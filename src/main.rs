mod render;
mod scene;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use render::{AssetStore, CpuRenderer, FrameGraph, GpuRenderer};
use scene::{LayerKind, Scene};
use serde::Serialize;
use std::{
    fs::{self, File},
    io::BufWriter,
    path::{Path, PathBuf},
    time::Instant,
};
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(
    name = "parallax-forge",
    version,
    about = "Headless, agent-first 2.5D animation renderer",
    long_about = "A deterministic command-line renderer. No window system, editor, or GUI is required."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Parse and validate a scene without rendering.
    Validate {
        #[arg(long)]
        scene: PathBuf,
        /// Print a machine-readable JSON result.
        #[arg(long)]
        json: bool,
    },
    /// Inspect scene graph nodes and their evaluated screen transforms.
    Inspect {
        #[arg(long)]
        scene: PathBuf,
        /// Frame number used to evaluate animated transforms.
        #[arg(long)]
        frame: Option<u64>,
        /// Print a machine-readable JSON result.
        #[arg(long)]
        json: bool,
    },
    /// Enumerate graphics adapters visible to wgpu.
    Capabilities {
        /// Print a machine-readable JSON result.
        #[arg(long)]
        json: bool,
    },
    /// Create a render plan without rendering or creating output files.
    Plan {
        #[arg(long)]
        scene: PathBuf,
        #[arg(long, value_enum, default_value_t = BackendArg::Auto)]
        backend: BackendArg,
        #[arg(long)]
        start: Option<u64>,
        #[arg(long)]
        end: Option<u64>,
        /// Print a machine-readable JSON result.
        #[arg(long)]
        json: bool,
    },
    /// Render a frame range to a numbered PNG image sequence.
    Render {
        #[arg(long)]
        scene: PathBuf,
        #[arg(long, alias = "output-dir")]
        output: PathBuf,
        /// auto prefers a hardware adapter and falls back to the CPU renderer.
        #[arg(long, value_enum, default_value_t = BackendArg::Auto)]
        backend: BackendArg,
        #[arg(long)]
        start: Option<u64>,
        #[arg(long)]
        end: Option<u64>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum BackendArg {
    Auto,
    Gpu,
    Cpu,
}

#[derive(Debug, Serialize)]
struct AdapterReport {
    name: String,
    backend: String,
    device_type: String,
    hardware_gpu: bool,
    vendor_id: u32,
    device_id: u32,
}

#[derive(Debug, Serialize)]
struct RenderManifest {
    engine: &'static str,
    engine_version: &'static str,
    project_name: String,
    scene_file: String,
    width: u32,
    height: u32,
    fps_numerator: u32,
    fps_denominator: u32,
    start_frame: u64,
    end_frame: u64,
    rendered_frames: u64,
    requested_backend: String,
    actual_backend: String,
    adapter: Option<String>,
    cpu_fallback_frames: u64,
    elapsed_ms: u128,
    output_format: &'static str,
    texture_assets: usize,
    texture_bytes_decoded: u64,
    masked_layers: usize,
    clipped_layers: usize,
    blend_modes: serde_json::Value,
    post_process_passes: usize,
    post_process_backend: &'static str,
    post_process_peak_bytes: u64,
    post_process: serde_json::Value,
}

fn main() {
    init_logging();
    if let Err(error) = run() {
        eprintln!("parallax-forge: {error:#}");
        std::process::exit(1);
    }
}

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Validate { scene, json } => validate_command(&scene, json),
        Commands::Inspect { scene, frame, json } => inspect_command(&scene, frame, json),
        Commands::Capabilities { json } => capabilities_command(json),
        Commands::Plan {
            scene,
            backend,
            start,
            end,
            json,
        } => plan_command(&scene, backend, start, end, json),
        Commands::Render {
            scene,
            output,
            backend,
            start,
            end,
        } => render_command(&scene, &output, backend, start, end),
    }
}

fn load_scene(path: &Path) -> Result<Scene> {
    let bytes =
        fs::read(path).with_context(|| format!("could not read scene: {}", path.display()))?;
    let scene: Scene = serde_json::from_slice(&bytes)
        .with_context(|| format!("scene JSON is invalid: {}", path.display()))?;
    scene.validate()?;
    Ok(scene)
}

