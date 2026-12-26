use super::{RenderBlendMode, RenderLayer, RenderMaskChannel, RenderShape};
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
                            let local_u = unit_x * 0.5 + 0.5;
                            let local_v = unit_y * 0.5 + 0.5;
                            if layer.clip_rect.is_some_and(|clip| {
                                local_u < clip[0]
                                    || local_v < clip[1]
                                    || local_u > clip[2]
                                    || local_v > clip[3]
                            }) {
                                continue;
                            }

                            let safe_uv_rect = layer
                                .texture
                                .as_ref()
                                .map(|texture| texture.texel_safe_uv_rect(layer.uv_rect))
                                .unwrap_or([0.5, 0.5, 0.5, 0.5]);
                            let uv = [
                                safe_uv_rect[0] + local_u * (safe_uv_rect[2] - safe_uv_rect[0]),
                                safe_uv_rect[1] + local_v * (safe_uv_rect[3] - safe_uv_rect[1]),
                            ];
                            let texel = layer
                                .texture
                                .as_ref()
                                .map(|texture| texture.sample_linear(uv[0], uv[1]))
                                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                            let mut mask_value = layer
                                .mask
                                .as_ref()
                                .map(|mask| {
                                    sample_mask_channel(
                                        mask.sample_linear(local_u, local_v),
                                        layer.mask_channel,
                                    )
                                })
                                .unwrap_or(1.0);
                            if layer.mask_invert {
                                mask_value = 1.0 - mask_value;
                            }
                            let source_rgb = [
                                layer.color[0] * texel[0],
                                layer.color[1] * texel[1],
                                layer.color[2] * texel[2],
                            ];
                            let alpha = (layer.color[3] * texel[3] * mask_value).clamp(0.0, 1.0);
                            composite_pixel(&mut dst, source_rgb, alpha, layer.blend_mode);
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

#[inline]
fn sample_mask_channel(sample: [f32; 4], channel: RenderMaskChannel) -> f32 {
    match channel {
        RenderMaskChannel::Alpha => sample[3],
        RenderMaskChannel::Luma => sample[0] * 0.2126 + sample[1] * 0.7152 + sample[2] * 0.0722,
        RenderMaskChannel::Red => sample[0],
    }
}

