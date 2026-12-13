#!/usr/bin/env python3
"""Turns the screen dumps in docs/screens/ into PNGs in docs/screenshots/.

Make the dumps first:

    cargo test screenshots -- --ignored
    python3 docs/render_screenshots.py      # needs Pillow: pip install pillow

Each dump is a grid of cells (symbol, ANSI colour name, bold, dim, reversed, underlined),
drawn here in a terminal window with the Catppuccin Mocha palette, like docs/demo.tape.
"""

import json
import shutil
import subprocess
import sys
from pathlib import Path

try:
    from PIL import Image, ImageDraw, ImageFont
except ImportError:
    sys.exit("This needs Pillow: pip install pillow")

ROOT = Path(__file__).resolve().parent
SCREENS = ROOT / "screens"
OUT = ROOT / "screenshots"

# Dumps whose PNG the README shows under another name.
NAMES = {
    "overview": "start_page",
    "project": "project_overview",
    "add-item": "create_new_item",
    "new-project": "create_new_project",
}

BG = (30, 30, 46)
FG = (205, 214, 244)
PALETTE = {
    "Reset": FG,
    "Black": (69, 71, 90),
    "Red": (243, 139, 168),
    "Green": (166, 227, 161),
    "Yellow": (249, 226, 175),
    "Blue": (137, 180, 250),
    "Magenta": (245, 194, 231),
    "Cyan": (148, 226, 213),
    "Gray": (186, 194, 222),
    "White": FG,
}
SIZE = 18
PAD = 24
TITLE_H = 34


def font_path(style):
    """A monospace font file from fontconfig, or a common fallback."""
    if shutil.which("fc-match"):
        out = subprocess.run(
            ["fc-match", "-f", "%{file}", f"monospace:{style}"],
            capture_output=True,
            text=True,
        ).stdout.strip()
        if out:
            return out
    for p in [
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/System/Library/Fonts/Menlo.ttc",
        "C:/Windows/Fonts/consola.ttf",
    ]:
        if Path(p).exists():
            return p
    sys.exit("No monospace font found; install DejaVu Sans Mono.")


def blend(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def render(dump, regular, bold):
    left, top, right, bottom = regular.getbbox("M")
    cw = regular.getlength("M")
    ch = round(SIZE * 1.45)
    w, h = dump["width"], dump["height"]
    img = Image.new("RGB", (round(cw * w) + PAD * 2, ch * h + PAD * 2 + TITLE_H), BG)
    d = ImageDraw.Draw(img)

    # Window bar: three dots and the title.
    d.rectangle([0, 0, img.width, TITLE_H], fill=(24, 24, 37))
    for i, c in enumerate([(243, 139, 168), (249, 226, 175), (166, 227, 161)]):
        x = 18 + i * 22
        d.ellipse([x, 11, x + 12, 23], fill=c)
    title = dump.get("title", "kit")
    d.text(((img.width - regular.getlength(title)) / 2, 8), title, font=regular, fill=(147, 153, 178))

    y0 = TITLE_H + PAD
    for y, row in enumerate(dump["rows"]):
        for x, cell in enumerate(row):
            fg = PALETTE.get(cell["fg"], FG)
            bg = BG
            if cell["d"]:
                fg = blend(fg, BG, 0.45)
            if cell["r"]:
                fg, bg = bg, fg
            px, py = PAD + x * cw, y0 + y * ch
            if bg != BG:
                d.rectangle([px, py, px + cw, py + ch], fill=bg)
            s = cell["s"]
            if s.strip():
                d.text((px, py + (ch - SIZE) / 2 - top / 2), s, font=bold if cell["b"] else regular, fill=fg)
            if cell.get("u"):
                d.line([px, py + ch - 3, px + cw, py + ch - 3], fill=fg)
    cur = dump.get("cursor")
    if cur:
        px, py = PAD + cur[0] * cw, y0 + cur[1] * ch
        d.rectangle([px, py + 2, px + 2, py + ch - 2], fill=FG)
    return img


def main():
    dumps = sorted(SCREENS.glob("*.json"))
    if not dumps:
        sys.exit("No dumps in docs/screens/: run cargo test screenshots -- --ignored first.")
    regular = ImageFont.truetype(font_path("regular"), SIZE)
    bold = ImageFont.truetype(font_path("bold"), SIZE)
    OUT.mkdir(exist_ok=True)
    for path in dumps:
        dump = json.loads(path.read_text())
        name = NAMES.get(path.stem, path.stem.replace("-", "_"))
        render(dump, regular, bold).save(OUT / f"{name}.png")
        print(f"docs/screenshots/{name}.png")


if __name__ == "__main__":
    main()
