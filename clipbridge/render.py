from collections import OrderedDict

import numpy as np
from PIL import Image, ImageChops

from .document import is_visible, opacity
from .format import ClipError
from .pixels import decode_offscreen
from .vectors import render_vectors


BLENDS = {
    1: ("DARKEN", np.minimum), 2: ("MULTIPLY", np.multiply),
    5: ("SUBTRACT", lambda b, s: b - s), 7: ("LIGHTEN", np.maximum),
    8: ("SCREEN", lambda b, s: b + s - b * s), 11: ("ADD", np.add),
    14: ("OVERLAY", lambda b, s: np.where(b <= 0.5, 2 * b * s, 1 - 2 * (1 - b) * (1 - s))),
    16: ("HARD_LIGHT", lambda b, s: np.where(s <= 0.5, 2 * b * s, 1 - 2 * (1 - b) * (1 - s))),
    21: ("DIFFERENCE", lambda b, s: np.abs(b - s)),
    22: ("EXCLUSION", lambda b, s: b + s - 2 * b * s),
}


def merge(back, front, blend):
    box = front.getbbox()
    if not box:
        return
    if blend not in BLENDS:
        back.alpha_composite(front.crop(box), box[:2])
        return
    backdrop = np.asarray(back.crop(box), dtype=np.float32) / 255
    source = np.asarray(front.crop(box), dtype=np.float32) / 255
    b, s = backdrop[:, :, :3], source[:, :, :3]
    ab, af = backdrop[:, :, 3:], source[:, :, 3:]
    alpha = af + ab * (1 - af)
    mixed = np.clip(BLENDS[blend][1](b, s), 0, 1)
    rgb = (1 - ab) * af * s + ab * af * mixed + (1 - af) * ab * b
    rgb = np.divide(rgb, alpha, out=np.zeros_like(rgb), where=alpha != 0)
    rgba = np.rint(np.concatenate((rgb, alpha), axis=2) * 255).astype(np.uint8)
    back.paste(Image.fromarray(rgba), box[:2])


def apply_opacity(image, value):
    if value != 1:
        table = [max(0, min(255, int(n * value))) for n in range(256)]
        image.putalpha(image.getchannel("A").point(table))


