use super::RenderLayer;
use rayon::prelude::*;

/// Deterministic per-pixel software renderer. It is the guaranteed no-GPU path.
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
        pixels
            .par_chunks_mut(4)
            .enumerate()
            .for_each(|(index, rgba)| {
                let x = (index % width as usize) as f32 + 0.5;
                let y = (index / width as usize) as f32 + 0.5;
                let mut dst = background;
                for layer in layers {
                    let dx = x - layer.center[0];
                    let dy = y - layer.center[1];
                    let (sin, cos) = layer.rotation_radians.sin_cos();
                    // Inverse-rotate the sample point into the layer's local rectangle.
                    let local_x = dx * cos + dy * sin;
                    let local_y = -dx * sin + dy * cos;
                    if local_x.abs() <= layer.half_size[0] && local_y.abs() <= layer.half_size[1] {
                        let alpha = layer.color[3].clamp(0.0, 1.0);
                        let inverse_alpha = 1.0 - alpha;
                        dst[0] = layer.color[0] * alpha + dst[0] * inverse_alpha;
                        dst[1] = layer.color[1] * alpha + dst[1] * inverse_alpha;
                        dst[2] = layer.color[2] * alpha + dst[2] * inverse_alpha;
                        dst[3] = alpha + dst[3] * inverse_alpha;
                    }
                }
                // Scene compositing is performed in linear light; PNG output is display-referred sRGB.
                rgba[0] = to_u8(linear_to_srgb(dst[0]));
                rgba[1] = to_u8(linear_to_srgb(dst[1]));
                rgba[2] = to_u8(linear_to_srgb(dst[2]));
                rgba[3] = to_u8(dst[3]);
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
