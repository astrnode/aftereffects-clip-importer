use crate::{
    camera::{Camera, CameraFrame},
    container::Container,
    pixels::Rect,
    timeline::{Action, read_actions, read_camera_actions},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, types::Value};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
};

pub(crate) type Id = i64;
type Index<T> = BTreeMap<Id, T>;

#[derive(Clone, Serialize)]
pub struct Cel {
    pub id: Id,
    pub name: String,
}

#[derive(Clone, Serialize)]
pub struct Span {
    pub cel: Id,
    pub start: i32,
    pub end: i32,
}

#[derive(Clone, Serialize)]
pub struct Track {
    pub id: Id,
    pub name: String,
    pub kind: &'static str,
    pub visible: bool,
    pub opacity: f64,
    pub blend: i64,
    pub cels: Vec<Cel>,
    pub exposures: Vec<Span>,
}

#[derive(Clone, Serialize)]
pub struct Timeline {
    id: Id,
    name: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    pub name: String,
    pub canvas: [u32; 2],
    pub crop: Option<[i32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera_size: Option<[u32; 2]>,
    pub timeline: String,
    pub timeline_id: Id,
    pub timelines: Vec<Timeline>,
    pub fps: f64,
    pub start: i32,
    pub end: i32,
    pub current: i32,
    pub tracks: Vec<Track>,
    pub warnings: BTreeSet<String>,
}

#[derive(Debug)]
pub(crate) struct Layer {
    pub id: Id,
    pub name: String,
    pub kind: i64,
    pub next: Id,
    pub first_child: Id,
    pub visible: bool,
    pub opacity: f64,
    pub blend: i64,
    pub clipped: bool,
    pub draft: bool,
    pub animation: bool,
    pub folder: bool,
    pub bitmap: Id,
    pub mask: Id,
    pub mask_disabled: bool,
    pub origin: [i64; 2],
    pub mask_origin: [i64; 2],
    pub vector_origin: [i64; 2],
    pub uuid: String,
    pub text: bool,
    pub paper: Option<[u8; 4]>,
    camera_snapshot: Vec<u8>,
}

impl Layer {
    fn from(row: &RowData) -> Self {
        Self {
            id: row.int("MainId"),
            name: row.text("LayerName", "Untitled"),
            kind: row.int("LayerType"),
            next: row.int("LayerNextIndex"),
            first_child: row.int("LayerFirstChildIndex"),
            visible: row.int_or("LayerVisibility", 1) & 1 != 0,
            opacity: row.int_or("LayerOpacity", 256).clamp(0, 256) as f64 / 256.0,
            blend: row.int("LayerComposite"),
            clipped: row.int("LayerClip") != 0,
            draft: row.int("DraftLayer") != 0,
            animation: row.int("AnimationFolder") != 0,
            folder: row.int("LayerFolder") & 1 != 0,
            bitmap: row.int("LayerRenderMipmap"),
            mask: row.int("LayerLayerMaskMipmap"),
            mask_disabled: row.int("LayerMasking") & 2 != 0,
            origin: [
                row.int("LayerOffsetX")
                    .saturating_add(row.int("LayerRenderOffscrOffsetX")),
                row.int("LayerOffsetY")
                    .saturating_add(row.int("LayerRenderOffscrOffsetY")),
            ],
            mask_origin: [
                row.int("LayerMaskOffsetX")
                    .saturating_add(row.int("LayerMaskOffscrOffsetX")),
                row.int("LayerMaskOffsetY")
                    .saturating_add(row.int("LayerMaskOffscrOffsetY")),
            ],
            vector_origin: [row.int("LayerOffsetX"), row.int("LayerOffsetY")],
            uuid: row.uuid("LayerUuid"),
            text: !row.bytes("TextLayerString").is_empty()
                || !row.bytes("TextLayerStringArray").is_empty(),
            camera_snapshot: row.bytes("Camera2DResizableImageInfo").to_vec(),
            paper: (row.int("LayerType") & !2 == 1584 && row.int("DrawColorEnable") != 0).then(
                || {
                    [
                        (row.int("DrawColorMainRed") as u32 >> 24) as u8,
                        (row.int("DrawColorMainGreen") as u32 >> 24) as u8,
                        (row.int("DrawColorMainBlue") as u32 >> 24) as u8,
                        255,
                    ]
                },
            ),
        }
    }
}

pub(crate) struct Offscreen {
    pub attribute: Vec<u8>,
    pub data: Vec<u8>,
}

pub struct Document {
    pub path: PathBuf,
    pub metadata: Metadata,
    pub(crate) container: Container,
    pub(crate) root: Id,
    pub(crate) layers: Index<Layer>,
    pub(crate) children: Index<Vec<Id>>,
    pub(crate) parents: Index<Id>,
    pub(crate) offscreens: Index<Offscreen>,
    pub(crate) mipmaps: Index<Option<Id>>,
    pub(crate) vector_refs: Index<Vec<Vec<u8>>>,
    pub(crate) camera: Option<Camera>,
}

impl Document {
    pub fn open(path: impl AsRef<Path>, timeline: Option<i64>) -> Result<Self> {
        let path = path.as_ref();
        let container = Container::open(path)?;
        let doc = container.with_database(|db| read_document(db, &container, path, timeline))?;
        Ok(Self {
            path: path.to_owned(),
            metadata: doc.metadata,
            container,
            root: doc.root,
            layers: doc.layers,
            children: doc.children,
            parents: doc.parents,
            offscreens: doc.offscreens,
            mipmaps: doc.mipmaps,
            vector_refs: doc.vector_refs,
            camera: doc.camera,
        })
    }

