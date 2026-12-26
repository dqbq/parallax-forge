use crate::scene::PostEffect;
use anyhow::{Result, bail};
use rayon::prelude::*;

#[derive(Debug, Clone, Copy)]
enum FramePass {
    Exposure(f32),
    Contrast(f32),
    Saturation(f32),
    GaussianBlur(u8),
    Bloom {
        threshold: f32,
        radius: u8,
        intensity: f32,
    },
}

/// Backend-neutral full-frame effect graph. The v0.6 implementation executes the
/// post stack in the shared CPU stage after either raster backend has produced RGBA8.
/// This guarantees matching CPU/GPU post output; native GPU effect passes are a later
/// optimization and are reported explicitly in the render manifest.
#[derive(Debug, Clone, Default)]
pub struct FrameGraph {
    passes: Vec<FramePass>,
}

impl FrameGraph {
    pub fn compile(effects: &[PostEffect]) -> Self {
        let passes = effects
            .iter()
            .map(|effect| match effect {
                PostEffect::Exposure { stops } => FramePass::Exposure(*stops),
                PostEffect::Contrast { amount } => FramePass::Contrast(*amount),
                PostEffect::Saturation { amount } => FramePass::Saturation(*amount),
                PostEffect::GaussianBlur { radius } => FramePass::GaussianBlur(*radius),
                PostEffect::Bloom {
                    threshold,
                    radius,
                    intensity,
                } => FramePass::Bloom {
                    threshold: *threshold,
                    radius: *radius,
                    intensity: *intensity,
                },
            })
            .collect();
        Self { passes }
    }

    pub fn pass_count(&self) -> usize {
        self.passes.len()
    }

    /// Conservative estimate of live RGBA8 plus float scratch storage for one frame.
    pub fn estimated_peak_bytes(&self, width: u32, height: u32) -> u64 {
        let per_pixel = if self
            .passes
            .iter()
            .any(|pass| matches!(pass, FramePass::Bloom { .. }))
        {
            68_u64
        } else if self
            .passes
            .iter()
            .any(|pass| matches!(pass, FramePass::GaussianBlur(_)))
        {
            52_u64
        } else if self.passes.is_empty() {
            4_u64
        } else {
            20_u64
        };
        (width as u64)
            .saturating_mul(height as u64)
            .saturating_mul(per_pixel)
    }

