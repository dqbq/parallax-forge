# Parallax Forge v0.5 — Compositing Foundations

This increment adds the same first compositing feature subset to both renderer backends. CPU equations have unit coverage; GPU/CPU pixel parity and hardware execution have not yet been verified.

## Added

- Per-layer blend modes: `normal`, `add`, `multiply`, and `screen`.
- GPU render-pipeline variants with premultiplied-source blend equations.
- Matching linear-light equations in the tiled CPU renderer.
- PNG texture masks with `alpha`, `luma`, or `red` channel selection.
- Optional mask inversion.
- Normalized layer-local clip rectangles `[left, top, right, bottom]`.
- Asset loading and path confinement for mask PNGs, using the same security checks as color textures.
- Compositing counts in validation, planning and render manifest output.
- Transform-only group validation so unsupported group-level compositing properties fail rather than being ignored.
- A compositor demonstration scene with external masks and all four blend modes.

## Scene schema additions

```json
{
  "blend_mode": "screen",
  "mask": {
    "texture": "assets/radial_luma_matte.png",
    "channel": "luma",
    "invert": false
  },
  "clip_rect": [0.05, 0.05, 0.95, 0.95]
}
```

`blend_mode` defaults to `normal`. `mask` is optional and maps its full image across the layer bounds. `channel` defaults to `alpha`; `luma` uses Rec.709 weights on linear-light RGB; `red` uses the linear red channel. `invert` defaults to false. `clip_rect` is optional and is expressed in normalized top-left-origin layer-local coordinates; values must be finite, within `[0, 1]`, and increasing.

## Compositing equations

The GPU outputs premultiplied source color and uses fixed-function blend states. CPU compositing follows the same equations in linear light:

- Normal: `S*a + D*(1-a)`
- Add: `S*a + D`
- Multiply: `S*a*D + D*(1-a)`
- Screen: `S*a*(1-D) + D`

Alpha uses source-over for all modes. `S` is straight source RGB after texture/tint sampling, `a` includes texture alpha, layer opacity, and mask coverage, and `D` is the destination RGB.

## Limitations

Group nodes are transform-only in v0.5; they cannot carry textures, masks, clips, or blend modes. This is not yet a full compositor graph. Masks are external PNG images mapped over a layer; there is no arbitrary layer-to-layer track matte dependency, multi-input node graph, nested precomp render target, Gaussian blur, bloom, or motion blur. GPU/CPU exact pixel parity remains to be demonstrated on real hardware. The independent Pillow demo is illustrative and is not output from the Rust executable.
