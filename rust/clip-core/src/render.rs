use crate::{
    document::{Document, Id, Layer},
    pixels::{Image, Rect, decode},
    vector,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    sync::Arc,
};

pub(crate) fn ae_blend(mode: i64) -> Option<&'static str> {
    Some(match mode {
        0 | 30 => "NORMAL",
        1 => "DARKEN",
        2 => "MULTIPLY",
        5 => "SUBTRACT",
        7 => "LIGHTEN",
        8 => "SCREEN",
        11 => "ADD",
        14 => "OVERLAY",
        16 => "HARD_LIGHT",
        21 => "DIFFERENCE",
        22 => "EXCLUSION",
        _ => return None,
    })
}

pub(crate) fn composite(back: &mut [u8], front: &[u8], blend: i64, opacity: f64) {
    let sa = (front[3] as f64 * opacity) as u32;
    if sa == 0 {
        return;
    }
    let da = u32::from(back[3]);
    if da == 0 || (sa == 255 && matches!(blend, 0 | 30)) {
        back[..3].copy_from_slice(&front[..3]);
        back[3] = sa as u8;
        return;
    }
    let alpha = sa * 255 + da * (255 - sa);
    if matches!(blend, 0 | 30) || ae_blend(blend).is_none() {
        let source_weight = sa * 255;
        let dest_weight = da * (255 - sa);
        for c in 0..3 {
            let rgb = u32::from(front[c]) * source_weight + u32::from(back[c]) * dest_weight;
            back[c] = ((rgb + alpha / 2) / alpha) as u8;
        }
    } else {
        for c in 0..3 {
            let b = f64::from(back[c]) / 255.0;
            let s = f64::from(front[c]) / 255.0;
            let mix = match blend {
                1 => b.min(s),
                2 => b * s,
                5 => b - s,
                7 => b.max(s),
                8 => b + s - b * s,
                11 => b + s,
                14 if b <= 0.5 => 2.0 * b * s,
                16 if s <= 0.5 => 2.0 * b * s,
                14 | 16 => 1.0 - 2.0 * (1.0 - b) * (1.0 - s),
                21 => (b - s).abs(),
                22 => b + s - 2.0 * b * s,
                _ => s,
            }
            .clamp(0.0, 1.0);
            let rgb = f64::from(sa * (255 - da)) * s
                + f64::from(sa * da) * mix
                + f64::from(da * (255 - sa)) * b;
            back[c] = (rgb * 255.0 / f64::from(alpha)).round() as u8;
        }
    }
    back[3] = ((alpha + 127) / 255) as u8;
}

fn merge(back: &mut Image, front: &Image, blend: i64, opacity: f64) {
    for (back, front) in back.pixels_mut().zip(front.pixels()) {
        composite(back, front, blend, opacity);
    }
}

pub struct Renderer {
    document: Arc<Document>,
    viewport: Rect,
    order: VecDeque<Id>,
    assets: HashMap<Id, Arc<Image>>,
    cache_count: usize,
    warnings: BTreeSet<String>,
}

impl Renderer {
    pub fn new(document: Arc<Document>, crop: bool) -> Result<Self> {
        let viewport = document.viewport(crop)?;
        Ok(Self::for_viewport(document, viewport))
    }

    pub fn camera_preview(document: Arc<Document>) -> Result<Self> {
        let viewport = document
            .camera_preview_viewport()
            .context("This timeline has no 2D camera to preview.")?;
        Ok(Self::for_viewport(document, viewport))
    }

    pub(crate) fn for_viewport(document: Arc<Document>, viewport: Rect) -> Self {
        let [width, height] = viewport.size();
        let cache_count = (192_000_000 / (width as usize * height as usize * 4)).clamp(1, 20);
        let warnings = document.metadata.warnings.clone();
        Self {
            document,
            viewport,
            order: VecDeque::new(),
            assets: HashMap::new(),
            cache_count,
            warnings,
        }
    }

    pub fn warnings(&self) -> &BTreeSet<String> {
        &self.warnings
    }

    pub(crate) fn viewport(&self) -> [i32; 4] {
        self.viewport.0
    }

    pub(crate) fn size(&self) -> [u32; 2] {
        self.viewport.size()
    }

    fn bitmap(&self, mipmap: Id, origin: [i64; 2]) -> Result<(Option<Image>, bool)> {
        if mipmap == 0 {
            return Ok((None, false));
        }
        let id = self
            .document
            .mipmaps
            .get(&mipmap)
            .context("Invalid CLIP render mipmap reference.")?;
        let Some(id) = id else {
            return Ok((None, false));
        };
        let screen = self
            .document
            .offscreens
            .get(id)
            .context("The CLIP render offscreen is missing.")?;
        if screen.attribute.is_empty() {
            return Ok((None, false));
        }
        let data = self
            .document
            .container
            .external(&screen.data, 256 * 1024 * 1024)?;
        let image = decode(
            &screen.attribute,
            data.as_deref(),
            self.viewport.relative_to(origin)?,
        )?;
        Ok((Some(image), data.is_some_and(|b| !b.is_empty())))
    }

    fn blend(&mut self, layer: &Layer) {
        if ae_blend(layer.blend).is_none() {
            self.warnings.insert(format!(
                "{}: blend mode {} is rendered as Normal.",
                layer.name, layer.blend
            ));
        }
    }

