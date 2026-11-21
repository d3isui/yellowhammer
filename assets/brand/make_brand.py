#!/usr/bin/env python3
"""Builds the Yellowhammer icon, logos and mark (SVG, plus PNG/ICO renders).

    python3 assets/brand/make_brand.py

The mark is a yellowhammer (yellow-shafted Northern Flicker, Alabama's state
bird) in silhouette. It's a woodpecker, hence the Hammer. The wordmark is set
in Anton (SIL Open Font License) and converted to outlines, so the SVGs don't
need the font installed.
Needs: fontTools, rsvg-convert, ImageMagick (for the .ico).
"""

import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
FONT = "/usr/share/fonts/truetype/google-fonts/ofl/anton/Anton-Regular.ttf"

# palette
YELLOW = "#F4B63F"
YELLOW_DEEP = "#E3962A"
INK = "#2B2A2E"
CREAM = "#F6E7C8"
BUFF = "#E9CFA0"
GREY = "#8C8378"
GREY_DARK = "#6E665D"
RED = "#C8362C"
SLATE = "#3B4046"
TAN = "#C79A5B"
TAN_DARK = "#9E733D"


# The mark: a yellowhammer (yellow-shafted flicker, a woodpecker) in
# silhouette, clinging to an unseen trunk, propped on its stiff tail. One flat
# shape, with the wing as a thin cut line, so it reads at any size.
BIRD_TRANSFORM = "translate(262 258) rotate(8) scale(0.98) translate(-319 -296)"


def silhouette(fill, cut):
    """The bird in a 512 x 512 box; `cut` is the colour behind it (the wing line)."""
    return f"""<g transform="{BIRD_TRANSFORM}">
<path fill="{fill}" d="
  M 470 176
  L 362 150
  C 352 112, 318 88, 280 92
  C 256 94, 238 104, 226 116
  L 206 106
  L 214 134
  C 204 152, 202 170, 208 186
  C 172 222, 160 282, 168 340
  C 172 372, 186 398, 206 416
  L 226 500
  L 252 430
  C 296 424, 334 396, 350 352
  C 366 308, 366 258, 352 222
  C 348 212, 350 200, 360 192
  Z"/>
<!-- wing: a cut line in the background colour -->
<path d="M 222 232 C 236 290, 250 344, 296 396" fill="none" stroke="{cut}" stroke-width="9" stroke-linecap="round"/>
<!-- foot gripping the trunk -->
<path fill="{fill}" d="M 330 368 L 380 360 L 384 372 L 352 380 L 380 390 L 374 400 L 330 392 Z"/>
</g>"""


def icon_svg():
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">
  <rect width="512" height="512" rx="112" fill="{YELLOW}"/>
  {silhouette(INK, YELLOW)}
</svg>
"""


def mark_svg(fill):
    """The bird alone, on a transparent background (wing line cut out)."""
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">
  <defs><mask id="m"><rect width="512" height="512" fill="black"/>{silhouette("white", "black")}</mask></defs>
  <g mask="url(#m)"><rect width="512" height="512" fill="{fill}"/></g>
</svg>
"""


def text_path(text, size, x, y, spacing=0.0):
    """Outline `text` in Anton as one SVG path, baseline at y. Returns (d, width)."""
    from fontTools.pens.svgPathPen import SVGPathPen
    from fontTools.pens.transformPen import TransformPen
    from fontTools.ttLib import TTFont

    f = TTFont(FONT)
    gs = f.getGlyphSet()
    cmap = f.getBestCmap()
    upm = f["head"].unitsPerEm
    s = size / upm
    pen = SVGPathPen(gs)
    cx = 0.0
    for ch in text:
        g = cmap[ord(ch)]
        tp = TransformPen(pen, (s, 0, 0, -s, x + cx, y))
        gs[g].draw(tp)
        cx += gs[g].width * s + spacing
    return pen.getCommands(), cx - spacing


def logo_svg():
    """Horizontal logo: icon + wordmark + tagline."""
    word, ww = text_path("YELLOWHAMMER", 150, 0, 0, spacing=4)
    tag, tw = text_path("TF2 MAP MAKER", 46, 0, 0, spacing=10)
    pad, icon = 40, 260
    tx = pad + icon + 44
    w = int(tx + ww + pad)
    h = icon + pad * 2
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">
  <g transform="translate({pad},{pad}) scale({icon / 512})">{icon_inner()}</g>
  <path transform="translate({tx},{pad + 168})" d="{word}" fill="{INK}"/>
  <path transform="translate({tx + 4},{pad + 236})" d="{tag}" fill="{YELLOW_DEEP}"/>
</svg>
"""


def logo_dark_svg():
    word, ww = text_path("YELLOWHAMMER", 150, 0, 0, spacing=4)
    tag, tw = text_path("TF2 MAP MAKER", 46, 0, 0, spacing=10)
    pad, icon = 40, 260
    tx = pad + icon + 44
    w = int(tx + ww + pad)
    h = icon + pad * 2
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">
  <rect width="{w}" height="{h}" fill="#1E1F23"/>
  <g transform="translate({pad},{pad}) scale({icon / 512})">{icon_inner()}</g>
  <path transform="translate({tx},{pad + 168})" d="{word}" fill="{CREAM}"/>
  <path transform="translate({tx + 4},{pad + 236})" d="{tag}" fill="{YELLOW}"/>
</svg>
"""


def icon_inner():
    """Icon contents without the outer <svg> (for embedding)."""
    s = icon_svg()
    return s[s.index(">") + 1: s.rindex("</svg>")]


def main():
    out = HERE
    (out / "icon.svg").write_text(icon_svg())
    (out / "logo.svg").write_text(logo_svg())
    (out / "logo-dark.svg").write_text(logo_dark_svg())
    (out / "mark.svg").write_text(mark_svg(INK))
    (out / "mark-yellow.svg").write_text(mark_svg(YELLOW))
    png = out / "png"
    png.mkdir(exist_ok=True)
    sizes = [16, 24, 32, 48, 64, 128, 256, 512, 1024]
    for n in sizes:
        src = out / "icon.svg"
        subprocess.run(["rsvg-convert", "-w", str(n), "-h", str(n), str(src), "-o", str(png / f"icon-{n}.png")], check=True)
    subprocess.run(["rsvg-convert", "-h", "340", str(out / "logo.svg"), "-o", str(png / "logo.png")], check=True)
    subprocess.run(["rsvg-convert", "-h", "340", str(out / "logo-dark.svg"), "-o", str(png / "logo-dark.png")], check=True)
    for name in ("mark", "mark-yellow"):
        subprocess.run(["rsvg-convert", "-w", "512", str(out / f"{name}.svg"), "-o", str(png / f"{name}.png")], check=True)
    # Windows icon with the usual sizes
    subprocess.run(
        ["convert"] + [str(png / f"icon-{n}.png") for n in (16, 24, 32, 48, 64, 128, 256)] + [str(out / "yellowhammer.ico")],
        check=True,
    )
    print("wrote", ", ".join(p.name for p in sorted(out.iterdir()) if p.is_file()))


if __name__ == "__main__":
    main()
