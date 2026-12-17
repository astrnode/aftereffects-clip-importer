"""Prepare local validation copies for Clip Studio Paint's native cel exporter."""

import argparse
import json
import sqlite3
import struct
import sys
from contextlib import closing
from itertools import pairwise
from pathlib import Path

# Reuse the development reader for evidence capture. The app has its own Rust reader.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from clipbridge.document import ClipDocument, uuid_key


def write_copy(document, db, destination):
    db.commit()
    database = db.serialize()
    start, end = document.container.database
    data = document.container.data
    with destination.open("xb") as output:
        output.write(data[:8])
        output.write(struct.pack(">Q", len(data) + len(database) - (end - start)))
        output.write(data[16:start - 8])
        output.write(struct.pack(">Q", len(database)))
        output.write(database)
        output.write(data[end:])


def database_for(document):
    db = sqlite3.connect(":memory:")
    start, end = document.container.database
    try:
        db.deserialize(document.container.data[start:end])
    except BaseException:
        db.close()
        raise
    return db


def tracks_for(document, database):
    rows = database.execute("SELECT MainId, LayerUuidWithTrack FROM Track")
    by_uuid = {uuid_key(uuid): track for track, uuid in rows}
    animation = [entry for entry in document.entries if entry["kind"] == "animation" and entry["cels"]]
    tracks = [by_uuid[uuid_key(document.layers[entry["id"]]["LayerUuid"])] for entry in animation]
    if not tracks:
        raise ValueError("This validation source has no populated animation folders")
    return animation, tracks


def set_root_contents(db, document, folder_ids, track_ids, current=None):
    db.executemany("UPDATE Track SET TrackNextIndex=? WHERE MainId=?",
                   ((following, previous) for previous, following in pairwise([*track_ids, 0])))
    db.execute("UPDATE Layer SET LayerFirstChildIndex=? WHERE MainId=?", (folder_ids[0], document.root))
    db.execute("UPDATE Canvas SET CanvasCurrentLayer=? WHERE CanvasRootFolder=?",
               (folder_ids[-1], document.root))
    db.execute("UPDATE TimeLine SET FirstTrack=? WHERE MainId=?", (track_ids[0], document.timeline_id))
    if current is not None:
        db.execute("UPDATE TimeLine SET CurrentFrame=? WHERE MainId=?", (current, document.timeline_id))


def expose_cels(document, destination):
    with closing(database_for(document)) as db:
        animation, tracks = tracks_for(document, db)
        ids = [entry["id"] for entry in animation]
        db.executemany("UPDATE Layer SET LayerVisibility=1, LayerNextIndex=?, LayerSelect=0 WHERE MainId=?",
                       ((following, previous) for previous, following in pairwise([*ids, 0])))
        set_root_contents(db, document, ids, tracks)
        write_copy(document, db, destination)


def hierarchy(document, layer_id):
    names = []
    while layer_id != document.root:
        names.append(document.layers[layer_id]["LayerName"] or "Untitled")
        layer_id = document.parents[layer_id]
    return names[::-1]


def expose_leaves(document, destination, mapping):
    with closing(database_for(document)) as db:
        animation, tracks = tracks_for(document, db)
        track = animation[-1]
        folder = track["id"]
        leaves = [layer_id for layer_id, children in document.children.items()
                  if not children and not document.layers[layer_id].get("AnimationFolder")]
        if not leaves:
            raise ValueError("This validation source has no leaf layers")
        entries = [{"id": layer_id, "hierarchy": hierarchy(document, layer_id),
                    "file": f"LayerReferences/{number}.png"}
                   for number, layer_id in enumerate(leaves, 1)]
        db.executemany("UPDATE Layer SET LayerName=?, LayerSelect=0, LayerVisibility=1, LayerNextIndex=?"
                       " WHERE MainId=?",
                       ((str(number), following, previous)
                        for number, (previous, following) in enumerate(pairwise([*leaves, 0]), 1)))
        db.execute("UPDATE Layer SET LayerFirstChildIndex=?, LayerNextIndex=0, LayerVisibility=1, LayerSelect=1,"
                   " LayerName='LayerReferences' WHERE MainId=?", (leaves[0], folder))
        first_frame = next(iter(track["exposures"]), {}).get("start", document.start)
        set_root_contents(db, document, [folder], [tracks[-1]], first_frame)
        write_copy(document, db, destination)
    with mapping.open("x", encoding="utf-8") as output:
        json.dump({"canvas": [document.width, document.height], "layers": entries},
                  output, ensure_ascii=False, indent=2)
        output.write("\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("clip", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        args.output.mkdir(parents=True, exist_ok=True)
        cels = args.output / "cel-reference-source.clip"
        leaves = args.output / "layer-reference-source.clip"
        mapping = args.output / "layer-reference-source.layers-proposed.json"
        for path in (cels, leaves, mapping):
            if path.exists():
                raise FileExistsError(f"Validation output already exists: {path}")
        with ClipDocument(args.clip) as document:
            expose_cels(document, cels)
            expose_leaves(document, leaves, mapping)
    except (KeyError, OSError, sqlite3.Error, ValueError) as exc:
        parser.exit(1, f"Could not prepare Clip Studio references: {exc}\n")
    print(f"Created {cels} and {leaves}.")
    print(f"Copy {mapping.name} to layers.json beside the exported LayerReferences folder.")


if __name__ == "__main__":
    main()
