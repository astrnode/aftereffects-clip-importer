use crate::{
    camera::Camera,
    document::{Cel, Document, Metadata, Track},
    pixels::{Image, write_png},
    render::{Renderer, ae_blend},
};
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeSet, HashSet},
    fmt::Write as _,
    fs::{self, File},
    io::BufWriter,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const IMPORT_SCRIPT: &str = "Import into After Effects.jsx";
const TEMPLATE: &str = include_str!("../../../clipbridge/import_package.jsx");

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportScope {
    #[default]
    VisibleOnTimeline,
    Everything,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportFormat {
    ImageSequence,
    #[default]
    IndividualImages,
}

#[derive(Serialize)]
struct ExportSequence {
    // Cels become consecutive source frames in manifest order. The optional
    // transparent frame comes after them.
    #[serde(skip_serializing_if = "Option::is_none")]
    blank: Option<String>,
}

#[derive(Serialize)]
struct ExportCel {
    #[serde(flatten)]
    cel: Cel,
    file: String,
    empty: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportTrack {
    id: i64,
    name: String,
    kind: &'static str,
    visible: bool,
    opacity: f64,
    blend: i64,
    exposures: Vec<crate::document::Span>,
    cels: Vec<ExportCel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sequence: Option<ExportSequence>,
    ae_blend: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    camera_fixed: bool,
}

impl ExportTrack {
    fn new(track: &Track, camera_fixed: bool) -> Self {
        Self {
            id: track.id,
            name: track.name.clone(),
            kind: track.kind,
            visible: track.visible,
            opacity: track.opacity,
            blend: track.blend,
            exposures: track.exposures.clone(),
            cels: Vec::new(),
            sequence: None,
            ae_blend: ae_blend(track.blend).unwrap_or("NORMAL"),
            camera_fixed,
        }
    }
}

#[derive(Serialize)]
struct Manifest<'a> {
    version: u32,
    #[serde(rename = "importFormat")]
    import_format: ImportFormat,
    size: [u32; 2],
    viewport: [i32; 4],
    #[serde(flatten)]
    timing: Timing<'a>,
    tracks: Vec<ExportTrack>,
    #[serde(skip_serializing_if = "Option::is_none")]
    camera: Option<&'a Camera>,
    warnings: &'a BTreeSet<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Timing<'a> {
    name: &'a str,
    canvas: [u32; 2],
    crop: Option<[i32; 4]>,
    timeline: &'a str,
    timeline_id: i64,
    fps: f64,
    start: i32,
    end: i32,
    current: i32,
}

impl<'a> From<&'a Metadata> for Timing<'a> {
    fn from(value: &'a Metadata) -> Self {
        Self {
            name: &value.name,
            canvas: value.canvas,
            crop: value.crop,
            timeline: &value.timeline,
            timeline_id: value.timeline_id,
            fps: value.fps,
            start: value.start,
            end: value.end,
            current: value.current,
        }
    }
}

pub struct ExportProgress {
    pub message: String,
    pub completed: usize,
    pub total: usize,
    pub import_steps: usize,
}

#[derive(Serialize)]
pub struct ExportResult {
    pub script: PathBuf,
    pub count: usize,
    pub warnings: BTreeSet<String>,
}

#[derive(Serialize)]
struct IndividualLayer {
    id: i64,
    name: String,
    hierarchy: Vec<String>,
    visible: bool,
    opacity: f64,
    file: String,
}

pub fn suggested_destination(parent: &Path, title: &str) -> PathBuf {
    let folder = format!("{} - After Effects Clip Importer", portable(title));
    let mut candidate = parent.join(&folder);
    for revision in 2.. {
        if !candidate.exists() {
            break;
        }
        candidate = parent.join(format!("{folder} {revision}"));
    }
    candidate
}

fn portable(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*#%".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut clean: String = clean
        .trim_matches([' ', '.'])
        .chars()
        .scan(0, |size, c| {
            *size += c.len_utf8();
            (*size <= 100).then_some(c)
        })
        .collect();
    while clean.ends_with([' ', '.']) {
        clean.pop();
    }
    let stem = clean
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
    {
        clean.insert(0, '_');
    }
    if clean.is_empty() {
        "Untitled".to_owned()
    } else {
        clean
    }
}

fn unique(base: String, id: i64, taken: &mut HashSet<String>) -> String {
    let mut name = base.clone();
    if !taken.insert(name.to_lowercase()) {
        name = format!("{base}-{id}");
        for suffix in 2.. {
            if taken.insert(name.to_lowercase()) {
                break;
            }
            name = format!("{base}-{id}-{suffix}");
        }
    }
    name
}

fn stage(destination: &Path, make: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    ensure!(
        !destination.exists(),
        "Export folder already exists: {}",
        destination.display()
    );
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temporary = tempfile::Builder::new()
        .prefix(".clipbridge-")
        .tempdir_in(parent)?;
    make(temporary.path())?;
    // Reserve the destination locally so concurrent exports cannot replace it.
    fs::create_dir(destination).with_context(|| format!("Create {}", destination.display()))?;
    let commit = || -> Result<()> {
        for item in fs::read_dir(temporary.path())? {
            let item = item?;
            fs::rename(item.path(), destination.join(item.file_name()))?;
        }
        Ok(())
    };
    if let Err(error) = commit() {
        let _ = fs::remove_dir_all(destination);
        return Err(error);
    }
    Ok(())
}

pub fn export_package(
    document: Arc<Document>,
    destination: &Path,
    crop: bool,
) -> Result<ExportResult> {
    export_package_with_progress(document, destination, crop, |_| {})
}

pub fn export_package_with_progress(
    document: Arc<Document>,
    destination: &Path,
    crop: bool,
    progress: impl FnMut(ExportProgress),
) -> Result<ExportResult> {
    export(
        document,
        destination,
        crop,
        None,
        ImportFormat::default(),
        progress,
    )
}

pub fn export_package_with_scope(
    document: Arc<Document>,
    destination: &Path,
    crop: bool,
    scope: ImportScope,
    progress: impl FnMut(ExportProgress),
) -> Result<ExportResult> {
    export_package_with_options(
        document,
        destination,
        crop,
        scope,
        ImportFormat::default(),
        progress,
    )
}

pub fn export_package_with_options(
    document: Arc<Document>,
    destination: &Path,
    crop: bool,
    scope: ImportScope,
    format: ImportFormat,
    progress: impl FnMut(ExportProgress),
) -> Result<ExportResult> {
    export(document, destination, crop, Some(scope), format, progress)
}

fn select_tracks(tracks: &[Track], scope: Option<ImportScope>) -> Vec<Cow<'_, Track>> {
    match scope {
        Some(ImportScope::VisibleOnTimeline) => tracks
            .iter()
            .filter(|track| track.visible && !track.exposures.is_empty())
            .map(|track| {
                let used: HashSet<_> = track.exposures.iter().map(|span| span.cel).collect();
                let mut track = track.clone();
                track.cels.retain(|cel| used.contains(&cel.id));
                Cow::Owned(track)
            })
            .collect(),
        Some(ImportScope::Everything) => tracks.iter().map(Cow::Borrowed).collect(),
        // CLI and library exports keep their existing selection when called without a scope.
        None => tracks
            .iter()
            .filter(|track| track.visible || track.kind == "animation")
            .map(Cow::Borrowed)
            .collect(),
    }
}

