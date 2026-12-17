"""Generate tiny, synthetic CLIP files for the public test suites."""

import argparse
from contextlib import closing
from dataclasses import dataclass, field
from pathlib import Path
import sqlite3
import struct
import zlib


@dataclass
class Node:
    name: str
    kind: str = "null"
    value: object = None
    children: tuple = ()
    properties: dict = field(default_factory=dict)


BINC_SCALARS = {
    "Byte": "B", "SByte": "b", "UInt16": "H", "Int16": "h",
    "Int32": "i", "UInt32": "I", "Single": "f", "Double": "d",
    "Float2": "2f", "Double2": "2d",
}


def mixer(root, revision=b"0100"):
    strings = {}

    def word(value):
        return struct.pack("<I", value)

    def name(value):
        return word(0xFFFFFFFF if value is None else strings.setdefault(value, len(strings)))

    def scalar(kind, value):
        if kind == "String":
            return name(value)
        return struct.pack("<" + BINC_SCALARS[kind], *(value if isinstance(value, tuple) else (value,)))

    def encode(node):
        prefix = bytes(12) if revision == b"0110" else b""
        result = [prefix, name(node.name), name(node.kind)]
        if node.kind.endswith("[]"):
            result.append(word(len(node.value)))
            result.extend(scalar(node.kind[:-2], value) for value in node.value)
        elif node.kind != "null":
            result.append(scalar(node.kind, node.value))
        result.append(word(len(node.properties)))
        for key, value in node.properties.items():
            result.extend((name(key), name(value)))
        result.append(word(len(node.children)))
        result.extend(encode(child) for child in node.children)
        return b"".join(result)

    body = encode(root)
    table = [s.encode("utf-8") for s in strings]
    data = word(len(table)) + b"".join(bytes([len(s)]) + s for s in table) + body
    return b"cmt " + revision + b"binc" + word(zlib.crc32(data)) + data


def placement(*curves, start=0.0, end=15.0, blend=0):
    def interval(name):
        return Node(name, children=(Node("Start", "Double", start), Node("End", "Double", end)))

    return Node("ActionNodeClip", children=(
        interval("TimeClip"), interval("MotionClip"),
        Node("MotionBlend", children=(Node("BlendEnable", "Byte", blend),)),
        *curves,
    ))


def cel_mixer():
    curve = Node("FCurve", children=(
        Node("Frame", "Double[]", [0.0, 5.0, 10.0]), Node("Tag", "String[]", ["01", "02", "missing"]),
    ), properties={"Type": "ImageCelName"})
    return mixer(Node("Root", children=(placement(curve, Node("FCurve", properties={"Type": "Opacity"})),)))


def camera_mixer(interpolation="Smooth"):
    def curve(name, values, modes, axis=None, slopes=None):
        properties = {"Type": name}
        if axis is not None:
            properties["Axis"] = axis
        nodes = [
            Node("Frame", "Double[]", [1.0, 3.0, 5.0, 7.0]),
            Node("Value", "Single[]", values),
            Node("Interp", "String[]", modes),
        ]
        if slopes is not None:
            nodes += [Node("LeftSlope", "Double[]", slopes), Node("RightSlope", "Double[]", slopes)]
        return Node("FCurve", children=tuple(nodes), properties=properties)

    animation = Node("AnimInfo", children=(
        Node("Param", "Float2", (6.0, 4.0), properties={"Name": "ImageCenter"}),
        Node("Param", "Double2", (8.0, 8.0), properties={"Name": "ImagePosition"}),
        Node("Param", "Double", 0.0, properties={"Name": "ImageRotation"}),
        Node("Param", "Single", 100.0, properties={"Name": "ImageScale"}),
        curve("ImagePosition", [8.0, 10.0, 12.0, 14.0], ["Linear", interpolation, "Constant", None], "X"),
        curve("ImagePosition", [8.0, 7.0, 10.0, 8.0], ["Smooth"] * 4, "Y"),
        curve("ImageScale", [100.0, 100.0, 100.0, 100.0], ["Smooth"] * 4, slopes=[0.0] * 4),
        curve("Opacity", [256.0, 256.0, 192.0, 192.0], ["Constant"] * 4),
    ))
    return mixer(Node("Root", children=(placement(animation, end=12),)), revision=b"0110")


