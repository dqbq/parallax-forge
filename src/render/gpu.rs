use super::{RenderLayer, RenderShape};
use anyhow::{Context, Result, anyhow, bail};
use bytemuck::{Pod, Zeroable};
use std::{collections::HashMap, mem::size_of, sync::mpsc, time::Duration};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 2],
    color: [f32; 4],
    local_position: [f32; 2],
    shape_data: [f32; 2],
    uv: [f32; 2],
}

const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4, 2 => Float32x2, 3 => Float32x2, 4 => Float32x2];
const WHITE_TEXTURE_KEY: &str = "__parallax_forge_builtin_white";

struct GpuTexture {
    _texture: wgpu::Texture,
    _view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

pub struct GpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    adapter_name: String,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    textures: HashMap<String, GpuTexture>,
    max_texture_dimension_2d: u32,
}

impl GpuRenderer {
    pub async fn new() -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
            .context("wgpu did not find a hardware graphics adapter")?;

        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            bail!("wgpu selected a software CPU adapter rather than a hardware GPU");
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .context("wgpu could not create a logical device")?;
        let max_texture_dimension_2d = device.limits().max_texture_dimension_2d;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("parallax-forge-flat-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/flat.wgsl").into()),
        });
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX_ATTRIBUTES,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("parallax-forge-2d-composite-pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(vertex_layout)],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let texture_layout = pipeline.get_bind_group_layout(0);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("parallax-forge-linear-clamp-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let white = upload_texture(
            &device,
            &queue,
            &texture_layout,
            &sampler,
            TextureUpload {
                label: WHITE_TEXTURE_KEY,
                width: 1,
                height: 1,
                rgba: &[255, 255, 255, 255],
            },
        );
        let mut textures = HashMap::new();
        textures.insert(WHITE_TEXTURE_KEY.to_string(), white);

        Ok(Self {
            device,
            queue,
            pipeline,
            adapter_name: format!("{} ({:?})", info.name, info.backend),
            texture_layout,
            sampler,
            textures,
            max_texture_dimension_2d,
        })
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn render(
        &mut self,
        width: u32,
        height: u32,
        background: [f32; 4],
        layers: &[RenderLayer],
    ) -> Result<Vec<u8>> {
        let mut vertices = Vec::with_capacity(layers.len() * 6);
        for layer in layers {
            if let Some(asset) = &layer.texture {
                if asset.width > self.max_texture_dimension_2d
                    || asset.height > self.max_texture_dimension_2d
                {
                    bail!(
                        "texture '{}' is {}x{}, exceeding this GPU device's {}-pixel 2D texture limit",
                        asset.key,
                        asset.width,
                        asset.height,
                        self.max_texture_dimension_2d
                    );
                }
                if !self.textures.contains_key(&asset.key) {
                    let uploaded = upload_texture(
                        &self.device,
                        &self.queue,
                        &self.texture_layout,
                        &self.sampler,
                        TextureUpload {
                            label: &asset.key,
                            width: asset.width,
                            height: asset.height,
                            rgba: &asset.rgba,
                        },
                    );
                    self.textures.insert(asset.key.clone(), uploaded);
                }
            }
            append_quad(&mut vertices, layer, width, height);
        }

        let vertex_buffer = if vertices.is_empty() {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("empty-vertex-buffer"),
                size: size_of::<Vertex>() as u64,
                usage: wgpu::BufferUsages::VERTEX,
                mapped_at_creation: false,
            })
        } else {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("frame-layer-vertices"),
                    contents: bytemuck::cast_slice(&vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                })
        };

        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen-frame-target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let unpadded_bytes_per_row = width.checked_mul(4).context("frame row size overflow")?;
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_bytes_per_row
            .div_ceil(alignment)
            .checked_mul(alignment)
            .context("padded frame row size overflow")?;
        let buffer_size = padded_bytes_per_row as u64 * height as u64;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame-readback-buffer"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let color_attachments = [Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: background[0] as f64,
                    g: background[1] as f64,
                    b: background[2] as f64,
                    a: background[3] as f64,
                }),
                store: wgpu::StoreOp::Store,
            },
        })];

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame-render-and-readback-encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("offscreen-2d-composite-pass"),
                color_attachments: &color_attachments,
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !vertices.is_empty() {
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                for (index, layer) in layers.iter().enumerate() {
                    let texture_key = layer
                        .texture
                        .as_ref()
                        .map(|asset| asset.key.as_str())
                        .unwrap_or(WHITE_TEXTURE_KEY);
                    let gpu_texture = self
                        .textures
                        .get(texture_key)
                        .ok_or_else(|| anyhow!("GPU texture cache is missing '{}'", texture_key))?;
                    pass.set_bind_group(0, &gpu_texture.bind_group, &[]);
                    let first_vertex = index as u32 * 6;
                    pass.draw(first_vertex..first_vertex + 6, 0..1);
                }
            }
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let submission = self.queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        let (sender, receiver) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: submission,
                timeout: Some(Duration::from_secs(60)),
            })
            .map_err(|error| anyhow!("GPU readback wait failed: {error}"))?;
        receiver
            .recv()
            .context("GPU readback callback did not arrive")?
            .context("GPU readback mapping failed")?;

        let mapped = slice
            .get_mapped_range()
            .map_err(|error| anyhow!("GPU readback range failed: {error}"))?;
        let mut rgba = vec![0_u8; width as usize * height as usize * 4];
        for row in 0..height as usize {
            let src_start = row * padded_bytes_per_row as usize;
            let src_end = src_start + unpadded_bytes_per_row as usize;
            let dst_start = row * unpadded_bytes_per_row as usize;
            let dst_end = dst_start + unpadded_bytes_per_row as usize;
            rgba[dst_start..dst_end].copy_from_slice(&mapped[src_start..src_end]);
        }
        drop(mapped);
        readback.unmap();
        Ok(rgba)
    }
}