fn sequence_options(track: &Track, format: ImportFormat) -> Option<bool> {
    (matches!(format, ImportFormat::ImageSequence)
        && track.kind == "animation"
        && !track.exposures.is_empty())
    .then(|| {
        // Also use the transparent frame to give a one-cel sequence two files.
        track.cels.len() == 1
            || track
                .exposures
                .windows(2)
                .any(|pair| pair[0].end < pair[1].start)
    })
}

fn export(
    document: Arc<Document>,
    destination: &Path,
    crop: bool,
    scope: Option<ImportScope>,
    format: ImportFormat,
    mut progress: impl FnMut(ExportProgress),
) -> Result<ExportResult> {
    let selected = select_tracks(&document.metadata.tracks, scope);
    let selected: Vec<_> = selected
        .iter()
        .map(|track| (track, sequence_options(track, format)))
        .collect();
    let drawings: usize = selected.iter().map(|(track, _)| track.cels.len()).sum();
    let files = drawings
        + selected
            .iter()
            .filter(|(_, blank)| *blank == Some(true))
            .count();
    let assembly_steps: usize = selected
        .iter()
        .map(|(track, sequence)| {
            if sequence.is_some() {
                2
            } else {
                track.cels.len() + track.exposures.len()
            }
        })
        .sum();
    let import_steps = files + assembly_steps + selected.len() + 2;
    let total = files + 4;
    let mut report = |message: String, completed| {
        progress(ExportProgress {
            message,
            completed,
            total,
            import_steps,
        })
    };
    report("Preparing full-resolution drawings".to_owned(), 0);
    let camera = document.camera.as_ref();
    let mut renderer = match camera {
        // Native camera renders can reveal artwork beyond the saved canvas.
        Some(camera) => Renderer::for_viewport(
            document.clone(),
            camera.artwork_viewport(document.metadata.canvas)?,
        ),
        None => Renderer::new(document.clone(), crop)?,
    };
    stage(destination, |root| {
        let mut tracks = Vec::new();
        let mut folders = HashSet::new();
        let mut written = 0;
        for (track, sequence) in &selected {
            let camera_fixed =
                camera.is_some_and(|camera| !document.is_inside(track.id, camera.layer_id));
            let mut entry = ExportTrack::new(track, camera_fixed);
            if track.cels.is_empty() {
                tracks.push(entry);
                continue;
            }
            let group = unique(portable(&track.name), track.id, &mut folders);
            let folder = format!("footage/{group}");
            fs::create_dir_all(root.join(&folder))?;
            let sequence_file = |index| format!("{folder}/frame-{index:06}.png");
            let mut filenames = HashSet::new();
            for (index, cel) in track.cels.iter().enumerate() {
                let file = if sequence.is_some() {
                    sequence_file(index)
                } else {
                    let stem = if track.kind == "animation" {
                        let label =
                            if cel.name.len() == 1 && cel.name.as_bytes()[0].is_ascii_digit() {
                                format!("0{}", cel.name)
                            } else {
                                cel.name.clone()
                            };
                        format!("{group}-{}", portable(&label))
                    } else {
                        group.clone()
                    };
                    format!("{folder}/{}.png", unique(stem, cel.id, &mut filenames))
                };
                written += 1;
                report(format!("Exporting image {written}/{files}"), written);
                let image = renderer.asset(cel.id)?;
                write_png(&image, BufWriter::new(File::create(root.join(&file))?))?;
                entry.cels.push(ExportCel {
                    cel: cel.clone(),
                    file,
                    empty: image.is_empty(),
                });
            }
            if let Some(needs_blank) = sequence {
                let blank = if *needs_blank {
                    let path = sequence_file(track.cels.len());
                    written += 1;
                    report(format!("Exporting image {written}/{files}"), written);
                    let image = Image::blank(renderer.size());
                    write_png(&image, BufWriter::new(File::create(root.join(&path))?))?;
                    Some(path)
                } else {
                    None
                };
                entry.sequence = Some(ExportSequence { blank });
            }
            tracks.push(entry);
        }
        report("Writing the animation manifest".to_owned(), files + 1);
        let manifest = Manifest {
            version: 1,
            import_format: format,
            size: renderer.size(),
            viewport: renderer.viewport(),
            timing: (&document.metadata).into(),
            tracks,
            camera,
            warnings: renderer.warnings(),
        };
        let file = BufWriter::new(File::create(root.join("manifest.json"))?);
        serde_json::to_writer_pretty(file, &manifest)?;
        report(
            "Generating the After Effects import script".to_owned(),
            files + 2,
        );
        let json = serde_json::to_string(&manifest)?;
        let mut javascript = String::with_capacity(json.len());
        for character in json.chars() {
            if character.is_ascii() {
                javascript.push(character);
            } else {
                for unit in character.encode_utf16(&mut [0; 2]) {
                    write!(&mut javascript, "\\u{unit:04x}")?;
                }
            }
        }
        ensure!(
            TEMPLATE.contains("/*__CLIP_BRIDGE_DATA__*/ null"),
            "Import template is invalid."
        );
        fs::write(
            root.join(IMPORT_SCRIPT),
            TEMPLATE.replacen("/*__CLIP_BRIDGE_DATA__*/ null", &javascript, 1),
        )?;
        report("Saving the exported package".to_owned(), files + 3);
        Ok(())
    })?;
    report("Export package saved".to_owned(), total);
    Ok(ExportResult {
        script: std::path::absolute(destination.join(IMPORT_SCRIPT))?,
        count: drawings,
        warnings: renderer.warnings().clone(),
    })
}

