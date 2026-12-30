#!/usr/bin/env python3
"""Draws Candela's icon: candela.ico (candela-app.exe, its window and tray icon,
Candela-Setup.exe and the Start-menu shortcut), web/icon.svg (the website's icon
and logo) and web/icons/ (the icons a phone puts on its home screen).

The design: a candle flame (the candela is the unit of luminous intensity, and
the word is Latin for candle) drawn three times, in red, green and blue light, on
a dark rounded square. The red copy leans left, the blue one right and the green
one stands tallest. Where they overlap, their light adds up as it does in an RGB
LED: red and green make yellow, green and blue cyan, red and blue magenta, all
three white. So the flame has a white core with the colour wheel around it, and a
soft glow.

The flame is four cubic Beziers. They are flattened into polygons and filled with
exact coverage along 16 sub-rows per pixel, which gives clean edges without an
image library; the glow is a Gaussian blur made of three box blurs. Small sizes
get a larger flame and less glow, so it stays readable in the tray.

Usage: python3 make-icon.py [candela.ico [icon.svg [preview.png]]]
Defaults: candela.ico next to this script and web/icon.svg in the repository; the
preview (256 px) is written only when named. `make-icon.py --phone` draws only
web/icons/. Uses only the Python standard library.
"""

import math
import os
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))

# The flame in a 100 x 100 box, its tip leaning right: cubic Beziers as (start,
# control, control, end).
FLAME = [
    ((58, 8), (55, 19), (70, 34), (70, 57)),
    ((70, 57), (70, 72), (61, 83), (50, 83)),
    ((50, 83), (39, 83), (30, 72), (30, 58)),
    ((30, 58), (30, 40), (50, 34), (58, 8)),
]
# The copies turn and scale about this point, just below the flame.
PIVOT = (50.0, 86.0)
# Each copy: colour, turn in degrees (clockwise), scale, shift. They are drawn as
# light: where they overlap, the colours add up (a screen blend).
COPIES = [
    ((0xFF, 0x1E, 0x46), -10.0, 0.94, (-3.0, 3.0)),  # red, leaning left
    ((0x1E, 0xFF, 0x5A), 0.0, 1.02, (0.0, -1.0)),  # green, the tallest
    ((0x20, 0x50, 0xFF), 10.0, 0.94, (3.0, 3.0)),  # blue, leaning right
]
# The background: a rounded square, a little lighter behind the flame.
CORNER = 22.0
TILE_CENTRE, TILE_RADIUS = (50.0, 58.0), 66.0
TILE_INNER, TILE_OUTER = (0x20, 0x21, 0x27), (0x0C, 0x0D, 0x10)
RIM_WIDTH = 1.5  # a faint light edge around the square
GLOW_SIGMA = 6.0

SIZES = [16, 20, 24, 28, 32, 36, 40, 48, 64, 96, 256]


# The icons of the phone's home screen: file, size, and for those the phone cuts to
# its own shape (no rounded corners of their own, no see-through part) the top and
# bottom of the flame: a maskable icon may lose all but the middle circle of 80 %.
PHONE = [
    ("app-192.png", 192, None),
    ("app-512.png", 512, None),
    ("app-maskable-512.png", 512, (17.0, 81.0)),
    ("apple-touch-icon.png", 180, (15.0, 85.0)),
]


def style(size):
    """(top and bottom of the flame in the 100 box, glow strength, rim strength)."""
    if size <= 24:
        return 5.0, 95.0, 0.35, 0.0
    if size <= 48:
        return 7.0, 93.0, 0.45, 0.07
    return 9.0, 91.0, 0.5, 0.07


# --- geometry -----------------------------------------------------------------


def apply(m, p):
    (a, b, c), (d, e, f) = m
    return (a * p[0] + b * p[1] + c, d * p[0] + e * p[1] + f)


def compose(m, n):
    """The transform m after n."""
    (a, b, c), (d, e, f) = m
    (g, h, i), (j, k, l) = n
    return (
        (a * g + b * j, a * h + b * k, a * i + b * l + c),
        (d * g + e * j, d * h + e * k, d * i + e * l + f),
    )


