"""Generates the figures of the benchmark documents (deterministic).

    python3 bench/docs/make-figs.py

Each image exercises a different embedding path: JPEG (copied as is), RGB
and palette PNG (compressed data copied), PNG with alpha and 16-bit PNG
(decoded and re-encoded). The PDF figure (`plot.pdf`) is made separately
with lualatex from `plot.tex`.
"""

import math
import pathlib
import random

from PIL import Image, ImageDraw, ImageFilter

OUT = pathlib.Path(__file__).resolve().parent / "figs"
OUT.mkdir(exist_ok=True)


def photo(w, h, seed):
    """A photo-like image: smooth colour fields with fine noise."""
    rnd = random.Random(seed)
    small = Image.new("RGB", (16, 12))
    small.putdata([tuple(rnd.randrange(256) for _ in range(3)) for _ in range(16 * 12)])
    img = small.resize((w, h), Image.BICUBIC)
    noise = Image.effect_noise((w, h), 24).convert("RGB")
    return Image.blend(img, noise, 0.12).filter(ImageFilter.SMOOTH)


def chart(w, h, seed):
    """A flat-colour bar chart, as plotting tools produce."""
    rnd = random.Random(seed)
    img = Image.new("RGB", (w, h), "white")
    d = ImageDraw.Draw(img)
    n = 12
    for i in range(n):
        x0 = 80 + i * (w - 160) // n
        x1 = x0 + (w - 160) // n - 20
        y0 = h - 80 - rnd.randrange(h // 5, h - 200)
        d.rectangle([x0, y0, x1, h - 80], fill=(40 + 15 * i, 90, 200 - 12 * i))
    d.line([(60, h - 80), (w - 60, h - 80)], fill="black", width=4)
    d.line([(80, 60), (80, h - 60)], fill="black", width=4)
    return img


def diagram(w, h):
    """A palette image: boxes and arrows."""
    img = Image.new("P", (w, h), 0)
    img.putpalette([255, 255, 255, 0, 0, 0, 200, 60, 40, 40, 120, 200, 250, 200, 60] + [0] * 753)
    d = ImageDraw.Draw(img)
    for i in range(4):
        x = 60 + i * (w - 120) // 4
        d.rectangle([x, h // 3, x + (w - 120) // 5, 2 * h // 3], outline=1, fill=2 + i % 3, width=6)
        if i:
            d.line([(x - 50, h // 2), (x, h // 2)], fill=1, width=6)
    return img


def overlay(w, h):
    """An RGBA image with soft transparency."""
    img = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    for i in range(9):
        r = 80 + 30 * i
        cx = w // 2 + int(200 * math.cos(i))
        cy = h // 2 + int(150 * math.sin(i))
        d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(30 * i, 120, 255 - 25 * i, 70))
    return img


def gray16(w, h):
    """A 16-bit grayscale gradient (scientific camera output)."""
    img = Image.new("I;16", (w, h))
    img.putdata([(x * 65535 // w + y * 7) & 0xFFFF for y in range(h) for x in range(w)])
    return img


photo(2400, 1600, 1).save(OUT / "photo1.jpg", quality=88)
photo(1800, 1200, 2).save(OUT / "photo2.jpg", quality=85, progressive=True)
photo(1600, 1600, 3).convert("L").save(OUT / "photo3.jpg", quality=85)
photo(1200, 800, 4).save(OUT / "photo4.png", dpi=(150, 150))
chart(1800, 1200, 5).save(OUT / "chart.png", dpi=(300, 300))
diagram(1600, 600).save(OUT / "diagram.png")
overlay(1200, 900).save(OUT / "overlay.png")
gray16(800, 600).save(OUT / "gradient16.png")
