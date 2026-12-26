mod cpu;
mod gpu;

pub use cpu::CpuRenderer;
pub use gpu::GpuRenderer;

#[derive(Debug, Clone)]
pub struct RenderLayer {
    pub id: String,
    pub z: f32,
    pub center: [f32; 2],
    pub half_size: [f32; 2],
    pub rotation_radians: f32,
    pub color: [f32; 4],
}
