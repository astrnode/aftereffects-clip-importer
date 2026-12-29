import json
import re
import shutil
import tempfile
from pathlib import Path

from PIL import Image

from .format import ClipError
from .render import BLENDS, Renderer


def portable_name(name):
    name = re.sub(r'[<>:"/\\|?*#%\x00-\x1f]', "_", name).strip(" .")
    name = name.encode("utf-8")[:100].decode("utf-8", errors="ignore").rstrip(" .")
    if re.fullmatch(r"(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\..*)?", name, re.IGNORECASE):
        name = "_" + name
    return name or "Untitled"


def unique_name(name, identity, used):
    base = name
    if name.casefold() in used:
        name = f"{base}-{identity}"
        suffix = 2
        while name.casefold() in used:
            name = f"{base}-{identity}-{suffix}"
            suffix += 1
    used.add(name.casefold())
    return name


def export_package(document, destination, crop=False, *, import_scope=None, import_format="individualImages"):
    if import_scope not in (None, "visibleOnTimeline", "everything"):
        raise ClipError("Unknown import scope.")
    if import_format not in ("imageSequence", "individualImages"):
        raise ClipError("Unknown import format.")
    destination = Path(destination)
    if destination.exists():
        raise ClipError(f"Export folder already exists: {destination}")
    if not destination.parent.is_dir():
        raise ClipError(f"Export folder's parent does not exist: {destination.parent}")
    renderer = Renderer(document, crop)
    with tempfile.TemporaryDirectory(prefix=".clipbridge-", dir=destination.parent) as tmp:
        stage = Path(tmp) / "package"
        stage.mkdir()
        manifest = document.metadata()
        manifest.update({
            "version": 1, "size": list(renderer.size), "viewport": list(renderer.box),
            "importFormat": import_format, "tracks": [],
        })
        folders = set()
        for track in document.entries:
            cels = track["cels"]
            if import_scope == "visibleOnTimeline":
                if not track["visible"] or not track["exposures"]:
                    continue
                used = {span["cel"] for span in track["exposures"]}
                cels = [cel for cel in cels if cel["id"] in used]
            elif import_scope is None and not track["visible"] and track["kind"] == "static":
                continue
            output = dict(track, cels=[], aeBlend=BLENDS.get(track["blend"], ("NORMAL",))[0])
            manifest["tracks"].append(output)
            if not cels:
                continue
            group = unique_name(portable_name(track["name"]), track["id"], folders)
            folder = Path("footage") / group
            (stage / folder).mkdir(parents=True)
            spans = track["exposures"]
            sequence = import_format == "imageSequence" and track["kind"] == "animation" and bool(spans)
            files = set()
            for index, cel in enumerate(cels):
                if sequence:
                    filename = f"frame-{index:06}.png"
                else:
                    label = cel["name"].zfill(2) if cel["name"].isascii() and cel["name"].isdecimal() else cel["name"]
                    base = f"{group}-{portable_name(label)}" if track["kind"] == "animation" else group
                    filename = unique_name(base, cel["id"], files) + ".png"
                relative = folder / filename
                image = renderer.asset(cel["id"])
                image.save(stage / relative, compress_level=3)
                output["cels"].append(dict(cel, file=relative.as_posix(), empty=not image.getbbox()))
            if sequence:
                output["sequence"] = {}
                if len(cels) == 1 or any(left["end"] < right["start"] for left, right in zip(spans, spans[1:])):
                    blank = folder / f"frame-{len(cels):06}.png"
                    Image.new("RGBA", renderer.size).save(stage / blank, compress_level=3)
                    output["sequence"]["blank"] = blank.as_posix()
        manifest["warnings"] = sorted(document.warnings)
        (stage / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        template = Path(__file__).with_name("import_package.jsx").read_text(encoding="utf-8")
        script = template.replace("/*__CLIP_BRIDGE_DATA__*/ null", json.dumps(manifest, ensure_ascii=True), 1)
        (stage / "Import into After Effects.jsx").write_text(script, encoding="utf-8")
        # Reserve the final directory without replacing an existing export.
        destination.mkdir()
        try:
            for item in stage.iterdir():
                item.rename(destination / item.name)
        except BaseException:
            shutil.rmtree(destination)
            raise
    return manifest