fn shape_counts(scene_data: &Scene) -> serde_json::Map<String, serde_json::Value> {
    let mut counts = serde_json::Map::new();
    counts.insert("rectangle".to_string(), serde_json::json!(0));
    counts.insert("ellipse".to_string(), serde_json::json!(0));
    counts.insert("rounded_rectangle".to_string(), serde_json::json!(0));
    for layer in scene_data
        .layers
        .iter()
        .filter(|layer| layer.kind == LayerKind::Layer)
    {
        let key = match layer.shape {
            crate::scene::LayerShape::Rectangle => "rectangle",
            crate::scene::LayerShape::Ellipse => "ellipse",
            crate::scene::LayerShape::RoundedRectangle => "rounded_rectangle",
        };
        let current = counts
            .get(key)
            .and_then(|value| value.as_u64())
            .unwrap_or(0);
        counts.insert(key.to_string(), serde_json::json!(current + 1));
    }
    counts
}

fn compositing_counts(scene_data: &Scene) -> serde_json::Value {
    let mut blend_modes = serde_json::Map::new();
    for mode in ["normal", "add", "multiply", "screen"] {
        blend_modes.insert(mode.to_string(), serde_json::json!(0));
    }
    let mut masked_layers = 0_u64;
    let mut clipped_layers = 0_u64;
    for layer in scene_data
        .layers
        .iter()
        .filter(|layer| layer.kind == LayerKind::Layer)
    {
        let mode = match layer.blend_mode {
            scene::BlendMode::Normal => "normal",
            scene::BlendMode::Add => "add",
            scene::BlendMode::Multiply => "multiply",
            scene::BlendMode::Screen => "screen",
        };
        let current = blend_modes
            .get(mode)
            .and_then(|value| value.as_u64())
            .unwrap_or(0);
        blend_modes.insert(mode.to_string(), serde_json::json!(current + 1));
        if layer.mask.is_some() {
            masked_layers += 1;
        }
        if layer.clip_rect.is_some() {
            clipped_layers += 1;
        }
    }
    serde_json::json!({
        "blend_modes": blend_modes,
        "masked_layers": masked_layers,
        "clipped_layers": clipped_layers
    })
}

fn post_process_report(scene_data: &Scene) -> serde_json::Value {
    let effects: Vec<serde_json::Value> = scene_data.post_process.iter().map(|effect| match effect {
        scene::PostEffect::Exposure { stops } => serde_json::json!({"type":"exposure", "stops":stops}),
        scene::PostEffect::Contrast { amount } => serde_json::json!({"type":"contrast", "amount":amount}),
        scene::PostEffect::Saturation { amount } => serde_json::json!({"type":"saturation", "amount":amount}),
        scene::PostEffect::GaussianBlur { radius } => serde_json::json!({"type":"gaussian_blur", "radius":radius}),
        scene::PostEffect::Bloom { threshold, radius, intensity } => serde_json::json!({"type":"bloom", "threshold":threshold, "radius":radius, "intensity":intensity}),
    }).collect();
    serde_json::json!({"pass_count": effects.len(), "execution_backend": "cpu_shared_post_stage", "effects": effects})
}