def attributes(width=24, height=20, encoding=(33, 4, 5), color=None):
    result = bytearray(160)
    struct.pack_into(">4I", result, 0, 16, 54, 42, 48)
    result[20:38] = "Parameter".encode("utf-16be")
    struct.pack_into(">8I", result, 38, width, height, (width + 255) // 256, (height + 255) // 256,
                     encoding[0], 0, encoding[1], encoding[2])
    result[74:92] = "InitColor".encode("utf-16be")
    if color is not None:
        struct.pack_into(">I", result, 96, 1)
        result[100:104] = bytes(color)
    return bytes(result)


def raster_record(pixels, index=0, present=True):
    encoded = zlib.compress(pixels)
    begin = "BlockDataBeginChunk".encode("utf-16be")
    end = "BlockDataEndChunk".encode("utf-16be")
    return (struct.pack(">2I", 112 + len(encoded), 19) + begin
            + struct.pack(">6I", index, len(pixels), 256, 256, int(present), len(encoded) + 4)
            + struct.pack("<I", len(encoded)) + encoded + bytes(4) + end)


def color_tile(color):
    red, green, blue, alpha = color
    return bytes([alpha]) * 65536 + bytes([blue, green, red, 0]) * 65536


def vector_record(points, *, header=88, stride=88, flags=0, radius=1.2, opacity=0.8):
    data = bytearray(header + stride * len(points))
    struct.pack_into(">6I", data, 0, header, 0, stride, 0, len(points), flags)
    data[40], data[44], data[48] = 120, 180, 205
    struct.pack_into(">d", data, 64, opacity)
    struct.pack_into(">d", data, header - 12, radius)
    for index, point in enumerate(points):
        x, y, width, alpha, *controls = point
        offset = header + stride * index
        struct.pack_into(">2d", data, offset, x, y)
        struct.pack_into(">2f", data, offset + 56, width, alpha)
        for offset_index, handle in enumerate(controls):
            struct.pack_into(">2d", data, offset + 88 + 16 * offset_index, *handle)
    return bytes(data)


def chunk(tag, body):
    return tag + struct.pack(">Q", len(body)) + body


def external(identifier, data):
    return chunk(b"CHNKExta", struct.pack(">Q", len(identifier)) + identifier + struct.pack(">Q", len(data)) + data)


def container_bytes(*chunks):
    payload = b"".join(chunks)
    return b"CSFCHUNK" + struct.pack(">2Q", 24 + len(payload), 24) + payload


