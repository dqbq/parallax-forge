# Agent contract (v0.2)

Parallax Forge is designed to be called by tools/agents, not operated through a desktop UI.

## Current operations

### Validate

```bash
parallax-forge validate --scene path/to/scene.json --json
```

Returns one JSON object with `valid`, `schema_version`, project name, layer count, frame range,
output dimensions, and counts for each supported shape primitive. Invalid input exits non-zero
and writes diagnostics to stderr.

### Capabilities

```bash
parallax-forge capabilities --json
```

Returns discovered wgpu adapters and identifies CPU fallback, supported shape primitives,
and supported output in this build.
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
2. Use `rectangle`, `ellipse`, or `rounded_rectangle` for `layers[].shape`; omitted shape values
   default to `rectangle`.
3. Call `validate`, then `plan`, before `render`.
4. Call `capabilities` before selecting a hardware-specific workflow.
5. Use `auto` unless the task explicitly requires a backend; use `gpu` only when failure is preferable
to silently switching renderers.
6. Treat the manifest—not the requested backend—as the source of truth for what actually rendered.
7. Preserve the original scene and assets. Write outputs to a job-specific directory.
8. Do not invent or assume asset paths, codecs, GPU names, or render completion. Read command results.
9. A production agent integration must constrain scene paths to approved roots and enforce frame,
resolution, memory, execution-time, and output-size quotas.

## Planned machine contract

The next API revision should add JSON Schema generation, stable machine error codes, `plan` and
`inspect` operations, JSON Lines progress, job IDs, cancellation/resume, and JSON-RPC 2.0 over stdio.
These should call the same internal Rust engine API as the CLI; there must not be a second renderer
implementation for agents.