    pub fn layer(&mut self, id: i64) -> Result<Image> {
        self.draw_layer(id, true)
    }

    fn draw_layer(&mut self, id: Id, apply_opacity: bool) -> Result<Image> {
        let document = self.document.clone();
        let layer = document.layers.get(&id).context("Unknown CLIP layer.")?;
        let children = document
            .children
            .get(&id)
            .context("CLIP layer is outside the canvas tree.")?;
        let mut image = if let Some(color) = layer.paper {
            Image::solid(color, document.metadata.canvas, self.viewport)
        } else if children.is_empty() {
            let (image, rendered) = self
                .bitmap(layer.bitmap, layer.origin)
                .with_context(|| format!("Decode layer {}", layer.name))?;
            let mut image = image.unwrap_or_else(|| Image::blank(self.viewport.size()));
            if !rendered {
                let mut vector_drawn = false;
                if let Some(references) = document.vector_refs.get(&id) {
                    for reference in references
                        .iter()
                        .filter(|reference| document.container.contains(reference))
                    {
                        if let Some(data) = document
                            .container
                            .external(reference, 32 * 1024 * 1024)?
                            .filter(|b| !b.is_empty())
                        {
                            vector::draw(
                                &data,
                                self.viewport.relative_to(layer.vector_origin)?,
                                &mut image,
                            )
                            .with_context(|| format!("Draw vector layer {}", layer.name))?;
                            vector_drawn = true;
                        }
                    }
                }
                if vector_drawn {
                    self.warnings.insert(format!(
                        "{}: uncached vectors use an approximate round brush.",
                        layer.name
                    ));
                } else if layer.kind & 4096 != 0 || layer.text {
                    self.warnings.insert(format!(
                        "{}: layer rendering data is unavailable.",
                        layer.name
                    ));
                }
            }
            image
        } else {
            let mut composed = Image::blank(self.viewport.size());
            self.draw_children(&mut composed, children)?;
            if composed.is_empty() {
                let (cached, present) = self.bitmap(layer.bitmap, layer.origin)?;
                if present && let Some(cached) = cached {
                    composed = cached;
                }
            }
            composed
        };
        if layer.mask != 0
            && !layer.mask_disabled
            && let (Some(mask), _) = self.bitmap(layer.mask, layer.mask_origin)?
        {
            image.apply_mask(&mask);
        }
        if apply_opacity {
            image.opacity(layer.opacity);
        }
        Ok(image)
    }

    fn draw_children(&mut self, result: &mut Image, children: &[Id]) -> Result<()> {
        let doc = self.document.clone();
        let mut clip_alpha: Option<Vec<u8>> = None;
        let needs_clip_alpha = children.iter().any(|id| doc.layers[id].clipped);
        for &id in children {
            let layer = &doc.layers[&id];
            if !layer.visible || layer.draft {
                if !layer.clipped {
                    clip_alpha = None;
                }
                continue;
            }
            self.blend(layer);
            if layer.blend == 30
                && layer.opacity == 1.0
                && layer.mask == 0
                && !layer.clipped
                && !doc.children[&id].is_empty()
            {
                self.draw_children(result, &doc.children[&id])?;
                clip_alpha = None;
                continue;
            }
            if layer.clipped && clip_alpha.is_none() {
                continue;
            }
            let mut front = self.draw_layer(id, true)?;
            if layer.clipped {
                for (rgba, &mask) in front
                    .pixels_mut()
                    .zip(clip_alpha.as_deref().unwrap_or_default())
                {
                    rgba[3] = (u16::from(rgba[3]) * u16::from(mask) / 255) as u8;
                }
            } else if needs_clip_alpha {
                clip_alpha = Some(front.pixels().map(|pixel| pixel[3]).collect());
            }
            merge(result, &front, layer.blend, 1.0);
        }
        Ok(())
    }

    pub fn asset(&mut self, id: i64) -> Result<Arc<Image>> {
        self.order.retain(|other| *other != id);
        self.order.push_back(id);
        if let Some(asset) = self.assets.get(&id) {
            return Ok(asset.clone());
        }
        let is_cel = self
            .document
            .parents
            .get(&id)
            .is_some_and(|parent| self.document.layers[parent].animation);
        let asset = Arc::new(self.draw_layer(id, is_cel)?);
        self.assets.insert(id, asset.clone());
        if self.assets.len() > self.cache_count
            && let Some(oldest) = self.order.pop_front()
        {
            self.assets.remove(&oldest);
        }
        Ok(asset)
    }

    pub fn frame(&mut self, frame: i32) -> Result<Image> {
        let doc = self.document.clone();
        ensure!(
            (doc.metadata.start..doc.metadata.end).contains(&frame),
            "Frame is outside the CLIP timeline."
        );
        let mut image = Image::blank(self.viewport.size());
        for track in doc.metadata.tracks.iter().filter(|track| track.visible) {
            let insertion = track.exposures.partition_point(|span| span.start <= frame);
            if let Some(span) = insertion
                .checked_sub(1)
                .and_then(|index| track.exposures.get(index))
                && frame < span.end
            {
                let cel = self.asset(span.cel)?;
                merge(&mut image, &cel, track.blend, track.opacity);
            }
        }
        Ok(image)
    }
}

#[cfg(test)]
#[path = "tests/render.rs"]
mod tests;
