"""Render the app and tray icons without external dependencies.

Run: python3 icons/make_icons.py
"""
import math
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).parent


def write_png(path, w, h, rgba):
    raw = b"".join(b"\x00" + bytes(rgba[y * w * 4:(y + 1) * w * 4]) for y in range(h))

    def chunk(kind, data):
        c = struct.pack(">I", len(data)) + kind + data
        return c + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 9))
    png += chunk(b"IEND", b"")
    path.write_bytes(png)


def rrect(px, py, cx, cy, hw, hh, r):
    qx = abs(px - cx) - hw + r
    qy = abs(py - cy) - hh + r
    return math.hypot(max(qx, 0), max(qy, 0)) + min(max(qx, qy), 0) - r


def glyph(x, y):
    """Coverage-free SDF for a printer glyph in a unit square (0..1)."""
    # Frame: rounded square outline.
    frame = abs(rrect(x, y, 0.5, 0.5, 0.40, 0.40, 0.10)) - 0.045
    # Gantry bar.
    bar = rrect(x, y, 0.5, 0.36, 0.30, 0.035, 0.02)
    # Toolhead with nozzle.
    head = rrect(x, y, 0.5, 0.42, 0.09, 0.07, 0.025)
    nozzle = max(abs(x - 0.5) - (0.58 - y) * 0.6, y - 0.58, 0.48 - y)
    # Bed and a part being printed.
    bed = rrect(x, y, 0.5, 0.76, 0.26, 0.025, 0.015)
    part = rrect(x, y, 0.5, 0.685, 0.10, 0.05, 0.015)
    return min(frame, bar, head, nozzle, bed, part)


def render(size, fn, ss=4):
    out = bytearray(size * size * 4)
    for py in range(size):
        for px in range(size):
            acc = [0.0, 0.0, 0.0, 0.0]
            for sy in range(ss):
                for sx in range(ss):
                    x = (px + (sx + 0.5) / ss) / size
                    y = (py + (sy + 0.5) / ss) / size
                    c = fn(x, y)
                    a = c[3]
                    acc[0] += c[0] * a
                    acc[1] += c[1] * a
                    acc[2] += c[2] * a
                    acc[3] += a
            n = ss * ss
            a = acc[3] / n
            i = (py * size + px) * 4
            if a > 0:
                out[i:i + 4] = bytes(
                    [round(acc[0] / acc[3]), round(acc[1] / acc[3]), round(acc[2] / acc[3]), round(a * 255)]
                )
    return out


def tray(x, y):
    return (0, 0, 0, 1.0) if glyph(x, y) <= 0 else (0, 0, 0, 0.0)


def app(x, y):
    if rrect(x, y, 0.5, 0.5, 0.41, 0.41, 0.09) > 0:
        return (0, 0, 0, 0.0)
    gx = (x - 0.5) / 0.62 + 0.5
    gy = (y - 0.5) / 0.62 + 0.5
    if glyph(gx, gy) <= 0:
        return (255, 255, 255, 1.0)
    t = y
    top = (32, 201, 151)
    bot = (12, 120, 110)
    return tuple(round(top[i] + (bot[i] - top[i]) * t) for i in range(3)) + (1.0,)


write_png(HERE / "tray.png", 44, 44, render(44, tray))
write_png(HERE / "icon.png", 512, 512, render(512, app, ss=2))