fn validate_command(path: &Path, json: bool) -> Result<()> {
    let scene = load_scene(path)?;
    let assets = AssetStore::load_for_scene(path, &scene)?;
    if json {
        println!(
            "{}",
            serde_json::json!({
                "valid": true,
                "schema_version": scene.schema_version,
                "project": scene.project.name,
                "layers": scene.layers.len(),
                "frame_start": scene.render.frame_start,
                "frame_end": scene.render.frame_end,
                "width": scene.render.width,
                "height": scene.render.height,
                "shape_primitives": shape_counts(&scene),
                "texture_assets": assets.texture_count(),
                "texture_bytes_decoded": assets.decoded_bytes(),
                "compositing": compositing_counts(&scene),
                "post_process": post_process_report(&scene)
            })
        );
    } else {
        let shapes = shape_counts(&scene);
        println!(
            "VALID: '{}' — {} layers, {}x{}, frames {}..{} | shapes: {}",
            scene.project.name,
            scene.layers.len(),
            scene.render.width,
            scene.render.height,
            scene.render.frame_start,
            scene.render.frame_end,
            shapes
                .iter()
                .map(|(name, count)| format!("{name}={count}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        println!(
            "Textures/masks: {} PNG asset(s), {} decoded bytes",
            assets.texture_count(),
            assets.decoded_bytes()
        );
        println!("Compositing: {}", compositing_counts(&scene));
        println!("Post-processing: {} pass(es)", scene.post_process.len());
    }
    Ok(())
}

fn inspect_command(path: &Path, frame_override: Option<u64>, json: bool) -> Result<()> {
    let scene = load_scene(path)?;
    let assets = AssetStore::load_for_scene(path, &scene)?;
    let evaluator = scene.compile()?;
    let frame = frame_override.unwrap_or(scene.render.frame_start);
    if frame < scene.render.frame_start || frame > scene.render.frame_end {
        bail!(
            "inspect frame {frame} is outside scene range {}..{}",
            scene.render.frame_start,
            scene.render.frame_end
        );
    }
    let evaluated = evaluator.evaluate(frame, &assets)?;
    let mut child_counts = std::collections::HashMap::<&str, usize>::new();
    for layer in &scene.layers {
        if let Some(parent) = layer.parent_id.as_deref() {
            *child_counts.entry(parent).or_default() += 1;
        }
    }
    let nodes: Vec<serde_json::Value> = scene.layers.iter().map(|layer| {
        serde_json::json!({
            "id": layer.id,
            "name": layer.name,
            "kind": match layer.kind { LayerKind::Layer => "layer", LayerKind::Group => "group" },
            "parent_id": layer.parent_id,
            "child_count": child_counts.get(layer.id.as_str()).copied().unwrap_or(0),
            "visible": layer.visible,
            "texture": layer.texture,
            "mask": layer.mask.as_ref().map(|mask| serde_json::json!({"texture": mask.texture, "channel": format!("{:?}", mask.channel).to_lowercase(), "invert": mask.invert})),
            "blend_mode": format!("{:?}", layer.blend_mode).to_lowercase(),
            "clip_rect": layer.clip_rect,
            "keyframe_count": layer.keyframes.len()
        })
    }).collect();
    let evaluated_nodes: Vec<serde_json::Value> = evaluated
        .iter()
        .map(|layer| {
            serde_json::json!({
                "id": layer.id,
                "world_z": layer.z,
                "screen_center": layer.center,
                "screen_half_size": layer.half_size,
                "screen_rotation_radians": layer.rotation_radians
            })
        })
        .collect();
    let group_count = scene
        .layers
        .iter()
        .filter(|layer| layer.kind == LayerKind::Group)
        .count();
    let report = serde_json::json!({
        "engine": "Parallax Forge",
        "engine_version": env!("CARGO_PKG_VERSION"),
        "project": scene.project.name,
        "frame": frame,
        "graph": {
            "node_count": scene.layers.len(),
            "group_count": group_count,
            "renderable_node_count": scene.layers.len() - group_count,
            "animated_camera_keyframes": scene.camera.keyframes.len(),
            "nodes": nodes
        },
        "evaluated_render_layers": evaluated_nodes,
        "post_process": post_process_report(&scene)
    });
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("Scene graph: '{}' at frame {}", scene.project.name, frame);
        println!(
            "{} nodes | {} groups | {} renderable nodes | {} camera keyframes",
            scene.layers.len(),
            group_count,
            scene.layers.len() - group_count,
            scene.camera.keyframes.len()
        );
        for layer in &scene.layers {
            let kind = if layer.kind == LayerKind::Group {
                "GROUP"
            } else {
                "LAYER"
            };
            let parent = layer.parent_id.as_deref().unwrap_or("<root>");
            println!(
                "  [{kind}] {} <- {} ({} keyframes)",
                layer.id,
                parent,
                layer.keyframes.len()
            );
        }
        println!("Evaluated visible render layers: {}", evaluated.len());
    }
    Ok(())
}

fn capabilities_command(json: bool) -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let reports: Vec<AdapterReport> = adapters
        .into_iter()
        .map(|adapter| {
            let info = adapter.get_info();
            AdapterReport {
                name: info.name,
                backend: format!("{:?}", info.backend),
                device_type: format!("{:?}", info.device_type),
                hardware_gpu: info.device_type != wgpu::DeviceType::Cpu,
                vendor_id: info.vendor,
                device_id: info.device,
            }
        })
        .collect();

    if json {
        println!(
            "{}",
            serde_json::json!({
                "engine": "Parallax Forge",
                "gpu_api": "wgpu",
                "adapters": reports,
                "cpu_fallback": true,
                "scene_graph": [
                    "parent_child_transforms",
                    "non_rendering_groups",
                    "inherited_visibility_opacity"
                ],
                "camera_animation": ["position", "rotation_deg", "focal_length"],
                "shape_primitives": ["rectangle", "ellipse", "rounded_rectangle"],
                "texture_formats": ["png-rgba8", "png-rgb8", "png-grayscale"],
                "compositing": {
                    "blend_modes": ["normal", "add", "multiply", "screen"],
                    "mask_channels": ["alpha", "luma", "red"],
                    "local_clip_rect": true
                },
                "post_process": {
                    "effects": [
                        "exposure",
                        "contrast",
                        "saturation",
                        "gaussian_blur",
                        "bloom"
                    ],
                    "execution_backend": "cpu_shared_post_stage"
                },
                "output": ["png-sequence"]
            })
        );
    } else {
        println!("Parallax Forge capabilities");
        println!("GPU API: wgpu / Vulkan, Metal, Direct3D 12, OpenGL where enabled by the build");
        if reports.is_empty() {
            println!("No GPU adapters found. CPU rendering is available.");
        } else {
            for (index, adapter) in reports.iter().enumerate() {
                println!(
                    "  [{}] {} | backend={} | type={} | hardware_gpu={} | vendor={:#06x} device={:#06x}",
                    index,
                    adapter.name,
                    adapter.backend,
                    adapter.device_type,
                    adapter.hardware_gpu,
                    adapter.vendor_id,
                    adapter.device_id
                );
            }
        }
        println!("CPU fallback: available");
        println!("Scene graph: parent-child transforms, groups, inherited visibility and opacity");
        println!("Camera animation: position, rotation, focal length");
        println!("Shape primitives: rectangle, ellipse, rounded_rectangle");
        println!("Image assets: PNG textures, bilinear filtering, sprite-sheet UV crops");
        println!(
            "Compositing: normal, add, multiply, screen; alpha/luma/red masks; local clipping"
        );
        println!(
            "Post effects: exposure, contrast, saturation, Gaussian blur, bloom (shared CPU post stage)"
        );
        println!("Current output: numbered PNG sequence");
    }
    Ok(())
}