def copy_transform(turn, scale, shift):
    """Scale and turn about PIVOT, then shift."""
    px, py = PIVOT
    t = math.radians(turn)
    cos, sin = math.cos(t) * scale, math.sin(t) * scale
    return (
        (cos, -sin, px - cos * px + sin * py + shift[0]),
        (sin, cos, py - sin * px - cos * py + shift[1]),
    )


def flatten(curves, tolerance):
    """The Beziers as a polygon, within `tolerance` of the curves."""
    points = [curves[0][0]]

    def mid(p, q):
        return ((p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0)

    def split(p0, p1, p2, p3, depth):
        dx, dy = p3[0] - p0[0], p3[1] - p0[1]
        length2 = dx * dx + dy * dy
        if length2 > 1e-12:
            d1 = abs((p1[0] - p0[0]) * dy - (p1[1] - p0[1]) * dx)
            d2 = abs((p2[0] - p0[0]) * dy - (p2[1] - p0[1]) * dx)
            flat = max(d1, d2) ** 2 <= tolerance * tolerance * length2
        else:
            flat = max(math.dist(p0, p1), math.dist(p0, p2)) <= tolerance
        if flat or depth >= 16:
            points.append(p3)
            return
        p01, p12, p23 = mid(p0, p1), mid(p1, p2), mid(p2, p3)
        p012, p123 = mid(p01, p12), mid(p12, p23)
        m = mid(p012, p123)
        split(p0, p01, p012, m, depth + 1)
        split(m, p123, p23, p3, depth + 1)

    for curve in curves:
        split(*curve, 0)
    return points


def copies(top, bottom):
    """Each copy's colour and Beziers in the 100 box, the group scaled and moved so
    that it spans top..bottom and is centred across."""
    placed = [(colour, copy_transform(turn, scale, shift)) for colour, turn, scale, shift in COPIES]
    xs, ys = [], []
    for _, m in placed:
        for x, y in flatten([[apply(m, p) for p in c] for c in FLAME], 0.01):
            xs.append(x)
            ys.append(y)
    k = (bottom - top) / (max(ys) - min(ys))
    fit = ((k, 0.0, 50.0 - k * (min(xs) + max(xs)) / 2.0), (0.0, k, top - k * min(ys)))
    return [(colour, [[apply(compose(fit, m), p) for p in c] for c in FLAME]) for colour, m in placed]


# --- raster -------------------------------------------------------------------


def add_span(acc, a, b, weight):
    """Adds `weight` times the part of each pixel that a..b covers."""
    n = len(acc)
    a, b = max(a, 0.0), min(b, float(n))
    if b <= a:
        return
    i, j = int(a), int(b)
    if i == j:
        acc[i] += (b - a) * weight
        return
    acc[i] += (i + 1 - a) * weight
    for k in range(i + 1, j):
        acc[k] += weight
    if j < n:
        acc[j] += (b - j) * weight


def coverage(polygon, size, sub):
    """The part of each pixel inside the polygon (pixel coordinates, non-zero rule),
    as rows of floats: exact along each of `sub` sub-rows per pixel row."""
    edges = []
    for (x0, y0), (x1, y1) in zip(polygon, polygon[1:] + polygon[:1]):
        if y0 != y1:
            edges.append((min(y0, y1), max(y0, y1), x0, y0, (x1 - x0) / (y1 - y0), 1 if y1 > y0 else -1))
    edges.sort()
    rows = [[0.0] * size for _ in range(size)]
    weight = 1.0 / sub
    for r in range(size):
        acc = rows[r]
        live = [e for e in edges if e[0] < r + 1 and e[1] > r]
        if not live:
            continue
        for s in range(sub):
            y = r + (s + 0.5) * weight
            crossings = sorted(
                (x0 + (y - y0) * slope, d) for top, bottom, x0, y0, slope, d in live if top <= y < bottom
            )
            wind, start = 0, 0.0
            for x, d in crossings:
                if wind == 0:
                    start = x
                wind += d
                if wind == 0:
                    add_span(acc, start, x, weight)
    return rows


def rounded_square_distance(p, size, corner):
    """Signed distance to a size x size square with rounded corners (negative inside)."""
    half = size / 2.0
    qx = abs(p[0] - half) - (half - corner)
    qy = abs(p[1] - half) - (half - corner)
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - corner


def ramp(distance_px):
    """Coverage from a signed distance: a linear ramp across one pixel."""
    return max(0.0, min(1.0, 0.5 - distance_px))


def box_widths(sigma, n=3):
    """Widths of n box blurs that together approximate a Gaussian blur."""
    ideal = math.sqrt(12.0 * sigma * sigma / n + 1.0)
    lower = int(ideal)
    if lower % 2 == 0:
        lower -= 1
    m = round((12.0 * sigma * sigma - n * lower * lower - 4 * n * lower - 3 * n) / (-4.0 * lower - 4.0))
    return [lower if i < m else lower + 2 for i in range(n)]


def box_blur_rows(rows, radius):
    """Box blur along each row, black outside the image."""
    width = 2 * radius + 1
    out = []
    for row in rows:
        n = len(row)
        prefix = [0.0]
        for v in row:
            prefix.append(prefix[-1] + v)
        out.append([(prefix[min(n, x + radius + 1)] - prefix[max(0, x - radius)]) / width for x in range(n)])
    return out


def blur(rows, sigma):
    for width in box_widths(sigma):
        radius = (width - 1) // 2
        if radius > 0:
            rows = box_blur_rows(rows, radius)
            rows = [list(c) for c in zip(*box_blur_rows([list(c) for c in zip(*rows)], radius))]
    return rows


def render(size, full=None):
    """Returns rows of (r, g, b, a) tuples, top row first. `full`: the square to its
    corners, with the flame from top to bottom as given."""
    top, bottom, glow, rim = style(size)
    if full:
        (top, bottom), rim = full, 0.0
    unit = size / 100.0
    sub = 16 if size <= 64 else 6
    layers = []
    for colour, curves in copies(top, bottom):
        polygon = flatten([[(x * unit, y * unit) for x, y in c] for c in curves], 0.03)
        layers.append(([v / 255.0 for v in colour], coverage(polygon, size, sub)))

    # The flames' light, premultiplied (each copy adds its colour as a screen
    # blend), and how much of each pixel they cover.
    light = [[[0.0] * size for _ in range(size)] for _ in range(4)]
    for y in range(size):
        for x in range(size):
            keep = [1.0, 1.0, 1.0, 1.0]
            for colour, cov in layers:
                v = cov[y][x]
                if v > 0.0:
                    for ch in range(3):
                        keep[ch] *= 1.0 - v * colour[ch]
                    keep[3] *= 1.0 - v
            for ch in range(4):
                light[ch][y][x] = 1.0 - keep[ch]
    halo = [blur(channel, GLOW_SIGMA * unit) for channel in light]

    corner = CORNER * unit
    rows = []
    for y in range(size):
        row = []
        for x in range(size):
            p = (x + 0.5, y + 0.5)
            d = rounded_square_distance(p, size, corner)
            alpha = 1.0 if full else ramp(d)
            t = min(1.0, math.dist((p[0] / unit, p[1] / unit), TILE_CENTRE) / TILE_RADIUS)
            tile = [(TILE_INNER[ch] + (TILE_OUTER[ch] - TILE_INNER[ch]) * t) / 255.0 for ch in range(3)]
            if rim:
                edge = rim * (alpha - ramp(d + RIM_WIDTH * unit))
                tile = [c + (1.0 - c) * edge for c in tile]
            # The glow over the square, then the flames over both.
            g = glow * halo[3][y][x]
            under = [glow * halo[ch][y][x] + (1.0 - g) * tile[ch] for ch in range(3)]
            a = light[3][y][x]
            colour = [light[ch][y][x] + (1.0 - a) * under[ch] for ch in range(3)]
            row.append(tuple(round(max(0.0, min(1.0, c)) * 255) for c in colour) + (round(alpha * 255),))
        rows.append(row)
    return rows


# --- files --------------------------------------------------------------------


def png(rows):
    size = len(rows)
    raw = b"".join(b"\x00" + bytes(c for px in row for c in px) for row in rows)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)  # 8-bit RGBA
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def dib(rows):
    """A 32-bit icon image: BITMAPINFOHEADER, bottom-up BGRA pixels, empty AND mask."""
    size = len(rows)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = b"".join(bytes((b, g, r, a)) for row in reversed(rows) for (r, g, b, a) in row)
    mask_stride = ((size + 31) // 32) * 4
    return header + pixels + b"\x00" * (mask_stride * size)


def ico(images):
    """images: (size, bytes) pairs; sizes of 256 are stored as PNG."""
    out = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries = b""
    data = b""
    for size, blob in images:
        dim = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(blob), offset + len(data))
        data += blob
    return out + entries + data


