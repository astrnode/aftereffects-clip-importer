"""Compare native Clip Studio PNG exports and After Effects Clip Importer PNGs as decoded RGBA8."""

import argparse
import json
import re
import sys
import unicodedata
from collections import Counter, defaultdict
from pathlib import Path

import numpy as np
from PIL import Image


def label(name):
    return unicodedata.normalize("NFC", str(name))


def insert(layers, key, path):
    if key in layers:
        raise ValueError(f"Ambiguous layer {' / '.join(key)}: {layers[key]} and {path}")
    layers[key] = path


def inventory(path, tracks):
    if path.is_dir():
        manifests = [file for name in ("manifest.json", "layers.json")
                     if (file := path / name).is_file()]
        if len(manifests) != 1:
            raise ValueError(f"Expected one manifest.json or layers.json in {path}")
        path = manifests[0]
    contents = json.loads(path.read_text(encoding="utf-8"))
    entries = {}
    if "tracks" in contents:
        for track in contents["tracks"]:
            name = label(track["name"])
            if tracks and name not in tracks:
                continue
            for cel in track["cels"]:
                insert(entries, (name, label(cel["name"])), path.parent / cel["file"])
    elif "layers" in contents:
        for layer in contents["layers"]:
            if "hierarchy" in layer:
                key = tuple(map(label, layer["hierarchy"]))
            else:
                key = (label(layer["track"]), label(layer["cel"]))
            if not key:
                raise ValueError(f"Missing layer hierarchy in {path}: {layer}")
            if not tracks or key[0] in tracks:
                insert(entries, key, path.parent / layer["file"])
    else:
        raise ValueError(f"Missing tracks or layers in {path}")
    return entries


def portable(value):
    return re.sub(r'[<>:"/\\|?*#%\x00-\x1f]', "_", value).strip(" .").casefold()


def name_variants(track, cel):
    names = {portable(cel)}
    number = re.fullmatch(r"([0-9]+)([^0-9]*)", cel)
    if number:
        digit, suffix = number.groups()
        names.update(portable(digit.lstrip("0").zfill(width) + suffix) for width in (1, 2, 3))
    names.update(f"{portable(track)}{separator}{name}" for name in tuple(names)
                 for separator in ("", "-", "_", " "))
    return names


def native_cels(directory, candidate, tracks):
    """Associate standard CSP export names with identities in the candidate manifest."""
    if any(len(key) != 2 for key in candidate):
        raise ValueError("A raw-layer reference needs a layers.json manifest with matching hierarchies")
    index = defaultdict(set)
    groups = {portable(key[0]) for key in candidate}
    for key, file in candidate.items():
        track, cel = key
        for stem in name_variants(track, cel) | {label(file.stem).casefold()}:
            index[portable(track), stem].add(key)
    entries, unmatched = {}, []
    for file in sorted(directory.rglob("*")):
        if file.suffix.casefold() != ".png" or not file.is_file():
            continue
        folder = portable(label(file.parent.name))
        stem = portable(label(file.stem))
        matches = index.get((folder, stem), set())
        if not matches:
            if not tracks or folder in groups:
                unmatched.append(str(file))
            continue
        if len(matches) > 1:
            # Prefer a literal filename over a numeric-padding or prefixed alias.
            literal = {key for key in matches if portable(key[1]) == stem}
            matches = literal or matches
        if len(matches) != 1:
            raise ValueError(f"Ambiguous Clip Studio PNG {file}; provide an explicit reference manifest")
        insert(entries, next(iter(matches)), file)
    return entries, unmatched


def rgba8(path):
    with path.open("rb") as source:
        header = source.read(25)
        if len(header) < 25 or header[:8] != b"\x89PNG\r\n\x1a\n" or header[24] > 8:
            raise ValueError(f"Expected a PNG with at most 8 bits per channel: {path}")
        source.seek(0)
        with Image.open(source) as image:
            return np.asarray(image.convert("RGBA"))


