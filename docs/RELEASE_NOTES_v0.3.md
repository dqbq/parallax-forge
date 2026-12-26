# Parallax Forge v0.3.0 — texture and sprite milestone

## Added

- PNG image asset loading relative to the scene JSON file.
- Canonicalized asset paths with project-root confinement and symlink escape rejection.
- RGBA8 texture normalization for PNG RGB, RGBA, grayscale, grayscale-alpha and expanded palette inputs.
- Shared decoded texture assets used by the software and GPU renderers.
- Linear-light bilinear CPU texture sampling.
- Cached GPU texture uploads using wgpu sRGB texture formats and a linear clamp sampler.
- `uv_rect` crop support for sprite sheets, including per-keyframe UV animation.
- Texel-center UV insetting to reduce neighboring-cell bleed from bilinear atlas sampling.
- Asset count and decoded-memory details in validation, planning and render manifests.
- GPU texture-dimension checks that make `--backend auto` switch to the CPU renderer when a texture exceeds the active device limit.
- A six-layer, 96-frame textured harbor demo with a four-frame animated sailboat atlas.

## Compatibility

Existing v1.0 scene files remain valid: omitted `texture` fields decode as no texture, and omitted `uv_rect` fields use the full image rectangle. The scene schema version remains `1.0` because all additions are optional.

## Current boundaries

- PNG only; JPEG, TIFF, OpenEXR, video plates and image sequences are not included yet.
- Texture images are treated as sRGB; ICC/gAMA profile interpretation and full OCIO integration are not included.
- GPU texture rendering uses per-layer draw calls; atlas batching, mipmaps, streaming and VRAM LRU budgets are future work.
- CPU/GPU golden-image parity and native Rust build checks must run in CI on supported hardware.
- The included Pillow preview is an explanatory reference, not output from the Rust engine.