    pub(crate) fn viewport(&self, crop: bool) -> Result<Rect> {
        let [w, h] = self.metadata.canvas;
        if crop {
            let bounds = self
                .metadata
                .crop
                .context("This document has no fixed output crop.")?;
            return Ok(Rect::new(bounds));
        }
        Ok(Rect::new([0, 0, w as i32, h as i32]))
    }

    pub(crate) fn camera_preview_viewport(&self) -> Option<Rect> {
        self.camera
            .as_ref()?
            .artwork_viewport(self.metadata.canvas)
            .ok()
            .or_else(|| self.viewport(false).ok())
    }

    /// Camera corners in clockwise order, normalized to the camera preview image.
    pub fn camera_outline(&self, frame: i32) -> Option<[[f64; 2]; 4]> {
        let camera = self.camera.as_ref()?;
        let sample = self.camera_frame(frame)?;
        let viewport = self.camera_preview_viewport()?;
        let [x0, y0, _, _] = viewport.0;
        let [width, height] = viewport.size();
        Some(sample.outline(camera.size).map(|[x, y]| {
            [
                (x - f64::from(x0)) / f64::from(width),
                (y - f64::from(y0)) / f64::from(height),
            ]
        }))
    }

    pub(crate) fn camera_frame(&self, frame: i32) -> Option<&CameraFrame> {
        let index = usize::try_from(frame.checked_sub(self.metadata.start)?).ok()?;
        self.camera.as_ref()?.frames.get(index)
    }

    pub(crate) fn layer_visible(&self, id: Id) -> bool {
        is_visible(&self.layers, &self.parents, id)
    }

    pub(crate) fn is_inside(&self, id: Id, ancestor: Id) -> bool {
        std::iter::successors(self.parents.get(&id), |&&parent| self.parents.get(&parent))
            .any(|&parent| parent == ancestor)
    }

