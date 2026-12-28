#!/usr/bin/env python3
"""Draws the app icon and writes assets/Todo.icns.

Run it again only to change the icon. It needs nothing beyond Python and the
sips and iconutil tools that come with macOS.
"""
import math
import os
import struct
import subprocess
import sys
import tempfile
import zlib

SIZE = 1024
# The plate: a rounded square with the margin macOS icons leave around it.
MARGIN, RADIUS = 100, 186
TOP, BOTTOM = (59, 130, 246), (29, 78, 216)
# The check mark, as two strokes that meet.
CHECK = [(318, 532), (452, 662), (712, 382)]
STROKE = 44


def plate(x, y):
    """Distance to the edge of the rounded square. Negative inside."""
    half = SIZE / 2 - MARGIN
    dx = abs(x - SIZE / 2) - (half - RADIUS)
    dy = abs(y - SIZE / 2) - (half - RADIUS)
    outside = math.hypot(max(dx, 0), max(dy, 0))
    return outside + min(max(dx, dy), 0) - RADIUS


def segment(x, y, a, b):
    """Distance from a point to the line from a to b."""
    (ax, ay), (bx, by) = a, b
    vx, vy = bx - ax, by - ay
    t = ((x - ax) * vx + (y - ay) * vy) / (vx * vx + vy * vy)
    t = min(1, max(0, t))
    return math.hypot(x - ax - t * vx, y - ay - t * vy)


def cover(distance):
    """How much of a pixel a shape covers, from its distance to the edge."""
    return min(1, max(0, 0.5 - distance))


def pixel(x, y):
    inside = cover(plate(x, y))
    if inside == 0:
        return (0, 0, 0, 0)
    t = (y - MARGIN) / (SIZE - 2 * MARGIN)
    color = [TOP[i] + (BOTTOM[i] - TOP[i]) * t for i in range(3)]
    stroke = min(segment(x, y, CHECK[0], CHECK[1]), segment(x, y, CHECK[1], CHECK[2]))
    white = cover(stroke - STROKE)
    color = [c + (255 - c) * white for c in color]
    return (*[round(c) for c in color], round(255 * inside))


def png(path):
    rows = bytearray()
    for y in range(SIZE):
        rows.append(0)
        for x in range(SIZE):
            rows.extend(pixel(x + 0.5, y + 0.5))

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    with open(path, "wb") as out:
        out.write(b"\x89PNG\r\n\x1a\n")
        out.write(chunk(b"IHDR", header))
        out.write(chunk(b"IDAT", zlib.compress(bytes(rows), 9)))
        out.write(chunk(b"IEND", b""))


def main():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    os.makedirs(os.path.join(root, "assets"), exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        full = os.path.join(work, "icon.png")
        png(full)
        iconset = os.path.join(work, "Todo.iconset")
        os.mkdir(iconset)
        for size in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                name = f"icon_{size}x{size}{'@2x' if scale == 2 else ''}.png"
                side = str(size * scale)
                subprocess.run(
                    ["sips", "-z", side, side, full, "--out", os.path.join(iconset, name)],
                    check=True,
                    stdout=subprocess.DEVNULL,
                )
        target = os.path.join(root, "assets", "Todo.icns")
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", target], check=True)
        if len(sys.argv) > 1:
            subprocess.run(["cp", full, sys.argv[1]], check=True)
    print("Wrote assets/Todo.icns")


if __name__ == "__main__":
    main()