struct TextureUpload<'a> {
    label: &'a str,
    width: u32,
    height: u32,
    rgba: &'a [u8],
}

fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    upload: TextureUpload<'_>,
) -> GpuTexture {
    let TextureUpload {
        label,
        width,
        height,
        rgba,
    } = upload;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });
    GpuTexture {
        _texture: texture,
        _view: view,
        bind_group,
    }
}

fn append_quad(vertices: &mut Vec<Vertex>, layer: &RenderLayer, width: u32, height: u32) {
    let (sin, cos) = layer.rotation_radians.sin_cos();
    let local = [
        [-layer.half_size[0], -layer.half_size[1]],
        [layer.half_size[0], -layer.half_size[1]],
        [layer.half_size[0], layer.half_size[1]],
        [-layer.half_size[0], layer.half_size[1]],
    ];
    let mut corners = [[0.0_f32; 2]; 4];
    for (index, point) in local.iter().enumerate() {
        let x = point[0] * cos - point[1] * sin + layer.center[0];
        let y = point[0] * sin + point[1] * cos + layer.center[1];
        corners[index] = [
            (x / width as f32) * 2.0 - 1.0,
            1.0 - (y / height as f32) * 2.0,
        ];
    }
    let alpha_color = layer.color;
    let shape_type = match layer.shape {
        RenderShape::Rectangle => 0.0,
        RenderShape::Ellipse => 1.0,
        RenderShape::RoundedRectangle => 2.0,
    };
    let local_positions = [
        [-1.0_f32, -1.0_f32],
        [1.0_f32, -1.0_f32],
        [1.0_f32, 1.0_f32],
        [-1.0_f32, 1.0_f32],
    ];
    let safe_uv_rect = layer
        .texture
        .as_ref()
        .map(|asset| asset.texel_safe_uv_rect(layer.uv_rect))
        .unwrap_or([0.5, 0.5, 0.5, 0.5]);
    let uv_positions = [
        [safe_uv_rect[0], safe_uv_rect[1]],
        [safe_uv_rect[2], safe_uv_rect[1]],
        [safe_uv_rect[2], safe_uv_rect[3]],
        [safe_uv_rect[0], safe_uv_rect[3]],
    ];
    let shape_data = [shape_type, layer.corner_radius.clamp(0.0, 1.0)];
    let indices = [0_usize, 1, 2, 0, 2, 3];
    for index in indices {
        vertices.push(Vertex {
            position: corners[index],
            color: alpha_color,
            local_position: local_positions[index],
            shape_data,
            uv: uv_positions[index],
        });
    }
}