def svg():
    """The icon as SVG, drawn like the 28-48 px icons. The copies are blended as
    light (screen) inside their own group, as render() does it."""
    top, bottom, glow, rim = style(32)

    def num(v):
        return f"{v:.2f}".rstrip("0").rstrip(".")

    def path(curves):
        out = f"M{num(curves[0][0][0])} {num(curves[0][0][1])}"
        for _, c1, c2, end in curves:
            out += "C" + " ".join(f"{num(x)} {num(y)}" for x, y in (c1, c2, end))
        return out + "Z"

    def hex_colour(c):
        return "#" + "".join(f"{v:02x}" for v in c)

    half = RIM_WIDTH / 2
    lines = [
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">',
        "<defs>",
        f'<radialGradient id="tile" cx="{num(TILE_CENTRE[0])}" cy="{num(TILE_CENTRE[1])}" r="{num(TILE_RADIUS)}" '
        f'gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="{hex_colour(TILE_INNER)}"/>'
        f'<stop offset="1" stop-color="{hex_colour(TILE_OUTER)}"/></radialGradient>',
        f'<filter id="glow" x="-50%" y="-50%" width="200%" height="200%">'
        f'<feGaussianBlur stdDeviation="{num(GLOW_SIGMA)}"/></filter>',
        "</defs>",
        f'<rect width="100" height="100" rx="{num(CORNER)}" fill="url(#tile)"/>',
        f'<rect x="{num(half)}" y="{num(half)}" width="{num(100 - RIM_WIDTH)}" height="{num(100 - RIM_WIDTH)}" '
        f'rx="{num(CORNER - half)}" fill="none" stroke="#fff" stroke-opacity="{num(rim)}" '
        f'stroke-width="{num(RIM_WIDTH)}"/>',
        f'<use href="#flame" filter="url(#glow)" opacity="{num(glow)}"/>',
        '<g id="flame" style="isolation:isolate">',
    ]
    for i, (colour, curves) in enumerate(copies(top, bottom)):
        blend = ' style="mix-blend-mode:screen"' if i else ""
        lines.append(f'<path fill="{hex_colour(colour)}"{blend} d="{path(curves)}"/>')
    lines += ["</g>", "</svg>"]
    return "\n".join(lines) + "\n"


def phone_icons(folder):
    os.makedirs(folder, exist_ok=True)
    for name, size, full in PHONE:
        with open(os.path.join(folder, name), "wb") as f:
            f.write(png(render(size, full)))
        print(f"wrote {os.path.join(folder, name)} ({size} px)")


def main():
    web = os.path.normpath(os.path.join(HERE, "..", "..", "..", "web"))
    if sys.argv[1:] == ["--phone"]:
        phone_icons(os.path.join(web, "icons"))
        return
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "candela.ico")
    svg_out = sys.argv[2] if len(sys.argv) > 2 else os.path.join(web, "icon.svg")
    preview = sys.argv[3] if len(sys.argv) > 3 else None
    images = []
    for size in SIZES:
        rows = render(size)
        images.append((size, png(rows) if size >= 256 else dib(rows)))
        if size == 256 and preview:
            with open(preview, "wb") as f:
                f.write(png(rows))
    with open(out, "wb") as f:
        f.write(ico(images))
    with open(svg_out, "w", encoding="utf-8", newline="\n") as f:
        f.write(svg())
    print(f"wrote {out} ({', '.join(str(s) for s in SIZES)} px) and {svg_out}")


if __name__ == "__main__":
    main()
