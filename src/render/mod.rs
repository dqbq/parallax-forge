mod assets;
mod cpu;
mod frame_graph;
mod gpu;

pub use assets::{AssetStore, TextureAsset};
pub use cpu::CpuRenderer;
pub use frame_graph::FrameGraph;
pub use gpu::GpuRenderer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderShape {
    Rectangle,
    Ellipse,
    RoundedRectangle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RenderBlendMode {
    Normal,
    Add,
    Multiply,
    Screen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderMaskChannel {
    Alpha,
    Luma,
    Red,
}

#[derive(Debug, Clone)]
pub struct RenderLayer {
    pub id: String,
    pub z: f32,
    pub center: [f32; 2],
    pub half_size: [f32; 2],
    pub rotation_radians: f32,
    pub shape: RenderShape,
    pub corner_radius: f32,
    pub color: [f32; 4],
    pub uv_rect: [f32; 4],
    pub texture: Option<std::sync::Arc<TextureAsset>>,
    pub mask: Option<std::sync::Arc<TextureAsset>>,
    pub mask_channel: RenderMaskChannel,
    pub mask_invert: bool,
    /// Normalized layer-local clipping rectangle [left, top, right, bottom].
    pub clip_rect: Option<[f32; 4]>,
    pub blend_mode: RenderBlendMode,
}
