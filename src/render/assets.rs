use anyhow::{Context, Result, bail};
use png::ColorType;
use std::{
    collections::HashMap,
    fs::File,
    io::BufReader,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use crate::scene::Scene;

/// Decoded, immutable image data shared by the CPU and GPU renderers.
/// Pixel storage is straight-alpha RGBA8 in sRGB encoding.
#[derive(Debug)]
pub struct TextureAsset {
    pub key: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl TextureAsset {
    /// Inset a crop to the centers of its outermost texels. This prevents bilinear
    /// filtering from sampling pixels belonging to adjacent sprites in an atlas.
    pub fn texel_safe_uv_rect(&self, rect: [f32; 4]) -> [f32; 4] {
        let width = self.width.max(1) as f32;
        let height = self.height.max(1) as f32;
        let left = ((rect[0] * width).floor() + 0.5).clamp(0.5, width - 0.5);
        let top = ((rect[1] * height).floor() + 0.5).clamp(0.5, height - 0.5);
        let right = ((rect[2] * width).ceil() - 0.5).clamp(0.5, width - 0.5);
        let bottom = ((rect[3] * height).ceil() - 0.5).clamp(0.5, height - 0.5);
        let right = right.max(left);
        let bottom = bottom.max(top);
        [left / width, top / height, right / width, bottom / height]
    }

    /// Bilinear sample using GPU-style normalized texel coordinates, returned in linear light.
    #[inline]
    pub fn sample_linear(&self, u: f32, v: f32) -> [f32; 4] {
        let x = (u.clamp(0.0, 1.0) * self.width as f32 - 0.5)
            .clamp(0.0, self.width.saturating_sub(1) as f32);
        let y = (v.clamp(0.0, 1.0) * self.height as f32 - 0.5)
            .clamp(0.0, self.height.saturating_sub(1) as f32);
        let x0 = x.floor() as u32;
        let y0 = y.floor() as u32;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = x - x0 as f32;
        let ty = y - y0 as f32;

        let a = self.pixel(x0, y0);
        let b = self.pixel(x1, y0);
        let c = self.pixel(x0, y1);
        let d = self.pixel(x1, y1);
        let mut result = [0.0; 4];
        for channel in 0..4 {
            let top = a[channel] + (b[channel] - a[channel]) * tx;
            let bottom = c[channel] + (d[channel] - c[channel]) * tx;
            result[channel] = top + (bottom - top) * ty;
        }
        result
    }

    #[inline]
    fn pixel(&self, x: u32, y: u32) -> [f32; 4] {
        let offset = ((y * self.width + x) * 4) as usize;
        [
            srgb_to_linear(self.rgba[offset]),
            srgb_to_linear(self.rgba[offset + 1]),
            srgb_to_linear(self.rgba[offset + 2]),
            self.rgba[offset + 3] as f32 / 255.0,
        ]
    }
}

#[derive(Debug, Default)]
pub struct AssetStore {
    textures: HashMap<String, Arc<TextureAsset>>,
    decoded_bytes: u64,
}

impl AssetStore {
    /// Load unique PNG files referenced by a scene. Relative paths are confined to the
    /// directory containing the scene file so an agent cannot escape its project root.
    pub fn load_for_scene(scene_path: &Path, scene: &Scene) -> Result<Self> {
        let scene_parent = scene_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let scene_dir = scene_parent.canonicalize().with_context(|| {
            format!(
                "could not resolve scene directory for {}",
                scene_path.display()
            )
        })?;

        let mut store = Self::default();
        for layer in &scene.layers {
            let references = [
                layer.texture.as_deref(),
                layer.mask.as_ref().map(|mask| mask.texture.as_str()),
            ];
            for reference in references.into_iter().flatten() {
                if store.textures.contains_key(reference) {
                    continue;
                }

                let relative = Path::new(reference);
                if relative.is_absolute()
                    || relative.components().any(|part| {
                        matches!(
                            part,
                            Component::ParentDir | Component::RootDir | Component::Prefix(_)
                        )
                    })
                {
                    bail!(
                        "layer '{}': image path '{}' must be relative and may not escape the scene directory",
                        layer.id,
                        reference
                    );
                }
                if relative
                    .extension()
                    .and_then(|value| value.to_str())
                    .map(|value| value.eq_ignore_ascii_case("png"))
                    != Some(true)
                {
                    bail!(
                        "layer '{}': '{}' is not a supported PNG image; this build supports PNG assets",
                        layer.id,
                        reference
                    );
                }

                let resolved = scene_dir.join(relative).canonicalize().with_context(|| {
                    format!(
                        "layer '{}': image asset '{}' does not exist or cannot be read",
                        layer.id, reference
                    )
                })?;
                if !resolved.starts_with(&scene_dir) {
                    bail!(
                        "layer '{}': image path '{}' resolves outside the scene directory",
                        layer.id,
                        reference
                    );
                }
                let key = resolved.to_string_lossy().into_owned();
                let asset = if let Some(existing) =
                    store.textures.values().find(|asset| asset.key == key)
                {
                    Arc::clone(existing)
                } else {
                    let decoded = Arc::new(decode_png(&resolved, key.clone())?);
                    store.decoded_bytes = store
                        .decoded_bytes
                        .saturating_add(decoded.rgba.len() as u64);
                    if store.decoded_bytes > 1_073_741_824 {
                        bail!("scene image assets exceed the 1 GiB decoded-memory safety limit");
                    }
                    decoded
                };
                store.textures.insert(reference.to_string(), asset);
            }
        }
        Ok(store)
    }

    pub fn texture(&self, reference: &str) -> Option<Arc<TextureAsset>> {
        self.textures.get(reference).map(Arc::clone)
    }

    pub fn texture_count(&self) -> usize {
        self.textures.len()
    }

    pub fn decoded_bytes(&self) -> u64 {
        self.decoded_bytes
    }
}

fn decode_png(path: &PathBuf, key: String) -> Result<TextureAsset> {
    let file =
        File::open(path).with_context(|| format!("could not open texture {}", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .with_context(|| format!("invalid PNG texture {}", path.display()))?;
    let header = reader.info();
    if header.width == 0 || header.height == 0 || header.width > 16_384 || header.height > 16_384 {
        bail!(
            "texture '{}' dimensions must be within 1..=16,384 pixels",
            path.display()
        );
    }
    let header_pixels = header.width as u64 * header.height as u64;
    if header_pixels > 67_108_864 {
        bail!(
            "texture '{}' exceeds the 67,108,864-pixel safety limit",
            path.display()
        );
    }
    let output_size = reader
        .output_buffer_size()
        .context("PNG decoder output size exceeds this platform's addressable memory")?;
    let mut buffer = vec![0; output_size];
    let info = reader
        .next_frame(&mut buffer)
        .with_context(|| format!("could not decode PNG texture {}", path.display()))?;
    let pixel_count = info.width as u64 * info.height as u64;
    let data = &buffer[..info.buffer_size()];
    let mut rgba = Vec::with_capacity(pixel_count as usize * 4);
    match info.color_type {
        ColorType::Rgba => rgba.extend_from_slice(data),
        ColorType::Rgb => {
            for pixel in data.chunks_exact(3) {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
        }
        ColorType::GrayscaleAlpha => {
            for pixel in data.chunks_exact(2) {
                rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
        }
        ColorType::Grayscale => {
            for value in data {
                rgba.extend_from_slice(&[*value, *value, *value, 255]);
            }
        }
        ColorType::Indexed => bail!(
            "PNG palette expansion failed for texture '{}'",
            path.display()
        ),
    }
    if rgba.len() != pixel_count as usize * 4 {
        bail!(
            "decoded texture '{}' returned an unexpected pixel buffer size",
            path.display()
        );
    }
    Ok(TextureAsset {
        key,
        width: info.width,
        height: info.height,
        rgba,
    })
}

#[inline]
fn srgb_to_linear(value: u8) -> f32 {
    let encoded = value as f32 / 255.0;
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_sampling_clamps_uvs_and_returns_linear_rgba() {
        let texture = TextureAsset {
            key: "test".into(),
            width: 1,
            height: 1,
            rgba: vec![255, 128, 0, 64],
        };
        let pixel = texture.sample_linear(-2.0, 4.0);
        assert!((pixel[0] - 1.0).abs() < 0.0001);
        assert!((pixel[1] - 0.21586).abs() < 0.001);
        assert_eq!(pixel[2], 0.0);
        assert!((pixel[3] - 64.0 / 255.0).abs() < 0.0001);
    }

    #[test]
    fn sprite_uv_rects_inset_to_texel_centers() {
        let texture = TextureAsset {
            key: "atlas".into(),
            width: 100,
            height: 20,
            rgba: vec![255; 100 * 20 * 4],
        };
        let crop = texture.texel_safe_uv_rect([0.25, 0.0, 0.5, 1.0]);
        assert!((crop[0] - 0.255).abs() < 0.0001);
        assert!((crop[2] - 0.495).abs() < 0.0001);
        assert!((crop[1] - 0.025).abs() < 0.0001);
        assert!((crop[3] - 0.975).abs() < 0.0001);
    }
}