    pub(crate) fn layer_path(&self, mut id: Id) -> Vec<String> {
        let mut names = Vec::new();
        while id != self.root {
            names.push(self.layers[&id].name.clone());
            let Some(parent) = self.parents.get(&id) else {
                break;
            };
            id = *parent;
        }
        names.reverse();
        names
    }
}

struct DocumentParts {
    metadata: Metadata,
    root: Id,
    layers: Index<Layer>,
    children: Index<Vec<Id>>,
    parents: Index<Id>,
    offscreens: Index<Offscreen>,
    mipmaps: Index<Option<Id>>,
    vector_refs: Index<Vec<Vec<u8>>>,
    camera: Option<Camera>,
}

fn is_visible(layers: &Index<Layer>, parents: &Index<Id>, mut id: Id) -> bool {
    loop {
        if !layers[&id].visible {
            return false;
        }
        match parents.get(&id) {
            Some(parent) => id = *parent,
            None => return true,
        }
    }
}

fn read_document(
    db: &Connection,
    container: &Container,
    path: &Path,
    requested: Option<Id>,
) -> Result<DocumentParts> {
    let tables = db
        .prepare("SELECT name FROM sqlite_schema WHERE type='table'")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    let table = |name: &str| -> Result<Index<RowData>> {
        if !tables.contains(name) {
            return Ok(Index::new());
        }
        let mut statement = db.prepare(&format!("SELECT * FROM \"{name}\""))?;
        let columns: Vec<_> = statement
            .column_names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let rows = statement.query_map([], |row| {
            columns
                .iter()
                .enumerate()
                .map(|(i, name)| Ok((name.clone(), row.get::<_, Value>(i)?)))
                .collect::<rusqlite::Result<HashMap<_, _>>>()
                .map(RowData)
        })?;
        rows.map(|row| row.map(|data| (data.int("MainId"), data)))
            .collect::<rusqlite::Result<_>>()
            .map_err(Into::into)
    };

    let project = table("Project")?.into_values().next().unwrap_or_default();
    let canvases = table("Canvas")?;
    let canvas_id = match project.int("ProjectCanvas") {
        0 => *canvases
            .keys()
            .next()
            .context("The CLIP document has no canvas.")?,
        id => id,
    };
    let canvas = canvases
        .get(&canvas_id)
        .context("The CLIP canvas is missing.")?;
    let (width, height) = (canvas.number("CanvasWidth"), canvas.number("CanvasHeight"));
    ensure!(
        width.is_finite()
            && height.is_finite()
            && width >= 1.0
            && height >= 1.0
            && width * height <= 64_000_000.0,
        "CLIP canvas dimensions exceed the supported range."
    );
    let root = canvas.int("CanvasRootFolder");
    let layers: Index<_> = table("Layer")?
        .into_iter()
        .filter(|(_, row)| row.int("CanvasId") == canvas_id)
        .map(|(id, row)| (id, Layer::from(&row)))
        .collect();
    let mut children = Index::new();
    let mut parents = Index::new();
    read_tree(root, 0, &layers, &mut children, &mut parents)?;

    let offscreens = table("Offscreen")?
        .into_iter()
        .filter(|(_, row)| row.int("CanvasId") == canvas_id)
        .map(|(id, row)| {
            (
                id,
                Offscreen {
                    attribute: row.bytes("Attribute").to_vec(),
                    data: row.bytes("BlockData").to_vec(),
                },
            )
        })
        .collect();
    let mip_info = table("MipmapInfo")?;
    let mipmaps = table("Mipmap")?
        .into_iter()
        .map(|(id, row)| {
            let screen = mip_info
                .get(&row.int("BaseMipmapInfo"))
                .filter(|info| info.number("ThisScale") == 100.0)
                .map(|info| info.int("Offscreen"));
            (id, screen)
        })
        .collect();
    let mut vector_refs = Index::<Vec<_>>::new();
    for vector in table("VectorObjectList")?
        .values()
        .filter(|row| row.int("CanvasId") == canvas_id)
    {
        let id = vector.int("LayerId");
        let reference = vector.bytes("VectorData");
        if !reference.is_empty() {
            vector_refs.entry(id).or_default().push(reference.to_vec());
        }
    }

    let crop_width = canvas.number("CropFrameWidth").round();
    let crop_height = canvas.number("CropFrameHeight").round();
    let x = ((width - crop_width) / 2.0 + canvas.number("CropFrameCropOffsetX")).round();
    let y = ((height - crop_height) / 2.0 + canvas.number("CropFrameCropOffsetY")).round();
    let crop = if crop_width >= 1.0
        && crop_height >= 1.0
        && crop_width * crop_height <= 64_000_000.0
        && x.abs() <= 100_000_000.0
        && y.abs() <= 100_000_000.0
    {
        Some([
            x as i32,
            y as i32,
            (x + crop_width) as i32,
            (y + crop_height) as i32,
        ])
    } else {
        None
    };

    let bank_id = project.int("ProjectCutBank");
    let banks = table("AnimationCutBank")?;
    let bank = banks.get(&bank_id);
    let mut timeline_rows = table("TimeLine")?;
    if bank.is_some() {
        timeline_rows.retain(|_, row| row.int("BankId") == bank_id);
    }
    let timelines: Vec<_> = timeline_rows
        .iter()
        .map(|(&id, row)| Timeline {
            id,
            name: row.text("TimeLineName", "Timeline"),
        })
        .collect();
    let timeline_id = requested
        .or_else(|| {
            bank.into_iter()
                .flat_map(|row| [row.int("CurrentIndex"), row.int("FirstTimeLine")])
                .find(|id| timeline_rows.contains_key(id))
        })
        .or_else(|| timeline_rows.keys().next().copied())
        .unwrap_or(0);
    let mut warnings = BTreeSet::new();
    let canvas_size = [width as u32, height as u32];
    let mut visible_cameras = children
        .keys()
        .copied()
        .filter(|&id| layers[&id].kind == 512 && is_visible(&layers, &parents, id));
    let camera_id = match (visible_cameras.next(), visible_cameras.next()) {
        (Some(id), None) => Some(id),
        (_, Some(_)) => {
            warnings.insert(
                "Camera motion is omitted because the CLIP has multiple visible 2D camera folders."
                    .to_owned(),
            );
            None
        }
        _ => None,
    };
    let mut camera_actions = Ok(Vec::new());
    let (start, end, current, fps, timeline_name, actions) = if timeline_id == 0
        && timelines.is_empty()
    {
        (0, 1, 0, 24.0, "Still image".to_owned(), Index::new())
    } else {
        let timeline = timeline_rows
            .get(&timeline_id)
            .context("The selected CLIP timeline is missing.")?;
        let (start, end, fps) = (
            timeline.number("StartFrame"),
            timeline.number("EndFrame"),
            timeline.number("FrameRate"),
        );
        ensure!(
            (1.0..=99.0).contains(&fps)
                && start.fract() == 0.0
                && end.fract() == 0.0
                && start.abs() < 10_000_000.0
                && (1.0..=100_000.0).contains(&(end - start)),
            "CLIP timeline timing exceeds the supported range."
        );
        let start = start as i32;
        let end = end as i32;
        let current = (timeline.number("CurrentFrame").round() as i32).clamp(start, end - 1);
        let by_uuid: HashMap<_, _> = children
            .keys()
            .filter(|id| !layers[id].uuid.is_empty())
            .map(|&id| (layers[&id].uuid.as_str(), id))
            .collect();
        let track_rows = table("Track")?;
        let mut track_id = timeline.int("FirstTrack");
        let mut seen = HashSet::new();
        let mut actions = Index::new();
        while track_id != 0 {
            ensure!(
                seen.insert(track_id),
                "The CLIP timeline track chain is cyclic."
            );
            let row = track_rows
                .get(&track_id)
                .context("A CLIP timeline track is missing.")?;
            track_id = row.int("TrackNextIndex");
            let kind = row.int("TrackKind");
            if kind == 4001 {
                warnings.insert("Audio tracks are omitted.".to_owned());
            }
            if let Some(&id) = by_uuid.get(row.uuid("LayerUuidWithTrack").as_str())
                && matches!(kind, 1000 | 2000 | 2001 | 2003 | 2005)
            {
                let reference = row.bytes("TrackActionMixer");
                let size = usize::try_from(row.int("TrackActionMixerSize"))?;
                if kind == 2005 && Some(id) == camera_id {
                    camera_actions = read_camera_actions(container, reference, size);
                    if let Ok(poses) = &camera_actions {
                        if poses.iter().any(|pose| pose.has_opacity_keys) {
                            warnings.insert(format!(
                                "{}: animated camera-folder opacity is omitted.",
                                layers[&id].name
                            ));
                        }
                        if !poses.is_empty() {
                            actions.insert(id, poses.iter().map(|pose| pose.placement()).collect());
                        }
                        continue;
                    }
                }
                let (placements, other_curves) = read_actions(container, reference, size)
                    .with_context(|| format!("Read timeline track {}", layers[&id].name))?;
                actions.insert(id, placements);
                if other_curves && Some(id) != camera_id {
                    warnings.insert(format!(
                        "{}: transform or opacity keyframes are omitted.",
                        layers[&id].name
                    ));
                }
            }
        }
        (
            start,
            end,
            current,
            fps,
            timeline.text("TimeLineName", "Timeline"),
            actions,
        )
    };

    let camera = camera_id.and_then(|id| {
        let layer = &layers[&id];
        match camera_actions.and_then(|actions| {
            Camera::read(
                id,
                &layer.camera_snapshot,
                crop,
                canvas_size,
                start..end,
                fps,
                &actions,
            )
        }) {
            Ok(camera) => Some(camera),
            Err(error) => {
                warnings.insert(format!(
                    "{}: camera motion is omitted. {error:#}",
                    layer.name
                ));
                None
            }
        }
    });

    let mut builder = Tracks {
        start,
        end,
        fps,
        layers: &layers,
        children: &children,
        actions: &actions,
        tracks: Vec::new(),
        warnings,
    };
    builder.add(root, &mut Vec::new(), true, 1.0);
    let Tracks {
        tracks, warnings, ..
    } = builder;
    let metadata = Metadata {
        name: path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled")
            .to_owned(),
        canvas: canvas_size,
        crop,
        camera_size: camera.as_ref().map(|camera| camera.size),
        timeline: timeline_name,
        timeline_id,
        timelines,
        fps,
        start,
        end,
        current,
        tracks,
        warnings,
    };
    Ok(DocumentParts {
        metadata,
        root,
        layers,
        children,
        parents,
        offscreens,
        mipmaps,
        vector_refs,
        camera,
    })
}

fn read_tree(
    id: Id,
    depth: usize,
    layers: &Index<Layer>,
    children: &mut Index<Vec<Id>>,
    parents: &mut Index<Id>,
) -> Result<()> {
    ensure!(depth <= 64, "CLIP layer nesting is too deep.");
    let layer = layers
        .get(&id)
        .context("A CLIP layer tree reference is missing.")?;
    ensure!(
        children.insert(id, Vec::new()).is_none(),
        "The CLIP layer tree is cyclic or has shared children."
    );
    let mut child = layer.first_child;
    while child != 0 {
        parents.insert(child, id);
        read_tree(child, depth + 1, layers, children, parents)?;
        children.get_mut(&id).unwrap().push(child);
        child = layers[&child].next;
    }
    Ok(())
}

struct Tracks<'a> {
    start: i32,
    end: i32,
    fps: f64,
    layers: &'a Index<Layer>,
    children: &'a Index<Vec<Id>>,
    actions: &'a Index<Vec<Action>>,
    tracks: Vec<Track>,
    warnings: BTreeSet<String>,
}

