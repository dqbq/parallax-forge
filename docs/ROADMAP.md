# Production roadmap: from renderer core to studio platform

## 0. Contract and reliability (current milestone)

- [x] Headless CLI; no UI dependency.
- [x] Strict, versioned JSON scene contract.
- [x] Rational FPS and frame-number timeline.
- [x] Basic per-layer transform keyframes (linear, smooth, step).
- [x] 2.5D camera perspective, Z ordering, rotation, opacity.
- [x] wgpu off-screen GPU pass and CPU software fallback.
- [x] PNG image sequence output, atomic frame writes, render manifest.
- [x] PNG texture assets, CPU bilinear sampling, cached GPU texture uploads, sprite-sheet UV keyframes.
- [ ] Compile and run CI on Linux, Windows, and macOS; add GPU/CPU render smoke tests.
- [ ] Golden-image tests and tolerance-based GPU/CPU parity tests.
- [ ] Crash-resume ledger, cancellation, disk-space checks, resource budgets.

## 1. 2.5D scene and asset system

- Asset registry with stable content hashes, immutable source files, metadata, color-space tags,
  relinking rules, and dependency manifests.
- Image assets: JPEG, TIFF, OpenEXR, texture atlas mipmaps, video plates/proxies and image sequences.
- [x] First PNG asset importer and animated normalized UV atlas crops (v0.3); production formats remain planned.
- [x] Scene graph parent transforms and animated 2.5D camera (v0.4); nested compositions remain planned.
- Video plates and proxies with explicit frame-rate/timecode handling.
- 2.5D planes/sprites with anchor points, pivots, crop/trim, nine-slice, parenting, constraints,
  camera-relative parallax, depth maps, and layered camera rigs.
- Vector paths, text/glyph shaping, SVG import, rendered-layer alpha mattes and track mattes.
- [x] Parent-child scene graph transforms, non-rendering groups, inherited visibility/opacity (v0.4).
- [ ] Nested compositions/precomps, reusable composition instances, constraints and stable edit IDs.
- Schema migrations and generated JSON Schema for agent validation.

## 2. Animation and simulation

- Typed animatable properties, expressions, procedural curves, graph-based modifiers.
- Hermite/Bezier easing, hold/linear/smooth, overshoot controls, markers, events, retiming.
- Deterministic particle systems, emitters, forces, attractors, turbulence, trails.
- [x] 2.5D camera animation for position, roll and focal length (v0.4).
- [ ] Camera shake, parallax rigs, lens/framing controls, constraints and camera layers.
- Frame-exact deterministic simulation with checkpointable state and seed control.
- Character/rig layers: puppet pins, bones, inverse kinematics, deformation meshes.

## 3. GPU rendering and compositing

- [x] v0.5 compositing foundation: normal/add/multiply/screen blend modes, external PNG alpha/luma/red channel masks with inversion, and normalized layer-local clip rectangles.
- GPU sprite/texture batching, bindless or descriptor indexing where supported, texture streaming.
- [x] v0.3 baseline GPU texture cache and per-layer sampling; batching, mipmaps, streaming and LRU budgets remain planned.
- Linear-light source sampling and premultiplied-source blend equations for the v0.5 supported blend subset; full alpha-convention specification, advanced blend modes and transfer functions remain planned.
- Render graph with explicit resource lifetimes, transient texture pooling, pass fusion, barriers.
- Compute effects: Gaussian/bokeh blur, glow, bloom, chromatic aberration, distortion, displacement,
  color correction, gradients, noise, edge and stylization effects.
- Depth-aware effects, normal/depth passes, volumetric/fog layers, shadows and 2.5D lights.
- MSAA/analytic antialiasing, temporal sampling, motion blur, depth of field.
- GPU memory budgets, LRU texture cache, device-loss recovery, adapter selection overrides.
- Vulkan/Metal/D3D12/OpenGL CI coverage; driver quirk database and deterministic fallback rules.

## 4. Color, image fidelity, and interchange

- OpenColorIO integration with ACES configs; explicit scene-linear working space and display transforms.
- 16-bit/half-float and 32-bit float pipeline; OpenEXR multilayer/multipart output.
- Render passes/AOVs, alpha conventions, premultiplication metadata, color metadata validation.
- TIFF/DPX options where commercially required; image sequence remains the lossless interchange base.
- Reference frame conformance tests for color transforms and transfer curves.

