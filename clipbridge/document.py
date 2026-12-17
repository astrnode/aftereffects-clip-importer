import math
from bisect import bisect_right
from collections import defaultdict
from contextlib import closing
from dataclasses import dataclass
from itertools import groupby
from pathlib import Path

from .format import ClipError, Container, read_mixer
from .pixels import MAX_PIXELS


def uuid_key(value):
    if isinstance(value, bytes):
        return value.hex()
    return (value or "").replace("-", "").lower()


def is_visible(layer):
    return bool((layer.get("LayerVisibility", 1) or 0) & 1)


def opacity(layer):
    return (layer.get("LayerOpacity", 256) or 0) / 256


@dataclass(frozen=True)
class Action:
    start: float
    end: float
    motion_start: float
    motion_end: float
    points: tuple
    names: tuple

    def cel_at(self, tick):
        source = self.motion_start + (tick - self.start) * (
            (self.motion_end - self.motion_start) / (self.end - self.start)
        )
        index = bisect_right(self.points, source + 1e-5) - 1
        return self.names[index] if index >= 0 else None


def actions_for(root):
    for node in root.walk("ActionNodeClip"):
        sections = {child.name: child.fields() for child in node.children}
        bounds = tuple(sections.get(part, {}).get(mark)
                       for part in ("TimeClip", "MotionClip") for mark in ("Start", "End"))
        if any(not isinstance(value, (int, float)) or not math.isfinite(value) for value in bounds):
            raise ClipError("Invalid CLIP clip placement.")
        if bounds[1] <= bounds[0] or bounds[3] < bounds[2]:
            raise ClipError("Invalid CLIP clip range.")
        if sections.get("MotionBlend", {}).get("BlendEnable"):
            raise ClipError("Blended CLIP cel placements are unsupported.")
        curves = [item.fields() for item in node.walk("FCurve")
                  if item.properties.get("Type") == "ImageCelName"]
        if len(curves) > 1:
            raise ClipError("A CLIP clip contains multiple cel-selection curves.")
        points, names = (), ()
        if curves:
            points = curves[0].get("Frame", ())
            names = curves[0].get("Tag", ())
            if not isinstance(points, (list, tuple)) or not isinstance(names, (list, tuple)):
                raise ClipError("Invalid CLIP cel assignments.")
            if len(points) != len(names) or any(
                not isinstance(n, (int, float)) or not math.isfinite(n) for n in points
            ) or any(a > b for a, b in zip(points, points[1:])):
                raise ClipError("Invalid CLIP cel assignment times or names.")
        yield Action(*bounds, tuple(points), tuple(names))