def build_database(db):
    db.executescript("""
        CREATE TABLE Project (MainId, ProjectCanvas, ProjectCutBank);
        INSERT INTO Project VALUES (1, 1, 2);
        CREATE TABLE Canvas (MainId, CanvasWidth, CanvasHeight, CanvasRootFolder, CropFrameWidth, CropFrameHeight);
        INSERT INTO Canvas VALUES (1, 24, 20, 1, 16, 12);
        CREATE TABLE AnimationCutBank (MainId, CurrentIndex, FirstTimeLine);
        INSERT INTO AnimationCutBank VALUES (2, 1, 1);
        CREATE TABLE TimeLine (MainId, BankId, TimeLineName, FrameRate, StartFrame, EndFrame, CurrentFrame, FirstTrack);
        INSERT INTO TimeLine VALUES (1, 2, 'Synthetic timeline', 24, 0, 6, 2, 1);
        INSERT INTO TimeLine VALUES (2, 2, 'Alternate timeline', 12, 1, 5, 1, 0);
        CREATE TABLE Layer (
            MainId, CanvasId, LayerName, LayerType, LayerNextIndex, LayerFirstChildIndex,
            LayerVisibility, LayerOpacity, LayerComposite, LayerFolder, AnimationFolder,
            LayerRenderMipmap, LayerUuid, LayerLayerMaskMipmap, LayerClip, DraftLayer,
            DrawColorEnable, DrawColorMainRed, DrawColorMainGreen, DrawColorMainBlue
        );
        INSERT INTO Layer VALUES
            (1, 1, 'Root', 0, 0, 2, 1, 256, 0, 1, 0, 0, 'root', 0, 0, 0, 0, 0, 0, 0),
            (2, 1, 'A', 0, 5, 3, 1, 192, 0, 1, 1, 0, 'animation', 0, 0, 0, 0, 0, 0, 0),
            (3, 1, '01', 0, 4, 0, 1, 256, 0, 0, 0, 1, 'first', 0, 0, 0, 0, 0, 0, 0),
            (4, 1, '02', 0, 0, 0, 1, 192, 0, 0, 0, 2, 'second', 3, 0, 0, 0, 0, 0, 0),
            (5, 1, 'Paper', 1584, 6, 0, 1, 256, 0, 0, 0, 4, 'paper', 0, 0, 0, 1, 4278190080, 4278190080, 4278190080),
            (6, 1, 'Ink', 0, 7, 0, 1, 192, 8, 0, 0, 0, 'ink', 0, 0, 0, 0, 0, 0, 0),
            (7, 1, 'Hidden', 0, 0, 0, 0, 256, 0, 0, 0, 0, 'hidden', 0, 0, 0, 0, 0, 0, 0);
        CREATE TABLE Mipmap (MainId, BaseMipmapInfo);
        INSERT INTO Mipmap VALUES (1, 1), (2, 2), (3, 3), (4, 4);
        CREATE TABLE MipmapInfo (MainId, ThisScale, Offscreen);
        INSERT INTO MipmapInfo VALUES (1, 100, 1), (2, 100, 2), (3, 100, 3), (4, 100, 4);
        CREATE TABLE Offscreen (MainId, CanvasId, Attribute, BlockData);
        CREATE TABLE VectorObjectList (MainId, CanvasId, LayerId, VectorData);
        INSERT INTO VectorObjectList VALUES (1, 1, 6, X'766563746F72');
        CREATE TABLE Track (MainId, TrackNextIndex, TrackKind, LayerUuidWithTrack, TrackActionMixer, TrackActionMixerSize);
        INSERT INTO Track VALUES (2, 0, 4001, NULL, NULL, 0);
    """)
    db.executescript("ALTER TABLE Canvas ADD COLUMN CanvasCurrentLayer; ALTER TABLE Layer ADD COLUMN LayerSelect;")
    db.executemany("INSERT INTO Offscreen VALUES (?, 1, ?, ?)", [
        (1, attributes(), b"first-tile"), (2, attributes(), b"second-tile"),
        (3, attributes(encoding=(1, 0, 1)), b"mask-tile"),
        (4, attributes(color=(255, 255, 255, 255)), b""),
    ])
    animation = cel_mixer()
    db.execute("INSERT INTO Track VALUES (1, 2, 1000, 'animation', ?, ?)", (animation, len(animation)))
    db.commit()


def make_clip(path, modify=None):
    with closing(sqlite3.connect(":memory:")) as db:
        build_database(db)
        if modify is not None:
            modify(db)
            db.commit()
        vector = vector_record([(10.0, 10.0, 1.0, 1.0), (13.0, 15.0, 0.5, 0.7)])
        path.write_bytes(container_bytes(
            external(b"first-tile", raster_record(color_tile((30, 40, 70, 180)))),
            external(b"second-tile", raster_record(color_tile((200, 70, 40, 255)))),
            external(b"mask-tile", raster_record(bytes([128]) * 65536)),
            external(b"vector", vector),
            chunk(b"CHNKSQLi", db.serialize()),
            chunk(b"CHNKFoot", b""),
        ))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--camera-mixer", action="store_true", help="Write the camera action mixer instead of a CLIP file")
    args = parser.parse_args()
    if args.camera_mixer:
        args.output.write_bytes(camera_mixer())
    else:
        make_clip(args.output)
