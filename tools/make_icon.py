"""Draws assets/app.ico: the white tile with three load bars, in all sizes Windows asks for."""
import pathlib, struct, zlib

SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
SAMPLES = 8
TILE = (0.0, 0.0, 1.0, 1.0, 0.24)  # left, top, right, bottom, corner radius
BARS = [(0.225, 0.53, 0.355, 0.77, 0.04), (0.435, 0.23, 0.565, 0.77, 0.04), (0.645, 0.38, 0.775, 0.77, 0.04)]


def inside(shape, x, y):
    left, top, right, bottom, r = shape
    if not (left <= x <= right and top <= y <= bottom):
        return False
    dx, dy = max(left + r - x, x - right + r, 0), max(top + r - y, y - bottom + r, 0)
    return dx * dx + dy * dy <= r * r


def snapped(size):
    """Small icons get bars on whole pixels, so they stay sharp."""
    if size > 48:
        return BARS
    grid = lambda v: round(v * size) / size
    width = max(1, round(0.13 * size)) / size
    return [(grid(l), grid(t), grid(l) + width, grid(b), 0) for l, t, _, b, _ in BARS]


def png(size):
    bars, rows = snapped(size), bytearray()
    for py in range(size):
        rows.append(0)
        for px in range(size):
            tile = dark = 0
            for i in range(SAMPLES * SAMPLES):
                x, y = (px + (i % SAMPLES + 0.5) / SAMPLES) / size, (py + (i // SAMPLES + 0.5) / SAMPLES) / size
                if inside(TILE, x, y):
                    tile += 1
                    dark += any(inside(b, x, y) for b in bars)
            shade = 0 if not tile else round(255 - 245 * dark / tile)
            rows += bytes((shade, shade, shade, round(255 * tile / SAMPLES**2)))
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    head = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")


images = [png(s) for s in SIZES]
offset, entries = 6 + 16 * len(SIZES), b""
for size, image in zip(SIZES, images):
    entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(image), offset)
    offset += len(image)
pathlib.Path("assets/app.ico").write_bytes(struct.pack("<HHH", 0, 1, len(SIZES)) + entries + b"".join(images))
pathlib.Path("target/icon-256.png").write_bytes(images[-1])
pathlib.Path("target/icon-32.png").write_bytes(images[3])
