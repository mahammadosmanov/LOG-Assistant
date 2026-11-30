#!/usr/bin/env python3
"""Generate a clean 1024x1024 PNG icon for LOG Assistant using Python stdlib."""
import math
import os
import struct
import zlib

SIZE = 512  # 512x512 crisp RGBA PNG (scaled cleanly by tauri icon)


def blend(bg, fg, alpha):
    a = max(0.0, min(1.0, alpha))
    return (
        int(bg[0] * (1 - a) + fg[0] * a),
        int(bg[1] * (1 - a) + fg[1] * a),
        int(bg[2] * (1 - a) + fg[2] * a),
        int(min(255, bg[3] + fg[3] * a * (255 - bg[3]) / 255.0)) if bg[3] < 255 else 255,
    )


def sdf_round_rect(px, py, cx, cy, hw, hh, r):
    dx = abs(px - cx) - (hw - r)
    dy = abs(py - cy) - (hh - r)
    ox = max(dx, 0.0)
    oy = max(dy, 0.0)
    return math.hypot(ox, oy) + min(max(dx, dy), 0.0) - r


def render():
    rows = []
    for y in range(SIZE):
        row = bytearray([0])  # filter type 0
        for x in range(SIZE):
            # Base rounded square background (emerald -> teal-blue gradient)
            d_bg = sdf_round_rect(x, y, SIZE / 2, SIZE / 2, SIZE * 0.44, SIZE * 0.44, SIZE * 0.12)
            t = (x + y) / (2.0 * SIZE)
            bg_r = int(14 + t * 12)
            bg_g = int(116 + (1 - t) * 44)
            bg_b = int(95 + t * 120)
            col = (0, 0, 0, 0)
            if d_bg < 1.5:
                cov = max(0.0, min(1.0, 1.0 - d_bg))
                col = (bg_r, bg_g, bg_b, int(cov * 255))

            # Subtle inner spreadsheet card (white glass)
            d_card = sdf_round_rect(x, y, SIZE * 0.46, SIZE * 0.50, SIZE * 0.24, SIZE * 0.28, SIZE * 0.045)
            if d_card < 1.5 and col[3] > 0:
                cov = max(0.0, min(1.0, 1.0 - d_card))
                col = blend(col, (248, 250, 252, 255), cov * 0.96)

            # Grid lines on the sheet (subtle teal/slate lines)
            if d_card < -4:
                in_grid_x = (SIZE * 0.27 < x < SIZE * 0.65)
                in_grid_y = (SIZE * 0.30 < y < SIZE * 0.70)
                if in_grid_x and in_grid_y:
                    # Header bar
                    if SIZE * 0.30 < y < SIZE * 0.38:
                        col = blend(col, (16, 185, 129, 255), 0.25)
                    # Horizontal rows
                    for ry in [0.38, 0.48, 0.58]:
                        if abs(y - SIZE * ry) < 2.5:
                            col = blend(col, (148, 163, 184, 255), 0.55)
                    # Vertical divider
                    if abs(x - SIZE * 0.44) < 2.5:
                        col = blend(col, (148, 163, 184, 255), 0.55)

            # Active live status ring + green dot at bottom-right of card
            dx = x - SIZE * 0.71
            dy = y - SIZE * 0.69
            dist = math.hypot(dx, dy)
            r_outer = SIZE * 0.13
            r_inner = SIZE * 0.092
            if dist < r_outer + 1.5:
                cov = max(0.0, min(1.0, r_outer + 0.5 - dist))
                col = blend(col, (15, 23, 42, 255), cov * 0.92)
            if dist < r_inner + 1.5:
                cov = max(0.0, min(1.0, r_inner + 0.5 - dist))
                col = blend(col, (34, 197, 94, 255), cov)

            row.extend(col)
        rows.append(bytes(row))

    raw = b"".join(rows)

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")

    out_path = os.path.join(os.path.dirname(__file__), "..", "app-icon.png")
    with open(out_path, "wb") as f:
        f.write(png)
    print("Generated", out_path)


if __name__ == "__main__":
    render()
