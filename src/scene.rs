use crate::render::AssetStore;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub schema_version: String,
    pub project: Project,
    pub render: RenderSettings,
    #[serde(default)]
    pub camera: Camera,
    #[serde(default)]
    pub layers: Vec<Layer>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RenderSettings {
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub frame_start: u64,
    pub frame_end: u64,
    pub background: [f32; 4],
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FrameRate {
    pub numerator: u32,
    pub denominator: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    /// Camera position in scene units. X/Y use pixel-like scene units; Z controls perspective.
    #[serde(default)]
    pub position: [f32; 3],
    /// Perspective focal length in the same units as Z. Use a large value for near-orthographic work.
    #[serde(default = "default_focal_length")]
    pub focal_length: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            focal_length: default_focal_length(),
        }
    }
}

fn default_focal_length() -> f32 {
    2000.0
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub id: String,
    pub name: String,
    /// World-space center [x, y, z]. Higher Z is drawn later (in front).
    pub position: [f32; 3],
    /// Unscaled width and height in scene units.
    pub size: [f32; 2],
    #[serde(default = "default_scale")]
    pub scale: [f32; 2],
    #[serde(default)]
    pub rotation_deg: f32,
    /// Geometry primitive. Defaults to `rectangle` for v1.0 scene compatibility.
    #[serde(default)]
    pub shape: LayerShape,
    /// Corner radius as a fraction of the half-size, in the range 0..=1.
    #[serde(default = "default_corner_radius")]
    pub corner_radius: f32,
    /// Optional PNG texture path, relative to the scene file.
    #[serde(default)]
    pub texture: Option<String>,
    /// Normalized top-left-origin texture crop [u0, v0, u1, v1].
    #[serde(default = "default_uv_rect")]
    pub uv_rect: [f32; 4],
    /// Linear RGBA tint values in the range 0..=1.
    pub color: [f32; 4],
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub keyframes: Vec<Keyframe>,
}

