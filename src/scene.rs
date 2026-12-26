use crate::render::AssetStore;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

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
    /// Ordered full-frame post-processing operations, evaluated after layer compositing.
    #[serde(default)]
    pub post_process: Vec<PostEffect>,
}

/// Ordered frame-level effects. Values operate in linear-light RGB.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum PostEffect {
    /// Multiply scene-linear RGB by 2^stops. Supported range: -8..=8.
    Exposure { stops: f32 },
    /// Contrast around 18% scene-linear gray. Supported range: 0..=4.
    Contrast { amount: f32 },
    /// Saturation relative to linear Rec.709 luma. Supported range: 0..=4.
    Saturation { amount: f32 },
    /// Separable Gaussian blur. Radius is in output pixels, 1..=32.
    GaussianBlur { radius: u8 },
    /// Highlight extraction, Gaussian spread, and additive composite.
    Bloom {
        threshold: f32,
        radius: u8,
        intensity: f32,
    },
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
    /// Camera roll in degrees. Positive values rotate the world counter-clockwise on screen.
    #[serde(default)]
    pub rotation_deg: f32,
    /// Frame-addressed camera animation. Unkeyed properties retain their base values.
    #[serde(default)]
    pub keyframes: Vec<CameraKeyframe>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CameraKeyframe {
    pub frame: u64,
    #[serde(default)]
    pub position: Option<[f32; 3]>,
    #[serde(default)]
    pub focal_length: Option<f32>,
    #[serde(default)]
    pub rotation_deg: Option<f32>,
    #[serde(default)]
    pub interpolation: Interpolation,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            focal_length: default_focal_length(),
            rotation_deg: 0.0,
            keyframes: Vec::new(),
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
    /// Optional parent node. Position/rotation/scale/opacity are local to this parent.
    #[serde(default)]
    pub parent_id: Option<String>,
    /// `group` nodes transform and organize children but do not draw pixels.
    #[serde(default)]
    pub kind: LayerKind,
    /// Local center [x, y, z]. Higher world Z is drawn later (in front).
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
    #[serde(default)]
    pub blend_mode: BlendMode,
    /// Optional image mask stretched across the layer's local bounds.
    #[serde(default)]
    pub mask: Option<LayerMask>,
    /// Optional normalized local clip rectangle [left, top, right, bottom].
    #[serde(default)]
    pub clip_rect: Option<[f32; 4]>,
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
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MaskChannel {
    #[default]
    Alpha,
    Luma,
    Red,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LayerMask {
    /// PNG path relative to the scene file. The image is mapped to the whole layer.
    pub texture: String,
    #[serde(default)]
    pub channel: MaskChannel,
    #[serde(default)]
    pub invert: bool,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    #[default]
    Layer,
    Group,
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
        if self.post_process.len() > 32 {
            bail!("post_process exceeds the safety limit of 32 frame effects");
        }
        for (index, effect) in self.post_process.iter().enumerate() {
            match effect {
                PostEffect::Exposure { stops } => {
                    if !stops.is_finite() || !(-8.0..=8.0).contains(stops) {
                        bail!("post_process[{index}].stops must be finite and inside -8..=8");
                    }
                }
                PostEffect::Contrast { amount } | PostEffect::Saturation { amount } => {
                    if !amount.is_finite() || !(0.0..=4.0).contains(amount) {
                        bail!("post_process[{index}].amount must be finite and inside 0..=4");
                    }
                }
                PostEffect::GaussianBlur { radius } => {
                    if !(1..=32).contains(radius) {
                        bail!("post_process[{index}].radius must be inside 1..=32");
                    }
                }
                PostEffect::Bloom {
                    threshold,
                    radius,
                    intensity,
                } => {
                    if !threshold.is_finite() || !(0.0..=1.0).contains(threshold) {
                        bail!("post_process[{index}].threshold must be finite and inside 0..=1");
                    }
                    if !(1..=32).contains(radius) {
                        bail!("post_process[{index}].radius must be inside 1..=32");
                    }
                    if !intensity.is_finite() || !(0.0..=4.0).contains(intensity) {
                        bail!("post_process[{index}].intensity must be finite and inside 0..=4");
                    }
                }
            }
        }
        ensure_finite(&self.camera.position, "camera.position")?;
        if !self.camera.focal_length.is_finite() || self.camera.focal_length <= 0.0 {
            bail!("camera.focal_length must be finite and greater than zero");
        }
        if !self.camera.rotation_deg.is_finite() {
            bail!("camera.rotation_deg must be finite");
        }
        if self.camera.keyframes.len() > 100_000 {
            bail!("camera keyframe count exceeds the current safety limit");
        }
        let mut camera_keyframe_frames = std::collections::HashSet::new();
        for key in &self.camera.keyframes {
            if !camera_keyframe_frames.insert(key.frame) {
                bail!("camera has duplicate keyframe at frame {}", key.frame);
            }
            if let Some(position) = key.position {
                ensure_finite(&position, "camera.keyframe.position")?;
            }
            if let Some(focal_length) = key.focal_length {
                if !focal_length.is_finite() || focal_length <= 0.0 {
                    bail!("camera keyframe focal_length must be finite and greater than zero");
                }
            }
            if let Some(rotation) = key.rotation_deg {
                if !rotation.is_finite() {
                    bail!("camera keyframe rotation_deg must be finite");
                }
            }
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
            if layer
                .parent_id
                .as_ref()
                .is_some_and(|parent| parent.trim().is_empty())
            {
                bail!(
                    "layer '{}'.parent_id must be null or a non-empty node id",
                    layer.id
                );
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
            if layer
                .mask
                .as_ref()
                .is_some_and(|mask| mask.texture.trim().is_empty())
            {
                bail!(
                    "layer '{}'.mask.texture must be a non-empty relative PNG path",
                    layer.id
                );
            }
            if let Some(clip) = layer.clip_rect {
                ensure_finite(&clip, &format!("layer '{}'.clip_rect", layer.id))?;
                if clip.iter().any(|value| !(0.0..=1.0).contains(value))
                    || clip[0] >= clip[2]
                    || clip[1] >= clip[3]
                {
                    bail!(
                        "layer '{}'.clip_rect must be an increasing normalized rectangle inside 0..=1",
                        layer.id
                    );
                }
            }
            if layer.kind == LayerKind::Group
                && (layer.texture.is_some()
                    || layer.mask.is_some()
                    || layer.clip_rect.is_some()
                    || layer.blend_mode != BlendMode::Normal)
            {
                bail!(
                    "group node '{}' is transform-only in this version; textures, masks, clipping, and blend modes belong on drawable child layers",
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
        self.topological_order()?;
        Ok(())
    }

    /// Returns nodes in parent-before-child order and rejects missing parents, cycles,
    /// and excessively deep hierarchies before a render job starts.
    fn topological_order(&self) -> Result<Vec<usize>> {
        let mut by_id = HashMap::with_capacity(self.layers.len());
        for (index, layer) in self.layers.iter().enumerate() {
            by_id.insert(layer.id.as_str(), index);
        }
        let mut children = vec![Vec::<usize>::new(); self.layers.len()];
        let mut indegree = vec![0_usize; self.layers.len()];
        for (index, layer) in self.layers.iter().enumerate() {
            if let Some(parent_id) = layer.parent_id.as_deref() {
                let parent = *by_id.get(parent_id).ok_or_else(|| {
                    anyhow::anyhow!(
                        "layer '{}': parent '{}' does not exist",
                        layer.id,
                        parent_id
                    )
                })?;
                if parent == index {
                    bail!("layer '{}': a node cannot parent itself", layer.id);
                }
                children[parent].push(index);
                indegree[index] = 1;
            }
        }

        let mut queue = VecDeque::new();
        let mut depth = vec![0_usize; self.layers.len()];
        for (index, degree) in indegree.iter().enumerate() {
            if *degree == 0 {
                queue.push_back(index);
            }
        }
        let mut order = Vec::with_capacity(self.layers.len());
        while let Some(parent) = queue.pop_front() {
            order.push(parent);
            for &child in &children[parent] {
                depth[child] = depth[parent] + 1;
                if depth[child] > 256 {
                    bail!(
                        "scene hierarchy exceeds the maximum depth of 256 at node '{}'",
                        self.layers[child].id
                    );
                }
                indegree[child] -= 1;
                if indegree[child] == 0 {
                    queue.push_back(child);
                }
            }
        }
        if order.len() != self.layers.len() {
            let cyclic = indegree
                .iter()
                .position(|degree| *degree > 0)
                .map(|index| self.layers[index].id.as_str())
                .unwrap_or("unknown");
            bail!("scene graph contains a parent cycle involving node '{cyclic}'");
        }
        Ok(order)
    }

    pub fn compile(&self) -> Result<SceneEvaluator<'_>> {
        let order = self.topological_order()?;
        let mut by_id = HashMap::with_capacity(self.layers.len());
        for (index, layer) in self.layers.iter().enumerate() {
            by_id.insert(layer.id.as_str(), index);
        }
        Ok(SceneEvaluator {
            scene: self,
            order,
            by_id,
        })
    }
}

pub struct SceneEvaluator<'a> {
    scene: &'a Scene,
    order: Vec<usize>,
    by_id: HashMap<&'a str, usize>,
}

impl SceneEvaluator<'_> {
    pub fn evaluate(
        &self,
        frame: u64,
        assets: &AssetStore,
    ) -> Result<Vec<crate::render::RenderLayer>> {
        let scene = self.scene;
        let mut world = vec![WorldTransform::default(); scene.layers.len()];
        for &index in &self.order {
            let layer = &scene.layers[index];
            let local_position =
                sample_vec3(&layer.keyframes, frame, layer.position, |key| key.position);
            let local_scale = sample_vec2(&layer.keyframes, frame, layer.scale, |key| key.scale);
            let local_rotation =
                sample_scalar(&layer.keyframes, frame, layer.rotation_deg, |key| {
                    key.rotation_deg
                });
            let local_opacity =
                sample_scalar(&layer.keyframes, frame, layer.opacity, |key| key.opacity);
            let (position, scale, rotation, opacity, visible) =
                if let Some(parent_id) = layer.parent_id.as_deref() {
                    let parent_index = *self.by_id.get(parent_id).expect("parent graph validated");
                    let parent = world[parent_index];
                    let (sin, cos) = parent.rotation_radians.sin_cos();
                    let px = local_position[0] * parent.scale[0];
                    let py = local_position[1] * parent.scale[1];
                    (
                        [
                            parent.position[0] + px * cos - py * sin,
                            parent.position[1] + px * sin + py * cos,
                            parent.position[2] + local_position[2],
                        ],
                        [
                            parent.scale[0] * local_scale[0],
                            parent.scale[1] * local_scale[1],
                        ],
                        parent.rotation_radians + local_rotation.to_radians(),
                        parent.opacity * local_opacity,
                        parent.visible && layer.visible,
                    )
                } else {
                    (
                        local_position,
                        local_scale,
                        local_rotation.to_radians(),
                        local_opacity,
                        layer.visible,
                    )
                };
            world[index] = WorldTransform {
                position,
                scale,
                rotation_radians: rotation,
                opacity,
                visible,
            };
        }

        let camera_position =
            sample_camera_vec3(&scene.camera.keyframes, frame, scene.camera.position);
        let camera_focal_length = sample_camera_scalar(
            &scene.camera.keyframes,
            frame,
            scene.camera.focal_length,
            |key| key.focal_length,
        );
        let camera_rotation = sample_camera_scalar(
            &scene.camera.keyframes,
            frame,
            scene.camera.rotation_deg,
            |key| key.rotation_deg,
        )
        .to_radians();
        let (camera_sin, camera_cos) = camera_rotation.sin_cos();

        let mut result = Vec::with_capacity(scene.layers.len());
        for (index, layer) in scene.layers.iter().enumerate() {
            let transform = world[index];
            if !transform.visible || layer.kind == LayerKind::Group {
                continue;
            }
            let uv_rect = sample_vec4(&layer.keyframes, frame, layer.uv_rect, |key| key.uv_rect);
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
            let mask = match layer.mask.as_ref() {
                Some(spec) => Some(assets.texture(&spec.texture).ok_or_else(|| {
                    anyhow::anyhow!(
                        "layer '{}': mask texture '{}' was not loaded",
                        layer.id,
                        spec.texture
                    )
                })?),
                None => None,
            };

            let depth = transform.position[2] - camera_position[2];
            let denominator = camera_focal_length - depth;
            if denominator <= camera_focal_length * 0.001 {
                bail!(
                    "layer '{}' crossed the camera near plane at frame {frame}",
                    layer.id
                );
            }
            let perspective = camera_focal_length / denominator;
            let relative_x = transform.position[0] - camera_position[0];
            let relative_y = transform.position[1] - camera_position[1];
            // Apply inverse camera roll before perspective projection.
            let camera_x = relative_x * camera_cos + relative_y * camera_sin;
            let camera_y = -relative_x * camera_sin + relative_y * camera_cos;
            let center = [
                scene.render.width as f32 * 0.5 + camera_x * perspective,
                scene.render.height as f32 * 0.5 + camera_y * perspective,
            ];
            let half_size = [
                layer.size[0] * transform.scale[0] * perspective * 0.5,
                layer.size[1] * transform.scale[1] * perspective * 0.5,
            ];
            let mut color = layer.color;
            color[3] *= transform.opacity;
            result.push(crate::render::RenderLayer {
                id: layer.id.clone(),
                z: transform.position[2],
                center,
                half_size,
                rotation_radians: transform.rotation_radians - camera_rotation,
                shape: match layer.shape {
                    LayerShape::Rectangle => crate::render::RenderShape::Rectangle,
                    LayerShape::Ellipse => crate::render::RenderShape::Ellipse,
                    LayerShape::RoundedRectangle => crate::render::RenderShape::RoundedRectangle,
                },
                corner_radius: layer.corner_radius,
                color,
                uv_rect,
                texture,
                mask,
                mask_channel: match layer
                    .mask
                    .as_ref()
                    .map(|spec| spec.channel)
                    .unwrap_or(MaskChannel::Alpha)
                {
                    MaskChannel::Alpha => crate::render::RenderMaskChannel::Alpha,
                    MaskChannel::Luma => crate::render::RenderMaskChannel::Luma,
                    MaskChannel::Red => crate::render::RenderMaskChannel::Red,
                },
                mask_invert: layer.mask.as_ref().is_some_and(|spec| spec.invert),
                clip_rect: layer.clip_rect,
                blend_mode: match layer.blend_mode {
                    BlendMode::Normal => crate::render::RenderBlendMode::Normal,
                    BlendMode::Add => crate::render::RenderBlendMode::Add,
                    BlendMode::Multiply => crate::render::RenderBlendMode::Multiply,
                    BlendMode::Screen => crate::render::RenderBlendMode::Screen,
                },
            });
        }
        result.sort_by(|a, b| a.z.total_cmp(&b.z).then_with(|| a.id.cmp(&b.id)));
        Ok(result)
    }
}

#[derive(Debug, Clone, Copy)]
struct WorldTransform {
    position: [f32; 3],
    scale: [f32; 2],
    rotation_radians: f32,
    opacity: f32,
    visible: bool,
}

impl Default for WorldTransform {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            scale: [1.0; 2],
            rotation_radians: 0.0,
            opacity: 1.0,
            visible: true,
        }
    }
}

