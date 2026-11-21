#!/usr/bin/env python3
"""Procedural, seamlessly tiling textures in a warm, painted TF2-ish style.

    python3 scripts/gen_textures.py OUT_DIR [--pack CUSTOM_DIR]

With --pack, also writes ready-to-use Source materials to
CUSTOM_DIR/materials/yellowhammer_pack/<name>.vtf + .vmt (point it at
tf/custom/yellowhammer_assets and they show up in Yellowhammer's Materials tab).

Writes 512x512 PNGs (one per material) plus `contact_sheet.png`. Everything
is built from periodic pieces (FFT noise, modulo layouts), so every texture
tiles without seams. At Yellowhammer's texture scale (0.25) a 512 px texture
covers 128 x 128 units.
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

N = 512
rng = np.random.default_rng(20261120)


# ---------------------------------------------------------------- helpers

def noise(scale=8.0, beta=2.0, aniso=(1.0, 1.0), seed=None):
    """Periodic fractal noise in 0..1. `scale` = feature count across the
    tile; `aniso` stretches features (x, y) for grain/streaks."""
    r = np.random.default_rng(seed) if seed is not None else rng
    white = r.standard_normal((N, N))
    f = np.fft.fft2(white)
    fy = np.fft.fftfreq(N)[:, None] * N / aniso[1]
    fx = np.fft.fftfreq(N)[None, :] * N / aniso[0]
    k = np.sqrt(fx * fx + fy * fy)
    k[0, 0] = 1.0
    amp = 1.0 / (1.0 + (k / scale) ** beta)
    amp[0, 0] = 0
    out = np.real(np.fft.ifft2(f * amp))
    out -= out.min()
    return out / out.max()


def lerp(a, b, t):
    t = np.asarray(t)[..., None] if np.ndim(t) else t
    return a * (1 - t) + b * t


def color(hexstr):
    h = hexstr.lstrip("#")
    return np.array([int(h[i:i + 2], 16) for i in (0, 2, 4)], dtype=np.float64) / 255.0


def smoothstep(e0, e1, x):
    t = np.clip((x - e0) / (e1 - e0), 0, 1)
    return t * t * (3 - 2 * t)


def finish(img, painterly=True):
    """Gentle posterize + soft contrast for the hand-painted look."""
    img = np.clip(img, 0, 1)
    if painterly:
        levels = 28.0
        img = np.round(img * levels) / levels * 0.35 + img * 0.65
    return np.clip(img, 0, 1)


def save(img, path):
    Image.fromarray((np.clip(img, 0, 1) * 255).astype(np.uint8), "RGB").save(path)


yy, xx = np.mgrid[0:N, 0:N].astype(np.float64)


def wrap_dist(a, b, period=N):
    d = np.abs(a - b) % period
    return np.minimum(d, period - d)


# ---------------------------------------------------------------- boards

def boards(vertical, count, base_colors, paint=None, wear=0.35, joints=True, gap=3.0, nails=True):
    """Wooden boards. `paint` (colour) paints over bare wood, worn away in
    patches. Returns RGB image."""
    along, across = (yy, xx) if vertical else (xx, yy)
    w = N / count
    idx = np.floor(across / w).astype(int) % count
    pos = across - idx * w  # 0..w within board
    # board-to-board variation
    tint = np.array([rng.uniform(-0.06, 0.06) for _ in range(count)])
    shift = np.array([rng.uniform(0, N) for _ in range(count)])
    grain_n = noise(scale=40, beta=1.6, aniso=(1, 14) if vertical else (14, 1))
    knots = noise(scale=6, beta=3.0)
    grain = (np.sin((across * 0.9 + grain_n * 60 + knots * 25)) * 0.5 + 0.5)
    fine = noise(scale=120, beta=1.2, aniso=(1, 30) if vertical else (30, 1))
    wood = lerp(base_colors[0], base_colors[1], grain * 0.6 + fine * 0.4)
    wood = wood * (1 + tint[idx])[..., None]

    img = wood
    if paint is not None:
        patches = noise(scale=10, beta=2.2)
        chip = noise(scale=60, beta=1.5)
        worn = smoothstep(1 - wear, 1 - wear + 0.08, patches * 0.7 + chip * 0.3)
        brush = noise(scale=25, beta=1.4, aniso=(1, 8) if vertical else (8, 1))
        painted = paint * (0.88 + 0.18 * brush)[..., None]
        painted = painted * (0.95 + 0.08 * grain)[..., None]  # grain shows through
        img = lerp(painted, wood, worn)

    # seams: dark gap with a light bevel on one side
    edge = np.minimum(pos, w - pos)
    seam = 1 - smoothstep(0, gap, edge) * 1.0
    bevel = smoothstep(gap, gap + 4, pos) * (1 - smoothstep(gap + 4, gap + 9, pos))
    img = img * (1 - 0.7 * seam)[..., None] + 0.05 * bevel[..., None]
    shade = 1 - 0.12 * smoothstep(w * 0.5, w, pos)  # slight cupping
    img = img * shade[..., None]

    if joints:
        # board ends at a random place per board (wrapping)
        joint_at = (shift[idx])
        d = wrap_dist(along, joint_at)
        img = img * (1 - 0.6 * (1 - smoothstep(0, 2.5, d)))[..., None]
        if nails:
            for b in range(count):
                c = (b + 0.5) * w
                for side in (-1, 1):
                    for jy in (shift[b] + 10, shift[b] - 10):
                        ax, ay = c + side * w * 0.28, jy % N
                        (px, py) = (ax, ay) if vertical else (ay, ax)
                        dd = np.sqrt(wrap_dist(xx, px) ** 2 + wrap_dist(yy, py) ** 2)
                        img = img * (1 - 0.55 * (1 - smoothstep(1.5, 3.2, dd)))[..., None]
    return img


# ---------------------------------------------------------------- blocks

def blocks(rows, cols, stagger, colors, mortar_col, mortar=4.0, jitter=0.18, rough=0.6, rounded=6.0, irregular=0.0):
    """Bricks / stone blocks in staggered rows. Returns (rgb, height)."""
    rh = N / rows
    row = np.floor(yy / rh).astype(int) % rows
    off = (row % 2) * stagger * (N / cols)
    # irregular: per-row random widths via random per-row offsets
    row_off = np.array([rng.uniform(0, N / cols) for _ in range(rows)]) * irregular
    xs = (xx + off + row_off[row]) % N
    cw = N / cols
    col = np.floor(xs / cw).astype(int) % cols
    lx = xs - col * cw
    ly = yy - row * rh
    # wobbly edges
    wob = (noise(scale=14, beta=2.0) - 0.5) * rough * 10
    ex = np.minimum(lx, cw - lx) + wob
    ey = np.minimum(ly, rh - ly) + wob * 0.7
    e = np.minimum(ex, ey)
    stone = smoothstep(mortar * 0.5, mortar * 0.5 + rounded, e)

    ids = row * 131 + col * 17
    tints = rng.uniform(-1, 1, size=rows * 131 + cols * 17 + 1)
    pick = (tints[ids] * 0.5 + 0.5)
    base = lerp(colors[0], colors[1], pick)
    base = base * (1 + jitter * (tints[(ids * 7) % len(tints)])[..., None] * 0.5)
    surf = noise(scale=30, beta=1.7)
    speck = noise(scale=150, beta=1.0)
    base = base * (0.82 + 0.25 * surf + 0.08 * speck)[..., None]
    # light from top-left: highlight top/left edges, shadow bottom/right
    gy = np.gradient(stone, axis=0)
    gx = np.gradient(stone, axis=1)
    light = np.clip(0.5 + (gx + gy) * 2.5, 0, 1)
    base = base * (0.85 + 0.3 * light)[..., None]
    m = mortar_col * (0.85 + 0.25 * noise(scale=80, beta=1.3))[..., None]
    img = lerp(m * 0.85, base, stone)
    return img, stone


# ---------------------------------------------------------------- textures

def wall_siding(paint):
    img = boards(True, 4, (color("#7a5636"), color("#a07548")), paint=paint, wear=0.3)
    # dirt rising from the bottom isn't tileable vertically, so add soft grime streaks instead
    streaks = noise(scale=30, beta=1.5, aniso=(1, 20))
    return finish(img * (0.9 + 0.12 * streaks)[..., None])


def wall_stone():
    img, h = blocks(5, 3, 0.5, (color("#8d8371"), color("#b3a58b")), color("#5d5446"), mortar=6, rough=1.4, rounded=9, irregular=1.0)
    moss = smoothstep(0.62, 0.8, noise(scale=8, beta=2.2)) * (1 - h) * 0.6
    img = lerp(img, color("#5f6b3a"), moss)
    return finish(img)


def wall_brick():
    img, h = blocks(16, 4, 0.5, (color("#8c4a32"), color("#b0603f")), color("#c9b9a0"), mortar=5, rough=0.5, rounded=4)
    soot = noise(scale=5, beta=2.5)
    img = img * (0.88 + 0.16 * soot)[..., None]
    return finish(img)


def wall_concrete():
    base = lerp(color("#8f8a80"), color("#aba597"), noise(scale=6, beta=2.2))
    base = base * (0.9 + 0.12 * noise(scale=90, beta=1.2))[..., None]
    # stains running down (vertically stretched, tileable)
    stains = smoothstep(0.55, 0.9, noise(scale=10, beta=1.8, aniso=(1, 9)))
    base = lerp(base, color("#6b6658"), stains * 0.45)
    # panel joints every 256 px + form-tie holes
    panel = 256
    ex = np.minimum(xx % panel, panel - xx % panel)
    ey = np.minimum(yy % panel, panel - yy % panel)
    joint = 1 - smoothstep(1, 3.5, np.minimum(ex, ey))
    base = base * (1 - 0.45 * joint)[..., None]
    for cx in (64, 192):
        for cy in (64, 192):
            for ox in (0, 256):
                for oy in (0, 256):
                    d = np.sqrt(wrap_dist(xx, cx + ox) ** 2 + wrap_dist(yy, cy + oy) ** 2)
                    base = base * (1 - 0.5 * (1 - smoothstep(3, 6, d)))[..., None]
    return finish(base)


def wall_corrugated():
    period = 32.0
    wave = np.sin(xx / period * 2 * np.pi)
    paint = color("#6f7d6a")
    base = paint * (0.78 + 0.22 * (wave * 0.5 + 0.5))[..., None]
    spec = smoothstep(0.85, 1.0, wave) * 0.12
    base = base + spec[..., None]
    rust = smoothstep(0.6, 0.85, noise(scale=14, beta=1.8, aniso=(1, 6)) * 0.7 + noise(scale=60, beta=1.3) * 0.3)
    base = lerp(base, color("#8a4b25") * (0.8 + 0.3 * noise(scale=80))[..., None], rust * 0.8)
    # sheet overlap seam + rivets every 256 px vertically
    seam_d = wrap_dist(yy, 0)
    base = base * (1 - 0.4 * (1 - smoothstep(1, 4, seam_d)))[..., None]
    for cx in np.arange(16, N, 64):
        d = np.sqrt(wrap_dist(xx, cx) ** 2 + wrap_dist(yy, 8) ** 2)
        base = base * (1 - 0.4 * (1 - smoothstep(2, 4, d)))[..., None] + 0.1 * (1 - smoothstep(0, 2, d))[..., None]
    return finish(base)


def floor_wood():
    img = boards(False, 8, (color("#6e4a2b"), color("#94673e")), paint=None)
    scuff = noise(scale=7, beta=2.2)
    return finish(img * (0.88 + 0.18 * scuff)[..., None])


def scatter(count, rmin, rmax, seed):
    """Random round blobs (wrapping): returns (mask 0..1, shade -1..1 from top-left light)."""
    r = np.random.default_rng(seed)
    mask = np.zeros((N, N))
    shade = np.zeros((N, N))
    for _ in range(count):
        cx, cy, rad = r.uniform(0, N), r.uniform(0, N), r.uniform(rmin, rmax)
        sx, sy = r.uniform(0.7, 1.3), r.uniform(0.7, 1.3)
        dx = (xx - cx + N / 2) % N - N / 2
        dy = (yy - cy + N / 2) % N - N / 2
        d = np.sqrt((dx / sx) ** 2 + (dy / sy) ** 2) / rad
        blob = 1 - smoothstep(0.75, 1.0, d)
        mask = np.maximum(mask, blob)
        shade = np.where(blob > 0.01, np.clip(-(dx + dy) / (rad * 1.6), -1, 1) * blob, shade)
    return mask, shade


def floor_dirt():
    base = lerp(color("#7a6245"), color("#a48862"), noise(scale=6, beta=2.0))
    grit = noise(scale=200, beta=0.6)
    base = base * (0.8 + 0.3 * noise(scale=40, beta=1.5) + 0.12 * grit)[..., None]
    tracks = smoothstep(0.55, 0.85, noise(scale=4, beta=2.5))
    base = lerp(base, color("#5e4a36"), tracks * 0.35)
    # dry cracks
    c = noise(scale=9, beta=2.0)
    crack = (1 - smoothstep(0.0, 0.01, np.abs(c - 0.5))) * smoothstep(0.5, 0.7, noise(scale=5, beta=2.0))
    base = base * (1 - 0.35 * crack)[..., None]
    # pebbles with a soft shadow
    m, sh = scatter(90, 3, 8, 7)
    pc = lerp(color("#7d7262"), color("#a39882"), noise(scale=150, beta=0.6)) * (1 + 0.3 * sh)[..., None]
    base = lerp(base, pc, m * 0.9)
    return finish(base)


def floor_grass():
    base = lerp(color("#4a6526"), color("#6f8c33"), noise(scale=6, beta=2.0))
    # blade strokes: many short, mostly upright dabs of lighter and darker green
    r = np.random.default_rng(11)
    img = Image.fromarray((np.clip(base, 0, 1) * 255).astype(np.uint8))
    big = Image.new("RGB", (N * 3, N * 3))
    for a in range(3):
        for b in range(3):
            big.paste(img, (a * N, b * N))
    d = ImageDraw.Draw(big)
    shades = ["#3d5520", "#56722b", "#6e8d35", "#86a43f", "#9cb553", "#4f6a26"]
    for _ in range(6000):
        x, y = r.uniform(N, 2 * N), r.uniform(N, 2 * N)
        ln = r.uniform(8, 20)
        ang = r.normal(-np.pi / 2, 0.45)
        col = shades[r.integers(len(shades))]
        x2, y2 = x + np.cos(ang) * ln, y + np.sin(ang) * ln
        for ox in (-N, 0, N):
            for oy in (-N, 0, N):
                d.line([(x + ox, y + oy), (x2 + ox, y2 + oy)], fill=col, width=3)
    arr = np.asarray(big.crop((N, N, 2 * N, 2 * N))).astype(np.float64) / 255.0
    dirt = smoothstep(0.72, 0.86, noise(scale=8, beta=2.0))
    arr = lerp(arr, color("#76603f") * (0.85 + 0.3 * noise(scale=90))[..., None], dirt * 0.6)
    arr = arr * (0.85 + 0.25 * noise(scale=5, beta=2.2))[..., None]
    return finish(arr)


def floor_flagstone():
    img, h = blocks(4, 4, 0.5, (color("#857c6e"), color("#a59a86")), color("#4f4a40"), mortar=7, rough=2.2, rounded=8, irregular=1.0)
    wear = noise(scale=5, beta=2.4)
    return finish(img * (0.9 + 0.15 * wear)[..., None])


def floor_diamond_plate():
    base = color("#7b7f80") * (0.85 + 0.2 * noise(scale=8, beta=2.0))[..., None]
    cell = 64.0
    u = (xx + yy) / cell
    v = (xx - yy) / cell
    # alternating raised dashes along the two diagonals
    fu, fv = u - np.floor(u), v - np.floor(v)
    par = (np.floor(u) + np.floor(v)) % 2
    a = np.where(par == 0, (np.abs(fu - 0.5) * 2) * 3.2 + (np.abs(fv - 0.5) * 2) ** 2 * 1.1, (np.abs(fv - 0.5) * 2) * 3.2 + (np.abs(fu - 0.5) * 2) ** 2 * 1.1)
    bump = 1 - smoothstep(0.55, 0.8, a)
    light = np.gradient(bump, axis=0) + np.gradient(bump, axis=1)
    base = base * (0.9 + 0.2 * bump)[..., None] + (light * 1.4)[..., None]
    grime = smoothstep(0.5, 0.9, noise(scale=6, beta=2.2))
    base = lerp(base, color("#4c4a44"), grime * 0.4)
    scratches = smoothstep(0.8, 0.95, noise(scale=200, beta=0.7, aniso=(25, 1)))
    base = base + 0.08 * scratches[..., None]
    return finish(base)


def ceiling_beams():
    img = boards(False, 4, (color("#4a3220"), color("#664429")), paint=None, nails=False)
    # cross beams every 256 px
    d = np.minimum(xx % 256, 256 - xx % 256)
    beam = 1 - smoothstep(18, 22, d)
    beam_grain = noise(scale=40, beta=1.6, aniso=(1, 14))
    beam_wood = lerp(color("#35220f"), color("#563a20"), np.sin(xx * 0.7 + beam_grain * 50) * 0.25 + 0.5 + 0.25 * noise(scale=120, aniso=(1, 30)))
    img = lerp(img * 0.85, beam_wood * 1.05, beam)
    edge = (1 - smoothstep(0, 3, np.abs(d - 20)))
    img = img * (1 - 0.5 * edge)[..., None]
    return finish(img)


def ceiling_metal():
    base = lerp(color("#6d7272"), color("#868b88"), noise(scale=5, beta=2.2))
    base = base * (0.9 + 0.12 * noise(scale=100, beta=1.2))[..., None]
    panel = 128
    ex = np.minimum(xx % panel, panel - xx % panel)
    ey = np.minimum(yy % panel, panel - yy % panel)
    e = np.minimum(ex, ey)
    base = base * (1 - 0.45 * (1 - smoothstep(1, 3, e)))[..., None]
    base = base + 0.06 * (smoothstep(3, 5, e) * (1 - smoothstep(5, 8, e)))[..., None]
    for cx in np.arange(10, N, 32):
        for cy in (10.0, 118.0):
            for k in range(4):
                for (px, py) in ((cx, cy + k * panel), (cy + k * panel, cx)):
                    d = np.sqrt(wrap_dist(xx, px) ** 2 + wrap_dist(yy, py) ** 2)
                    base = base * (1 - 0.35 * (1 - smoothstep(2.5, 4, d)))[..., None] + 0.12 * (1 - smoothstep(0, 2.2, d))[..., None]
    stains = smoothstep(0.65, 0.9, noise(scale=7, beta=2.0))
    base = lerp(base, color("#6b5a42"), stains * 0.35)
    return finish(base)


def ceiling_plaster():
    base = lerp(color("#c8bea6"), color("#ddd4bd"), noise(scale=5, beta=2.2))
    base = base * (0.94 + 0.08 * noise(scale=120, beta=1.0))[..., None]
    stain_n = noise(scale=2.5, beta=3.0)
    stain = smoothstep(0.72, 0.95, stain_n)
    ring = smoothstep(0.715, 0.725, stain_n) * (1 - smoothstep(0.725, 0.745, stain_n))
    base = lerp(base, color("#b5a47f"), stain * 0.3)
    base = base * (1 - 0.08 * ring)[..., None]
    # hairline cracks along ridges of a noise field
    c = noise(scale=10, beta=2.0)
    crack = 1 - smoothstep(0.0, 0.012, np.abs(c - 0.5))
    crack *= smoothstep(0.55, 0.75, noise(scale=6, beta=2.0))
    base = base * (1 - 0.35 * crack)[..., None]
    return finish(base)


# name -> (generator, surfaceprop)
TEXTURES = {
    "wall_red_siding": (lambda: wall_siding(color("#a3392c")), "wood"),
    "wall_blu_siding": (lambda: wall_siding(color("#4f6f8f")), "wood"),
    "wall_stone": (wall_stone, "rock"),
    "wall_brick": (wall_brick, "brick"),
    "wall_concrete": (wall_concrete, "concrete"),
    "wall_corrugated_metal": (wall_corrugated, "metal"),
    "floor_wood_planks": (floor_wood, "wood"),
    "floor_dirt": (floor_dirt, "dirt"),
    "floor_grass": (floor_grass, "grass"),
    "floor_flagstone": (floor_flagstone, "rock"),
    "floor_diamond_plate": (floor_diamond_plate, "metal"),
    "ceiling_wood_beams": (ceiling_beams, "wood"),
    "ceiling_metal_panels": (ceiling_metal, "metal"),
    "ceiling_plaster": (ceiling_plaster, "plaster"),
}


# ---------------------------------------------------------------- Source output

def _downsample(a):
    h, w = a.shape[:2]
    if h == 1 and w == 1:
        return a
    a = a.astype(np.uint32)
    if h > 1 and w > 1:
        s = a[0::2, 0::2] + a[1::2, 0::2] + a[0::2, 1::2] + a[1::2, 1::2]
        return (s // 4).astype(np.uint8)
    if h > 1:
        return ((a[0::2] + a[1::2]) // 2).astype(np.uint8)
    return ((a[:, 0::2] + a[:, 1::2]) // 2).astype(np.uint8)


def encode_vtf(rgb):
    """VTF 7.2, BGRA8888, full mip chain (same layout as Yellowhammer's own encoder)."""
    import struct
    rgba = np.dstack([(np.clip(rgb, 0, 1) * 255).astype(np.uint8), np.full(rgb.shape[:2], 255, np.uint8)])
    h, w = rgba.shape[:2]
    mips = [rgba]
    while mips[-1].shape[0] > 1 or mips[-1].shape[1] > 1:
        mips.append(_downsample(mips[-1]))
    refl = [(mips[-1][0, 0, c] / 255.0) ** 2.2 for c in range(3)]
    head = b"VTF\0" + struct.pack("<III", 7, 2, 80) + struct.pack("<HHIHH", w, h, 0, 1, 0) + b"\0" * 4
    head += struct.pack("<fff", *refl) + b"\0" * 4 + struct.pack("<f", 1.0) + struct.pack("<I", 12)
    head += struct.pack("<B", len(mips)) + struct.pack("<I", 0xFFFFFFFF) + bytes([0, 0]) + struct.pack("<H", 1)
    head = head.ljust(80, b"\0")
    body = b"".join(m[:, :, [2, 1, 0, 3]].tobytes() for m in reversed(mips))
    return head + body


def vmt(texture, surfaceprop):
    return f'"LightmappedGeneric"\n{{\n\t"$basetexture" "{texture}"\n\t"$surfaceprop" "{surfaceprop}"\n}}\n'


def main():
    args = [a for a in sys.argv[1:]]
    pack = None
    if "--pack" in args:
        i = args.index("--pack")
        pack = Path(args[i + 1]) / "materials" / "yellowhammer_pack"
        del args[i:i + 2]
        pack.mkdir(parents=True, exist_ok=True)
    out = Path(args[0] if args else "textures")
    out.mkdir(parents=True, exist_ok=True)
    tiles = []
    for name, (gen, prop) in TEXTURES.items():
        img = gen()
        save(img, out / f"{name}.png")
        if pack is not None:
            (pack / f"{name}.vtf").write_bytes(encode_vtf(img))
            (pack / f"{name}.vmt").write_text(vmt(f"yellowhammer_pack/{name}", prop))
        tiles.append((name, img))
        print(f"{name} ({prop})")
    # contact sheet: each texture tiled 2x2 at half size so seams would show
    cols = 4
    cell = 384
    rows = (len(tiles) + cols - 1) // cols
    sheet = Image.new("RGB", (cols * cell, rows * (cell + 22)), (30, 30, 30))
    draw = ImageDraw.Draw(sheet)
    for i, (name, img) in enumerate(tiles):
        t = Image.fromarray((np.clip(img, 0, 1) * 255).astype(np.uint8))
        t2 = Image.new("RGB", (N * 2, N * 2))
        for a in range(2):
            for b in range(2):
                t2.paste(t, (a * N, b * N))
        t2 = t2.resize((cell - 8, cell - 8), Image.LANCZOS)
        x, y = (i % cols) * cell, (i // cols) * (cell + 22)
        sheet.paste(t2, (x + 4, y + 4))
        draw.text((x + 6, y + cell - 2), name, fill=(230, 230, 230))
    sheet.save(out / "contact_sheet.png")


if __name__ == "__main__":
    main()