#[inline]
fn composite_pixel(dst: &mut [f32; 4], source: [f32; 3], alpha: f32, mode: RenderBlendMode) {
    let inverse_alpha = 1.0 - alpha;
    for channel in 0..3 {
        let premultiplied = source[channel] * alpha;
        dst[channel] = match mode {
            RenderBlendMode::Normal => premultiplied + dst[channel] * inverse_alpha,
            RenderBlendMode::Add => premultiplied + dst[channel],
            RenderBlendMode::Multiply => {
                premultiplied * dst[channel] + dst[channel] * inverse_alpha
            }
            RenderBlendMode::Screen => premultiplied * (1.0 - dst[channel]) + dst[channel],
        }
        .clamp(0.0, 1.0);
    }
    // Alpha remains source-over for every blend mode.
    dst[3] = (alpha + dst[3] * inverse_alpha).clamp(0.0, 1.0);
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
            mask: None,
            mask_channel: RenderMaskChannel::Alpha,
            mask_invert: false,
            clip_rect: None,
            blend_mode: RenderBlendMode::Normal,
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
            mask: None,
            mask_channel: RenderMaskChannel::Alpha,
            mask_invert: false,
            clip_rect: None,
            blend_mode: RenderBlendMode::Normal,
        };
        let pixels = CpuRenderer.render(1, 1, [0.0, 0.0, 0.0, 1.0], &[layer]);
        assert_eq!(&pixels[0..4], &[0, 255, 0, 255]);
    }

    #[test]
    fn blend_modes_match_expected_linear_equations() {
        let mut normal = [0.2, 0.4, 0.6, 1.0];
        composite_pixel(&mut normal, [0.8, 0.5, 0.25], 0.5, RenderBlendMode::Normal);
        assert!((normal[0] - 0.5).abs() < 0.0001);
        assert!((normal[1] - 0.45).abs() < 0.0001);

        let mut add = [0.2, 0.4, 0.6, 1.0];
        composite_pixel(&mut add, [0.8, 0.5, 0.25], 0.5, RenderBlendMode::Add);
        assert!((add[0] - 0.6).abs() < 0.0001);
        assert!((add[1] - 0.65).abs() < 0.0001);

        let mut multiply_partial = [0.2, 0.4, 0.6, 1.0];
        composite_pixel(
            &mut multiply_partial,
            [0.8, 0.5, 0.25],
            0.5,
            RenderBlendMode::Multiply,
        );
        assert!((multiply_partial[0] - 0.18).abs() < 0.0001);
        assert!((multiply_partial[1] - 0.30).abs() < 0.0001);

        let mut screen_partial = [0.2, 0.4, 0.6, 1.0];
        composite_pixel(
            &mut screen_partial,
            [0.8, 0.5, 0.25],
            0.5,
            RenderBlendMode::Screen,
        );
        assert!((screen_partial[0] - 0.52).abs() < 0.0001);
        assert!((screen_partial[1] - 0.55).abs() < 0.0001);

        let mut multiply = [0.2, 0.4, 0.6, 1.0];
        composite_pixel(
            &mut multiply,
            [0.8, 0.5, 0.25],
            1.0,
            RenderBlendMode::Multiply,
        );
        assert!((multiply[0] - 0.16).abs() < 0.0001);
        assert!((multiply[1] - 0.2).abs() < 0.0001);

        let mut screen = [0.2, 0.4, 0.6, 1.0];
        composite_pixel(&mut screen, [0.8, 0.5, 0.25], 1.0, RenderBlendMode::Screen);
        assert!((screen[0] - 0.84).abs() < 0.0001);
        assert!((screen[1] - 0.7).abs() < 0.0001);
    }

    #[test]
    fn local_clip_rectangle_rejects_pixels_outside_its_bounds() {
        let layer = RenderLayer {
            id: "clipped".into(),
            z: 0.0,
            center: [1.0, 0.5],
            half_size: [1.0, 0.5],
            rotation_radians: 0.0,
            shape: RenderShape::Rectangle,
            corner_radius: 0.18,
            color: [1.0, 0.0, 0.0, 1.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            texture: None,
            mask: None,
            mask_channel: RenderMaskChannel::Alpha,
            mask_invert: false,
            clip_rect: Some([0.0, 0.0, 0.5, 1.0]),
            blend_mode: RenderBlendMode::Normal,
        };
        let pixels = CpuRenderer.render(2, 1, [0.0, 0.0, 0.0, 1.0], &[layer]);
        assert!(pixels[0] > 240);
        assert_eq!(&pixels[4..7], &[0, 0, 0]);
    }

    #[test]
    fn alpha_mask_channel_is_applied_before_blending() {
        let mask = std::sync::Arc::new(super::super::TextureAsset {
            key: "mask-half".into(),
            width: 1,
            height: 1,
            rgba: vec![128, 128, 128, 128],
        });
        let layer = RenderLayer {
            id: "masked".into(),
            z: 0.0,
            center: [0.5, 0.5],
            half_size: [1.0, 1.0],
            rotation_radians: 0.0,
            shape: RenderShape::Rectangle,
            corner_radius: 0.18,
            color: [1.0, 0.0, 0.0, 1.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            texture: None,
            mask: Some(mask),
            mask_channel: RenderMaskChannel::Alpha,
            mask_invert: false,
            clip_rect: None,
            blend_mode: RenderBlendMode::Normal,
        };
        let pixels = CpuRenderer.render(1, 1, [0.0, 0.0, 0.0, 1.0], &[layer]);
        assert!(pixels[0] > 180 && pixels[0] < 200);
    }

    #[test]
    fn mask_channels_use_linear_rgb_for_luma_and_red() {
        let sample = [0.25, 0.5, 0.75, 0.125];
        assert!((sample_mask_channel(sample, RenderMaskChannel::Alpha) - 0.125).abs() < 0.0001);
        assert!((sample_mask_channel(sample, RenderMaskChannel::Red) - 0.25).abs() < 0.0001);
        let expected_luma = 0.25 * 0.2126 + 0.5 * 0.7152 + 0.75 * 0.0722;
        assert!(
            (sample_mask_channel(sample, RenderMaskChannel::Luma) - expected_luma).abs() < 0.0001
        );
    }

    #[test]
    fn inverted_alpha_mask_reverses_coverage() {
        let mask = std::sync::Arc::new(super::super::TextureAsset {
            key: "mask-quarter".into(),
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 64],
        });
        let layer = RenderLayer {
            id: "inverted-masked".into(),
            z: 0.0,
            center: [0.5, 0.5],
            half_size: [1.0, 1.0],
            rotation_radians: 0.0,
            shape: RenderShape::Rectangle,
            corner_radius: 0.18,
            color: [1.0, 0.0, 0.0, 1.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            texture: None,
            mask: Some(mask),
            mask_channel: RenderMaskChannel::Alpha,
            mask_invert: true,
            clip_rect: None,
            blend_mode: RenderBlendMode::Normal,
        };
        let pixels = CpuRenderer.render(1, 1, [0.0, 0.0, 0.0, 1.0], &[layer]);
        // 1 - 64/255 coverage in linear light, converted to display sRGB.
        assert!(pixels[0] > 220 && pixels[0] < 240);
    }
}
