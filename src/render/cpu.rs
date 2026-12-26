use super::{RenderLayer, RenderShape};
use rayon::prelude::*;

const TILE_SIZE: u32 = 32;

struct PreparedLayer<'a> {
    source: &'a RenderLayer,
    sin: f32,
    cos: f32,
    inverse_half_size: [f32; 2],
}

/// Deterministic tiled software renderer. The 32x32 spatial bins avoid testing every
/// scene layer against every pixel, which is important for CPU fallback on dense scenes.
pub struct CpuRenderer;

impl CpuRenderer {
    pub fn render(
        &self,
        width: u32,
        height: u32,
        background: [f32; 4],
        layers: &[RenderLayer],
    ) -> Vec<u8> {
        let mut pixels = vec![0_u8; width as usize * height as usize * 4];
        if width == 0 || height == 0 {
            return pixels;
        }

        let tile_columns = width.div_ceil(TILE_SIZE) as usize;
        let tile_rows = height.div_ceil(TILE_SIZE) as usize;
        let mut tile_bins = vec![Vec::<usize>::new(); tile_columns * tile_rows];
        let mut prepared = Vec::with_capacity(layers.len());

        for layer in layers {
            let (sin, cos) = layer.rotation_radians.sin_cos();
            let extent_x = cos.abs() * layer.half_size[0] + sin.abs() * layer.half_size[1];
            let extent_y = sin.abs() * layer.half_size[0] + cos.abs() * layer.half_size[1];
            let left = (layer.center[0] - extent_x)
                .floor()
                .clamp(0.0, width as f32) as u32;
            let top = (layer.center[1] - extent_y)
                .floor()
                .clamp(0.0, height as f32) as u32;
            let right = (layer.center[0] + extent_x).ceil().clamp(0.0, width as f32) as u32;
            let bottom = (layer.center[1] + extent_y)
                .ceil()
                .clamp(0.0, height as f32) as u32;
            if right <= left || bottom <= top {
                continue;
            }

            let prepared_index = prepared.len();
            prepared.push(PreparedLayer {
                source: layer,
                sin,
                cos,
                inverse_half_size: [1.0 / layer.half_size[0], 1.0 / layer.half_size[1]],
            });

            let min_tile_x = (left / TILE_SIZE) as usize;
            let max_tile_x = ((right - 1) / TILE_SIZE) as usize;
            let min_tile_y = (top / TILE_SIZE) as usize;
            let max_tile_y = ((bottom - 1) / TILE_SIZE) as usize;
            for tile_y in min_tile_y..=max_tile_y {
                for tile_x in min_tile_x..=max_tile_x {
                    tile_bins[tile_y * tile_columns + tile_x].push(prepared_index);
                }
            }
        }

        let row_bytes = width as usize * 4;
        pixels
            .par_chunks_mut(row_bytes)
            .enumerate()
            .for_each(|(y, row)| {
                let tile_y = y / TILE_SIZE as usize;
                let py = y as f32 + 0.5;
                for (x, rgba) in row.chunks_exact_mut(4).enumerate() {
                    let tile_x = x / TILE_SIZE as usize;
                    let candidate_layers = &tile_bins[tile_y * tile_columns + tile_x];
                    let px = x as f32 + 0.5;
                    let mut dst = background;

                    for &prepared_index in candidate_layers {
                        let item = &prepared[prepared_index];
                        let layer = item.source;
                        let dx = px - layer.center[0];
                        let dy = py - layer.center[1];
                        // Inverse-rotate the sample point into the layer's local rectangle.
                        let local_x = dx * item.cos + dy * item.sin;
                        let local_y = -dx * item.sin + dy * item.cos;
                        let unit_x = local_x * item.inverse_half_size[0];
                        let unit_y = local_y * item.inverse_half_size[1];
                        if inside_shape(layer.shape, layer.corner_radius, unit_x, unit_y) {
                            let safe_uv_rect = layer
                                .texture
                                .as_ref()
                                .map(|texture| texture.texel_safe_uv_rect(layer.uv_rect))
                                .unwrap_or([0.5, 0.5, 0.5, 0.5]);
                            let uv = [
                                safe_uv_rect[0]
                                    + (unit_x * 0.5 + 0.5) * (safe_uv_rect[2] - safe_uv_rect[0]),
                                safe_uv_rect[1]
                                    + (unit_y * 0.5 + 0.5) * (safe_uv_rect[3] - safe_uv_rect[1]),
                            ];
                            let texel = layer
                                .texture
                                .as_ref()
                                .map(|texture| texture.sample_linear(uv[0], uv[1]))
                                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                            let source = [
                                layer.color[0] * texel[0],
                                layer.color[1] * texel[1],
                                layer.color[2] * texel[2],
                                (layer.color[3] * texel[3]).clamp(0.0, 1.0),
                            ];
                            let alpha = source[3];
                            let inverse_alpha = 1.0 - alpha;
                            dst[0] = source[0] * alpha + dst[0] * inverse_alpha;
                            dst[1] = source[1] * alpha + dst[1] * inverse_alpha;
                            dst[2] = source[2] * alpha + dst[2] * inverse_alpha;
                            dst[3] = alpha + dst[3] * inverse_alpha;
                        }
                    }

                    // Scene compositing is performed in linear light; PNG output is display-referred sRGB.
                    rgba[0] = to_u8(linear_to_srgb(dst[0]));
                    rgba[1] = to_u8(linear_to_srgb(dst[1]));
                    rgba[2] = to_u8(linear_to_srgb(dst[2]));
                    rgba[3] = to_u8(dst[3]);
                }
            });
        pixels
    }
}

