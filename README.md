# Parallax Forge

A headless, agent-first 2.5D animation and rendering engine starter written in Rust.
There is no editor, window, GUI, or display-server requirement.

> **Status:** v0.3 engineering increment, not yet a finished studio renderer.
> It validates strict JSON scenes and renders animated vector layers and PNG image textures,
> including sprite-sheet UV animation, with a wgpu GPU backend or a tiled Rayon-parallel CPU fallback.

## Design goals

- One executable: `parallax-forge` is the only runtime entry point.
- Headless first: all operations are command-line and JSON driven.
- GPU-first: wgpu selects a high-performance adapter and renders to off-screen textures.
- Resilient fallback: `--backend auto` falls back to software rendering if GPU setup or a frame fails.
- Agent-safe contract: versioned, strict scene schema; validation before render; stable frame names;
  non-zero failure exit codes; atomic frame/manifest writes; JSON validation/capability output.
- Deterministic timeline evaluation: rational frame rate and frame-number-based keyframes.
- Vector primitives: rectangles, ellipses, and rounded rectangles.
- Image assets: PNG decoding, linear-light bilinear CPU sampling, sRGB GPU textures, and cached GPU uploads.
- Sprite animation: normalized UV crop rectangles can be keyed and stepped through texture atlases.
- CPU fallback acceleration: 32x32 spatial bins reduce per-pixel layer tests in dense scenes.

## Build

Rust 1.87 or newer is required by the selected dependency set.

```bash
cargo build --release
```

The executable is at `target/release/parallax-forge` (Windows: `parallax-forge.exe`).

## Commands

```bash
# Validate scene structure and decode every referenced image asset
parallax-forge validate --scene examples/first_scene.json --json
parallax-forge validate --scene examples/demo_texture_parallax.json --json

# Detect adapters and report rendering capabilities
parallax-forge capabilities --json

# Make a dry-run plan: validates assets and estimates frame storage
parallax-forge plan --scene examples/demo_texture_parallax.json --backend auto --json

# Render all frames; hardware GPU first, CPU fallback automatically
parallax-forge render \
  --scene examples/demo_texture_parallax.json \
  --output ./out/texture-harbor \
  --backend auto

# Force software rendering
parallax-forge render --scene examples/demo_texture_parallax.json --output ./out/texture-harbor-cpu --backend cpu

# Require a GPU (fail rather than silently falling back)
parallax-forge render --scene examples/demo_texture_parallax.json --output ./out/texture-harbor-gpu --backend gpu
```

The output directory receives `frame_000000.png`, ... and `render_manifest.json`.
Logs go to stderr; command results and the render manifest go to stdout.
Set `RUST_LOG=debug` for detailed logs.

## Scene format v1.0

- `render.width`, `render.height`: output pixel dimensions (currently max 8,192 each and 33,554,432 total pixels).
- `render.fps`: rational frame rate `{ "numerator": 24000, "denominator": 1001 }`.
- `render.frame_start`, `render.frame_end`: inclusive frame range.
- `render.background`: linear RGBA values in `[0, 1]`.
- `camera.position`: world-space camera position.
- `camera.focal_length`: perspective focal length; large values approach orthographic projection.
- `layers`: ordered by evaluated Z (low Z first/farther away, high Z last/closer to camera).
- `layers[].shape`: `rectangle` (default), `ellipse`, or `rounded_rectangle`.
- `layers[].corner_radius`: rounded-rectangle radius from 0 to 1.
- `layers[].texture`: optional PNG filename relative to the scene JSON file. Absolute paths and parent-directory traversal are rejected; canonicalized assets must remain inside the scene directory.
- `layers[].uv_rect`: normalized top-left-origin crop `[u0, v0, u1, v1]`; defaults to the full image.
- `keyframes[].uv_rect`: animates a sprite crop. Use `"interpolation": "step"` for discrete atlas frames.
- `keyframes`: frame-numbered transform/opacity/sprite keys. Interpolation is `linear`, `smooth`, or `step`.

The current v0.3 asset importer supports PNG inputs and normalizes supported palette, RGB, RGBA and grayscale forms to RGBA8. It does not yet import JPEG, TIFF, EXR, video, SVG or vector paths. Images are treated as sRGB (embedded ICC/gAMA profile interpretation is not implemented); they are sampled in linear light by the CPU renderer and sampled from sRGB textures by the GPU renderer. Texture GPU resources are cached for the lifetime of a render job; a production LRU/VRAM budget is still needed.

See [`docs/RELEASE_NOTES_v0.3.md`](docs/RELEASE_NOTES_v0.3.md) for this increment's change notes. See [`examples/first_scene.json`](examples/first_scene.json) for a legacy-compatible baseline,
[`examples/demo_neon_harbor.json`](examples/demo_neon_harbor.json) for dense vector primitives,
and [`examples/demo_texture_parallax.json`](examples/demo_texture_parallax.json) for texture plates and sprite-sheet animation.

### Demo preview

A reference preview is included in [`demo/`](demo/):

- `texture_harbor_preview.gif` — animated textured harbor with a four-cell sailboat atlas.
- `texture_harbor_still.png` — representative still.
- `texture_harbor_storyboard.png` — four sampled frames.

The preview was generated with `tools/render_reference_preview.py` using Pillow. It is **not output from the Rust executable** and does not prove GPU/CPU parity. After building the engine, render the same scene using the command above and compare the output against the reference.

Regenerate the preview with:

```bash
python -m pip install Pillow
python tools/render_reference_preview.py --scene examples/demo_texture_parallax.json --output demo
```

## Important single-binary reality

The application and its Rust dependencies can be distributed as one executable. A GPU executable still
uses the operating system's graphics driver/runtime (for example Vulkan, Metal, Direct3D 12, or OpenGL).
Those drivers cannot realistically be embedded as a universal part of one portable binary. Build and
test release artifacts per target OS/architecture. `auto` mode uses the CPU renderer if the GPU path
cannot be initialized or fails during a frame.

This starter writes PNG sequences rather than MP4. Rendering and encoding remain separate stages.
High-bit-depth EXR masters, hardware encoding, audio, render farms, and advanced compositing remain on
the roadmap.

## Current limitations

Not production-ready for client finals. Current support includes vector primitives, PNG textures,
sprite-sheet UV crops/keyframes, 2.5D perspective scaling, Z sorting, rotation, opacity, PNG8 output,
and basic logs/manifests. It does not yet support image/video sequence decoding, JPEG/TIFF/EXR,
parent-child scene graphs, animated cameras, audio, masks/mattes, vector paths, 3D meshes, motion blur,
depth of field, compositing graphs, ACES/OCIO, distributed rendering, or MP4/ProRes delivery.
GPU textures are currently drawn as per-layer draw calls; texture batching, mipmap generation,
streaming, memory budgeting and eviction are future optimization work.

Do not use it for client finals until the roadmap gates (tests, color pipeline, encoder validation,
crash recovery, and cross-platform render parity) are complete.

## Commercial release note

The repository intentionally does not choose a commercial/open-source license on the operator's behalf.
Select and review a license, third-party notices, codec patent obligations, and GPU SDK terms before
redistributing a studio build.
