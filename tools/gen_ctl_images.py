"""Writes the small images the control tests take as resources:
win/tests/c/ctlstatic.ico (a 32x32 and a 16x16 image, 4 bits per pixel,
with an AND mask) and win/tests/c/ctlstatic.bmp (24x12, 24 bits per
pixel), and win/tests/c/ctlused.ico (16x16, 24 bits per pixel) and
ctlused.bmp (8x6, 24 bits per pixel), whose headers have biClrUsed set
and a colour table of that many entries before the bits (which a reader
must skip although the image has no palette). The pictures are simple patterns made here, so that drawing them
can be checked pixel by pixel.

    python tools/gen_ctl_images.py
"""

import os
import struct

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "win", "tests", "c")

# The 16 colours of the 4-bit images (B, G, R, 0).
PALETTE = [
    (0, 0, 0), (0, 0, 128), (0, 128, 0), (0, 128, 128), (128, 0, 0), (128, 0, 128), (128, 128, 0), (192, 192, 192),
    (128, 128, 128), (0, 0, 255), (0, 255, 0), (0, 255, 255), (255, 0, 0), (255, 0, 255), (255, 255, 0), (255, 255, 255),
]


def icon_image(size):
    """BITMAPINFOHEADER, palette, XOR bits (4 bpp) and AND mask of one
    image: a ring of colours around a transparent middle, and a diagonal."""
    pixels = []
    mask = []
    for y in range(size):
        row = []
        mrow = []
        for x in range(size):
            edge = min(x, y, size - 1 - x, size - 1 - y)
            if x == y:
                row.append(9)
                mrow.append(0)
            elif edge < size // 8:
                row.append(1 + (x + y) % 15)
                mrow.append(0)
            elif edge < size // 4:
                row.append(15)
                mrow.append(0)
            else:
                # Transparent: colour 0, mask 1.
                row.append(0)
                mrow.append(1)
        pixels.append(row)
        mask.append(mrow)
    header = struct.pack("<IiiHHIIiiII", 40, size, 2 * size, 1, 4, 0, 0, 0, 0, 16, 0)
    pal = b"".join(struct.pack("<BBBB", b, g, r, 0) for (b, g, r) in PALETTE)
    xor = bytearray()
    stride = ((size * 4 + 31) // 32) * 4
    for y in range(size - 1, -1, -1):
        row = bytearray(stride)
        for x in range(size):
            v = pixels[y][x]
            if x % 2 == 0:
                row[x // 2] |= v << 4
            else:
                row[x // 2] |= v
        xor += row
    and_bits = bytearray()
    mstride = ((size + 31) // 32) * 4
    for y in range(size - 1, -1, -1):
        row = bytearray(mstride)
        for x in range(size):
            if mask[y][x]:
                row[x // 8] |= 0x80 >> (x % 8)
        and_bits += row
    return header + pal + bytes(xor) + bytes(and_bits)


def write_icon(path):
    images = [icon_image(32), icon_image(16)]
    out = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    for size, data in zip([32, 16], images):
        out += struct.pack("<BBBBHHII", size, size, 16, 0, 1, 4, len(data), offset)
        offset += len(data)
    out += b"".join(images)
    with open(path, "wb") as f:
        f.write(out)


def write_bitmap(path):
    w, h = 24, 12
    stride = (w * 3 + 3) & ~3
    bits = bytearray()
    for y in range(h - 1, -1, -1):
        row = bytearray(stride)
        for x in range(w):
            r = (x * 10) & 0xFF
            g = (y * 20) & 0xFF
            b = 200 if (x // 4 + y // 4) % 2 else 40
            row[3 * x:3 * x + 3] = bytes([b, g, r])
        bits += row
    info = struct.pack("<IiiHHIIiiII", 40, w, h, 1, 24, 0, len(bits), 0, 0, 0, 0)
    head = struct.pack("<2sIHHI", b"BM", 14 + len(info) + len(bits), 0, 0, 14 + len(info))
    with open(path, "wb") as f:
        f.write(head + info + bytes(bits))


# The colour table of the images with biClrUsed: not used by any pixel.
UNUSED_TABLE = [(0x11, 0x22, 0x33), (0x44, 0x55, 0x66), (0x77, 0x88, 0x99)]


def used_icon(path):
    size = 16
    used = len(UNUSED_TABLE)
    stride = ((size * 24 + 31) // 32) * 4
    xor = bytearray()
    and_bits = bytearray()
    mstride = ((size + 31) // 32) * 4
    for y in range(size - 1, -1, -1):
        row = bytearray(stride)
        mrow = bytearray(mstride)
        for x in range(size):
            # Quadrants of red, green, blue and yellow, a white diagonal,
            # and a transparent square in the middle.
            if x == y:
                bgr = (255, 255, 255)
            elif x < 8 and y < 8:
                bgr = (0, 0, 255)
            elif y < 8:
                bgr = (0, 255, 0)
            elif x < 8:
                bgr = (255, 0, 0)
            else:
                bgr = (0, 255, 255)
            if 6 <= x < 10 and 6 <= y < 10 and x != y:
                bgr = (0, 0, 0)
                mrow[x // 8] |= 0x80 >> (x % 8)
            row[3 * x:3 * x + 3] = bytes(bgr)
        xor += row
        and_bits += mrow
    header = struct.pack("<IiiHHIIiiII", 40, size, 2 * size, 1, 24, 0, 0, 0, 0, used, 0)
    table = b"".join(struct.pack("<BBBB", b, g, r, 0) for (b, g, r) in UNUSED_TABLE)
    data = header + table + bytes(xor) + bytes(and_bits)
    out = struct.pack("<HHH", 0, 1, 1)
    out += struct.pack("<BBBBHHII", size, size, 0, 0, 1, 24, len(data), 6 + 16)
    with open(path, "wb") as f:
        f.write(out + data)


def used_bitmap(path):
    w, h = 8, 6
    stride = (w * 3 + 3) & ~3
    bits = bytearray()
    for y in range(h - 1, -1, -1):
        row = bytearray(stride)
        for x in range(w):
            row[3 * x:3 * x + 3] = bytes([x * 30, y * 40, 255 if (x + y) % 2 else 0])
        bits += row
    used = 2
    table = b"".join(struct.pack("<BBBB", b, g, r, 0) for (b, g, r) in UNUSED_TABLE[:used])
    info = struct.pack("<IiiHHIIiiII", 40, w, h, 1, 24, 0, len(bits), 0, 0, used, 0)
    off = 14 + len(info) + len(table)
    head = struct.pack("<2sIHHI", b"BM", off + len(bits), 0, 0, off)
    with open(path, "wb") as f:
        f.write(head + info + table + bytes(bits))


if __name__ == "__main__":
    write_icon(os.path.join(OUT, "ctlstatic.ico"))
    write_bitmap(os.path.join(OUT, "ctlstatic.bmp"))
    used_icon(os.path.join(OUT, "ctlused.ico"))
    used_bitmap(os.path.join(OUT, "ctlused.bmp"))
