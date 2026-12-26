#!/usr/bin/env python3
"""Render a Pillow reference preview from a Parallax Forge scene JSON file.

This is a documentation/demo renderer, not the Rust engine. It supports the v0.3
texture + UV crop scene subset and intentionally does not certify GPU/CPU parity.
Requires Pillow: python -m pip install Pillow
"""
from __future__ import annotations

import argparse
import json
import math
from pathlib import Path
from typing import Any

from PIL import Image, ImageChops, ImageDraw, ImageFilter


def linear_to_srgb(value: float) -> int:
    value = max(0.0, min(1.0, value))
    encoded = value * 12.92 if value <= 0.0031308 else 1.055 * (value ** (1.0 / 2.4)) - 0.055
    return round(max(0.0, min(1.0, encoded)) * 255)


def srgb_to_linear(value: int) -> float:
    encoded = value / 255.0
    return encoded / 12.92 if encoded <= 0.04045 else ((encoded + 0.055) / 1.055) ** 2.4


def sample_scalar(keys: list[dict[str, Any]], frame: int, base: float, field: str) -> float:
    samples = sorted(
        ((int(k["frame"]), float(k[field]), k.get("interpolation", "linear"))
         for k in keys if field in k), key=lambda item: item[0]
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
             for k in keys if field in k], frame, float(base[i]), field
        )
        for i in range(len(base))
    ]


def apply_shape_mask(sprite: Image.Image, shape: str, corner_radius: float) -> Image.Image:
    if shape == "rectangle":
        return sprite
    mask = Image.new("L", sprite.size, 0)
    draw = ImageDraw.Draw(mask)
    bounds = (0, 0, sprite.width - 1, sprite.height - 1)
    if shape == "ellipse":
        draw.ellipse(bounds, fill=255)
    elif shape == "rounded_rectangle":
        radius = max(0, min(min(sprite.size) // 2, round(min(sprite.size) * corner_radius * 0.5)))
        draw.rounded_rectangle(bounds, radius=radius, fill=255)
    alpha = ImageChops.multiply(sprite.getchannel("A"), mask)
    sprite.putalpha(alpha)
    return sprite


def layer_sprite(layer: dict[str, Any], width: int, height: int,
                 camera: dict[str, Any], frame: int, scene_dir: Path) -> tuple[Image.Image, tuple[int, int]] | None:
    if not layer.get("visible", True):
        return None
    keys = layer.get("keyframes", [])
    position = sample_vector(keys, frame, layer["position"], "position")
    scale = sample_vector(keys, frame, layer.get("scale", [1.0, 1.0]), "scale")
    rotation = sample_scalar(keys, frame, layer.get("rotation_deg", 0.0), "rotation_deg")
    opacity = sample_scalar(keys, frame, layer.get("opacity", 1.0), "opacity")
    uv = sample_vector(keys, frame, layer.get("uv_rect", [0.0, 0.0, 1.0, 1.0]), "uv_rect")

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
    tint_linear = tuple(float(color[i]) for i in range(3))
    tint_alpha = max(0.0, min(1.0, float(color[3]) * opacity))
    texture_ref = layer.get("texture")
    if texture_ref:
        texture = Image.open(scene_dir / texture_ref).convert("RGBA")
        left = round(uv[0] * texture.width)
        top = round(uv[1] * texture.height)
        right = max(left + 1, round(uv[2] * texture.width))
        bottom = max(top + 1, round(uv[3] * texture.height))
        sprite = texture.crop((left, top, right, bottom)).resize((sw, sh), Image.Resampling.LANCZOS)
        red, green, blue, alpha = sprite.split()
        red_lut = [linear_to_srgb(srgb_to_linear(value) * tint_linear[0]) for value in range(256)]
        green_lut = [linear_to_srgb(srgb_to_linear(value) * tint_linear[1]) for value in range(256)]
        blue_lut = [linear_to_srgb(srgb_to_linear(value) * tint_linear[2]) for value in range(256)]
        alpha_lut = [round(value * tint_alpha) for value in range(256)]
        sprite = Image.merge("RGBA", (
            red.point(red_lut), green.point(green_lut), blue.point(blue_lut), alpha.point(alpha_lut)
        ))
    else:
        rgba = (*(linear_to_srgb(value) for value in tint_linear), round(tint_alpha * 255))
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

    sprite = apply_shape_mask(sprite, layer.get("shape", "rectangle"), float(layer.get("corner_radius", 0.18)))
    if abs(rotation) > 0.001:
        sprite = sprite.rotate(-rotation, resample=Image.Resampling.BICUBIC, expand=True)
    origin = (round(cx - sprite.width / 2), round(cy - sprite.height / 2))
    return sprite, origin


def render_frame(scene: dict[str, Any], frame: int, scene_dir: Path) -> Image.Image:
    settings = scene["render"]
    width, height = int(settings["width"]), int(settings["height"])
    bg = settings["background"]
    canvas = Image.new("RGBA", (width, height), (
        linear_to_srgb(float(bg[0])), linear_to_srgb(float(bg[1])), linear_to_srgb(float(bg[2])),
        round(float(bg[3]) * 255),
    ))
    camera = scene.get("camera", {})
    evaluated = []
    for layer in scene.get("layers", []):
        keys = layer.get("keyframes", [])
        z = sample_vector(keys, frame, layer["position"], "position")[2]
        evaluated.append((z, layer["id"], layer))
    for _, _, layer in sorted(evaluated, key=lambda item: (item[0], item[1])):
        prepared = layer_sprite(layer, width, height, camera, frame, scene_dir)
        if prepared is not None:
            sprite, origin = prepared
            canvas.alpha_composite(sprite, dest=origin)
    return canvas.convert("RGB")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scene", type=Path, default=Path("examples/demo_texture_parallax.json"))
    parser.add_argument("--output", type=Path, default=Path("demo"))
    parser.add_argument("--samples", type=int, default=24)
    args = parser.parse_args()

    scene_path = args.scene.resolve()
    scene = json.loads(scene_path.read_text())
    start = int(scene["render"]["frame_start"])
    end = int(scene["render"]["frame_end"])
    samples = max(2, args.samples)
    frame_numbers = sorted({round(start + (end - start) * i / (samples - 1)) for i in range(samples)})
    args.output.mkdir(parents=True, exist_ok=True)
    frames = [render_frame(scene, frame, scene_path.parent) for frame in frame_numbers]
    frames[0].save(args.output / "texture_harbor_preview.gif", save_all=True,
                   append_images=frames[1:], duration=80, loop=0, optimize=True)
    frames[len(frames) // 2].save(args.output / "texture_harbor_still.png")

    thumb_w, thumb_h = 480, 270
    board = Image.new("RGB", (thumb_w * 2, thumb_h * 2), (7, 18, 37))
    indices = [0, len(frames) // 3, (2 * len(frames)) // 3, len(frames) - 1]
    for slot, index in enumerate(indices):
        thumb = frames[index].resize((thumb_w, thumb_h), Image.Resampling.LANCZOS)
        board.paste(thumb, ((slot % 2) * thumb_w, (slot // 2) * thumb_h))
    board.save(args.output / "texture_harbor_storyboard.png")
    print(f"Wrote {len(frames)} reference frames to {args.output}")
    print("NOTE: Pillow reference preview only; it is not rendered by the Rust executable.")


if __name__ == "__main__":
    main()
