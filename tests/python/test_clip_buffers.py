import contextlib
from pathlib import Path
import sqlite3
import struct
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch
import zlib

from PIL import Image

from clipbridge.document import actions_for, uuid_key
from clipbridge.format import BincReader, ClipError, Container, inflate, read_mixer
from clipbridge.pixels import PLANE, decode_offscreen, raster_tile
from clipbridge.vectors import render_vectors, strokes
from tests.fixtures.generate_clip import (
    Node, attributes, cel_mixer, chunk, color_tile, container_bytes, external, mixer, placement,
    raster_record, vector_record,
)


def binc_body(data):
    return b"cmt 0100binc" + struct.pack("<I", zlib.crc32(data)) + data


class ContainerTests(unittest.TestCase):
    def test_rejects_inconsistent_chunk_metadata(self):
        database = chunk(b"CHNKSQLi", b"SQLite format 3\x00" + bytes(32))
        footer = chunk(b"CHNKFoot", b"")
        tiny = external(b"id", b"")
        cases = [
            (b"NOTCLIP!" + bytes(80), "CSFCHUNK"),
            (container_bytes(database, footer) + bytes(1), "container length"),
            (container_bytes(database, b"CHNKExta" + struct.pack(">Q", 100)), "extends beyond"),
            (container_bytes(chunk(b"CHNKExta", b""), database, footer), "Truncated CLIP external"),
            (container_bytes(chunk(b"CHNKExta", bytes(16)), database, footer), "external chunk ID"),
            (container_bytes(tiny, tiny, database, footer), "duplicate CLIP external"),
            (container_bytes(chunk(b"CHNKSQLi", bytes(48)), footer), "Invalid CLIP SQLite"),
            (container_bytes(database, chunk(b"CHNKFoot", b"extra")), "Invalid CLIP footer"),
            (container_bytes(database), "database or footer is missing"),
        ]
        with tempfile.TemporaryDirectory() as disk:
            path = Path(disk) / "fixture.clip"
            for data, reason in cases:
                with self.subTest(reason=reason):
                    path.write_bytes(data)
                    with self.assertRaisesRegex(ClipError, reason):
                        Container(path)

    def test_limits_external_reads_and_closes_a_failed_database(self):
        database = chunk(b"CHNKSQLi", b"SQLite format 3\x00" + bytes(32))
        with tempfile.TemporaryDirectory() as disk:
            path = Path(disk) / "fixture.clip"
            path.write_bytes(container_bytes(external(b"test", b"1234"), database, chunk(b"CHNKFoot", b"")))
            with contextlib.closing(Container(path)) as container:
                self.assertEqual(container.read_external("test", 4), b"1234")
                with self.assertRaisesRegex(ClipError, "exceeds the supported size"):
                    container.read_external("test", 3)
                client = Mock()
                client.deserialize.side_effect = sqlite3.DatabaseError("Bad SQLite fixture")
                with patch("clipbridge.format.sqlite3.connect", return_value=client):
                    with self.assertRaisesRegex(sqlite3.DatabaseError, "Bad SQLite fixture"):
                        container.open_database()
                client.close.assert_called_once()

    def test_inflater_distinguishes_limits_lengths_and_invalid_compression(self):
        packed = zlib.compress(b"test")
        self.assertEqual(inflate(packed, 4, 4), b"test")
        for data, limit, expected, reason in [
            (b"not zlib", 10, None, "Invalid compressed CLIP data"),
            (packed, 3, None, "data boundaries"),
            (packed + b"trailing", 10, None, "data boundaries"),
            (packed, 10, 6, "unexpected decoded size"),
        ]:
            with self.subTest(reason=reason), self.assertRaisesRegex(ClipError, reason):
                inflate(data, limit, expected)