def metrics(reference, candidate):
    ref_alpha, candidate_alpha = reference[:, :, 3], candidate[:, :, 3]
    visible = (ref_alpha != 0) | (candidate_alpha != 0)
    visible_pixels = int(np.count_nonzero(visible))
    if np.array_equal(reference, candidate):
        return {
            "pixels": int(visible.size),
            "visible_pixels": visible_pixels,
            "different_rgba_pixels": 0,
            "different_alpha_pixels": 0,
            "different_visible_rgba_pixels": 0,
            "different_fully_transparent_rgb_pixels": 0,
            "max_abs_delta_rgba": [0, 0, 0, 0],
            "alpha_mae": 0.0,
            "visible_rgb_mae": 0.0,
        }
    changed = np.any(reference != candidate, axis=2)
    alpha_changed = ref_alpha != candidate_alpha
    changed_pixels = int(np.count_nonzero(changed))
    visible_changed = int(np.count_nonzero(changed & visible))
    delta = np.abs(reference.astype(np.int16) - candidate)
    return {
        "pixels": int(changed.size),
        "visible_pixels": visible_pixels,
        "different_rgba_pixels": changed_pixels,
        "different_alpha_pixels": int(np.count_nonzero(alpha_changed)),
        "different_visible_rgba_pixels": visible_changed,
        "different_fully_transparent_rgb_pixels": changed_pixels - visible_changed,
        "max_abs_delta_rgba": delta.max(axis=(0, 1)).tolist(),
        "alpha_mae": float(delta[:, :, 3].mean()),
        "visible_rgb_mae": float(delta[:, :, :3][visible].mean()) if visible_pixels else 0.0,
    }


def compare(reference, candidate, unmatched):
    results = []
    for key in sorted(reference.keys() | candidate.keys()):
        ref, actual = reference.get(key), candidate.get(key)
        row = {"identity": list(key), "reference": str(ref) if ref else None,
               "candidate": str(actual) if actual else None}
        results.append(row)
        if ref is None or not ref.is_file():
            row["status"] = "missing_reference"
            continue
        if actual is None or not actual.is_file():
            row["status"] = "missing_candidate"
            continue
        try:
            a, b = rgba8(ref), rgba8(actual)
        except (OSError, ValueError) as exc:
            row.update(status="read_error", error=str(exc))
            continue
        row.update(reference_size=list(a.shape[1::-1]), candidate_size=list(b.shape[1::-1]))
        if a.shape != b.shape:
            row["status"] = "dimension_mismatch"
            continue
        row.update(metrics(a, b))
        row["status"] = "different" if row["different_rgba_pixels"] else "exact"
    counts = Counter(row["status"] for row in results)
    summary = {
        "expected": len(results),
        "compared": counts["exact"] + counts["different"],
        "exact_rgba_layers": counts["exact"],
        "exact_alpha_layers": sum(row.get("different_alpha_pixels") == 0 for row in results),
        "exact_visible_rgba_layers": sum(row.get("different_visible_rgba_pixels") == 0 for row in results),
        "unmatched_reference_files": len(unmatched),
        "status_counts": dict(sorted(counts.items())),
    }
    for field in ("pixels", "visible_pixels", "different_rgba_pixels", "different_alpha_pixels",
                  "different_visible_rgba_pixels", "different_fully_transparent_rgb_pixels"):
        summary[field] = sum(row.get(field, 0) for row in results)
    return {"summary": summary, "unmatched_reference_files": unmatched, "layers": results}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path, help="CSP cel-export directory or comparison manifest")
    parser.add_argument("candidate", type=Path, help="After Effects Clip Importer package directory or manifest")
    parser.add_argument("--track", action="append", default=[], help="Compare only this track or top-level folder")
    parser.add_argument("--json", type=Path, help="Write machine-readable results to this path")
    args = parser.parse_args()

    try:
        tracks = {label(track) for track in args.track}
        candidate = inventory(args.candidate, tracks)
        if not candidate:
            raise ValueError("No candidate layers match the requested scope")
        if args.reference.is_dir() and not any((args.reference / name).exists()
                                                for name in ("manifest.json", "layers.json")):
            reference, unmatched = native_cels(args.reference, candidate, tracks)
        else:
            reference, unmatched = inventory(args.reference, tracks), []
        result = compare(reference, candidate, unmatched)
        if args.json:
            args.json.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    except (KeyError, OSError, TypeError, ValueError) as exc:
        parser.exit(2, f"Comparison failed: {exc}\n")

    summary = result["summary"]
    print(f"{summary['exact_rgba_layers']}/{summary['expected']} exact RGBA layers, "
          f"{summary['exact_alpha_layers']} exact alpha, "
          f"{summary['exact_visible_rgba_layers']} exact visible RGBA")
    for row in result["layers"]:
        if row["status"] == "exact":
            continue
        detail = row["status"]
        if detail == "different":
            detail = (f"{row['different_rgba_pixels']} differing pixels, "
                      f"{row['different_alpha_pixels']} alpha, "
                      f"{row['different_visible_rgba_pixels']} visible RGBA")
        elif detail == "dimension_mismatch":
            detail = f"dimension mismatch {row['reference_size']} vs {row['candidate_size']}"
        elif detail == "read_error":
            detail = row["error"]
        print(" / ".join(row["identity"]), detail, sep=" — ")
    for file in unmatched:
        print(f"Unmatched Clip Studio PNG: {file}")
    return int(summary["exact_rgba_layers"] != summary["expected"] or bool(unmatched))


if __name__ == "__main__":
    sys.exit(main())
