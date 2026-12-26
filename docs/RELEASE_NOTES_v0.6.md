# Parallax Forge v0.6 — Frame Post-Processing Graph

## Added

- Strict ordered `post_process` array on the scene schema. Existing v0.1–v0.5 scenes remain valid because the field defaults to an empty array.
- Exposure in stops, contrast around 18% linear gray, saturation against linear Rec.709 luma.
- Separable Gaussian blur with premultiplied-alpha sampling to reduce transparent-edge halos.
- Bloom using luminance threshold extraction, Gaussian spread and additive composite.
- Shared `FrameGraph` stage compiled once per render job and executed after either GPU or CPU base rasterization.
- Validation bounds: maximum 32 effects; exposure -8..=8; contrast/saturation 0..=4; blur radius 1..=32; bloom threshold 0..=1, radius 1..=32 and intensity 0..=4.
- `validate`, `inspect`, `plan`, `capabilities` and render manifest expose effect names/count and the post-effect execution backend.
- VFX Harbor scene and independent reference preview.

## Deliberate limitation

The v0.6 effect graph executes on CPU after a GPU or CPU raster frame has been read back. This shares one deterministic implementation and avoids falsely claiming GPU parity, but it creates a GPU readback and CPU processing cost. Native GPU effect passes, HDR render targets, transient resource pooling and backend parity tests are not included yet.

## Verification

Python scene JSON validation and reference preview generation are available. Rust compilation and unit tests must be run with Rust 1.87+ because this build workspace does not provide `rustc` or `cargo`. The reference preview is not output from the Rust executable.
