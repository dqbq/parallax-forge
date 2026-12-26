#!/usr/bin/env python3
"""Pillow reference preview for v0.5 compositing + 2.5D camera demos.

This is an independent visual reference implementation, not the Rust renderer.
It supports the v0.4 scene graph/camera subset plus v0.5 blend modes,
external PNG masks and normalized local clip rectangles.
Requires Pillow and NumPy: python -m pip install Pillow numpy
"""
from __future__ import annotations

import argparse
import json
import math
from pathlib import Path
from typing import Any

from PIL import Image, ImageChops, ImageDraw, ImageOps
import numpy as np


def linear_to_srgb(value: float) -> int:
    value = max(0.0, min(1.0, value))
    encoded = value * 12.92 if value <= 0.0031308 else 1.055 * (value ** (1.0 / 2.4)) - 0.055
    return round(max(0.0, min(1.0, encoded)) * 255)


def srgb_to_linear(value: int) -> float:
    encoded = value / 255.0
    return encoded / 12.92 if encoded <= 0.04045 else ((encoded + 0.055) / 1.055) ** 2.4


def sample_scalar(keys: list[dict[str, Any]], frame: int, base: float, field: str) -> float:
    samples = sorted(
        ((int(key["frame"]), float(key[field]), key.get("interpolation", "linear"))
         for key in keys if field in key), key=lambda item: item[0]
    )
    if not samples or frame < samples[0][0]:
        return base
    if frame == samples[0][0]:
        return samples[0][1]
    if frame >= samples[-1][0]:
        return samples[-1][1]
    for (left_frame, left_value, mode), (right_frame, right_value, _) in zip(samples, samples[1:]):
        if left_frame <= frame <= right_frame:
            t = (frame - left_frame) / (right_frame - left_frame)
            if mode == "smooth":
                t = t * t * (3.0 - 2.0 * t)
            elif mode == "step":
                t = 0.0
            return left_value + (right_value - left_value) * t
    return base


def sample_vector(keys: list[dict[str, Any]], frame: int, base: list[float], field: str) -> list[float]:
    return [
        sample_scalar(
            [{"frame": key["frame"], field: key[field][i], "interpolation": key.get("interpolation", "linear")}
             for key in keys if field in key], frame, float(base[i]), field
        )
        for i in range(len(base))
    ]


def resolve_graph(scene: dict[str, Any], frame: int) -> list[dict[str, Any]]:
    layers = scene.get("layers", [])
    by_id = {layer["id"]: index for index, layer in enumerate(layers)}
    resolved: dict[int, dict[str, Any]] = {}
    visiting: set[int] = set()

    def resolve(index: int) -> dict[str, Any]:
        if index in resolved:
            return resolved[index]
        if index in visiting:
            raise ValueError(f"parent cycle at {layers[index]['id']}")
        visiting.add(index)
        layer = layers[index]
        keys = layer.get("keyframes", [])
        local_position = sample_vector(keys, frame, layer["position"], "position")
        local_scale = sample_vector(keys, frame, layer.get("scale", [1.0, 1.0]), "scale")
        local_rotation = math.radians(sample_scalar(keys, frame, layer.get("rotation_deg", 0.0), "rotation_deg"))
        local_opacity = sample_scalar(keys, frame, layer.get("opacity", 1.0), "opacity")
        visible = layer.get("visible", True)
        parent_id = layer.get("parent_id")

        if parent_id:
            parent_index = by_id[parent_id]
            parent = resolve(parent_index)
            px = local_position[0] * parent["scale"][0]
            py = local_position[1] * parent["scale"][1]
            sin_r, cos_r = math.sin(parent["rotation"]), math.cos(parent["rotation"])
            world_position = [
                parent["position"][0] + px * cos_r - py * sin_r,
                parent["position"][1] + px * sin_r + py * cos_r,
                parent["position"][2] + local_position[2],
            ]
            world_scale = [parent["scale"][0] * local_scale[0], parent["scale"][1] * local_scale[1]]
            world_rotation = parent["rotation"] + local_rotation
            world_opacity = parent["opacity"] * local_opacity
            world_visible = parent["visible"] and visible
        else:
            world_position = local_position
            world_scale = local_scale
            world_rotation = local_rotation
            world_opacity = local_opacity
            world_visible = visible

        state = {
            "position": world_position,
            "scale": world_scale,
            "rotation": world_rotation,
            "opacity": world_opacity,
            "visible": world_visible,
            "uv": sample_vector(keys, frame, layer.get("uv_rect", [0, 0, 1, 1]), "uv_rect"),
        }
        resolved[index] = state
        visiting.remove(index)
        return state

    states = [resolve(index) for index in range(len(layers))]
    return [
        {"source": layer, **states[index]}
        for index, layer in enumerate(layers)
        if layer.get("kind", "layer") == "layer" and states[index]["visible"]
    ]


