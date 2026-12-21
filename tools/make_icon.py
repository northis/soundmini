"""Generate soundmini.ico: a yellow house with a bass clef on a purple ambient.

Pure Pillow, no source images: the favicon's bass clef path is rasterised
with cairosvg-free primitives so the icon can be rebuilt on any machine.
Run: python tools/make_icon.py
"""
from __future__ import annotations

from pathlib import Path

from PIL import Image, ImageDraw

BG_TOP = (46, 16, 101)
BG_BOTTOM = (124, 58, 237)
YELLOW = (250, 204, 21)
SIZES = [16, 24, 32, 48, 64, 128, 256]


def gradient(size: int) -> Image.Image:
    img = Image.new("RGBA", (size, size))
    px = img.load()
    for y in range(size):
        t = y / max(1, size - 1)
        r = round(BG_TOP[0] + (BG_BOTTOM[0] - BG_TOP[0]) * t)
        g = round(BG_TOP[1] + (BG_BOTTOM[1] - BG_TOP[1]) * t)
        b = round(BG_TOP[2] + (BG_BOTTOM[2] - BG_TOP[2]) * t)
        for x in range(size):
            px[x, y] = (r, g, b, 255)
    return img


def round_mask(size: int, radius: int) -> Image.Image:
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, size - 1, size - 1], radius=radius, fill=255)
    return mask


def draw_clef(draw: ImageDraw.ImageDraw, cx: float, cy: float, scale: float) -> None:
    """A simplified bass clef: a hook shape with two dots, drawn from y-down coords."""
    w = max(1, round(scale))
    # main stroke of the clef (the "curl" shape): an arc opening to the right
    box = [cx - 3.6 * scale, cy - 3.6 * scale, cx + 3.0 * scale, cy + 3.6 * scale]
    draw.arc(box, start=120, end=400, fill=YELLOW, width=w)
    # the small tip curling inward
    tip = [cx - 1.5 * scale, cy - 0.6 * scale, cx + 2.4 * scale, cy + 3.0 * scale]
    draw.arc(tip, start=180, end=340, fill=YELLOW, width=w)
    # the two dots
    dot = max(1, round(1.0 * scale))
    for dy in (-2.4, 0.2):
        x0 = cx + 4.4 * scale
        y0 = cy + dy * scale
        draw.ellipse([x0 - dot, y0 - dot, x0 + dot, y0 + dot], fill=YELLOW)


def draw_house(img: Image.Image) -> None:
    size = img.width
    draw = ImageDraw.Draw(img)
    s = size / 256.0
    # roof: yellow triangle
    draw.polygon([(128 * s, 34 * s), (40 * s, 128 * s), (216 * s, 128 * s)], fill=YELLOW)
    # body: yellow rounded rectangle
    top, bottom = 118 * s, 218 * s
    draw.rounded_rectangle([56 * s, top, 200 * s, bottom], radius=10 * s, fill=YELLOW)
    # inner purple panel so the clef reads
    draw.rounded_rectangle([70 * s, 132 * s, 186 * s, 204 * s], radius=8 * s, fill=BG_BOTTOM)
    # door (purple) and clef inside
    draw.rectangle([116 * s, 168 * s, 140 * s, 204 * s], fill=BG_TOP)
    draw_clef(draw, 128 * s, 160 * s, 7.0 * s)


def build(size: int) -> Image.Image:
    base = gradient(size).convert("RGBA")
    mask = round_mask(size, round(size * 0.22))
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    img.paste(base, (0, 0), mask)
    draw_house(img)
    return img


def main() -> int:
    out = Path(__file__).resolve().parents[1] / "crates" / "cli" / "assets" / "soundmini.ico"
    out.parent.mkdir(parents=True, exist_ok=True)
    frames = [build(size) for size in SIZES]
    # Downsample from the 256 frame so every size stays sharp and tiny sizes keep the clef.
    big = frames[-1]
    frames = [big.resize((size, size), Image.Resampling.LANCZOS) for size in SIZES]
    big.save(out, format="ICO", sizes=[(s, s) for s in SIZES], append_images=frames[:-1])
    print(f"wrote {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
