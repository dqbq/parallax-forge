# Agent contract (v0.4)

Parallax Forge is designed to be called by tools/agents, not operated through a desktop UI.

## Current operations

### Validate

```bash
parallax-forge validate --scene path/to/scene.json --json
```

Returns one JSON object with `valid`, `schema_version`, project name, layer count, frame range,
and output dimensions. It also decodes every referenced PNG asset and reports asset count/decoded bytes. Invalid input exits non-zero and writes diagnostics to stderr.

### Inspect

```bash
parallax-forge inspect --scene path/to/scene.json --frame 48 --json
```

Returns the node list (IDs, kinds, parents, child counts, visibility and keyframe counts) plus
screen-space transforms for renderable nodes at the requested frame. If `--frame` is omitted,
the scene start frame is used. This is a read-only operation.

### Capabilities

```bash
parallax-forge capabilities --json
```

Returns discovered wgpu adapters and identifies CPU fallback and supported output in this build.
The reported adapter list is host-specific and must not be assumed by an agent in advance. Adapters
reported by wgpu as `DeviceType::Cpu` are not counted as hardware GPUs for auto-selection.

### Plan

```bash
parallax-forge plan --scene path/to/scene.json --backend auto --json
```

Returns a dry-run estimate for frame count, dimensions, layer count, raw RGBA storage, adapter count,
and the selected backend policy. Adapter discovery is not a guarantee that device creation will work.

### Render

```bash
parallax-forge render \
  --scene path/to/scene.json \
  --output path/to/output \
  --backend auto \
  --start 0 \
  --end 71
```

`start` and `end` are optional inclusive frame overrides. On success, stdout contains the final
JSON render manifest. The output directory contains numbered PNG frames and
`render_manifest.json`. Logs and progress messages are written to stderr.

## Rules for agents

1. Generate a scene file with `schema_version: "1.0"`.
2. Call `validate`, then `plan`, before `render`.
3. Call `capabilities` before selecting a hardware-specific workflow.
4. Use `auto` unless the task explicitly requires a backend; use `gpu` only when failure is preferable
to silently switching renderers.
5. Treat the manifest—not the requested backend—as the source of truth for what actually rendered.
6. Preserve the original scene and assets. Write outputs to a job-specific directory.
7. Do not invent or assume asset paths, codecs, GPU names, or render completion. Read command results.
8. A production agent integration must constrain scene paths to approved roots and enforce frame,
resolution, memory, execution-time, and output-size quotas.

## Planned machine contract

Future API revisions should add JSON Schema generation, stable machine error codes, richer `plan`
output, JSON Lines progress, job IDs, cancellation/resume, and JSON-RPC 2.0 over stdio.
These should call the same internal Rust engine API as the CLI; there must not be a second renderer
implementation for agents.

## v0.3 texture contract

A layer may set `texture` to a PNG path relative to the scene JSON. Absolute paths and `..` path
components are rejected, and resolved symlinks must remain inside the scene directory. The current
importer supports PNG to RGBA8, with bilinear sampling on CPU and cached sRGB GPU textures.
`uv_rect: [u0, v0, u1, v1]` selects a normalized sprite-sheet region; keyframes may animate
`uv_rect` and should use `interpolation: "step"` for discrete atlas cells.

## v0.4 scene graph and camera contract

`layers[].parent_id` may reference any node in the same scene. Parent transforms are evaluated before
children; local XY position is scaled and rotated by the parent, Z positions add, scale multiplies,
rotation adds, and opacity multiplies. Visibility is inherited. A `kind: "group"` node participates
in transform inheritance and inspection but is not rendered. Unknown parents, self-parenting, cycles,
and hierarchy depth greater than 256 are rejected.

The camera supports optional frame-keyed `position`, `rotation_deg` and `focal_length`. Unkeyed
properties retain their base camera value. Camera roll is applied as an inverse world rotation before
perspective projection.


## v0.5 compositing contract

Renderable layers may set `blend_mode` to `normal` (default), `add`, `multiply`, or `screen`. A `mask` object may reference an in-project PNG and select `alpha`, `luma`, or `red` data with optional inversion. Masks are mapped across the full layer-local bounds. A `clip_rect` can constrain drawing to a normalized local rectangle `[left, top, right, bottom]`. Group nodes are transform-only in v0.5 and reject textures, masks, clipping, or non-normal blend modes; apply compositing properties to drawable children. All mask paths use the same canonicalized scene-directory confinement and PNG decode/memory limits as regular texture paths.

The mask is an external image, not a reference to another rendered layer. Agents must not describe this as a fully general track-matte graph. Arbitrary layer-to-layer mattes, nested compositor graphs, blur/bloom passes, and motion blur are not supported in this increment.
