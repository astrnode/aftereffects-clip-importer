import mmap
import os
import sqlite3
import struct
import zlib
from dataclasses import dataclass


class ClipError(ValueError):
    """A malformed or unsupported Clip Studio Paint file."""


def inflate(data, limit, expected=None):
    decoder = zlib.decompressobj()
    try:
        result = decoder.decompress(data, limit + 1)
    except zlib.error as exc:
        raise ClipError("Invalid compressed CLIP data.") from exc
    if len(result) > limit or not decoder.eof or decoder.unused_data:
        raise ClipError("Invalid compressed CLIP data boundaries.")
    if expected is not None and len(result) != expected:
        raise ClipError("Compressed CLIP data has an unexpected decoded size.")
    return result


class Container:
    def __init__(self, path):
        self.external = {}
        self.file = path.open("rb")
        try:
            if os.fstat(self.file.fileno()).st_size < 80:
                raise ClipError("Expected a Clip Studio Paint CSFCHUNK file.")
            self.data = mmap.mmap(self.file.fileno(), 0, access=mmap.ACCESS_READ)
            self.database = self._index()
        except BaseException:
            self.close()
            raise

    def close(self):
        if hasattr(self, "data"):
            self.data.close()
        self.file.close()

    def _index(self):
        data = self.data
        if len(data) < 80 or data[:8] != b"CSFCHUNK":
            raise ClipError("Expected a Clip Studio Paint CSFCHUNK file.")
        size, position = struct.unpack_from(">QQ", data, 8)
        if size != len(data) or position != 24:
            raise ClipError("The CLIP container length or header is invalid.")
        database = None
        while position + 16 <= size:
            tag, length = struct.unpack_from(">8sQ", data, position)
            start = position + 16
            end = start + length
            if end > size:
                raise ClipError("A CLIP chunk extends beyond the file.")
            if tag == b"CHNKExta":
                if length < 16:
                    raise ClipError("Truncated CLIP external chunk.")
                id_size, = struct.unpack_from(">Q", data, start)
                payload = start + 16 + id_size
                if not 0 < id_size <= 128 or payload > end:
                    raise ClipError("Invalid CLIP external chunk ID.")
                body_size, = struct.unpack_from(">Q", data, payload - 8)
                identifier = data[start + 8:payload - 8]
                if payload + body_size != end or identifier in self.external:
                    raise ClipError("Invalid or duplicate CLIP external chunk.")
                self.external[identifier] = (payload, end)
            elif tag == b"CHNKSQLi":
                if database is not None or length > 256 * 1024 * 1024 or data[start:start + 16] != b"SQLite format 3\x00":
                    raise ClipError("Invalid CLIP SQLite chunk.")
                database = (start, end)
            elif tag == b"CHNKFoot":
                if database is not None and length == 0 and end == size:
                    return database
                raise ClipError("Invalid CLIP footer.")
            position = end
        raise ClipError("The CLIP SQLite database or footer is missing.")

    def read_external(self, reference, max_bytes=None):
        if isinstance(reference, str):
            reference = reference.encode("utf-8")
        bounds = self.external.get(reference)
        if bounds:
            start, end = bounds
            if max_bytes is not None and end - start > max_bytes:
                raise ClipError("CLIP external data exceeds the supported size.")
            return self.data[start:end]
        return None

    def open_database(self):
        start, end = self.database
        db = sqlite3.connect(":memory:")
        try:
            db.deserialize(self.data[start:end])
            db.execute("PRAGMA trusted_schema = OFF")
            db.execute("PRAGMA query_only = ON")
            db.row_factory = sqlite3.Row
        except BaseException:
            db.close()
            raise
        return db


@dataclass
class Node:
    name: str
    value: object
    properties: dict
    children: list

    def fields(self):
        return {child.name: child.value for child in self.children}

    def walk(self, name):
        if self.name == name:
            yield self
        for child in self.children:
            yield from child.walk(name)


class BincReader:
    """Read the primary action mixer's typed, little-endian node tree."""

    types = {
        "Byte": "B", "SByte": "b", "UInt16": "H", "Int16": "h", "UInt32": "I",
        "Int32": "i", "Single": "f", "Double": "d", "String": "I",
        "Float2": "2f", "Float3": "3f", "Double2": "2d", "Double3": "3d",
        "Quat": "4f", "Matrix44": "16f",
    }

    def __init__(self, data):
        if len(data) < 20 or data[:12] != b"cmt 0100binc":
            raise ClipError("Unsupported primary CLIP action mixer revision.")
        checksum, = struct.unpack_from("<I", data, 12)
        if checksum != zlib.crc32(data[16:]):
            raise ClipError("Invalid CLIP action mixer checksum.")
        self.data = data
        self.position = 16
        self.strings = [self.take(self.read("B")).decode("utf-8") for _ in range(self.count())]

    def take(self, size):
        end = self.position + size
        if end > len(self.data):
            raise ClipError("Truncated CLIP action mixer.")
        start, self.position = self.position, end
        return self.data[start:end]

    def read(self, fmt):
        layout = struct.Struct("<" + fmt)
        values = layout.unpack(self.take(layout.size))
        return values[0] if len(values) == 1 else values

    def count(self):
        count = self.read("I")
        if count > 250_000 or count > len(self.data) - self.position:
            raise ClipError("Invalid CLIP action mixer record count.")
        return count

    def string(self):
        index = self.read("I")
        if index == 0xFFFFFFFF:
            return None
        if index >= len(self.strings):
            raise ClipError("Invalid CLIP action mixer string reference.")
        return self.strings[index]

    def node(self, depth=0):
        if depth > 64:
            raise ClipError("CLIP action mixer nesting is too deep.")
        name, kind = self.string(), self.string()
        value = None
        if kind != "null":
            if kind is None or kind.removesuffix("[]") not in self.types:
                raise ClipError(f"Unsupported CLIP action mixer type {kind!r}.")
            base = kind.removesuffix("[]")
            read_value = self.string if base == "String" else lambda: self.read(self.types[base])
            value = [read_value() for _ in range(self.count())] if kind.endswith("[]") else read_value()
        properties = {self.string(): self.string() for _ in range(self.count())}
        children = [self.node(depth + 1) for _ in range(self.count())]
        if depth == 0 and self.position != len(self.data):
            raise ClipError("Unexpected bytes after the CLIP action mixer.")
        return Node(name, value, properties, children)


def read_mixer(container, track):
    expected = track.get("TrackActionMixerSize") or 0
    if not expected:
        return Node("", None, {}, [])
    limit = 16 * 1024 * 1024
    if not 0 < expected <= limit:
        raise ClipError("CLIP action mixer exceeds the supported size.")
    reference = track.get("TrackActionMixer")
    body = container.read_external(reference, limit)
    if body is None:
        body = reference if isinstance(reference, bytes) and not reference.startswith(b"extrnlid") else b""
    if body.startswith(b"cmt "):
        decoded = body
    elif len(body) > 4 and struct.unpack_from("<I", body)[0] == len(body) - 4:
        decoded = inflate(body[4:], limit, expected)
    else:
        raise ClipError("Missing or invalid CLIP action mixer data.")
    if len(decoded) != expected:
        raise ClipError("CLIP action mixer has an unexpected decoded size.")
    return BincReader(decoded).node()