class Renderer:
    def __init__(self, document, crop=False):
        self.document = document
        self.box = document.viewport(crop)
        self.size = (self.box[2] - self.box[0], self.box[3] - self.box[1])
        self.cache = OrderedDict()

    def blank(self):
        return Image.new("RGBA", self.size)

    def _offscreen(self, layer, mask=False):
        doc = self.document
        key = "LayerLayerMaskMipmap" if mask else "LayerRenderMipmap"
        mip_id = layer.get(key)
        if not mip_id:
            return None, False
        try:
            mip = doc.mipmaps[mip_id]
            info = doc.mip_info[mip["BaseMipmapInfo"]]
            if info["ThisScale"] != 100:
                return None, False
            offscreen = doc.offscreens[info["Offscreen"]]
        except KeyError as exc:
            raise ClipError(f"{layer['LayerName']}: invalid render mipmap reference.") from exc
        attribute, ref = offscreen["Attribute"], offscreen["BlockData"]
        data = doc.container.read_external(ref, 256 * 1024 * 1024)
        if not attribute:
            return None, False
        offsets = ("LayerMaskOffset", "LayerMaskOffscrOffset") if mask else (
            "LayerOffset", "LayerRenderOffscrOffset",
        )
        x, y = (sum(layer.get(field + axis) or 0 for field in offsets) for axis in ("X", "Y"))
        box = (self.box[0] - x, self.box[1] - y, self.box[2] - x, self.box[3] - y)
        return decode_offscreen(attribute, data, box), data is not None

    def _blend(self, layer):
        mode = layer.get("LayerComposite") or 0
        if mode not in BLENDS and mode not in (0, 30):
            self.document.warnings.add(f"{layer['LayerName']}: blend mode {mode} is rendered as Normal.")
        return mode

    def _layer(self, layer_id, *, apply_layer_opacity=True):
        doc = self.document
        layer = doc.layers[layer_id]
        children = doc.children[layer_id]
        kind = layer.get("LayerType") or 0
        if children:
            image = self.blank()
            self._draw_children(image, children)
            if not image.getbbox():
                cached, present = self._offscreen(layer)
                if present and cached.mode == "RGBA":
                    image = cached
        else:
            image, present = self._offscreen(layer)
            if image is None or image.mode != "RGBA":
                image = self.blank()
            if not present:
                refs = [blob for ref in doc.vector_refs[layer_id]
                        if (blob := doc.container.read_external(ref, 32 * 1024 * 1024))]
                if refs:
                    doc.warnings.add(f"{layer['LayerName']}: uncached vectors use an approximate round brush.")
                    x, y = (layer.get("LayerOffset" + axis) or 0 for axis in ("X", "Y"))
                    box = (self.box[0] - x, self.box[1] - y, self.box[2] - x, self.box[3] - y)
                    for blob in refs:
                        render_vectors(blob, box, image)
                elif kind & 4096 or layer.get("TextLayerString"):
                    doc.warnings.add(f"{layer['LayerName']}: layer rendering data is unavailable.")
        if layer.get("LayerLayerMaskMipmap") and not (layer.get("LayerMasking") or 0) & 2:
            mask, _ = self._offscreen(layer, mask=True)
            if mask is not None:
                if mask.mode != "L":
                    mask = mask.getchannel("A")
                image.putalpha(ImageChops.multiply(image.getchannel("A"), mask))
        if apply_layer_opacity:
            apply_opacity(image, opacity(layer))
        return image

    def _draw_children(self, result, children):
        clip_alpha = None
        for child in children:
            layer = self.document.layers[child]
            if not is_visible(layer) or layer.get("DraftLayer"):
                if not layer.get("LayerClip"):
                    clip_alpha = None
                continue
            if self._blend(layer) == 30 and opacity(layer) == 1 and self.document.children[child] and not (
                layer.get("LayerClip") or layer.get("LayerLayerMaskMipmap")
            ):
                self._draw_children(result, self.document.children[child])
                clip_alpha = None
                continue
            image = self._layer(child)
            if not layer.get("LayerClip"):
                clip_alpha = image.getchannel("A")
            elif clip_alpha is None:
                continue
            else:
                image.putalpha(ImageChops.multiply(image.getchannel("A"), clip_alpha))
            merge(result, image, self._blend(layer))

    def asset(self, layer_id):
        if layer_id not in self.cache:
            parent = self.document.parents.get(layer_id)
            is_cel = self.document.layers.get(parent, {}).get("AnimationFolder")
            image = self._layer(layer_id, apply_layer_opacity=bool(is_cel))
            self.cache[layer_id] = image
            # Bound the live cel buffers when scrubbing large canvases.
            budget = max(1, min(16, 192_000_000 // (self.size[0] * self.size[1] * 4)))
            if len(self.cache) > budget:
                self.cache.popitem(last=False)
        self.cache.move_to_end(layer_id)
        return self.cache[layer_id]

    def frame(self, frame, only=None):
        if not self.document.start <= frame < self.document.end:
            raise ClipError("Frame lies outside the CLIP timeline.")
        image = self.blank()
        for track in self.document.entries:
            if (only is None and not track["visible"]) or (only is not None and only != track["id"]):
                continue
            cel_id = next((x["cel"] for x in track["exposures"] if x["start"] <= frame < x["end"]), None)
            if cel_id is not None:
                cel = self.asset(cel_id)
                if track["opacity"] != 1:
                    cel = cel.copy()
                    apply_opacity(cel, track["opacity"])
                merge(image, cel, track["blend"])
        return image
