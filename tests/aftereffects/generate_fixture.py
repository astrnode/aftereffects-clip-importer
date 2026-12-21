"""Build a synthetic animation package using the production import template."""

import argparse
import json
from pathlib import Path
import struct
import zlib


ROOT = Path(__file__).resolve().parents[2]
TEMPLATE = ROOT / "clipbridge" / "import_package.jsx"
PLACEHOLDER = "/*__CLIP_BRIDGE_DATA__*/ null"


def png_chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def make_fixture(output):
    template = TEMPLATE.read_text(encoding="utf-8")
    if template.count(PLACEHOLDER) != 1:
        raise ValueError("The After Effects template needs exactly one manifest placeholder.")

    width, height = 16, 16
    rgba_row = bytes([75, 52, 140, 255]) * 8 + bytes([255, 255, 255, 0]) * 8
    scanlines = (b"\x00" + rgba_row) * height
    png = (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
        + png_chunk(b"IDAT", zlib.compress(scanlines))
        + png_chunk(b"IEND", b"")
    )
    manifest = {
        "version": 1, "name": "Clip Importer Smoke Test", "size": [width, height],
        "viewport": [0, 0, width, height], "start": 10, "end": 16, "current": 12, "fps": 24,
        "camera": {
            "size": [12, 12], "fixedOffset": [0, 0],
            "frames": [
                {"frame": 10, "position": [6, 6], "scale": [100, 100], "rotation": 0},
                {"frame": 15, "position": [8, 6], "scale": [100, 100], "rotation": 0},
            ],
        },
        "tracks": [{
            "name": "A", "kind": "animation", "visible": True,
            "opacity": 0.75, "aeBlend": "NORMAL", "cameraFixed": False,
            "cels": [{"id": 1, "name": "01", "file": "footage/A-01.png"}],
            "exposures": [{"cel": 1, "start": 10, "end": 12}, {"cel": 1, "start": 14, "end": 16}],
        }],
    }

    output.mkdir(parents=True)
    (output / "footage").mkdir()
    (output / "footage" / "A-01.png").write_bytes(png)
    (output / "Import into After Effects.jsx").write_text(
        template.replace(PLACEHOLDER, json.dumps(manifest)), encoding="utf-8",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    make_fixture(parser.parse_args().output)