fn plan_command(
    scene_path: &Path,
    requested_backend: BackendArg,
    start_override: Option<u64>,
    end_override: Option<u64>,
    json: bool,
) -> Result<()> {
    let scene = load_scene(scene_path)?;
    let assets = AssetStore::load_for_scene(scene_path, &scene)?;
    let frame_graph = FrameGraph::compile(&scene.post_process);
    let start = start_override.unwrap_or(scene.render.frame_start);
    let end = end_override.unwrap_or(scene.render.frame_end);
    if start > end {
        bail!("start frame ({start}) must be <= end frame ({end})");
    }
    if end - start > 1_000_000 {
        bail!("requested range exceeds the safety limit of 1,000,001 frames");
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter_count = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()))
        .into_iter()
        .filter(|adapter| adapter.get_info().device_type != wgpu::DeviceType::Cpu)
        .count();
    if matches!(requested_backend, BackendArg::Gpu) && adapter_count == 0 {
        bail!("GPU backend was requested, but no hardware GPU adapters were discovered");
    }
    let backend_plan = match requested_backend {
        BackendArg::Cpu => "cpu_forced",
        BackendArg::Gpu => "gpu_required_adapter_detected_device_not_yet_opened",
        BackendArg::Auto if adapter_count > 0 => "gpu_preferred_cpu_fallback_enabled",
        BackendArg::Auto => "cpu_only_no_adapter_detected",
    };
    let frame_count = end - start + 1;
    let pixels_per_frame = scene.render.width as u64 * scene.render.height as u64;
    let rgba8_bytes_per_frame = pixels_per_frame * 4;
    let total_uncompressed_rgba8_bytes = rgba8_bytes_per_frame.saturating_mul(frame_count);
    let report = serde_json::json!({
        "plan_only": true,
        "project": scene.project.name,
        "scene_file": scene_path.display().to_string(),
        "backend_plan": backend_plan,
        "discovered_gpu_adapters": adapter_count,
        "cpu_fallback_available": true,
        "width": scene.render.width,
        "height": scene.render.height,
        "fps": { "numerator": scene.render.fps.numerator, "denominator": scene.render.fps.denominator },
        "start_frame": start,
        "end_frame": end,
        "frame_count": frame_count,
        "layer_count": scene.layers.len(),
        "shape_primitives": shape_counts(&scene),
        "texture_asset_count": assets.texture_count(),
        "texture_bytes_decoded": assets.decoded_bytes(),
        "compositing": compositing_counts(&scene),
        "post_process": post_process_report(&scene),
        "post_process_backend": "cpu_shared_post_stage_after_gpu_or_cpu_raster",
        "post_process_peak_bytes_estimate": frame_graph.estimated_peak_bytes(scene.render.width, scene.render.height),
        "pixels_per_frame": pixels_per_frame,
        "rgba8_bytes_per_frame_uncompressed": rgba8_bytes_per_frame,
        "sequence_bytes_uncompressed_estimate": total_uncompressed_rgba8_bytes,
        "output_format": "png-sequence",
        "notes": [
            "Adapter discovery does not guarantee device creation or successful rendering.",
            "PNG file sizes vary with scene content and compression.",
            "This build does not yet package MP4/ProRes video."
        ]
    });
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("{}", report);
    }
    Ok(())
}