## 5. Encoding and audio

- Separate `Encoder` trait so rendering is not coupled to one codec/container.
- First embedded delivery candidate: OpenH264 source build + pure-Rust MP4 muxer (H.264 video-only
  baseline first); verify exact bitstream/muxing semantics, licensing, patent obligations, quality,
  bitrates, timestamps, keyframe cadence, and decoder interoperability before release.
- Evaluate platform hardware encoders (NVENC, Intel QSV, AMD AMF, Apple VideoToolbox, VA-API) behind
  capability probing; never assume they exist on every GPU.
- ProRes/DNxHR and AAC/PCM workflows may require a separate FFmpeg-based distribution or a statically
  linked build. The licensing and binary-size/runtime implications need a dedicated release decision.
- Audio timeline, sample-accurate mixing, loudness meters, resampling, fades, stems, M&E, timecode.
- Variable frame rate input policy, audio/video sync tests, mux validation, metadata and captions.

## 6. Agentic control plane (no UI)

Give agents a small number of safe, composable operations rather than a broad unsafe scripting surface:

1. `capabilities`: supported renderer, adapters, formats, limits, encoders, feature flags.
2. `validate`: schema, assets, missing references, timeline, color pipeline, output compatibility.
3. `inspect`: scene graph, layer bounds, keyframes, dependencies, warnings, cost estimates.
4. `plan`: dry-run render plan, estimated frames/VRAM/disk/time, selected backend, fallback plan.
5. `render`: idempotent job ID, frame range, quality profile, output contract, cancellation token.
6. `status`: structured progress, current frame/pass, throughput, memory, warnings, checkpoints.
7. `cancel` / `resume`: safe cancellation and checkpoint-based restart.
8. `package`: gather output, metadata, checksums, provenance, dependencies, validation report.

Agent interfaces:
- Stable CLI with `--json` and JSON Lines progress on a dedicated stream.
- Optional JSON-RPC 2.0 over stdio as a thin wrapper around the same engine API.
- Generated JSON Schema and machine-readable error codes; no arbitrary shell execution or dynamic code.
- Deterministic job manifests, idempotency keys, asset sandbox roots, path allowlists, resource quotas.
- Every agent action supports dry-run/plan where appropriate and records provenance.

## 7. Studio operations

- Render queue with local workers first, then remote workers.
- Content-addressable asset and frame cache; cache key includes scene hash, engine build, renderer,
  device/driver identity, color config, plugin versions, and render settings.
- Sharding by frame and tile; retry failed shards; atomic artifact commits.
- Worker capability matching and resource scheduling; GPU VRAM reservations.
- Telemetry: render duration by pass, throughput, cache hit rate, GPU/CPU utilization, memory peaks.
- Reproducible containers/builds, SBOM, signed release artifacts, dependency/license scanning.
- Deliberate project license selection and third-party codec/GPU SDK patent and redistribution review.
- Fuzz JSON/schema parsers, malformed media tests, golden frames, long-run soak tests, fault injection.
- CI release matrix for target OS/architecture and GPU vendor families.

## 8. Production quality gates (do not skip)

A feature is not production-ready merely because it renders one sample. Require:

- Unit and property tests for timeline math, interpolation, camera transforms, blend equations.
- Golden-image regression tests on every supported backend with documented tolerance.
- Deterministic CPU reference output for all supported core operations.
- GPU device-loss, out-of-memory, invalid asset, corrupt file, and interrupted process recovery tests.
- Long-duration high-resolution soak tests; memory and handle leak checks.
- Color pipeline validation against trusted reference images.
- Encoder bitstream/container validation in independent players/decoders.
- Cross-platform build and real-hardware test matrix.
- Reproducible release build, SBOM, licenses, security policy, versioned scene migrations.

## Architectural rule

Keep these layers independent:

`agent protocol -> job scheduler -> scene compiler/evaluator -> render graph -> backend (GPU/CPU) -> frame store -> encoder/muxer -> package manifest`

The GPU renderer and CPU renderer should implement the same documented feature subset. Unsupported effects must fail validation or use a declared fallback; never silently render a visually different result.