def evaluate_camera(camera: dict[str, Any], frame: int) -> dict[str, Any]:
    keys = camera.get("keyframes", [])
    return {
        "position": sample_vector(keys, frame, camera.get("position", [0, 0, 0]), "position"),
        "focal_length": sample_scalar(keys, frame, float(camera.get("focal_length", 2000)), "focal_length"),
        "rotation": math.radians(sample_scalar(keys, frame, float(camera.get("rotation_deg", 0)), "rotation_deg")),
    }


def shape_mask(sprite: Image.Image, shape: str, corner_radius: float) -> Image.Image:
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


def make_layer_sprite(layer: dict[str, Any], state: dict[str, Any], camera: dict[str, Any],
                      width: int, height: int, scene_dir: Path) -> tuple[Image.Image, tuple[int, int]] | None:
    position = state["position"]
    depth = position[2] - camera["position"][2]
    denominator = camera["focal_length"] - depth
    if denominator <= camera["focal_length"] * 0.001:
        raise ValueError(f"layer {layer['id']} crossed camera near plane")
    perspective = camera["focal_length"] / denominator
    rel_x = position[0] - camera["position"][0]
    rel_y = position[1] - camera["position"][1]
    sin_c, cos_c = math.sin(camera["rotation"]), math.cos(camera["rotation"])
    camera_x = rel_x * cos_c + rel_y * sin_c
    camera_y = -rel_x * sin_c + rel_y * cos_c
    cx = width * 0.5 + camera_x * perspective
    cy = height * 0.5 + camera_y * perspective
    sw = max(1, round(layer["size"][0] * state["scale"][0] * perspective))
    sh = max(1, round(layer["size"][1] * state["scale"][1] * perspective))

    color = layer["color"]
    tint_linear = tuple(float(color[i]) for i in range(3))
    tint_alpha = max(0.0, min(1.0, float(color[3]) * state["opacity"]))
    texture_ref = layer.get("texture")
    if texture_ref:
        with Image.open(scene_dir / texture_ref) as source:
            texture = source.convert("RGBA")
        uv = state["uv"]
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

    sprite = shape_mask(sprite, layer.get("shape", "rectangle"), float(layer.get("corner_radius", 0.18)))

    mask_spec = layer.get("mask")
    if mask_spec:
        with Image.open(scene_dir / mask_spec["texture"]) as mask_source:
            mask_image = mask_source.convert("RGBA").resize(sprite.size, Image.Resampling.BILINEAR)
        channel = mask_spec.get("channel", "alpha")
        if channel == "alpha":
            mask_channel = mask_image.getchannel("A")
        elif channel == "red":
            lut = [round(srgb_to_linear(value) * 255) for value in range(256)]
            mask_channel = mask_image.getchannel("R").point(lut)
        else:
            values = np.asarray(mask_image, dtype=np.uint8)
            linear = np.take(np.array([srgb_to_linear(i) for i in range(256)], dtype=np.float32), values[:, :, :3])
            luma = linear[:, :, 0] * 0.2126 + linear[:, :, 1] * 0.7152 + linear[:, :, 2] * 0.0722
            mask_channel = Image.fromarray(np.clip(np.round(luma * 255), 0, 255).astype(np.uint8), "L")
        if mask_spec.get("invert", False):
            mask_channel = ImageOps.invert(mask_channel)
        sprite.putalpha(ImageChops.multiply(sprite.getchannel("A"), mask_channel))

    clip = layer.get("clip_rect")
    if clip:
        clip_mask = Image.new("L", sprite.size, 0)
        clip_draw = ImageDraw.Draw(clip_mask)
        left = round(float(clip[0]) * sprite.width)
        top = round(float(clip[1]) * sprite.height)
        right = round(float(clip[2]) * sprite.width)
        bottom = round(float(clip[3]) * sprite.height)
        clip_draw.rectangle((left, top, max(left, right - 1), max(top, bottom - 1)), fill=255)
        sprite.putalpha(ImageChops.multiply(sprite.getchannel("A"), clip_mask))

    screen_rotation = math.degrees(state["rotation"] - camera["rotation"])
    if abs(screen_rotation) > 0.001:
        sprite = sprite.rotate(-screen_rotation, resample=Image.Resampling.BICUBIC, expand=True)
    origin = (round(cx - sprite.width / 2), round(cy - sprite.height / 2))
    return sprite, origin