fn render_command(
    scene_path: &Path,
    output_dir: &Path,
    requested_backend: BackendArg,
    start_override: Option<u64>,
    end_override: Option<u64>,
) -> Result<()> {
    let scene = load_scene(scene_path)?;
    let assets = AssetStore::load_for_scene(scene_path, &scene)?;
    let evaluator = scene.compile()?;
    let frame_graph = FrameGraph::compile(&scene.post_process);
    let start = start_override.unwrap_or(scene.render.frame_start);
    let end = end_override.unwrap_or(scene.render.frame_end);
    if start > end {
        bail!("start frame ({start}) must be <= end frame ({end})");
    }
    if end - start > 1_000_000 {
        bail!("requested range exceeds the safety limit of 1,000,001 frames");
    }
    fs::create_dir_all(output_dir).with_context(|| {
        format!(
            "could not create output directory: {}",
            output_dir.display()
        )
    })?;

    let started = Instant::now();
    let (mut gpu, mut actual_backend, adapter_name) = match requested_backend {
        BackendArg::Cpu => (None, "cpu".to_string(), None),
        BackendArg::Gpu => {
            let renderer = pollster::block_on(GpuRenderer::new())
                .context("GPU backend requested, but a usable GPU could not be initialized")?;
            let name = renderer.adapter_name().to_string();
            (Some(renderer), "gpu".to_string(), Some(name))
        }
        BackendArg::Auto => match pollster::block_on(GpuRenderer::new()) {
            Ok(renderer) => {
                let name = renderer.adapter_name().to_string();
                info!(adapter = %name, "GPU renderer initialized");
                (Some(renderer), "gpu".to_string(), Some(name))
            }
            Err(error) => {
                warn!(error = %error, "GPU initialization failed; using CPU renderer");
                (None, "cpu".to_string(), None)
            }
        },
    };

    let cpu = CpuRenderer;
    let mut cpu_fallback_frames = 0_u64;
    let total_frames = end - start + 1;
    let mut completed = 0_u64;

    for frame_number in start..=end {
        let evaluated = evaluator.evaluate(frame_number, &assets)?;
        let background = scene.render.background;
        let gpu_result = if let Some(renderer) = gpu.as_mut() {
            Some(renderer.render(
                scene.render.width,
                scene.render.height,
                background,
                &evaluated,
            ))
        } else {
            None
        };
        let mut rgba = match gpu_result {
            Some(Ok(pixels)) => pixels,
            Some(Err(error)) if matches!(requested_backend, BackendArg::Auto) => {
                warn!(frame = frame_number, error = %error, "GPU frame failed; switching this and remaining frames to CPU");
                gpu = None;
                actual_backend = "gpu_with_cpu_fallback".to_string();
                cpu_fallback_frames += 1;
                cpu.render(
                    scene.render.width,
                    scene.render.height,
                    background,
                    &evaluated,
                )
            }
            Some(Err(error)) => {
                return Err(error).context(format!("GPU failed on frame {frame_number}"));
            }
            None => {
                if matches!(requested_backend, BackendArg::Auto) {
                    cpu_fallback_frames += 1;
                }
                cpu.render(
                    scene.render.width,
                    scene.render.height,
                    background,
                    &evaluated,
                )
            }
        };

        frame_graph
            .execute(scene.render.width, scene.render.height, &mut rgba)
            .with_context(|| format!("post-processing failed on frame {frame_number}"))?;

        let frame_path = output_dir.join(format!("frame_{frame_number:06}.png"));
        write_png_atomic(&frame_path, scene.render.width, scene.render.height, &rgba)?;
        completed += 1;
        if completed == 1 || completed == total_frames || completed % 25 == 0 {
            info!(
                frame = frame_number,
                completed,
                total = total_frames,
                backend = %actual_backend,
                "frame rendered"
            );
        }
    }

    let manifest = RenderManifest {
        engine: "Parallax Forge",
        engine_version: env!("CARGO_PKG_VERSION"),
        project_name: scene.project.name.clone(),
        scene_file: scene_path.display().to_string(),
        width: scene.render.width,
        height: scene.render.height,
        fps_numerator: scene.render.fps.numerator,
        fps_denominator: scene.render.fps.denominator,
        start_frame: start,
        end_frame: end,
        rendered_frames: completed,
        requested_backend: format!("{requested_backend:?}").to_lowercase(),
        actual_backend,
        adapter: adapter_name,
        cpu_fallback_frames,
        elapsed_ms: started.elapsed().as_millis(),
        output_format: "png-sequence",
        texture_assets: assets.texture_count(),
        texture_bytes_decoded: assets.decoded_bytes(),
        masked_layers: scene
            .layers
            .iter()
            .filter(|layer| layer.mask.is_some())
            .count(),
        clipped_layers: scene
            .layers
            .iter()
            .filter(|layer| layer.clip_rect.is_some())
            .count(),
        blend_modes: compositing_counts(&scene)["blend_modes"].clone(),
        post_process_passes: frame_graph.pass_count(),
        post_process_backend: "cpu_shared_post_stage",
        post_process_peak_bytes: frame_graph
            .estimated_peak_bytes(scene.render.width, scene.render.height),
        post_process: post_process_report(&scene),
    };
    write_json_atomic(&output_dir.join("render_manifest.json"), &manifest)?;
    println!("{}", serde_json::to_string_pretty(&manifest)?);
    Ok(())
}

fn write_png_atomic(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    let expected = width as usize * height as usize * 4;
    if rgba.len() != expected {
        bail!(
            "renderer returned {} bytes; expected {expected}",
            rgba.len()
        );
    }
    let temp_path = path.with_extension("png.partial");
    {
        let file = File::create(&temp_path)
            .with_context(|| format!("could not create output: {}", temp_path.display()))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().context("PNG header write failed")?;
        writer
            .write_image_data(rgba)
            .context("PNG pixel write failed")?;
    }
    fs::rename(&temp_path, path)
        .with_context(|| format!("could not atomically commit frame {}", path.display()))?;
    Ok(())
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let temp_path = path.with_extension("json.partial");
    {
        let file = File::create(&temp_path)?;
        serde_json::to_writer_pretty(BufWriter::new(file), value)?;
    }
    fs::rename(&temp_path, path)
        .with_context(|| format!("could not commit manifest {}", path.display()))?;
    Ok(())
}
