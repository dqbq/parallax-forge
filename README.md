# Parallax Forge

A headless, agent-first 2.5D animation and rendering engine starter written in Rust.
There is no editor, window, GUI, or display-server requirement.

> **Status:** v0.2 engineering increment, not yet a finished studio renderer.
> It can validate JSON scene files and render animated, perspective-scaled, rotated rectangle,
> ellipse, and rounded-rectangle layers to a PNG sequence using a wgpu GPU backend or a tiled,
> Rayon-parallel CPU fallback.

## Design goals

- One executable: `parallax-forge` is the only runtime entry point.
- Headless first: all operations are command-line and JSON driven.
- GPU-first: wgpu selects a high-performance adapter and renders to off-screen textures.
- Resilient fallback: `--backend auto` falls back to software rendering if GPU setup or a frame fails.
- Agent-safe contract: versioned, strict scene schema; validation before render; stable frame names;
  non-zero failure exit codes; atomic frame/manifest writes; JSON validation/capability output.
- Deterministic timeline evaluation: rational frame rate and frame-number-based keyframes.
- Vector primitives: rectangles, ellipses, and rounded rectangles with GPU/CPU shape coverage.
- CPU fallback acceleration: 32x32 spatial bins reduce per-pixel layer tests in dense scenes.

## Build

Rust 1.87 or newer is required by the selected wgpu release.

```bash
cargo build --release
```

The executable is at `target/release/parallax-forge` (Windows: `parallax-forge.exe`).

## Commands

```bash
# Validate a scene, no rendering
parallax-forge validate --scene examples/first_scene.json --json

# Detect adapters and report rendering capabilities
parallax-forge capabilities --json

# Make a dry-run plan: no output files and no frame rendering
parallax-forge plan --scene examples/first_scene.json --backend auto --json

# Render all frames; hardware GPU first, CPU fallback automatically
parallax-forge render \
  --scene examples/first_scene.json \
  --output ./out/first-shot \
  --backend auto

# Force software rendering
parallax-forge render --scene examples/first_scene.json --output ./out/cpu --backend cpu

# Require a GPU (fail rather than silently falling back)
parallax-forge render --scene examples/first_scene.json --output ./out/gpu --backend gpu

# Render a subset of frames
parallax-forge render --scene examples/first_scene.json --output ./out/preview --start 12 --end 24
```

The output directory receives `frame_000000.png`, ... and `render_manifest.json`.
Logs go to stderr; command results and the render manifest go to stdout.
Set `RUST_LOG=debug` for detailed logs.

## Scene format v1.0

- `render.width`, `render.height`: output pixel dimensions (currently max 8,192 each and 33,554,432 total pixels).
- `render.fps`: rational frame rate `{ "numerator": 24000, "denominator": 1001 }`.
- `render.frame_start`, `render.frame_end`: inclusive frame range.
- `render.background`: linear RGBA values in `[0, 1]`; PNG RGB is converted to display-referred sRGB after compositing.
- `camera.position`: world-space camera position.
- `camera.focal_length`: perspective focal length; large values approach orthographic projection.
- `layers`: ordered by evaluated Z (low Z first/farther away, high Z last/closer to camera).
- `layers[].shape`: `rectangle` (default), `ellipse`, or `rounded_rectangle`.
- `layers[].corner_radius`: rounded-rectangle radius from 0 to 1, relative to the layer half-size.
- `keyframes`: frame-numbered transform/opacity keys. Interpolation is `linear`, `smooth`, or `step`.

See [`examples/first_scene.json`](examples/first_scene.json) for a small baseline scene and
[`examples/demo_neon_harbor.json`](examples/demo_neon_harbor.json) for a dense animated scene
using all three vector primitives.

### Demo preview

A reference preview is included in [`demo/`](demo/):

- `neon_harbor_preview.gif` — short animated storyboard preview.
- `neon_harbor_still.png` — representative frame.
- `neon_harbor_storyboard.png` — four-frame comparison.

The preview was generated with `tools/render_reference_preview.py` using Pillow so the visual
concept can be inspected without a Rust toolchain. Regenerate it with `python -m pip install Pillow`
then `python tools/render_reference_preview.py`. It is **not** output from the Rust executable and
does not prove GPU/CPU output parity. Once Rust 1.87+ is installed, render the actual scene with:

```bash
cargo run --release -- render \
  --scene examples/demo_neon_harbor.json \
  --output ./out/neon-harbor \
  --backend auto
```

## Important single-binary reality

The application and its Rust dependencies can be distributed as one executable. A GPU executable still
uses the operating system's graphics driver/runtime (for example Vulkan, Metal, Direct3D 12, or OpenGL).
Those drivers cannot realistically be embedded as a universal part of one portable binary. Build and test
release artifacts per target OS/architecture. Do not promise GPU availability on machines without a working
driver; `auto` mode is the fallback contract. The starter rejects adapters reported by wgpu as `DeviceType::Cpu`
for its hardware-GPU path and uses its own CPU renderer instead.

This starter writes PNG sequences rather than MP4. Keeping rendering and encoding as separate stages is
intentional: a studio-quality pipeline should preserve high-bit-depth EXR masters and then encode delivery
formats with a separately validated encoder backend. See `docs/ROADMAP.md` for the encoder strategy.

## Current limitations

This is not yet a production-ready studio renderer. It currently supports solid-color rectangles,
ellipses, rounded rectangles, 2.5D perspective scaling, Z sorting, rotation, opacity, simple keyframes, PNG8 output, and basic logs/manifests.
It does not yet support image/video assets, audio, masks, vector paths, 3D meshes, motion blur, depth of field,
compositing graphs, ACES/OCIO, EXR, render farms, distributed caching, or final MP4/ProRes delivery.
Do not use it for client finals until the roadmap gates (tests, color pipeline, encoder validation,
crash recovery, and cross-platform render parity) are complete.

## Commercial release note

The repository intentionally does not choose a commercial/open-source license on the operator's behalf.
Select and review a license, third-party notices, codec patent obligations, and GPU SDK terms before
redistributing a studio build.
