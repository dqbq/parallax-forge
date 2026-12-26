#!/usr/bin/env python3
"""Render a lightweight visual reference for a Parallax Forge JSON scene.

This utility is for producing docs/demo previews only. It is not the Rust renderer and
must never be used as evidence of GPU backend correctness or production render parity.
Requires Pillow: python -m pip install Pillow
"""
from __future__ import annotations

import argparse
import json
import math
from pathlib import Path
from typing import Any

from PIL import Image, ImageDraw, ImageFilter


def linear_to_srgb(value: float) -> int:
    value = max(0.0, min(1.0, value))
    if value <= 0.0031308:
        encoded = value * 12.92
    else:
        encoded = 1.055 * (value ** (1.0 / 2.4)) - 0.055
    return round(max(0.0, min(1.0, encoded)) * 255)


def sample_scalar(keys: list[dict[str, Any]], frame: int, base: float, field: str) -> float:
    samples = sorted(
        ((int(k["frame"]), float(k[field]), k.get("interpolation", "linear"))
         for k in keys if field in k),
        key=lambda item: item[0],
    )
    if not samples or frame < samples[0][0]:
        return base
    if frame == samples[0][0]:
        return samples[0][1]
    if frame >= samples[-1][0]:
        return samples[-1][1]
    for (lf, lv, mode), (rf, rv, _) in zip(samples, samples[1:]):
        if lf <= frame <= rf:
            t = (frame - lf) / (rf - lf)
            if mode == "smooth":
                t = t * t * (3.0 - 2.0 * t)
            elif mode == "step":
                t = 0.0
            return lv + (rv - lv) * t
    return base


def sample_vector(keys: list[dict[str, Any]], frame: int, base: list[float], field: str) -> list[float]:
    return [
        sample_scalar(
            [{"frame": k["frame"], field: k[field][i], "interpolation": k.get("interpolation", "linear")}
             for k in keys if field in k],
            frame,
            float(base[i]),
            field,
        )
        for i in range(len(base))
    ]


def layer_sprite(layer: dict[str, Any], width: int, height: int,
                 camera: dict[str, Any], frame: int) -> tuple[Image.Image, tuple[int, int]] | None:
    if not layer.get("visible", True):
        return None
    keys = layer.get("keyframes", [])
    position = sample_vector(keys, frame, layer["position"], "position")
    scale = sample_vector(keys, frame, layer.get("scale", [1.0, 1.0]), "scale")
    rotation = sample_scalar(keys, frame, layer.get("rotation_deg", 0.0), "rotation_deg")
    opacity = sample_scalar(keys, frame, layer.get("opacity", 1.0), "opacity")

    camera_position = camera.get("position", [0.0, 0.0, 0.0])
    focal_length = float(camera.get("focal_length", 2000.0))
    depth = position[2] - camera_position[2]
    denominator = focal_length - depth
    if denominator <= focal_length * 0.001:
        return None
    perspective = focal_length / denominator
    cx = width * 0.5 + (position[0] - camera_position[0]) * perspective
    cy = height * 0.5 + (position[1] - camera_position[1]) * perspective
    sw = max(1, round(layer["size"][0] * scale[0] * perspective))
    sh = max(1, round(layer["size"][1] * scale[1] * perspective))

    color = layer["color"]
    rgba = (
        linear_to_srgb(float(color[0])),
        linear_to_srgb(float(color[1])),
        linear_to_srgb(float(color[2])),
        round(max(0.0, min(1.0, float(color[3]) * opacity)) * 255),
    )
    sprite = Image.new("RGBA", (sw, sh), (0, 0, 0, 0))
    draw = ImageDraw.Draw(sprite)
    shape = layer.get("shape", "rectangle")
    if shape == "ellipse":
        draw.ellipse((0, 0, sw - 1, sh - 1), fill=rgba)
    elif shape == "rounded_rectangle":
        radius = max(0, min(min(sw, sh) // 2, round(min(sw, sh) * float(layer.get("corner_radius", 0.18)) * 0.5)))
        draw.rounded_rectangle((0, 0, sw - 1, sh - 1), radius=radius, fill=rgba)
    else:
        draw.rectangle((0, 0, sw - 1, sh - 1), fill=rgba)

    if abs(rotation) > 0.001:
        sprite = sprite.rotate(-rotation, resample=Image.Resampling.BICUBIC, expand=True)
    origin = (round(cx - sprite.width / 2), round(cy - sprite.height / 2))
    return sprite, origin


def render_frame(scene: dict[str, Any], frame: int) -> Image.Image:
    settings = scene["render"]
    width, height = int(settings["width"]), int(settings["height"])
    bg = settings["background"]
    canvas = Image.new("RGBA", (width, height), (
        linear_to_srgb(float(bg[0])),
        linear_to_srgb(float(bg[1])),
        linear_to_srgb(float(bg[2])),
        round(float(bg[3]) * 255),
    ))
    ordered = sorted(scene.get("layers", []), key=lambda item: (item["position"][2], item["id"]))
    # Correct order is re-evaluated using keyed Z values, not static scene declaration order.
    camera = scene.get("camera", {})
    evaluated = []
    for layer in ordered:
        keys = layer.get("keyframes", [])
        z = sample_scalar(keys, frame, float(layer["position"][2]), "position_z")
        # position_z helper is intentionally replaced below by a scalar sample from position[2].
        z_samples = [{"frame": k["frame"], "position_z": k["position"][2],
                      "interpolation": k.get("interpolation", "linear")}
                     for k in keys if "position" in k]
        z = sample_scalar(z_samples, frame, float(layer["position"][2]), "position_z")
        evaluated.append((z, layer["id"], layer))
    for _, _, layer in sorted(evaluated, key=lambda item: (item[0], item[1])):
        prepared = layer_sprite(layer, width, height, camera, frame)
        if prepared is None:
            continue
        sprite, origin = prepared
        canvas.alpha_composite(sprite, dest=origin)
    return canvas.convert("RGB")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scene", type=Path, default=Path("examples/demo_neon_harbor.json"))
    parser.add_argument("--output", type=Path, default=Path("demo"))
    parser.add_argument("--samples", type=int, default=25)
    args = parser.parse_args()

    scene = json.loads(args.scene.read_text())
    start = int(scene["render"]["frame_start"])
    end = int(scene["render"]["frame_end"])
    samples = max(2, args.samples)
    frame_numbers = sorted({round(start + (end - start) * i / (samples - 1)) for i in range(samples)})
    args.output.mkdir(parents=True, exist_ok=True)

    frames = [render_frame(scene, frame) for frame in frame_numbers]
    frames[0].save(args.output / "neon_harbor_preview.gif", save_all=True,
                   append_images=frames[1:], duration=80, loop=0, optimize=True)
    frames[len(frames) // 2].save(args.output / "neon_harbor_still.png")

    # A compact side-by-side storyboard for quick inspection.
    thumb_w, thumb_h = 480, 270
    board = Image.new("RGB", (thumb_w * 2, thumb_h * 2), (7, 18, 37))
    indices = [0, len(frames) // 3, (2 * len(frames)) // 3, len(frames) - 1]
    for slot, index in enumerate(indices):
        thumb = frames[index].resize((thumb_w, thumb_h), Image.Resampling.LANCZOS)
        board.paste(thumb, ((slot % 2) * thumb_w, (slot // 2) * thumb_h))
    board.save(args.output / "neon_harbor_storyboard.png")
    print(f"Wrote {len(frames)} reference frames to {args.output}")
    print("NOTE: Pillow reference preview only; not rendered by the Rust executable.")


if __name__ == "__main__":
    main()
