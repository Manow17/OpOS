"""Writes the pictures the desktop's File Manager and Image Viewer scenes
put on the test disk (desktop/tests/pictures/, copied to
\\ctests\\pictures): pictures made here from simple shapes, encoded by
Windows's own encoders through the WIC probe (desktop/image/tools):

* canyon.jpg: 960x640, a landscape (JPEG, 4:2:0, quality 0.9): larger than
  the Image Viewer's window, so it is shrunk to fit;
* mosaic.bmp: 240x160, coloured tiles (24-bit BMP): smaller than the
  window, so it shows at 100%;
* badge.png: 200x200, a round badge with a transparent outside and a
  half-transparent halo (32-bit BGRA PNG): drawn over a checkerboard;
* torn.png: the first half of a PNG: the viewer must say it cannot open
  it;
* notes.txt: a line of text (a file that is not an image).

    set OPOS_WICIMG=path\\to\\wicimg.exe
    python tools/gen_app_images.py
"""

import math
import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "desktop", "tests", "pictures")


def clamp(v):
    return max(0, min(255, int(round(v))))


def mix(a, b, t):
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(3))


def canyon(w, h):
    """B, G, R rows: sky, sun, three ridges, a river."""
    def ridge(x, base, waves):
        return base + sum(a * math.sin(f * x + p) for a, f, p in waves)

    far = [(22, 0.011, 0.4), (9, 0.031, 1.7), (4, 0.07, 0.2)]
    mid = [(30, 0.007, 2.1), (14, 0.023, 0.9), (5, 0.061, 2.6)]
    near = [(38, 0.005, 4.0), (18, 0.017, 1.3), (6, 0.049, 0.7)]
    sun = (0.73 * w, 0.27 * h)
    out = bytearray()
    for y in range(h):
        for x in range(w):
            # The sky, with the sun's glow.
            c = mix((196, 122, 66), (150, 196, 250), min(1.0, y / (0.56 * h)))
            d = math.hypot(x - sun[0], y - sun[1])
            glow = math.exp(-max(0.0, d - 34) / 70.0)
            c = mix(c, (205, 240, 255), glow * 0.8)
            if d < 34:
                c = mix((205, 240, 255), (225, 250, 255), 1 - d / 34)
            # The ridges, far to near: (B, G, R) colours.
            for base, waves, top, bottom, strata in (
                (0.52 * h, far, (150, 120, 170), (120, 96, 140), 0.0),
                (0.64 * h, mid, (72, 108, 200), (48, 80, 160), 0.10),
                (0.78 * h, near, (40, 70, 150), (24, 44, 100), 0.16),
            ):
                ry = ridge(x, base, waves)
                if y >= ry:
                    t = min(1.0, (y - ry) / (h - ry + 1))
                    c = mix(top, bottom, t)
                    if strata:
                        band = math.sin(y * 0.35 + 0.015 * x + math.sin(x * 0.01) * 2)
                        c = tuple(v * (1 + strata * band) for v in c)
            # The river, winding down the valley.
            if y > 0.8 * h:
                cx = 0.46 * w + 70 * math.sin(y / 23.0)
                half = 8 + (y - 0.8 * h) * 0.55
                if abs(x - cx) < half:
                    edge = min(1.0, (half - abs(x - cx)) / 4)
                    c = mix(c, (190, 140, 70), edge)
            out += bytes((clamp(c[0]), clamp(c[1]), clamp(c[2])))
    return out


def hsv(h, s, v):
    i = int(h * 6) % 6
    f = h * 6 - int(h * 6)
    p, q, t = v * (1 - s), v * (1 - s * f), v * (1 - s * (1 - f))
    return [(v, t, p), (q, v, p), (p, v, t), (p, q, v), (t, p, v), (v, p, q)][i]