impl Tracks<'_> {
    fn add(&mut self, id: Id, ancestors: &mut Vec<Id>, visible: bool, opacity: f64) {
        let layer = &self.layers[&id];
        let visible = visible && layer.visible;
        let opacity = opacity * layer.opacity;
        let children = &self.children[&id];
        if layer.animation {
            let mut by_name = BTreeMap::new();
            let cels: Vec<_> = children
                .iter()
                .map(|&id| {
                    let name = self.layers[&id].name.clone();
                    by_name.entry(name.clone()).or_insert(id);
                    Cel { id, name }
                })
                .collect();
            let exposures = self.spans(id, ancestors, Some(&by_name));
            self.tracks.push(Track {
                id,
                name: layer.name.clone(),
                visible,
                opacity,
                blend: layer.blend,
                kind: "animation",
                cels,
                exposures,
            });
        } else if !children.is_empty() {
            if !ancestors.is_empty() && (!matches!(layer.blend, 0 | 30) || layer.mask != 0) {
                self.warnings.insert(format!(
                    "{}: effects on a parent folder are omitted.",
                    layer.name
                ));
            }
            ancestors.push(id);
            for &child in children {
                self.add(child, ancestors, visible, opacity);
            }
            ancestors.pop();
        } else if !ancestors.is_empty() && !matches!(layer.kind, 512 | 800) && !layer.draft {
            let exposures = self.spans(id, ancestors, None);
            let name = layer.name.clone();
            self.tracks.push(Track {
                id,
                name: name.clone(),
                visible,
                opacity,
                blend: layer.blend,
                kind: "static",
                cels: vec![Cel { id, name }],
                exposures,
            });
        }
    }

    fn active(&self, id: Id, tick: f64) -> Option<&Action> {
        self.actions
            .get(&id)?
            .iter()
            .rev()
            .find(|action| action.start <= tick + 1e-7 && tick + 1e-7 < action.end)
    }

    fn spans(
        &mut self,
        id: Id,
        ancestors: &[Id],
        names: Option<&BTreeMap<String, Id>>,
    ) -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        let mut boundaries = BTreeSet::from([self.start, self.end]);
        for layer in std::iter::once(&id).chain(ancestors) {
            if let Some(actions) = self.actions.get(layer) {
                for action in actions {
                    boundaries.extend(action.boundaries().map(|tick| {
                        ((tick * self.fps / 60.0 - 1e-6).ceil() as i32).clamp(self.start, self.end)
                    }));
                }
            }
        }
        let boundaries: Vec<_> = boundaries.into_iter().collect();
        for pair in boundaries.windows(2) {
            let (frame, end) = (pair[0], pair[1]);
            let tick = frame as f64 * 60.0 / self.fps;
            if ancestors.iter().any(|&parent| {
                self.actions.contains_key(&parent) && self.active(parent, tick).is_none()
            }) {
                continue;
            }
            let clip = self.active(id, tick);
            let asset = if let Some(names) = names {
                if let Some(name) = clip
                    .and_then(|action| action.tag_at(tick))
                    .filter(|tag| !tag.is_empty())
                {
                    let asset = names.get(name).copied();
                    if asset.is_none() {
                        let warning =
                            format!("{}: missing drawing {name:?}.", self.layers[&id].name);
                        self.warnings.insert(warning);
                    }
                    asset
                } else {
                    None
                }
            } else {
                (clip.is_some() || !self.actions.contains_key(&id)).then_some(id)
            };
            if let Some(cel) = asset {
                if let Some(previous) = spans
                    .last_mut()
                    .filter(|span| span.cel == cel && span.end == frame)
                {
                    previous.end = end;
                } else {
                    spans.push(Span {
                        cel,
                        start: frame,
                        end,
                    });
                }
            }
        }
        spans
    }
}

