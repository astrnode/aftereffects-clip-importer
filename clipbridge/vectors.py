import math
import struct
from itertools import pairwise

from PIL import Image, ImageDraw

from .format import ClipError


def strokes(data):
    offset = 0
    while offset < len(data):
        if len(data) - offset < 24:
            raise ClipError("Truncated CLIP vector record.")
        header, _, stride, _, count, flags = struct.unpack_from(">6I", data, offset)
        end = offset + header + stride * count
        if header < 24 or stride < 16 or end > len(data):
            raise ClipError("Invalid CLIP vector record boundaries.")
        if flags & 0xD == 4:
            offset = end
            continue
        if header not in (88, 92, 96) or stride not in (88, 104, 120):
            raise ClipError("Unsupported uncached CLIP vector stroke layout.")
        radius_offset = {88: 76, 92: 80, 96: 84}[header]
        radius, = struct.unpack_from(">d", data, offset + radius_offset)
        opacity, = struct.unpack_from(">d", data, offset + 64)
        color = tuple(data[offset + channel] for channel in (40, 44, 48))
        points = []
        for position in range(offset + header, end, stride):
            x, y = struct.unpack_from(">2d", data, position)
            width, alpha = struct.unpack_from(">2f", data, position + 56)
            controls = [struct.unpack_from(">2d", data, i)
                        for i in range(position + 88, position + stride, 16)]
            if not all(math.isfinite(v) and abs(v) < 1e7
                       for v in (x, y, width, alpha, *(v for pair in controls for v in pair))):
                raise ClipError("Invalid CLIP vector stroke coordinates.")
            points.append((x, y, max(0, width), max(0, min(1, alpha)), controls))
        if not (math.isfinite(radius) and 0 <= radius <= 8192 and 0 <= opacity <= 1):
            raise ClipError("Invalid CLIP vector stroke style.")
        if points and radius and opacity:
            yield color, radius, opacity, points, bool(flags & 0x100)
        offset = end


def samples(points, closed):
    yield points[0][:4]
    for start, end in pairwise(points + points[:1] if closed else points):
        nodes = [start[:2], *start[4], end[:2]]
        length = sum(math.dist(a, b) for a, b in pairwise(nodes))
        steps = max(1, min(2048, math.ceil(length / 0.65)))
        for index in range(1, steps + 1):
            t = index / steps
            curve = nodes
            while len(curve) > 1:
                curve = [(ax + (bx - ax) * t, ay + (by - ay) * t) for (ax, ay), (bx, by) in pairwise(curve)]
            yield (*curve[0], start[2] + (end[2] - start[2]) * t, start[3] + (end[3] - start[3]) * t)


def render_vectors(data, box, output):
    for color, radius, stroke_alpha, points, closed in strokes(data):
        coords = [p[:2] for p in points] + [handle for p in points for handle in p[4]]
        reach = radius * max(p[2] for p in points) + 2
        left = max(box[0], math.floor(min(x for x, y in coords) - reach))
        top = max(box[1], math.floor(min(y for x, y in coords) - reach))
        right = min(box[2], math.ceil(max(x for x, y in coords) + reach))
        bottom = min(box[3], math.ceil(max(y for x, y in coords) + reach))
        if left >= right or top >= bottom:
            continue
        size = (right - left, bottom - top)
        scale = 3 if size[0] * size[1] < 2_000_000 else 1
        mask = Image.new("L", (size[0] * scale, size[1] * scale))
        draw = ImageDraw.Draw(mask)
        for x, y, width, alpha in samples(points, closed):
            x, y, r = (x - left) * scale, (y - top) * scale, width * radius * scale
            if r > 0:
                draw.ellipse((x - r, y - r, x + r, y + r), fill=round(alpha * stroke_alpha * 255))
        ink = Image.new("RGBA", size, color)
        ink.putalpha(mask.resize(size, Image.Resampling.LANCZOS) if scale > 1 else mask)
        output.alpha_composite(ink, (left - box[0], top - box[1]))