class ClipDocument:
    def __init__(self, path, timeline_id=None):
        self.path = Path(path)
        self.container = Container(self.path)
        self.warnings = set()
        try:
            with closing(self.container.open_database()) as db:
                self._read(db, timeline_id)
        except BaseException:
            self.container.close()
            raise

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.container.close()

    def _read(self, db, timeline_id):
        tables = {row[0] for row in db.execute("SELECT name FROM sqlite_schema WHERE type='table'")}

        def rows(table):
            return [dict(row) for row in db.execute(f'SELECT * FROM "{table}"')] if table in tables else []

        def index(table):
            return {row["MainId"]: row for row in rows(table)}

        project = next(iter(rows("Project")), {})
        canvases = index("Canvas")
        if not canvases:
            raise ClipError("CLIP contains no canvas.")
        canvas_id = project.get("ProjectCanvas") or next(iter(canvases))
        canvas = canvases[canvas_id]
        self.width, self.height = int(canvas["CanvasWidth"]), int(canvas["CanvasHeight"])
        if min(self.width, self.height) <= 0 or self.width * self.height > MAX_PIXELS:
            raise ClipError("CLIP canvas dimensions exceed the supported size.")
        self.root = canvas["CanvasRootFolder"]
        self.layers = {key: row for key, row in index("Layer").items() if row["CanvasId"] == canvas_id}
        self.mipmaps, self.mip_info, self.offscreens = index("Mipmap"), index("MipmapInfo"), index("Offscreen")
        self.vector_refs = defaultdict(list)
        for vector in rows("VectorObjectList"):
            if vector.get("CanvasId") == canvas_id and vector.get("VectorData"):
                self.vector_refs[vector["LayerId"]].append(vector["VectorData"])
        self.children, self.parents = {}, {}
        if self.root not in self.layers:
            raise ClipError("CLIP canvas root layer is missing.")
        self._walk_layers(self.root)

        self.crop = None
        width, height = round(canvas.get("CropFrameWidth") or 0), round(canvas.get("CropFrameHeight") or 0)
        if min(width, height) > 0 and width * height <= MAX_PIXELS:
            x = round((self.width - width) / 2 + (canvas.get("CropFrameCropOffsetX") or 0))
            y = round((self.height - height) / 2 + (canvas.get("CropFrameCropOffsetY") or 0))
            self.crop = (x, y, x + width, y + height)

        timelines = index("TimeLine")
        bank = index("AnimationCutBank").get(project.get("ProjectCutBank"), {})
        if bank:
            timelines = {key: row for key, row in timelines.items() if row["BankId"] == bank["MainId"]}
        if not timelines:
            raise ClipError("CLIP contains no animation timeline.")
        self.timelines = [{"id": key, "name": row["TimeLineName"]} for key, row in timelines.items()]
        if timeline_id is None:
            timeline_id = bank.get("CurrentIndex") or bank.get("FirstTimeLine") or next(iter(timelines))
        if timeline_id not in timelines:
            raise ClipError(f"CLIP has no timeline with ID {timeline_id}.")
        timeline = timelines[timeline_id]
        self.timeline_id = timeline_id
        self.timeline_name = timeline["TimeLineName"]
        self.fps = timeline["FrameRate"]
        start, end = timeline["StartFrame"], timeline["EndFrame"]
        if not all(isinstance(n, (int, float)) and math.isfinite(n) for n in (self.fps, start, end)):
            raise ClipError("CLIP contains invalid timeline timing.")
        if not (1 <= self.fps <= 99 and int(start) == start and int(end) == end and 0 < end - start <= 100_000):
            raise ClipError("CLIP timeline duration or frame rate exceeds the supported range.")
        self.start, self.end = int(start), int(end)
        self.current = min(max(round(timeline.get("CurrentFrame") or 0), self.start), self.end - 1)
        self.actions = {}
        track_rows = index("Track")
        by_uuid = {uuid_key(self.layers[layer_id].get("LayerUuid")): layer_id for layer_id in self.children}
        track_id, seen = timeline["FirstTrack"], set()
        while track_id:
            track = track_rows.get(track_id)
            if not track or track_id in seen:
                raise ClipError("Invalid CLIP timeline track chain.")
            seen.add(track_id)
            layer_id = by_uuid.get(uuid_key(track.get("LayerUuidWithTrack")))
            kind = track["TrackKind"]
            if layer_id and kind in (1000, 2000, 2001, 2003, 2005):
                root = read_mixer(self.container, track)
                self.actions[layer_id] = tuple(sorted(actions_for(root), key=lambda action: action.start))
                if next((curve for curve in root.walk("FCurve")
                         if curve.properties.get("Type") != "ImageCelName"), None):
                    name = self.layers[layer_id]["LayerName"]
                    self.warnings.add(f"{name}: transform or opacity keyframes are omitted.")
            elif kind == 4001:
                self.warnings.add("Audio tracks are omitted.")
            track_id = track["TrackNextIndex"]

        self.entries = []
        self._make_entries(self.root, [], True, 1.0)
        if not any(entry["kind"] == "animation" for entry in self.entries):
            raise ClipError("CLIP contains no animation folders.")

    def _walk_layers(self, layer_id, depth=0):
        if depth > 64:
            raise ClipError("CLIP layer folder nesting is too deep.")
        if layer_id not in self.layers or layer_id in self.children:
            raise ClipError("Invalid CLIP layer tree reference.")
        self.children[layer_id] = children = []
        child = self.layers[layer_id].get("LayerFirstChildIndex")
        while child:
            self.parents[child] = layer_id
            self._walk_layers(child, depth + 1)
            children.append(child)
            child = self.layers[child].get("LayerNextIndex")

    def _active_actions(self, layer_id, tick):
        return [action for action in self.actions.get(layer_id, ()) if action.start <= tick < action.end]

    def _inside_parent_clips(self, ancestors, tick):
        return all(layer_id not in self.actions or bool(self._active_actions(layer_id, tick))
                   for layer_id in ancestors)

    def _make_entries(self, layer_id, ancestors, visible, inherited_opacity):
        layer = self.layers[layer_id]
        name = layer.get("LayerName") or "Untitled"
        visible = visible and is_visible(layer)
        alpha = inherited_opacity * opacity(layer)
        children = self.children[layer_id]
        blend = layer.get("LayerComposite") or 0
        kind = layer.get("LayerType") or 0
        if layer.get("AnimationFolder"):
            by_name = {}
            cels = []
            for child in children:
                label = self.layers[child].get("LayerName") or "Untitled"
                by_name.setdefault(label, child)
                cels.append({"id": child, "name": label})
            exposures = self._spans(layer_id, ancestors, by_name)
            self.entries.append({"id": layer_id, "name": name, "kind": "animation", "cels": cels,
                                 "visible": visible, "opacity": alpha, "blend": blend, "exposures": exposures})
            return
        if children or layer_id == self.root:
            if layer_id != self.root and (blend not in (0, 30) or layer.get("LayerLayerMaskMipmap")):
                self.warnings.add(f"{name}: effects on a parent folder are omitted.")
            for child in children:
                self._make_entries(child, [*ancestors, layer_id], visible, alpha)
        elif visible and kind != 800 and not layer.get("DraftLayer"):
            self.entries.append({"id": layer_id, "name": name, "kind": "static", "visible": True,
                                 "opacity": alpha, "blend": blend, "cels": [{"id": layer_id, "name": name}],
                                 "exposures": self._spans(layer_id, ancestors)})

    def _spans(self, layer_id, ancestors, by_name=None):
        def source(frame):
            tick = frame * 60 / self.fps
            if not self._inside_parent_clips(ancestors, tick):
                return None
            actions = self._active_actions(layer_id, tick)
            if by_name is None:
                return layer_id if layer_id not in self.actions or actions else None
            if not actions:
                return None
            tag = actions[-1].cel_at(tick)
            if tag and tag not in by_name:
                self.warnings.add(f"{self.layers[layer_id]['LayerName']}: missing drawing {tag!r}.")
            return by_name.get(tag)

        spans, start = [], self.start
        for asset, frames in groupby(range(self.start, self.end), key=source):
            end = start + sum(1 for _ in frames)
            if asset is not None:
                spans.append({"cel": asset, "start": start, "end": end})
            start = end
        return spans

    def viewport(self, crop=False):
        if crop and not self.crop:
            raise ClipError("This CLIP has no animation output frame.")
        return self.crop if crop else (0, 0, self.width, self.height)

    def metadata(self):
        return {
            "name": self.path.stem, "canvas": [self.width, self.height],
            "crop": self.crop, "timeline": self.timeline_name, "timelineId": self.timeline_id,
            "timelines": self.timelines, "fps": self.fps, "start": self.start, "end": self.end,
            "current": self.current, "tracks": self.entries, "warnings": sorted(self.warnings),
        }