class ActionMixerTests(unittest.TestCase):
    def test_reports_invalid_binc_headers_records_and_references(self):
        null = mixer(Node("Root"))
        unknown = binc_body(null[16:].replace(b"null", b"junk"))
        deep = Node("Root")
        for _ in range(65):
            deep = Node("Folder", children=(deep,))
        for data, reason in [
            (bytes(20), "Unsupported primary"),
            (null[:-1] + b"\xff", "checksum"),
            (binc_body(struct.pack("<I", 1) + bytes([20])), "Truncated CLIP"),
            (binc_body(struct.pack("<I", 250001)), "record count"),
            (binc_body(struct.pack("<4I", 0, 0, 0, 0)), "string reference"),
            (unknown, "Unsupported CLIP action mixer type"),
            (mixer(deep), "nesting is too deep"),
            (binc_body(null[16:] + b"extra"), "Unexpected bytes"),
        ]:
            with self.subTest(reason=reason), self.assertRaisesRegex(ClipError, reason):
                BincReader(data).node()

    def test_reads_compressed_mixer_with_an_unassigned_drawing(self):
        source = mixer(placement(Node("FCurve", children=(
            Node("Frame", "Double[]", [2.5, 5.0]), Node("Tag", "String[]", [None, "02"]),
        ), properties={"Type": "ImageCelName"})))
        packed = zlib.compress(source)
        container = SimpleNamespace(read_external=lambda *_: struct.pack("<I", len(packed)) + packed)
        track = {"TrackActionMixerSize": len(source), "TrackActionMixer": b"external"}
        [action] = list(actions_for(read_mixer(container, track)))
        self.assertIsNone(action.cel_at(0))
        self.assertIsNone(action.cel_at(3))
        self.assertEqual(action.cel_at(5), "02")
        self.assertEqual(uuid_key(bytes.fromhex("ABCD")), "abcd")
        self.assertEqual(read_mixer(container, {}).children, [])
        with self.assertRaisesRegex(ClipError, "exceeds the supported size"):
            read_mixer(container, {"TrackActionMixerSize": 20_000_000})

    def test_validates_missing_mixer_and_decoded_length(self):
        missing = SimpleNamespace(read_external=lambda *_: None)
        with self.assertRaisesRegex(ClipError, "Missing or invalid"):
            read_mixer(missing, {"TrackActionMixerSize": 20, "TrackActionMixer": b"extrnlid-unknown"})
        raw = cel_mixer()
        with self.assertRaisesRegex(ClipError, "unexpected decoded size"):
            read_mixer(missing, {"TrackActionMixerSize": len(raw) + 1, "TrackActionMixer": raw})

    def test_rejects_unsupported_cel_placements(self):
        def curve(*nodes):
            return Node("FCurve", children=nodes, properties={"Type": "ImageCelName"})
        time = Node("Frame", "Double[]", [0.0])
        tag = Node("Tag", "String[]", ["01"])
        for node, reason in [
            (Node("ActionNodeClip"), "clip placement"),
            (placement(end=0), "clip range"),
            (placement(blend=1), "Blended CLIP"),
            (placement(curve(time, tag), curve(time, tag)), "multiple cel-selection"),
            (placement(curve(Node("Frame", "Double", 0.0), tag)), "Invalid CLIP cel assignments"),
            (placement(curve(Node("Frame", "Double[]", [1.0, 0.0]), tag)), "assignment times"),
        ]:
            with self.subTest(reason=reason), self.assertRaisesRegex(ClipError, reason):
                list(actions_for(BincReader(mixer(node)).node()))


class RasterAndVectorTests(unittest.TestCase):
    def test_decodes_greyscale_bitplanes_and_rejects_unsupported_layouts(self):
        grey = raster_tile(bytes([64]) * PLANE + bytes([147]) * PLANE, 17, 1, 2)
        self.assertEqual(grey.getpixel((0, 0)), (147, 147, 147, 64))
        bits = bytes([128]) * (PLANE // 8) + bytes([255]) * (PLANE // 8)
        monochrome = raster_tile(bits, 17, 1, 1)
        self.assertEqual(monochrome.getpixel((0, 0)), (255, 255, 255, 255))
        self.assertEqual(monochrome.getpixel((1, 0)), (255, 255, 255, 0))
        with self.assertRaisesRegex(ClipError, "Unsupported CLIP tile encoding"):
            raster_tile(b"", 33, 4, 5)

    def test_bounds_and_record_errors_are_distinct(self):
        pixels = color_tile((30, 40, 50, 200))
        record = raster_record(pixels)
        malformed = bytearray(record)
        struct.pack_into(">I", malformed, 54, 128)
        bad_record = bytearray(record)
        struct.pack_into(">I", bad_record, 4, 5)
        attr = attributes()
        self.assertIsNone(decode_offscreen(attr, record, (50, 50, 60, 60)).getbbox())
        for header, data, reason in [
            (b"", None, "raster attributes"),
            (bytes(160), None, "Unsupported CLIP raster"),
            (attributes(width=0), None, "raster dimensions"),
            (attributes(256 * 262145, 256), None, "grid exceeds"),
            (attr, bytes(bad_record), "raster tile record"),
            (attr, record + record, "duplicate CLIP raster"),
            (attr, bytes(malformed), "tile geometry"),
            (attr, b"trailing only", "Expected CLIP raster tile"),
        ]:
            with self.subTest(reason=reason), self.assertRaisesRegex(ClipError, reason):
                decode_offscreen(header, data, (0, 0, 24, 20))

    def test_draws_open_and_closed_vectors_and_rejects_malformed_records(self):
        points = [(5, 5, 1, 1), (11, 10, 1, 1)]
        self.assertEqual(list(strokes(vector_record(points, flags=4))), [])
        stroke = vector_record(points, flags=0x100)
        image = Image.new("RGBA", (16, 16))
        render_vectors(stroke, (0, 0, 16, 16), image)
        self.assertTrue(image.getbbox())
        empty = Image.new("RGBA", (8, 8))
        render_vectors(stroke, (80, 80, 88, 88), empty)
        self.assertFalse(empty.getbbox())
        for raw, reason in [
            (stroke[:15], "Truncated CLIP vector"),
            (stroke[:-1], "record boundaries"),
            (vector_record(points, header=100), "Unsupported uncached"),
            (vector_record([(float("nan"), 2, 1, 1)]), "stroke coordinates"),
            (vector_record(points, radius=-1), "stroke style"),
        ]:
            with self.subTest(reason=reason), self.assertRaisesRegex(ClipError, reason):
                list(strokes(raw))