fn linear_to_srgb(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

fn to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Shape coverage test in normalized local coordinates [-1, 1].
#[inline]
fn inside_shape(shape: RenderShape, corner_radius: f32, x: f32, y: f32) -> bool {
    match shape {
        RenderShape::Rectangle => x.abs() <= 1.0 && y.abs() <= 1.0,
        RenderShape::Ellipse => x * x + y * y <= 1.0,
        RenderShape::RoundedRectangle => {
            let radius = corner_radius.clamp(0.0, 1.0);
            let qx = x.abs() - (1.0 - radius);
            let qy = y.abs() - (1.0 - radius);
            let outside_x = qx.max(0.0);
            let outside_y = qy.max(0.0);
            let signed_distance = outside_x.hypot(outside_y) + qx.max(qy).min(0.0) - radius;
            signed_distance <= 0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ellipse_rejects_its_corners() {
        assert!(inside_shape(RenderShape::Ellipse, 0.18, 0.0, 0.0));
        assert!(!inside_shape(RenderShape::Ellipse, 0.18, 0.95, 0.95));
    }

    #[test]
    fn rounded_rectangle_rounds_only_the_corners() {
        assert!(inside_shape(RenderShape::RoundedRectangle, 0.2, 0.0, 0.0));
        assert!(!inside_shape(
            RenderShape::RoundedRectangle,
            0.2,
            0.99,
            0.99
        ));
        assert!(inside_shape(RenderShape::RoundedRectangle, 0.2, 0.8, 0.8));
    }

    #[test]
    fn cpu_renderer_renders_ellipse_inside_its_bounds() {
        let layer = RenderLayer {
            id: "ellipse".into(),
            z: 0.0,
            center: [8.0, 8.0],
            half_size: [6.0, 6.0],
            rotation_radians: 0.0,
            shape: RenderShape::Ellipse,
            corner_radius: 0.18,
            color: [1.0, 0.0, 0.0, 1.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            texture: None,
        };
        let pixels = CpuRenderer.render(16, 16, [0.0, 0.0, 0.0, 1.0], &[layer]);
        let center = (8 * 16 + 8) * 4;
        let corner = (2 * 16 + 2) * 4;
        assert!(pixels[center] > 240);
        assert_eq!(&pixels[corner..corner + 3], &[0, 0, 0]);
    }
    #[test]
    fn cpu_renderer_samples_texture_in_linear_light() {
        let texture = std::sync::Arc::new(super::super::TextureAsset {
            key: "test-green".into(),
            width: 1,
            height: 1,
            rgba: vec![0, 255, 0, 255],
        });
        let layer = RenderLayer {
            id: "textured-quad".into(),
            z: 0.0,
            center: [0.5, 0.5],
            half_size: [1.0, 1.0],
            rotation_radians: 0.0,
            shape: RenderShape::Rectangle,
            corner_radius: 0.18,
            color: [1.0, 1.0, 1.0, 1.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            texture: Some(texture),
        };
        let pixels = CpuRenderer.render(1, 1, [0.0, 0.0, 0.0, 1.0], &[layer]);
        assert_eq!(&pixels[0..4], &[0, 255, 0, 255]);
    }
}