#[derive(Default)]
struct RowData(HashMap<String, Value>);

impl RowData {
    fn int(&self, key: &str) -> i64 {
        self.int_or(key, 0)
    }

    fn int_or(&self, key: &str, fallback: i64) -> i64 {
        match self.0.get(key) {
            Some(Value::Integer(value)) => *value,
            Some(Value::Real(value)) => *value as i64,
            Some(Value::Null) => 0,
            _ => fallback,
        }
    }

    fn number(&self, key: &str) -> f64 {
        match self.0.get(key) {
            Some(Value::Real(value)) => *value,
            Some(Value::Integer(value)) => *value as f64,
            _ => 0.0,
        }
    }

    fn bytes(&self, key: &str) -> &[u8] {
        match self.0.get(key) {
            Some(Value::Blob(value)) => value,
            Some(Value::Text(value)) => value.as_bytes(),
            _ => &[],
        }
    }

    fn text(&self, key: &str, fallback: &str) -> String {
        let raw = self.bytes(key);
        if raw.is_empty() {
            fallback.to_owned()
        } else {
            String::from_utf8_lossy(raw).into_owned()
        }
    }

    fn uuid(&self, key: &str) -> String {
        match self.0.get(key) {
            Some(Value::Blob(raw)) if raw.len() == 16 => {
                raw.iter().map(|b| format!("{b:02x}")).collect()
            }
            _ => self.text(key, "").replace('-', "").to_ascii_lowercase(),
        }
    }
}

#[cfg(test)]
#[path = "tests/document.rs"]
mod tests;