fn sample_camera_scalar(
    keys: &[CameraKeyframe],
    frame: u64,
    base: f32,
    pick: impl Fn(&CameraKeyframe) -> Option<f32>,
) -> f32 {
    let mut samples: Vec<(u64, f32, Interpolation)> = keys
        .iter()
        .filter_map(|key| pick(key).map(|value| (key.frame, value, key.interpolation)))
        .collect();
    samples.sort_by_key(|sample| sample.0);
    sample_samples(&samples, frame, base)
}

fn sample_camera_vec3(keys: &[CameraKeyframe], frame: u64, base: [f32; 3]) -> [f32; 3] {
    [
        sample_camera_scalar(keys, frame, base[0], |key| {
            key.position.map(|value| value[0])
        }),
        sample_camera_scalar(keys, frame, base[1], |key| {
            key.position.map(|value| value[1])
        }),
        sample_camera_scalar(keys, frame, base[2], |key| {
            key.position.map(|value| value[2])
        }),
    ]
}

fn sample_samples(samples: &[(u64, f32, Interpolation)], frame: u64, base: f32) -> f32 {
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
        if (left_frame..right_frame).contains(&frame) {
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
        assert!(
            scene
                .compile()
                .unwrap()
                .evaluate(0, &AssetStore::default())
                .is_ok()
        );
        assert!(
            scene
                .layers
                .iter()
                .all(|layer| layer.blend_mode == BlendMode::Normal)
        );
        assert!(
            scene
                .layers
                .iter()
                .all(|layer| layer.mask.is_none() && layer.clip_rect.is_none())
        );
        assert!(
            scene
                .compile()
                .unwrap()
                .evaluate(0, &AssetStore::default())
                .is_ok()
        );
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
    fn vfx_demo_validates_ordered_post_process_effects() {
        let scene: Scene =
            serde_json::from_str(include_str!("../examples/demo_vfx_harbor.json")).unwrap();
        scene.validate().unwrap();
        assert_eq!(scene.post_process.len(), 5);
        assert!(matches!(
            &scene.post_process[0],
            PostEffect::Exposure { .. }
        ));
        assert!(matches!(&scene.post_process[4], PostEffect::Bloom { .. }));
    }

    #[test]
    fn post_process_effect_values_are_bounded() {
        let mut scene: Scene =
            serde_json::from_str(include_str!("../examples/first_scene.json")).unwrap();
        scene.post_process.push(PostEffect::Exposure { stops: 9.0 });
        assert!(scene.validate().unwrap_err().to_string().contains("-8..=8"));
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
    fn transform_only_groups_reject_drawable_compositing_properties() {
        let mut scene: Scene =
            serde_json::from_str(include_str!("../examples/demo_camera_rig.json")).unwrap();
        let group = scene
            .layers
            .iter_mut()
            .find(|layer| layer.kind == LayerKind::Group)
            .unwrap();
        group.clip_rect = Some([0.0, 0.0, 0.5, 1.0]);
        assert!(
            scene
                .validate()
                .unwrap_err()
                .to_string()
                .contains("transform-only")
        );
    }

    #[test]
    fn compositing_demo_validates_masks_blends_and_clip_rectangles() {
        let scene: Scene =
            serde_json::from_str(include_str!("../examples/demo_compositing_harbor.json")).unwrap();
        scene.validate().unwrap();
        assert!(
            scene
                .layers
                .iter()
                .any(|layer| layer.blend_mode == BlendMode::Add)
        );
        assert!(
            scene
                .layers
                .iter()
                .any(|layer| layer.blend_mode == BlendMode::Multiply)
        );
        assert!(
            scene
                .layers
                .iter()
                .any(|layer| layer.blend_mode == BlendMode::Screen)
        );
        assert!(scene.layers.iter().any(|layer| layer.mask.is_some()));
        assert!(scene.layers.iter().any(|layer| layer.clip_rect.is_some()));
        let scene_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/demo_compositing_harbor.json");
        let assets = AssetStore::load_for_scene(&scene_path, &scene).unwrap();
        assert_eq!(assets.texture_count(), 6);
        let evaluated = scene.compile().unwrap().evaluate(48, &assets).unwrap();
        assert!(
            evaluated
                .iter()
                .any(|layer| layer.blend_mode == crate::render::RenderBlendMode::Screen)
        );
        assert!(evaluated.iter().any(|layer| layer.mask.is_some()));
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
        let rendered_layers = scene.compile().unwrap().evaluate(16, &assets).unwrap();
        let boat = rendered_layers
            .iter()
            .find(|layer| layer.id == "sailboat")
            .unwrap();
        assert_eq!(boat.uv_rect, [0.5, 0.0, 0.75, 1.0]);
        assert!(boat.texture.is_some());
    }

    fn minimal_scene(layers: &str, camera: &str) -> Scene {
        let json = format!(
            r#"{{
            "schema_version":"1.0",
            "project":{{"name":"scene graph test"}},
            "render":{{"width":100,"height":100,"fps":{{"numerator":24,"denominator":1}},"frame_start":0,"frame_end":10,"background":[0.0,0.0,0.0,1.0]}},
            "camera":{camera},
            "layers":{layers}
        }}"#
        );
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn group_parent_transforms_children_and_inherits_opacity() {
        let scene = minimal_scene(
            r#"[
            {"id":"rig","name":"Rig","kind":"group","position":[10.0,20.0,0.0],"size":[1.0,1.0],"scale":[2.0,2.0],"rotation_deg":90.0,"color":[1.0,1.0,1.0,1.0],"opacity":0.5},
            {"id":"sprite","name":"Child sprite","parent_id":"rig","position":[10.0,0.0,0.0],"size":[10.0,10.0],"color":[1.0,1.0,1.0,1.0],"opacity":0.8}
        ]"#,
            r#"{"position":[0.0,0.0,0.0],"focal_length":2000.0}"#,
        );
        scene.validate().unwrap();
        let evaluated = scene
            .compile()
            .unwrap()
            .evaluate(0, &AssetStore::default())
            .unwrap();
        assert_eq!(evaluated.len(), 1, "groups must not draw pixels");
        let child = &evaluated[0];
        assert_eq!(child.id, "sprite");
        assert!((child.center[0] - 60.0).abs() < 0.001);
        assert!((child.center[1] - 90.0).abs() < 0.001);
        assert!((child.half_size[0] - 10.0).abs() < 0.001);
        assert!((child.rotation_radians.to_degrees() - 90.0).abs() < 0.001);
        assert!((child.color[3] - 0.4).abs() < 0.001);
    }

    #[test]
    fn hidden_group_hides_all_descendants() {
        let scene = minimal_scene(
            r#"[
            {"id":"rig","name":"Rig","kind":"group","position":[0.0,0.0,0.0],"size":[1.0,1.0],"visible":false,"color":[1.0,1.0,1.0,1.0]},
            {"id":"sprite","name":"Child sprite","parent_id":"rig","position":[0.0,0.0,0.0],"size":[10.0,10.0],"color":[1.0,1.0,1.0,1.0]}
        ]"#,
            "{}",
        );
        scene.validate().unwrap();
        assert!(
            scene
                .compile()
                .unwrap()
                .evaluate(0, &AssetStore::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn camera_keyframes_animate_position_rotation_and_focal_length() {
        let scene = minimal_scene(
            r#"[
            {"id":"sprite","name":"Sprite","position":[100.0,0.0,-500.0],"size":[10.0,10.0],"color":[1.0,1.0,1.0,1.0]}
        ]"#,
            r#"{
            "position":[0.0,0.0,0.0],"focal_length":1000.0,
            "keyframes":[
                {"frame":0,"position":[0.0,0.0,0.0],"rotation_deg":0.0,"focal_length":1000.0,"interpolation":"linear"},
                {"frame":10,"position":[100.0,0.0,0.0],"rotation_deg":90.0,"focal_length":2000.0,"interpolation":"linear"}
            ]
        }"#,
        );
        scene.validate().unwrap();
        let evaluated = scene
            .compile()
            .unwrap()
            .evaluate(10, &AssetStore::default())
            .unwrap();
        let sprite = &evaluated[0];
        assert!((sprite.center[0] - 50.0).abs() < 0.001);
        assert!((sprite.center[1] - 50.0).abs() < 0.001);
        assert!((sprite.rotation_radians.to_degrees() + 90.0).abs() < 0.001);
        assert!(
            (sprite.half_size[0] - 4.0).abs() < 0.001,
            "animated focal length should change perspective scale"
        );
    }

    #[test]
    fn invalid_scene_graph_parent_and_cycles_are_rejected() {
        let missing = minimal_scene(
            r#"[
            {"id":"child","name":"Child","parent_id":"missing","position":[0.0,0.0,0.0],"size":[1.0,1.0],"color":[1.0,1.0,1.0,1.0]}
        ]"#,
            "{}",
        );
        assert!(
            missing
                .validate()
                .unwrap_err()
                .to_string()
                .contains("does not exist")
        );

        let cycle = minimal_scene(
            r#"[
            {"id":"a","name":"A","parent_id":"b","position":[0.0,0.0,0.0],"size":[1.0,1.0],"color":[1.0,1.0,1.0,1.0]},
            {"id":"b","name":"B","parent_id":"a","position":[0.0,0.0,0.0],"size":[1.0,1.0],"color":[1.0,1.0,1.0,1.0]}
        ]"#,
            "{}",
        );
        assert!(cycle.validate().unwrap_err().to_string().contains("cycle"));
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