def mosaic(w, h, tile=20):
    """B, G, R rows: tiles of colours with light grout between them."""
    out = bytearray()
    for y in range(h):
        for x in range(w):
            i, j = x // tile, y // tile
            if x % tile == 0 or y % tile == 0:
                r, g, b = 236, 232, 224
            else:
                hue = ((i * 5 + j * 3) % 16) / 16.0
                light = 0.62 + 0.3 * (((i + 2 * j) % 3) / 2.0)
                r, g, b = (v * 255 for v in hsv(hue, 0.55, light))
            out += bytes((clamp(b), clamp(g), clamp(r)))
    return out


def inside_star(x, y, cx, cy, outer, inner):
    """Whether (x, y) is inside a five-pointed star."""
    pts = []
    for k in range(10):
        a = -math.pi / 2 + k * math.pi / 5
        rad = outer if k % 2 == 0 else inner
        pts.append((cx + rad * math.cos(a), cy + rad * math.sin(a)))
    n = 0
    for k in range(10):
        (x0, y0), (x1, y1) = pts[k], pts[(k + 1) % 10]
        if (y0 > y) != (y1 > y) and x < x0 + (y - y0) * (x1 - x0) / (y1 - y0):
            n += 1
    return n % 2 == 1


def badge(size):
    """B, G, R, A rows (straight alpha): a disc with a ring and a star, a
    half-transparent halo, nothing outside; 4x4 samples per pixel."""
    c = size / 2.0
    out = bytearray()
    for y in range(size):
        for x in range(size):
            acc = [0.0, 0.0, 0.0, 0.0]
            for sy in range(4):
                for sx in range(4):
                    px, py = x + (sx + 0.5) / 4, y + (sy + 0.5) / 4
                    d = math.hypot(px - c, py - c)
                    if inside_star(px, py, c, c + 4, 50, 21):
                        col, a = (255, 255, 255), 1.0
                    elif d < 74:
                        col, a = mix((255, 150, 60), (190, 200, 40), (py - c + 74) / 148), 1.0
                    elif d < 82:
                        col, a = (255, 220, 170), 1.0
                    elif d < 96:
                        col, a = (255, 150, 60), 0.35
                    else:
                        continue
                    for i in range(3):
                        acc[i] += col[i] * a
                    acc[3] += a
            a = acc[3] / 16
            if a == 0:
                out += bytes(4)
            else:
                out += bytes((clamp(acc[0] / acc[3]), clamp(acc[1] / acc[3]), clamp(acc[2] / acc[3]), clamp(a * 255)))
    return out


def encode(wicimg, tmp, container, fmt, w, h, pixels, name, *options):
    raw = os.path.join(tmp, name + ".bin")
    with open(raw, "wb") as f:
        f.write(pixels)
    out = os.path.join(tmp, name)
    subprocess.run([wicimg, "encode", container, fmt, str(w), str(h), raw, out, *options], check=True)
    with open(out, "rb") as f:
        return f.read()


def main():
    wicimg = os.environ.get("OPOS_WICIMG")
    if not wicimg:
        sys.exit("set OPOS_WICIMG to the WIC probe (desktop/image/tools/README.md)")
    os.makedirs(OUT, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        files = {
            "canyon.jpg": encode(wicimg, tmp, "jpeg", "24bgr", 960, 640, canyon(960, 640), "canyon.jpg", "--quality", "0.9", "--subsampling", "420"),
            "mosaic.bmp": encode(wicimg, tmp, "bmp", "24bgr", 240, 160, mosaic(240, 160), "mosaic.bmp"),
            "badge.png": encode(wicimg, tmp, "png", "32bgra", 200, 200, badge(200), "badge.png"),
        }
        whole = encode(wicimg, tmp, "png", "24bgr", 240, 160, mosaic(240, 160, 16), "whole.png")
        files["torn.png"] = whole[: len(whole) // 2]
        files["notes.txt"] = b"Pictures for the File Manager and Image Viewer scenes.\r\n"
        for name, data in files.items():
            with open(os.path.join(OUT, name), "wb") as f:
                f.write(data)
            print(f"{name}: {len(data)} bytes")


if __name__ == "__main__":
    main()