def composite_sprite(canvas_rgb: np.ndarray, canvas_alpha: np.ndarray,
                     sprite: Image.Image, origin: tuple[int, int], mode: str) -> None:
    height, width = canvas_alpha.shape
    x0, y0 = origin
    x1, y1 = x0 + sprite.width, y0 + sprite.height
    cx0, cy0, cx1, cy1 = max(0, x0), max(0, y0), min(width, x1), min(height, y1)
    if cx1 <= cx0 or cy1 <= cy0:
        return
    crop = np.asarray(sprite.crop((cx0 - x0, cy0 - y0, cx1 - x0, cy1 - y0)).convert("RGBA"), dtype=np.uint8)
    lut = np.array([srgb_to_linear(i) for i in range(256)], dtype=np.float32)
    source_rgb = np.take(lut, crop[:, :, :3])
    source_alpha = crop[:, :, 3].astype(np.float32) / 255.0
    dest_rgb = canvas_rgb[cy0:cy1, cx0:cx1]
    dest_alpha = canvas_alpha[cy0:cy1, cx0:cx1]
    a = source_alpha[:, :, None]
    if mode == "add":
        result = source_rgb * a + dest_rgb
    elif mode == "multiply":
        result = source_rgb * a * dest_rgb + dest_rgb * (1.0 - a)
    elif mode == "screen":
        result = source_rgb * a * (1.0 - dest_rgb) + dest_rgb
    else:
        result = source_rgb * a + dest_rgb * (1.0 - a)
    dest_rgb[:] = np.clip(result, 0.0, 1.0)
    dest_alpha[:] = source_alpha + dest_alpha * (1.0 - source_alpha)


def render_frame(scene: dict[str, Any], frame: int, scene_dir: Path) -> Image.Image:
    settings = scene["render"]
    width, height = int(settings["width"]), int(settings["height"])
    bg = settings["background"]
    canvas_rgb = np.empty((height, width, 3), dtype=np.float32)
    canvas_rgb[:, :, 0] = float(bg[0])
    canvas_rgb[:, :, 1] = float(bg[1])
    canvas_rgb[:, :, 2] = float(bg[2])
    canvas_alpha = np.full((height, width), float(bg[3]), dtype=np.float32)
    camera = evaluate_camera(scene.get("camera", {}), frame)
    evaluated = resolve_graph(scene, frame)
    evaluated.sort(key=lambda item: (item["position"][2], item["source"]["id"]))
    for item in evaluated:
        prepared = make_layer_sprite(item["source"], item, camera, width, height, scene_dir)
        if prepared is not None:
            sprite, origin = prepared
            composite_sprite(canvas_rgb, canvas_alpha, sprite, origin, item["source"].get("blend_mode", "normal"))

    encoded = np.where(canvas_rgb <= 0.0031308, canvas_rgb * 12.92,
                       1.055 * np.power(np.clip(canvas_rgb, 0.0, 1.0), 1.0 / 2.4) - 0.055)
    rgb8 = np.clip(np.round(encoded * 255), 0, 255).astype(np.uint8)
    alpha8 = np.clip(np.round(canvas_alpha * 255), 0, 255).astype(np.uint8)
    return Image.fromarray(np.dstack((rgb8, alpha8)), "RGBA").convert("RGB")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scene", type=Path, default=Path("examples/demo_compositing_harbor.json"))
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
    frames[0].save(args.output / "compositing_harbor_preview.gif", save_all=True,
                   append_images=frames[1:], duration=80, loop=0, optimize=True)
    frames[len(frames) // 2].save(args.output / "compositing_harbor_still.png")

    thumb_w, thumb_h = 480, 270
    board = Image.new("RGB", (thumb_w * 2, thumb_h * 2), (7, 18, 37))
    indices = [0, len(frames) // 3, (2 * len(frames)) // 3, len(frames) - 1]
    for slot, index in enumerate(indices):
        thumb = frames[index].resize((thumb_w, thumb_h), Image.Resampling.LANCZOS)
        board.paste(thumb, ((slot % 2) * thumb_w, (slot // 2) * thumb_h))
    board.save(args.output / "compositing_harbor_storyboard.png")
    print(f"Wrote {len(frames)} independent reference frames to {args.output}")
    print("NOTE: Pillow/NumPy reference preview only; not rendered by the Rust executable.")


if __name__ == "__main__":
    main()