fn default_scale() -> [f32; 2] {
    [1.0, 1.0]
}
fn default_corner_radius() -> f32 {
    0.18
}
fn default_uv_rect() -> [f32; 4] {
    [0.0, 0.0, 1.0, 1.0]
}
fn default_opacity() -> f32 {
    1.0
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LayerShape {
    #[default]
    Rectangle,
    Ellipse,
    RoundedRectangle,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Keyframe {
    pub frame: u64,
    #[serde(default)]
    pub position: Option<[f32; 3]>,
    #[serde(default)]
    pub scale: Option<[f32; 2]>,
    #[serde(default)]
    pub rotation_deg: Option<f32>,
    #[serde(default)]
    pub opacity: Option<f32>,
    /// Optional sprite-sheet crop, animated with the same interpolation mode as other properties.
    #[serde(default)]
    pub uv_rect: Option<[f32; 4]>,
    #[serde(default)]
    pub interpolation: Interpolation,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    #[default]
    Linear,
    Smooth,
    Step,
}

impl Scene {
    pub fn validate(&self) -> Result<()> {
        if self.schema_version != "1.0" {
            bail!(
                "unsupported schema_version '{}'; supported version is '1.0'",
                self.schema_version
            );
        }
        if self.project.name.trim().is_empty() {
            bail!("project.name must not be empty");
        }
        if self.render.width == 0 || self.render.height == 0 {
            bail!("render width and height must be greater than zero");
        }
        if self.render.width > 8_192 || self.render.height > 8_192 {
            bail!("render dimensions exceed the current 8,192-pixel safety limit");
        }
        let frame_pixels = self.render.width as u64 * self.render.height as u64;
        if frame_pixels > 33_554_432 {
            bail!("frame exceeds the current 33,554,432-pixel memory safety limit");
        }
        if self.render.fps.numerator == 0 || self.render.fps.denominator == 0 {
            bail!("fps numerator and denominator must both be positive");
        }
        if self.render.frame_end < self.render.frame_start {
            bail!("frame_end must be greater than or equal to frame_start");
        }
        if self.render.frame_end - self.render.frame_start > 1_000_000 {
            bail!("scene range exceeds the safety limit of 1,000,001 frames");
        }
        ensure_finite(&self.render.background, "render.background")?;
        ensure_unit_range(&self.render.background, "render.background")?;
        ensure_finite(&self.camera.position, "camera.position")?;
        if !self.camera.focal_length.is_finite() || self.camera.focal_length <= 0.0 {
            bail!("camera.focal_length must be finite and greater than zero");
        }

        if self.layers.len() > 20_000 {
            bail!("scene exceeds the current 20,000-layer safety limit");
        }
        let mut ids = std::collections::HashSet::new();
        let mut total_keyframes = 0_usize;
        for layer in &self.layers {
            if layer.id.trim().is_empty() || layer.name.trim().is_empty() {
                bail!("every layer must have a non-empty id and name");
            }
            if !ids.insert(layer.id.as_str()) {
                bail!(
                    "duplicate layer id '{}'; layer ids must be unique",
                    layer.id
                );
            }
            ensure_finite(&layer.position, &format!("layer '{}'.position", layer.id))?;
            ensure_finite(&layer.size, &format!("layer '{}'.size", layer.id))?;
            ensure_finite(&layer.scale, &format!("layer '{}'.scale", layer.id))?;
            ensure_finite(&layer.color, &format!("layer '{}'.color", layer.id))?;
            ensure_finite(&layer.uv_rect, &format!("layer '{}'.uv_rect", layer.id))?;
            if layer.uv_rect.iter().any(|v| !(0.0..=1.0).contains(v))
                || layer.uv_rect[0] >= layer.uv_rect[2]
                || layer.uv_rect[1] >= layer.uv_rect[3]
            {
                bail!(
                    "layer '{}'.uv_rect must be an increasing normalized rectangle inside 0..=1",
                    layer.id
                );
            }
            if layer
                .texture
                .as_ref()
                .is_some_and(|path| path.trim().is_empty())
            {
                bail!(
                    "layer '{}'.texture must be null or a non-empty relative PNG path",
                    layer.id
                );
            }
            if layer.size.iter().any(|v| *v <= 0.0) {
                bail!("layer '{}'.size values must be greater than zero", layer.id);
            }
            if layer.scale.iter().any(|v| *v <= 0.0) {
                bail!(
                    "layer '{}'.scale values must be greater than zero",
                    layer.id
                );
            }
            if !layer.rotation_deg.is_finite()
                || !layer.opacity.is_finite()
                || !layer.corner_radius.is_finite()
            {
                bail!(
                    "layer '{}': rotation, opacity, and corner radius must be finite",
                    layer.id
                );
            }
            if !(0.0..=1.0).contains(&layer.opacity) {
                bail!("layer '{}'.opacity must be in 0..=1", layer.id);
            }
            if !(0.0..=1.0).contains(&layer.corner_radius) {
                bail!("layer '{}'.corner_radius must be in 0..=1", layer.id);
            }
            ensure_unit_range(&layer.color, &format!("layer '{}'.color", layer.id))?;
            if layer.keyframes.len() > 100_000 {
                bail!(
                    "layer '{}': keyframe count exceeds the current safety limit",
                    layer.id
                );
            }
            total_keyframes = total_keyframes.saturating_add(layer.keyframes.len());
            if total_keyframes > 1_000_000 {
                bail!("scene exceeds the current 1,000,000-keyframe safety limit");
            }
            let mut keyframe_frames = std::collections::HashSet::new();
            for key in &layer.keyframes {
                if !keyframe_frames.insert(key.frame) {
                    bail!(
                        "layer '{}': duplicate keyframe at frame {}",
                        layer.id,
                        key.frame
                    );
                }
                if let Some(v) = key.position {
                    ensure_finite(&v, "keyframe.position")?;
                }
                if let Some(v) = key.scale {
                    ensure_finite(&v, "keyframe.scale")?;
                    if v.iter().any(|component| *component <= 0.0) {
                        bail!(
                            "layer '{}': keyframe scale values must be greater than zero",
                            layer.id
                        );
                    }
                }
                if let Some(v) = key.rotation_deg {
                    if !v.is_finite() {
                        bail!("layer '{}': non-finite keyframe rotation", layer.id);
                    }
                }
                if let Some(v) = key.opacity {
                    if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                        bail!(
                            "layer '{}': keyframe opacity must be finite and in 0..=1",
                            layer.id
                        );
                    }
                }
                if let Some(v) = key.uv_rect {
                    ensure_finite(&v, "keyframe.uv_rect")?;
                    if v.iter().any(|component| !(0.0..=1.0).contains(component))
                        || v[0] >= v[2]
                        || v[1] >= v[3]
                    {
                        bail!(
                            "layer '{}': keyframe uv_rect must be an increasing normalized rectangle inside 0..=1",
                            layer.id
                        );
                    }
                }
            }
        }
        Ok(())
    }

    pub fn evaluate(
        &self,
        frame: u64,
        assets: &AssetStore,
    ) -> Result<Vec<crate::render::RenderLayer>> {
        let mut result = Vec::with_capacity(self.layers.len());
        for layer in self.layers.iter().filter(|layer| layer.visible) {
            let position = sample_vec3(&layer.keyframes, frame, layer.position, |k| k.position);
            let scale = sample_vec2(&layer.keyframes, frame, layer.scale, |k| k.scale);
            let rotation = sample_scalar(&layer.keyframes, frame, layer.rotation_deg, |k| {
                k.rotation_deg
            });
            let opacity = sample_scalar(&layer.keyframes, frame, layer.opacity, |k| k.opacity);
            let uv_rect = sample_vec4(&layer.keyframes, frame, layer.uv_rect, |k| k.uv_rect);
            let texture = match layer.texture.as_deref() {
                Some(reference) => Some(assets.texture(reference).ok_or_else(|| {
                    anyhow::anyhow!(
                        "layer '{}': texture '{}' was not loaded",
                        layer.id,
                        reference
                    )
                })?),
                None => None,
            };

            let depth = position[2] - self.camera.position[2];
            let denominator = self.camera.focal_length - depth;
            if denominator <= self.camera.focal_length * 0.001 {
                bail!(
                    "layer '{}' crossed the camera near plane at frame {frame}",
                    layer.id
                );
            }
            let perspective = self.camera.focal_length / denominator;
            let center = [
                self.render.width as f32 * 0.5
                    + (position[0] - self.camera.position[0]) * perspective,
                self.render.height as f32 * 0.5
                    + (position[1] - self.camera.position[1]) * perspective,
            ];
            let half_size = [
                layer.size[0] * scale[0] * perspective * 0.5,
                layer.size[1] * scale[1] * perspective * 0.5,
            ];
            let mut color = layer.color;
            color[3] *= opacity;
            result.push(crate::render::RenderLayer {
                id: layer.id.clone(),
                z: position[2],
                center,
                half_size,
                rotation_radians: rotation.to_radians(),
                shape: match layer.shape {
                    LayerShape::Rectangle => crate::render::RenderShape::Rectangle,
                    LayerShape::Ellipse => crate::render::RenderShape::Ellipse,
                    LayerShape::RoundedRectangle => crate::render::RenderShape::RoundedRectangle,
                },
                corner_radius: layer.corner_radius,
                color,
                uv_rect,
                texture,
            });
        }
        result.sort_by(|a, b| a.z.total_cmp(&b.z).then_with(|| a.id.cmp(&b.id)));
        Ok(result)
    }
}

fn ensure_finite<const N: usize>(values: &[f32; N], field: &str) -> Result<()> {
    if values.iter().any(|value| !value.is_finite()) {
        bail!("{field} must contain only finite numbers");
    }
    Ok(())
}

fn ensure_unit_range<const N: usize>(values: &[f32; N], field: &str) -> Result<()> {
    if values.iter().any(|value| !(0.0..=1.0).contains(value)) {
        bail!("{field} values must be in 0..=1");
    }
    Ok(())
}

fn sample_scalar(
    keys: &[Keyframe],
    frame: u64,
    base: f32,
    pick: impl Fn(&Keyframe) -> Option<f32>,
) -> f32 {
    let mut samples: Vec<(u64, f32, Interpolation)> = keys
        .iter()
        .filter_map(|key| pick(key).map(|value| (key.frame, value, key.interpolation)))
        .collect();
    samples.sort_by_key(|sample| sample.0);
    if samples.is_empty() {
        return base;
    }
    if frame < samples[0].0 {
        return base;
    }
    if frame == samples[0].0 {
        return samples[0].1;
    }
    if frame >= samples[samples.len() - 1].0 {
        return samples[samples.len() - 1].1;
    }

    for pair in samples.windows(2) {
        let (left_frame, left_value, interpolation) = pair[0];
        let (right_frame, right_value, _) = pair[1];
        if (left_frame..=right_frame).contains(&frame) {
            let span = (right_frame - left_frame) as f32;
            let mut t = (frame - left_frame) as f32 / span;
            t = match interpolation {
                Interpolation::Linear => t,
                Interpolation::Smooth => t * t * (3.0 - 2.0 * t),
                Interpolation::Step => 0.0,
            };
            return left_value + (right_value - left_value) * t;
        }
    }
    base
}

fn sample_vec2(
    keys: &[Keyframe],
    frame: u64,
    base: [f32; 2],
    pick: impl Fn(&Keyframe) -> Option<[f32; 2]> + Copy,
) -> [f32; 2] {
    [
        sample_scalar(keys, frame, base[0], |key| pick(key).map(|v| v[0])),
        sample_scalar(keys, frame, base[1], |key| pick(key).map(|v| v[1])),
    ]
}

fn sample_vec4(
    keys: &[Keyframe],
    frame: u64,
    base: [f32; 4],
    pick: impl Fn(&Keyframe) -> Option<[f32; 4]> + Copy,
) -> [f32; 4] {
    [
        sample_scalar(keys, frame, base[0], |key| pick(key).map(|v| v[0])),
        sample_scalar(keys, frame, base[1], |key| pick(key).map(|v| v[1])),
        sample_scalar(keys, frame, base[2], |key| pick(key).map(|v| v[2])),
        sample_scalar(keys, frame, base[3], |key| pick(key).map(|v| v[3])),
    ]
}

fn sample_vec3(
    keys: &[Keyframe],
    frame: u64,
    base: [f32; 3],
    pick: impl Fn(&Keyframe) -> Option<[f32; 3]> + Copy,
) -> [f32; 3] {
    [
        sample_scalar(keys, frame, base[0], |key| pick(key).map(|v| v[0])),
        sample_scalar(keys, frame, base[1], |key| pick(key).map(|v| v[1])),
        sample_scalar(keys, frame, base[2], |key| pick(key).map(|v| v[2])),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(frame: u64, value: f32, interpolation: Interpolation) -> Keyframe {
        Keyframe {
            frame,
            position: None,
            scale: None,
            rotation_deg: Some(value),
            opacity: None,
            uv_rect: None,
            interpolation,
        }
    }

    #[test]
    fn values_before_first_key_use_the_base_value() {
        let keys = vec![key(10, 20.0, Interpolation::Linear)];
        assert_eq!(sample_scalar(&keys, 0, 5.0, |k| k.rotation_deg), 5.0);
    }

    #[test]
    fn linear_keyframes_interpolate_by_frame_number() {
        let keys = vec![
            key(0, 0.0, Interpolation::Linear),
            key(10, 100.0, Interpolation::Linear),
        ];
        assert_eq!(sample_scalar(&keys, 5, -1.0, |k| k.rotation_deg), 50.0);
    }

    #[test]
    fn old_scene_layers_default_to_rectangles_and_full_texture_uvs() {
        let scene: Scene =
            serde_json::from_str(include_str!("../examples/first_scene.json")).unwrap();
        assert!(
            scene
                .layers
                .iter()
                .all(|layer| layer.shape == LayerShape::Rectangle)
        );
        assert!(scene.layers.iter().all(|layer| layer.texture.is_none()));
        assert!(
            scene
                .layers
                .iter()
                .all(|layer| layer.uv_rect == [0.0, 0.0, 1.0, 1.0])
        );
        assert!(scene.evaluate(0, &AssetStore::default()).is_ok());
    }

    #[test]
    fn sprite_sheet_uv_keyframes_hold_discrete_cells() {
        let mut left = key(0, 0.0, Interpolation::Step);
        left.uv_rect = Some([0.0, 0.0, 0.25, 1.0]);
        let mut right = key(10, 0.0, Interpolation::Step);
        right.uv_rect = Some([0.75, 0.0, 1.0, 1.0]);
        let keys = vec![left, right];
        assert_eq!(
            sample_vec4(&keys, 9, [0.0, 0.0, 1.0, 1.0], |k| k.uv_rect),
            [0.0, 0.0, 0.25, 1.0]
        );
        assert_eq!(
            sample_vec4(&keys, 10, [0.0, 0.0, 1.0, 1.0], |k| k.uv_rect),
            [0.75, 0.0, 1.0, 1.0]
        );
    }

    #[test]
    fn demo_scene_uses_all_supported_vector_shapes() {
        let scene: Scene =
            serde_json::from_str(include_str!("../examples/demo_neon_harbor.json")).unwrap();
        assert!(scene.validate().is_ok());
        assert!(
            scene
                .layers
                .iter()
                .any(|layer| layer.shape == LayerShape::Ellipse)
        );
        assert!(
            scene
                .layers
                .iter()
                .any(|layer| layer.shape == LayerShape::RoundedRectangle)
        );
    }

    #[test]
    fn texture_demo_loads_png_assets_and_sprite_uv_keys() {
        let scene: Scene =
            serde_json::from_str(include_str!("../examples/demo_texture_parallax.json")).unwrap();
        assert!(scene.validate().is_ok());
        let scene_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/demo_texture_parallax.json");
        let assets = AssetStore::load_for_scene(&scene_path, &scene).unwrap();
        assert_eq!(assets.texture_count(), 4);
        assert!(assets.decoded_bytes() > 0);
        let rendered_layers = scene.evaluate(16, &assets).unwrap();
        let boat = rendered_layers
            .iter()
            .find(|layer| layer.id == "sailboat")
            .unwrap();
        assert_eq!(boat.uv_rect, [0.5, 0.0, 0.75, 1.0]);
        assert!(boat.texture.is_some());
    }

    #[test]
    fn step_keyframes_hold_the_left_value_until_the_next_key() {
        let keys = vec![
            key(0, 10.0, Interpolation::Step),
            key(10, 90.0, Interpolation::Linear),
        ];
        assert_eq!(sample_scalar(&keys, 9, 0.0, |k| k.rotation_deg), 10.0);
        assert_eq!(sample_scalar(&keys, 10, 0.0, |k| k.rotation_deg), 90.0);
    }
}