pub fn export_layers(document: Arc<Document>, destination: &Path, crop: bool) -> Result<usize> {
    let mut renderer = Renderer::new(document.clone(), crop)?;
    let mut entries = Vec::new();
    stage(destination, |root| {
        fs::create_dir(root.join("layers"))?;
        for (&id, children) in &document.children {
            let layer = &document.layers[&id];
            // Folder cels are covered by the animation export. The Story Information
            // overlay is editor-generated and has no corresponding isolated layer export.
            if id == document.root
                || !children.is_empty()
                || layer.folder
                || layer.animation
                || layer.kind == 800
            {
                continue;
            }
            let path = format!("layers/{}-{}.png", layer.id, portable(&layer.name));
            let image = renderer.layer(id)?;
            write_png(&image, BufWriter::new(File::create(root.join(&path))?))?;
            entries.push(IndividualLayer {
                id,
                name: layer.name.clone(),
                hierarchy: document.layer_path(id),
                visible: document.layer_visible(id),
                opacity: layer.opacity,
                file: path,
            });
        }
        let manifest = serde_json::json!({
            "canvas": document.metadata.canvas, "size": renderer.size(),
            "layers": entries, "warnings": renderer.warnings(),
        });
        serde_json::to_writer_pretty(
            BufWriter::new(File::create(root.join("layers.json"))?),
            &manifest,
        )
        .map_err(|error| anyhow!(error))?;
        Ok(())
    })?;
    Ok(entries.len())
}

#[cfg(test)]
#[path = "tests/export.rs"]
mod tests;
