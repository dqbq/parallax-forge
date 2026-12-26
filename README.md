# Parallax Forge

A headless, agent-first 2.5D animation and rendering engine starter written in Rust.
There is no editor, window, GUI, or display-server requirement.

> **Status:** v0.6 engineering increment, not yet a finished studio renderer.
> It validates strict JSON scenes and renders animated vector/image layers, sprite-sheet UV animation,
> hierarchical parent/group transforms, animated 2.5D cameras, basic blend modes, image masks and local clipping. The v0.6 ordered frame post stack runs after either wgpu or tiled CPU base rasterization.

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
- Scene graph: parent-child position/scale/rotation inheritance, non-rendering groups, inherited visibility and opacity.
- Camera animation: frame-keyed position, roll and focal length.
- Agent inspection: `inspect --json` reports scene nodes and evaluated screen transforms.
- Compositing foundations: normal, add, multiply and screen blend modes; alpha/luma/red texture masks; optional layer-local clip rectangles.
- Frame-level post graph: ordered exposure, contrast, saturation, separable Gaussian blur and bloom operations in linear-light RGB. The v0.6 shared post stage currently runs on CPU after GPU or CPU rasterization to keep output semantics consistent.
- CPU fallback acceleration: 32x32 spatial bins reduce per-pixel layer tests in dense scenes.

## Build

Rust 1.87 or newer is required by the selected dependency set.

```bash
cargo test
cargo build --release
```

The executable is at `target/release/parallax-forge` (Windows: `parallax-forge.exe`).

## Commands

