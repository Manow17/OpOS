"""Writes the icons of the real GUI programs of the desktop's exit tests
(desktop/tests/apps): swatches.ico, order.ico and orbits.ico, each with a
32x32 and a 16x16 image of 32 bits per pixel (straight alpha, as Windows
Vista and later write them) and the AND mask older readers use. The
pictures are simple shapes made here:

* swatches: four rounded colour squares;
* order: a sheet of paper with lines and a tick;
* orbits: a sun with a planet on a ring.

    python tools/gen_app_icons.py
"""

import math
import os
import struct

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "desktop", "tests", "apps")


def coverage(size, inside, samples=4):
    """Per-pixel coverage (0..1) of the shape `inside(x, y)` (coordinates in
    units of the image's size, 0..1), from samples x samples points."""
    rows = []
    for y in range(size):
        row = []
        for x in range(size):
            hits = 0
            for sy in range(samples):
                for sx in range(samples):
                    px = (x + (sx + 0.5) / samples) / size
                    py = (y + (sy + 0.5) / samples) / size
                    if inside(px, py):
                        hits += 1
            row.append(hits / (samples * samples))
        rows.append(row)
    return rows


def over(dst, color, cov):
    """`color` (r, g, b, a 0..255) with coverage `cov` over `dst` (straight
    alpha), source over."""
    r, g, b, a = color
    sa = a / 255 * cov
    dr, dg, db, da = dst
    da /= 255
    oa = sa + da * (1 - sa)
    if oa <= 0:
        return (0, 0, 0, 0)
    mix = lambda s, d: (s * sa + d * da * (1 - sa)) / oa
    return (mix(r, dr), mix(g, dg), mix(b, db), oa * 255)


def round_box(x0, y0, x1, y1, rad):
    def inside(x, y):
        if not (x0 <= x <= x1 and y0 <= y <= y1):
            return False
        cx = min(max(x, x0 + rad), x1 - rad)
        cy = min(max(y, y0 + rad), y1 - rad)
        return (x - cx) ** 2 + (y - cy) ** 2 <= rad * rad
    return inside


def disc(cx, cy, rad):
    return lambda x, y: (x - cx) ** 2 + (y - cy) ** 2 <= rad * rad


def ring(cx, cy, r0, r1):
    return lambda x, y: r0 * r0 <= (x - cx) ** 2 + (y - cy) ** 2 <= r1 * r1


def line(x0, y0, x1, y1, half):
    def inside(x, y):
        dx, dy = x1 - x0, y1 - y0
        t = max(0, min(1, ((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy)))
        px, py = x0 + t * dx, y0 + t * dy
        return (x - px) ** 2 + (y - py) ** 2 <= half * half
    return inside


SHAPES = {
    "swatches": [
        (round_box(0.06, 0.06, 0.46, 0.46, 0.08), (0xE0, 0x4F, 0x5F, 255)),
        (round_box(0.54, 0.06, 0.94, 0.46, 0.08), (0xF2, 0xB1, 0x34, 255)),
        (round_box(0.06, 0.54, 0.46, 0.94, 0.08), (0x2E, 0xA0, 0x8F, 255)),
        (round_box(0.54, 0.54, 0.94, 0.94, 0.08), (0x3B, 0x6E, 0xD8, 255)),
    ],
    "order": [
        (round_box(0.16, 0.06, 0.84, 0.94, 0.06), (0xF4, 0xF1, 0xE8, 255)),
        (line(0.28, 0.26, 0.72, 0.26, 0.035), (0x60, 0x6A, 0x7A, 255)),
        (line(0.28, 0.42, 0.72, 0.42, 0.035), (0x60, 0x6A, 0x7A, 255)),
        (line(0.28, 0.58, 0.56, 0.58, 0.035), (0x60, 0x6A, 0x7A, 255)),
        (line(0.48, 0.80, 0.58, 0.88, 0.05), (0x2E, 0xA0, 0x4F, 255)),
        (line(0.58, 0.88, 0.80, 0.66, 0.05), (0x2E, 0xA0, 0x4F, 255)),
    ],
    "orbits": [
        (disc(0.5, 0.5, 0.48), (0x10, 0x18, 0x30, 255)),
        (ring(0.5, 0.5, 0.33, 0.37), (0x8E, 0x9C, 0xC0, 255)),
        (disc(0.5, 0.5, 0.17), (0xF7, 0xB7, 0x31, 255)),
        (disc(0.76, 0.26, 0.09), (0x4C, 0x9D, 0xF0, 255)),
    ],
}


def image(name, size):
    pixels = [[(0, 0, 0, 0)] * size for _ in range(size)]
    for inside, color in SHAPES[name]:
        cov = coverage(size, inside)
        for y in range(size):
            for x in range(size):
                if cov[y][x] > 0:
                    pixels[y][x] = over(pixels[y][x], color, cov[y][x])
    return pixels


def icon_entry(pixels):
    """BITMAPINFOHEADER (height doubled), BGRA rows bottom up, AND mask."""
    size = len(pixels)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    xor = bytearray()
    for y in reversed(range(size)):
        for x in range(size):
            r, g, b, a = pixels[y][x]
            xor += bytes((round(b), round(g), round(r), round(a)))
    stride = ((size + 31) // 32) * 4
    mask = bytearray()
    for y in reversed(range(size)):
        row = bytearray(stride)
        for x in range(size):
            if round(pixels[y][x][3]) < 128:
                row[x // 8] |= 0x80 >> (x % 8)
        mask += row
    return header + bytes(xor) + bytes(mask)


def write_icon(name):
    images = [icon_entry(image(name, s)) for s in (32, 16)]
    out = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    for size, data in zip((32, 16), images):
        out += struct.pack("<BBBBHHII", size, size, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    for data in images:
        out += data
    path = os.path.join(OUT, name + ".ico")
    with open(path, "wb") as f:
        f.write(out)
    print("wrote", path)


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    for n in SHAPES:
        write_icon(n)