    pub fn execute(&self, width: u32, height: u32, rgba: &mut [u8]) -> Result<()> {
        if self.passes.is_empty() {
            return Ok(());
        }
        if width == 0 || height == 0 {
            bail!("frame graph dimensions must be greater than zero");
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| anyhow::anyhow!("frame graph RGBA buffer size overflow"))?;
        if rgba.len() != expected {
            bail!(
                "frame graph received invalid RGBA buffer: {}x{}, {} bytes (expected {})",
                width,
                height,
                rgba.len(),
                expected
            );
        }

        let mut pixels: Vec<[f32; 4]> = rgba
            .chunks_exact(4)
            .map(|pixel| {
                [
                    srgb_to_linear(pixel[0] as f32 / 255.0),
                    srgb_to_linear(pixel[1] as f32 / 255.0),
                    srgb_to_linear(pixel[2] as f32 / 255.0),
                    pixel[3] as f32 / 255.0,
                ]
            })
            .collect();

        for pass in &self.passes {
            match *pass {
                FramePass::Exposure(stops) => {
                    let multiplier = 2.0_f32.powf(stops);
                    pixels.par_iter_mut().for_each(|pixel| {
                        for channel in &mut pixel[0..3] {
                            *channel = (*channel * multiplier).clamp(0.0, 65_504.0);
                        }
                    });
                }
                FramePass::Contrast(amount) => {
                    pixels.par_iter_mut().for_each(|pixel| {
                        for channel in &mut pixel[0..3] {
                            *channel = ((*channel - 0.18) * amount + 0.18).clamp(0.0, 65_504.0);
                        }
                    });
                }
                FramePass::Saturation(amount) => {
                    pixels.par_iter_mut().for_each(|pixel| {
                        let luma = pixel[0] * 0.2126 + pixel[1] * 0.7152 + pixel[2] * 0.0722;
                        for channel in &mut pixel[0..3] {
                            *channel = (luma + (*channel - luma) * amount).clamp(0.0, 65_504.0);
                        }
                    });
                }
                FramePass::GaussianBlur(radius) => {
                    pixels = gaussian_blur(&pixels, width as usize, height as usize, radius);
                }
                FramePass::Bloom {
                    threshold,
                    radius,
                    intensity,
                } => {
                    let mut highlights = pixels.clone();
                    highlights
                        .par_iter_mut()
                        .zip(pixels.par_iter())
                        .for_each(|(out, source)| {
                            let luma = source[0] * 0.2126 + source[1] * 0.7152 + source[2] * 0.0722;
                            let contribution = if luma > threshold {
                                ((luma - threshold) / luma.max(1.0e-6)).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            out[0] = source[0] * contribution;
                            out[1] = source[1] * contribution;
                            out[2] = source[2] * contribution;
                            out[3] = source[3];
                        });
                    let bloom = gaussian_blur(&highlights, width as usize, height as usize, radius);
                    pixels
                        .par_iter_mut()
                        .zip(bloom.par_iter())
                        .for_each(|(base, glow)| {
                            for channel in 0..3 {
                                base[channel] = (base[channel] + glow[channel] * intensity)
                                    .clamp(0.0, 65_504.0);
                            }
                            base[3] = base[3].max((glow[3] * intensity).clamp(0.0, 1.0));
                        });
                }
            }
        }

        for (out, pixel) in rgba.chunks_exact_mut(4).zip(pixels.iter()) {
            out[0] = to_u8(linear_to_srgb(pixel[0]));
            out[1] = to_u8(linear_to_srgb(pixel[1]));
            out[2] = to_u8(linear_to_srgb(pixel[2]));
            out[3] = to_u8(pixel[3]);
        }
        Ok(())
    }
}

fn gaussian_blur(input: &[[f32; 4]], width: usize, height: usize, radius: u8) -> Vec<[f32; 4]> {
    let kernel = gaussian_kernel(radius as usize);
    let r = radius as isize;
    let mut horizontal = vec![[0.0_f32; 4]; input.len()];
    horizontal
        .par_iter_mut()
        .enumerate()
        .for_each(|(index, output)| {
            let x = (index % width) as isize;
            let y = index / width;
            let mut premul = [0.0_f32; 3];
            let mut alpha = 0.0_f32;
            for offset in -r..=r {
                let sample_x = (x + offset).clamp(0, width as isize - 1) as usize;
                let source = input[y * width + sample_x];
                let weight = kernel[(offset + r) as usize];
                for c in 0..3 {
                    premul[c] += source[c] * source[3] * weight;
                }
                alpha += source[3] * weight;
            }
            output[3] = alpha.clamp(0.0, 1.0);
            if alpha > 1.0e-6 {
                for c in 0..3 {
                    output[c] = premul[c] / alpha;
                }
            }
        });

    let mut output = vec![[0.0_f32; 4]; input.len()];
    output
        .par_iter_mut()
        .enumerate()
        .for_each(|(index, pixel)| {
            let x = index % width;
            let y = (index / width) as isize;
            let mut premul = [0.0_f32; 3];
            let mut alpha = 0.0_f32;
            for offset in -r..=r {
                let sample_y = (y + offset).clamp(0, height as isize - 1) as usize;
                let source = horizontal[sample_y * width + x];
                let weight = kernel[(offset + r) as usize];
                for c in 0..3 {
                    premul[c] += source[c] * source[3] * weight;
                }
                alpha += source[3] * weight;
            }
            pixel[3] = alpha.clamp(0.0, 1.0);
            if alpha > 1.0e-6 {
                for c in 0..3 {
                    pixel[c] = premul[c] / alpha;
                }
            }
        });
    output
}

fn gaussian_kernel(radius: usize) -> Vec<f32> {
    let sigma = (radius as f32 * 0.5).max(0.5);
    let mut weights: Vec<f32> = (-(radius as isize)..=radius as isize)
        .map(|offset| (-((offset * offset) as f32) / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f32 = weights.iter().sum();
    weights.iter_mut().for_each(|weight| *weight /= total);
    weights
}

#[inline]
fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
fn to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_graph_preserves_pixels() {
        let mut pixels = vec![20, 40, 60, 255];
        FrameGraph::default().execute(1, 1, &mut pixels).unwrap();
        assert_eq!(pixels, vec![20, 40, 60, 255]);
    }

    #[test]
    fn exposure_increases_linear_light_values() {
        let mut pixels = vec![128, 128, 128, 255];
        FrameGraph::compile(&[PostEffect::Exposure { stops: 1.0 }])
            .execute(1, 1, &mut pixels)
            .unwrap();
        assert!(pixels[0] > 170);
        assert_eq!(pixels[3], 255);
    }

    #[test]
    fn gaussian_blur_spreads_a_bright_pixel_and_preserves_alpha_edges() {
        let mut pixels = vec![0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 255];
        FrameGraph::compile(&[PostEffect::GaussianBlur { radius: 1 }])
            .execute(3, 1, &mut pixels)
            .unwrap();
        assert!(pixels[0] > 0 && pixels[8] > 0);
        assert!(pixels[4] < 255);
        assert_eq!(pixels[3], 255);
    }

    #[test]
    fn bloom_adds_spread_without_changing_frame_alpha() {
        let mut pixels = vec![0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 255];
        FrameGraph::compile(&[PostEffect::Bloom {
            threshold: 0.5,
            radius: 2,
            intensity: 1.0,
        }])
        .execute(3, 1, &mut pixels)
        .unwrap();
        assert!(pixels[0] > 0 && pixels[8] > 0);
        assert_eq!(pixels[3], 255);
        assert_eq!(pixels[7], 255);
    }

    #[test]
    fn invalid_frame_buffer_is_rejected() {
        let mut pixels = vec![0, 0, 0, 255];
        assert!(
            FrameGraph::compile(&[PostEffect::Exposure { stops: 1.0 }])
                .execute(2, 1, &mut pixels)
                .is_err()
        );
    }

    #[test]
    fn peak_memory_estimate_accounts_for_blur_and_bloom_scratch() {
        assert_eq!(FrameGraph::default().estimated_peak_bytes(10, 10), 400);
        assert_eq!(
            FrameGraph::compile(&[PostEffect::Exposure { stops: 0.0 }])
                .estimated_peak_bytes(10, 10),
            2_000
        );
        assert_eq!(
            FrameGraph::compile(&[PostEffect::GaussianBlur { radius: 1 }])
                .estimated_peak_bytes(10, 10),
            5_200
        );
        assert_eq!(
            FrameGraph::compile(&[PostEffect::Bloom {
                threshold: 0.5,
                radius: 2,
                intensity: 1.0
            }])
            .estimated_peak_bytes(10, 10),
            6_800
        );
    }
}