```bash
# Validate scene structure and decode every referenced image asset
parallax-forge validate --scene examples/first_scene.json --json
parallax-forge validate --scene examples/demo_texture_parallax.json --json
parallax-forge validate --scene examples/demo_camera_rig.json --json
parallax-forge validate --scene examples/demo_compositing_harbor.json --json
parallax-forge validate --scene examples/demo_vfx_harbor.json --json

# Inspect the graph and evaluated screen transforms at a frame
parallax-forge inspect --scene examples/demo_camera_rig.json --frame 48 --json

# Detect adapters and report rendering capabilities
parallax-forge capabilities --json

# Make a dry-run plan: validates assets and estimates frame storage
parallax-forge plan --scene examples/demo_texture_parallax.json --backend auto --json
parallax-forge plan --scene examples/demo_compositing_harbor.json --backend auto --json
parallax-forge plan --scene examples/demo_vfx_harbor.json --backend auto --json

# Render all frames; hardware GPU first, CPU fallback automatically
parallax-forge render \
  --scene examples/demo_camera_rig.json \
  --output ./out/camera-rig-harbor \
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
- `camera.rotation_deg`: camera roll in degrees.
- `camera.keyframes`: optional animated `position`, `rotation_deg` and `focal_length` values.
- `layers[].parent_id`: optional ID of a parent node. Position/scale/rotation are local to the parent.
- `layers[].kind`: `layer` (default) or `group`; groups transform and organize children without drawing. In v0.5, groups are transform-only: put textures, masks, clipping and blend modes on drawable child layers.
- Parent transforms propagate scale, rotation, position, opacity and visibility to descendants.
- `layers`: renderable nodes are ordered by evaluated world Z (low Z first/farther away, high Z last/closer to camera).
- `layers[].shape`: `rectangle` (default), `ellipse`, or `rounded_rectangle`.
- `layers[].corner_radius`: rounded-rectangle radius from 0 to 1.
- `layers[].texture`: optional PNG filename relative to the scene JSON file. Absolute paths and parent-directory traversal are rejected; canonicalized assets must remain inside the scene directory.
- `layers[].uv_rect`: normalized top-left-origin crop `[u0, v0, u1, v1]`; defaults to the full image.
- `layers[].blend_mode`: `normal` (default), `add`, `multiply`, or `screen`.
- `layers[].mask`: optional PNG image mask with `texture`, `channel` (`alpha`, `luma`, or `red`) and optional `invert`; the image is mapped over the layer bounds.
- `layers[].clip_rect`: optional normalized local rectangle `[left, top, right, bottom]` that clips pixels within the layer bounds.
- `keyframes[].uv_rect`: animates a sprite crop. Use `"interpolation": "step"` for discrete atlas frames.
- `keyframes`: frame-numbered transform/opacity/sprite keys. Interpolation is `linear`, `smooth`, or `step`.
- `post_process`: optional ordered full-frame effect list: `exposure` (`stops`), `contrast` (`amount`), `saturation` (`amount`), `gaussian_blur` (`radius` pixels), and `bloom` (`threshold`, `radius`, `intensity`). Numeric bounds are checked during scene validation.

The v0.5 engine retains the v0.3 PNG asset importer, which normalizes supported palette, RGB, RGBA and grayscale forms to RGBA8. It does not yet import JPEG, TIFF, EXR, video, SVG or vector paths. Images are treated as sRGB (embedded ICC/gAMA profile interpretation is not implemented); they are sampled in linear light by the CPU renderer and sampled from sRGB textures by the GPU renderer. Texture GPU resources are cached for the lifetime of a render job; a production LRU/VRAM budget is still needed.

See [`docs/RELEASE_NOTES_v0.6.md`](docs/RELEASE_NOTES_v0.6.md) for this increment's change notes and [`docs/RELEASE_NOTES_v0.5.md`](docs/RELEASE_NOTES_v0.5.md) for the compositing baseline. See [`examples/first_scene.json`](examples/first_scene.json) for a legacy-compatible baseline,
[`examples/demo_neon_harbor.json`](examples/demo_neon_harbor.json) for dense vector primitives,
[`examples/demo_texture_parallax.json`](examples/demo_texture_parallax.json) for texture plates and sprite-sheet animation,
and [`examples/demo_camera_rig.json`](examples/demo_camera_rig.json) for parent groups and animated camera movement, plus [`examples/demo_compositing_harbor.json`](examples/demo_compositing_harbor.json) for blend modes, masks and clipping, and [`examples/demo_vfx_harbor.json`](examples/demo_vfx_harbor.json) for ordered frame effects.

### Demo preview

A reference preview is included in [`demo/`](demo/):

- `texture_harbor_preview.gif` — animated textured harbor with a four-cell sailboat atlas.
- `texture_harbor_still.png` — representative still.
- `texture_harbor_storyboard.png` — four sampled frames.
- `camera_rig_harbor_preview.gif` — parented harbor scene with a moving/rolling camera.
- `camera_rig_harbor_still.png` and `camera_rig_harbor_storyboard.png` — representative v0.4 frames.
- `compositing_harbor_preview.gif`, `compositing_harbor_still.png`, and `compositing_harbor_storyboard.png` — independent v0.5 compositor reference output.
- `vfx_harbor_preview.gif`, `vfx_harbor_still.png`, and `vfx_harbor_storyboard.png` — independent v0.6 exposure/contrast/saturation/blur/bloom reference output.

The v0.3 preview uses `tools/render_reference_preview.py`; the v0.4 preview uses `tools/render_reference_v04.py`; the v0.5 preview uses `tools/render_reference_v05.py`; the v0.6 preview uses `tools/render_reference_v06.py`. These are independent Pillow reference renderers. They are **not output from the Rust executable** and do not prove GPU/CPU parity. After building the engine, render the same scene using the command above and compare the output against the reference.

Regenerate the preview with:

```bash
python -m pip install Pillow numpy
python tools/render_reference_preview.py --scene examples/demo_texture_parallax.json --output demo
python tools/render_reference_v04.py --scene examples/demo_camera_rig.json --output demo
python tools/render_reference_v05.py --scene examples/demo_compositing_harbor.json --output demo
python tools/render_reference_v06.py --scene examples/demo_vfx_harbor.json --output demo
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

Not production-ready for client finals. Current support includes vector primitives, PNG textures, sprite-sheet UV crops/keyframes, parent-child 2.5D transforms, non-rendering group nodes, animated camera position/roll/focal length, Z sorting, inherited opacity/visibility, four blend modes, external PNG channel masks, local clipping rectangles, ordered exposure/contrast/saturation/Gaussian blur/bloom post effects, PNG8 output, and basic logs/manifests. It does not yet support image/video sequence decoding, JPEG/TIFF/EXR, nested composition assets, constraints, audio, arbitrary layer-to-layer track mattes, graph-level intermediate render-target nodes, GPU-native post-effect passes, motion blur, depth of field, ACES/OCIO, distributed rendering, or MP4/ProRes delivery.
GPU textures are currently drawn as per-layer draw calls; texture batching, mipmap generation,
streaming, memory budgeting and eviction are future optimization work.

Do not use it for client finals until the roadmap gates (tests, color pipeline, encoder validation,
crash recovery, and cross-platform render parity) are complete.

## Commercial release note

The repository intentionally does not choose a commercial/open-source license on the operator's behalf.
Select and review a license, third-party notices, codec patent obligations, and GPU SDK terms before
redistributing a studio build.
