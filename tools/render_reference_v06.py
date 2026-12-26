#!/usr/bin/env python3
"""Independent Pillow/NumPy visual reference for v0.6 frame effects.

This script layers an illustrative post stack over the v0.5 scene reference.
It is not the Rust renderer and does not validate pixel parity.
Requires Pillow and NumPy; Gaussian blur uses Pillow's reference filter.
"""
from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageEnhance, ImageFilter

sys.path.insert(0, str(Path(__file__).resolve().parent))
from render_reference_v05 import render_frame


def srgb_to_linear(values: np.ndarray) -> np.ndarray:
    return np.where(values <= 0.04045, values / 12.92, ((values + 0.055) / 1.055) ** 2.4)


def linear_to_srgb(values: np.ndarray) -> np.ndarray:
    values = np.clip(values, 0.0, 1.0)
    return np.where(values <= 0.0031308, values * 12.92, 1.055 * np.power(values, 1.0 / 2.4) - 0.055)


def apply_effects(image: Image.Image, effects: list[dict]) -> Image.Image:
    rgb = np.asarray(image.convert("RGB"), dtype=np.float32) / 255.0
    linear = srgb_to_linear(rgb)
    for effect in effects:
        kind = effect["type"]
        if kind == "exposure":
            linear *= 2.0 ** float(effect["stops"])
        elif kind == "contrast":
            amount = float(effect["amount"])
            linear = (linear - 0.18) * amount + 0.18
        elif kind == "saturation":
            amount = float(effect["amount"])
            luma = linear[:, :, 0:1] * 0.2126 + linear[:, :, 1:2] * 0.7152 + linear[:, :, 2:3] * 0.0722
            linear = luma + (linear - luma) * amount
        elif kind == "gaussian_blur":
            # Visual-reference approximation; Rust implementation blurs premultiplied-alpha RGBA.
            encoded = Image.fromarray(np.clip(np.round(linear_to_srgb(linear) * 255), 0, 255).astype(np.uint8), "RGB")
            encoded = encoded.filter(ImageFilter.GaussianBlur(radius=float(effect["radius"])))
            linear = srgb_to_linear(np.asarray(encoded, dtype=np.float32) / 255.0)
        elif kind == "bloom":
            threshold = float(effect["threshold"])
            intensity = float(effect["intensity"])
            luma = linear[:, :, 0:1] * 0.2126 + linear[:, :, 1:2] * 0.7152 + linear[:, :, 2:3] * 0.0722
            contribution = np.where(luma > threshold, (luma - threshold) / np.maximum(luma, 1.0e-6), 0.0)
            highlights = np.clip(linear * contribution, 0.0, 1.0)
            encoded = Image.fromarray(np.clip(np.round(linear_to_srgb(highlights) * 255), 0, 255).astype(np.uint8), "RGB")
            glow = encoded.filter(ImageFilter.GaussianBlur(radius=float(effect["radius"])))
            glow_linear = srgb_to_linear(np.asarray(glow, dtype=np.float32) / 255.0)
            linear = linear + glow_linear * intensity
        else:
            raise ValueError(f"unsupported reference effect: {kind}")
        linear = np.clip(linear, 0.0, 65_504.0)

    encoded = np.clip(np.round(linear_to_srgb(linear) * 255), 0, 255).astype(np.uint8)
    return Image.fromarray(encoded, "RGB")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scene", type=Path, default=Path("examples/demo_vfx_harbor.json"))
    parser.add_argument("--output", type=Path, default=Path("demo"))
    parser.add_argument("--samples", type=int, default=16)
    args = parser.parse_args()

    scene_path = args.scene.resolve()
    scene = json.loads(scene_path.read_text())
    start = int(scene["render"]["frame_start"])
    end = int(scene["render"]["frame_end"])
    samples = max(2, args.samples)
    frames = sorted({round(start + (end - start) * i / (samples - 1)) for i in range(samples)})
    args.output.mkdir(parents=True, exist_ok=True)

    images = [apply_effects(render_frame(scene, frame, scene_path.parent), scene.get("post_process", [])) for frame in frames]
    stem = "vfx_harbor"
    images[0].save(args.output / f"{stem}_preview.gif", save_all=True, append_images=images[1:], duration=90, loop=0, optimize=True)
    images[len(images) // 2].save(args.output / f"{stem}_still.png")

    thumb_w, thumb_h = 480, 270
    board = Image.new("RGB", (thumb_w * 2, thumb_h * 2), (7, 18, 37))
    indices = [0, len(images) // 3, (2 * len(images)) // 3, len(images) - 1]
    for slot, index in enumerate(indices):
        board.paste(images[index].resize((thumb_w, thumb_h), Image.Resampling.LANCZOS),
                    ((slot % 2) * thumb_w, (slot // 2) * thumb_h))
    board.save(args.output / f"{stem}_storyboard.png")
    print(f"Wrote {len(images)} independent VFX reference frames to {args.output}")
    print("NOTE: Pillow reference only; not rendered by the Rust executable and not a GPU parity test.")


if __name__ == "__main__":
    main()
