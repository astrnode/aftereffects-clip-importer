import struct

import numpy as np
from PIL import Image

from .format import ClipError, inflate


TILE = 256
PLANE = TILE * TILE
BEGIN = "BlockDataBeginChunk".encode("utf-16be")
END = "BlockDataEndChunk".encode("utf-16be")
MAX_PIXELS = 64_000_000


def raster_tile(raw, mode, channels, depth):
    if (mode, channels, depth) == (33, 4, 5) and len(raw) == 5 * PLANE:
        pixels = np.frombuffer(raw, dtype=np.uint8)
        bgra = pixels[PLANE:].reshape(TILE, TILE, 4)
        rgba = bgra[:, :, [2, 1, 0, 3]].copy()
        rgba[:, :, 3] = pixels[:PLANE].reshape(TILE, TILE)
        return Image.fromarray(rgba)
    if (mode, channels, depth) == (17, 1, 2) and len(raw) == 2 * PLANE:
        return Image.merge("LA", (
            Image.frombytes("L", (TILE, TILE), raw[PLANE:]),
            Image.frombytes("L", (TILE, TILE), raw[:PLANE]),
        )).convert("RGBA")
    if (mode, channels, depth) == (17, 1, 1) and len(raw) == PLANE // 4:
        alpha, gray = (Image.frombytes("1", (TILE, TILE), raw[i:i + PLANE // 8]).convert("L")
                       for i in (0, PLANE // 8))
        return Image.merge("LA", (gray, alpha)).convert("RGBA")
    if (mode, channels, depth) == (1, 0, 1) and len(raw) == PLANE:
        return Image.frombytes("L", (TILE, TILE), raw)
    raise ClipError(f"Unsupported CLIP tile encoding ({mode}, {channels}, {depth}, {len(raw)} bytes).")


def decode_offscreen(attribute, data, box):
    """Decode the tiles that intersect box, in offscreen-local coordinates."""
    if not attribute or len(attribute) < 160:
        raise ClipError("Missing or invalid CLIP raster attributes.")
    initial, parameter, color_size, block_size = struct.unpack_from(">4I", attribute)
    color_start = initial + parameter
    if (
        initial != 16 or parameter < 54 or color_size < 42
        or color_start + color_size + block_size != len(attribute)
        or attribute[20:38] != "Parameter".encode("utf-16be")
        or attribute[color_start + 4:color_start + 22] != "InitColor".encode("utf-16be")
    ):
        raise ClipError("Unsupported CLIP raster attributes.")
    width, height, columns, rows, mode, _, channels, depth = struct.unpack_from(">8I", attribute, 38)
    if not width or not height or columns != (width + 255) // 256 or rows != (height + 255) // 256:
        raise ClipError("Invalid CLIP raster dimensions.")
    if columns * rows > 262_144:
        raise ClipError("CLIP raster grid exceeds the supported size.")
    has_color, packed = struct.unpack_from(">II", attribute, color_start + 26)
    default = packed.to_bytes(4, "big") if has_color else b"\0\0\0\0"
    image = Image.new("L" if channels == 0 else "RGBA", (box[2] - box[0], box[3] - box[1]))
    bounds = (max(box[0], 0), max(box[1], 0), min(box[2], width), min(box[3], height))
    if bounds[0] >= bounds[2] or bounds[1] >= bounds[3]:
        return image
    if has_color:
        image.paste(default[0] if channels == 0 else tuple(default), (
            bounds[0] - box[0], bounds[1] - box[1], bounds[2] - box[0], bounds[3] - box[1],
        ))
    if data is None:
        return image
    offset, seen = 0, set()
    while data[offset + 8:offset + 46] == BEGIN:
        size, name_length = struct.unpack_from(">II", data, offset)
        if size < 104 or offset + size > len(data) or name_length != 19:
            raise ClipError("Invalid CLIP raster tile record.")
        index, decoded, w, h, present = struct.unpack_from(">5I", data, offset + 46)
        end = offset + size
        if index in seen or index >= columns * rows or data[end - 34:end] != END:
            raise ClipError("Invalid or duplicate CLIP raster tile index.")
        seen.add(index)
        x, y = (index % columns) * TILE, (index // columns) * TILE
        crop = (max(bounds[0], x), max(bounds[1], y), min(bounds[2], x + TILE), min(bounds[3], y + TILE))
        if present and crop[0] < crop[2] and crop[1] < crop[3]:
            section, = struct.unpack_from(">I", data, offset + 66)
            length, = struct.unpack_from("<I", data, offset + 70)
            if (w, h) != (TILE, TILE) or section != length + 4 or length != size - 112:
                raise ClipError("Invalid CLIP raster tile geometry or compressed length.")
            raw = inflate(data[offset + 74:offset + 74 + length], 5 * PLANE, decoded)
            tile = raster_tile(raw, mode, channels, depth)
            image.paste(tile.crop((crop[0] - x, crop[1] - y, crop[2] - x, crop[3] - y)),
                        (crop[0] - box[0], crop[1] - box[1]))
        offset = end
    if not seen and data:
        raise ClipError("Expected CLIP raster tile data.")
    return image
