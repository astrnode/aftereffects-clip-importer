use anyhow::Result;
use clip_core::{
    Document, ImportFormat, ImportScope, Renderer, export_layers, export_package,
    export_package_with_options, export_package_with_scope, suggested_destination,
};
use rusqlite::Connection;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{BufReader, Cursor},
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::Arc,
};
use tempfile::TempDir;

const FIXTURE: &[u8] = include_bytes!("../../../tests/fixtures/synthetic-timeline.clip");

fn source(root: &Path) -> Result<PathBuf> {
    let path = root.join("synthetic-timeline.clip");
    fs::write(&path, FIXTURE)?;
    Ok(path)
}

fn fixture_with_database(
    root: &Path,
    edit: impl FnOnce(&Connection) -> Result<()>,
) -> Result<PathBuf> {
    let mut offset = 24;
    loop {
        let size = u64::from_be_bytes(FIXTURE[offset + 8..offset + 16].try_into()?) as usize;
        let start = offset + 16;
        let end = start + size;
        if &FIXTURE[offset..offset + 8] == b"CHNKSQLi" {
            let sqlite = root.join("test.sqlite");
            fs::write(&sqlite, &FIXTURE[start..end])?;
            let db = Connection::open(&sqlite)?;
            edit(&db)?;
            drop(db);
            let changed = fs::read(sqlite)?;
            let mut file = FIXTURE[..offset + 8].to_vec();
            file.extend_from_slice(&(changed.len() as u64).to_be_bytes());
            file.extend(changed);
            file.extend_from_slice(&FIXTURE[end..]);
            let len = file.len() as u64;
            file[8..16].copy_from_slice(&len.to_be_bytes());
            let clip = root.join("modified.clip");
            fs::write(&clip, file)?;
            return Ok(clip);
        }
        offset = end;
    }
}

fn install_camera(db: &Connection) -> Result<()> {
    let mut snapshot = [0; 184];
    for (offset, value) in [(0, 120_u32), (4, 16), (8, 4), (32, 12), (36, 8)] {
        snapshot[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }
    for (offset, value) in [
        (40, 1.0_f64),
        (48, 1.0),
        (64, 8.0),
        (72, 8.0),
        (80, 6.0),
        (88, 4.0),
    ] {
        snapshot[offset..offset + 8].copy_from_slice(&value.to_be_bytes());
    }
    db.execute_batch(
        "ALTER TABLE Layer ADD COLUMN Camera2DResizableImageInfo;
         UPDATE Layer SET LayerFirstChildIndex = 8 WHERE MainId = 1;
         UPDATE Layer SET LayerNextIndex = 0 WHERE MainId = 2;",
    )?;
    db.execute(
        "INSERT INTO Layer (MainId, CanvasId, LayerName, LayerType, LayerNextIndex, LayerFirstChildIndex,
            LayerVisibility, LayerOpacity, LayerFolder, Camera2DResizableImageInfo)
         VALUES (8, 1, 'Camera', 512, 5, 2, 1, 256, 1, ?1)",
        [snapshot.as_slice()],
    )?;
    Ok(())
}

#[test]
fn renders_the_timeline_and_reuses_the_correct_drawings() -> Result<()> {
    let root = TempDir::new()?;
    let document = Arc::new(Document::open(source(root.path())?, None)?);
    assert_eq!(document.metadata.canvas, [24, 20]);
    assert_eq!(document.metadata.crop, Some([4, 4, 20, 16]));
    let track = &document.metadata.tracks[0];
    assert_eq!(track.name, "A");
    assert_eq!(track.exposures.len(), 2);
    assert_eq!((track.exposures[0].cel, track.exposures[0].end), (3, 2));
    assert_eq!((track.exposures[1].cel, track.exposures[1].end), (4, 4));
    assert!(
        document
            .metadata
            .warnings
            .iter()
            .any(|warning| warning.contains("missing drawing"))
    );
    assert_eq!(document.camera_outline(2), None);
    assert!(Renderer::camera_preview(document.clone()).is_err());

    let mut renderer = Renderer::new(document, true)?;
    assert_eq!(renderer.asset(3)?.pixels().next(), Some(&[30, 40, 70, 180]));
    let second = renderer.asset(4)?;
    assert_eq!(second.pixels().next(), Some(&[200, 70, 40, 96]));
    assert!(Arc::ptr_eq(&second, &renderer.asset(4)?));
    assert!(!renderer.asset(6)?.is_empty());
    assert!(renderer.layer(7)?.is_empty());
    assert!(renderer.asset(99).is_err());
    let drawing = renderer.frame(2)?;
    assert_eq!((drawing.width, drawing.height), (16, 12));
    assert_eq!(
        drawing.preview(8).map(|image| (image.width, image.height)),
        Some((8, 6))
    );
    assert!(drawing.preview(16).is_none());
    assert!(renderer.frame(6).is_err());
    Ok(())
}

#[test]
fn exports_animation_packages_and_isolated_layers() -> Result<()> {
    let root = TempDir::new()?;
    let document = Arc::new(Document::open(source(root.path())?, None)?);
    let destination = suggested_destination(root.path(), "CON");
    let result = export_package(document.clone(), &destination, false)?;
    assert_eq!(result.count, 4);
    assert!(result.script.is_file());
    assert_ne!(suggested_destination(root.path(), "CON"), destination);
    assert!(export_package(document.clone(), &destination, false).is_err());
    assert!(export_package(document.clone(), &root.path().join("missing/export"), false).is_err());

    let manifest: Value = serde_json::from_reader(File::open(destination.join("manifest.json"))?)?;
    let script = fs::read_to_string(result.script)?;
    assert_eq!(manifest["importFormat"], "individualImages");
    assert_eq!(manifest["tracks"][0]["aeBlend"], "NORMAL");
    assert!(script.contains("var manifest = {"));
    assert!(!script.contains("/*__CLIP_BRIDGE_DATA__*/ null"));

    let layers = root.path().join("layers");
    assert_eq!(export_layers(document, &layers, true)?, 5);
    let manifest: Value = serde_json::from_reader(File::open(layers.join("layers.json"))?)?;
    let hidden = manifest["layers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|layer| layer["id"] == 7)
        .unwrap();
    assert_eq!(hidden["visible"], false);
    let reader = png::Decoder::new(BufReader::new(File::open(
        layers.join(hidden["file"].as_str().unwrap()),
    )?))
    .read_info()?;
    assert_eq!((reader.info().width, reader.info().height), (16, 12));
    Ok(())
}

#[test]
fn import_scopes_select_artwork_and_keep_timeline_exposures_intact() -> Result<()> {
    let root = TempDir::new()?;
    let source = fixture_with_database(root.path(), |db| {
        db.execute_batch(
            "UPDATE Layer SET LayerNextIndex = 8 WHERE MainId = 4;
             UPDATE Layer SET LayerRenderMipmap = 1, LayerNextIndex = 9 WHERE MainId = 7;
             INSERT INTO Layer (MainId, CanvasId, LayerName, LayerFirstChildIndex,
                 LayerVisibility, LayerOpacity, LayerFolder, AnimationFolder, LayerRenderMipmap)
             VALUES (8, 1, 'Unassigned', 0, 1, 256, 0, 0, 1),
                 (9, 1, 'Hidden folder', 10, 0, 256, 1, 0, 0),
                 (10, 1, 'Hidden animation', 11, 1, 256, 1, 1, 0),
                 (11, 1, '01', 0, 1, 256, 0, 0, 1);
             UPDATE Layer SET LayerUuid = 'hidden-animation' WHERE MainId = 10;
             UPDATE Track SET TrackNextIndex = 3 WHERE MainId = 2;
             INSERT INTO Track
                 SELECT 3, 0, TrackKind, 'hidden-animation', TrackActionMixer, TrackActionMixerSize
                 FROM Track WHERE MainId = 1;",
        )?;
        Ok(())
    })?;
    let document = Arc::new(Document::open(source, None)?);
    let export = |name, scope| -> Result<(Value, usize)> {
        let mut progress = None;
        let destination = root.path().join(name);
        let result =
            export_package_with_scope(document.clone(), &destination, false, scope, |update| {
                progress = Some(update);
            })?;
        let manifest: Value =
            serde_json::from_reader(File::open(destination.join("manifest.json"))?)?;
        let tracks = manifest["tracks"].as_array().unwrap();
        let mut drawings = 0;
        for cel in tracks
            .iter()
            .flat_map(|track| track["cels"].as_array().unwrap())
        {
            let path = destination.join(cel["file"].as_str().unwrap());
            assert!(path.is_file());
            drawings += 1;
        }
        assert_eq!(result.count, drawings);
        let progress = progress.unwrap();
        assert_eq!(progress.total, drawings + 4);
        assert_eq!(progress.completed, progress.total);
        Ok((manifest, progress.import_steps))
    };
    let (visible, visible_steps) = export("visible", ImportScope::default())?;
    let (everything, everything_steps) = export("everything", ImportScope::Everything)?;
    let visible = visible["tracks"].as_array().unwrap();
    let everything = everything["tracks"].as_array().unwrap();
    assert_eq!(visible.len(), 3);
    assert_eq!(everything.len(), 5);
    assert_eq!(visible[0]["cels"].as_array().unwrap().len(), 2);
    assert_eq!(everything[0]["cels"][2]["id"], 8);
    assert_eq!(visible[0]["exposures"], everything[0]["exposures"]);
    assert_eq!(everything[3]["name"], "Hidden");
    assert_eq!(everything[3]["visible"], false);
    assert_eq!(everything[4]["name"], "Hidden animation");
    assert_eq!(everything[4]["visible"], false);
    assert_eq!(everything[4]["exposures"][0]["cel"], 11);
    assert_eq!(everything_steps - visible_steps, 10);
    Ok(())
}

#[test]
fn exports_numbered_sequence_frames_and_transparency_for_gaps() -> Result<()> {
    let root = TempDir::new()?;
    let mut document = Document::open(source(root.path())?, None)?;
    let track = &mut document.metadata.tracks[0];
    let mut repeated = track.exposures[0].clone();
    repeated.start = 5;
    repeated.end = 6;
    track.exposures.push(repeated);

    let document = Arc::new(document);
    let export = |name, document| -> Result<(Value, Vec<clip_core::ExportProgress>)> {
        let destination = root.path().join(name);
        let mut progress = Vec::new();
        let result = export_package_with_options(
            document,
            &destination,
            true,
            ImportScope::default(),
            ImportFormat::ImageSequence,
            |update| progress.push(update),
        )?;
        let manifest: Value =
            serde_json::from_reader(File::open(destination.join("manifest.json"))?)?;
        let tracks = manifest["tracks"].as_array().unwrap();
        let mut count = 0;
        for cel in tracks
            .iter()
            .flat_map(|track| track["cels"].as_array().unwrap())
        {
            assert!(destination.join(cel["file"].as_str().unwrap()).is_file());
            count += 1;
        }
        assert_eq!(result.count, count);
        Ok((manifest, progress))
    };

    let (manifest, progress) = export("sequence", document.clone())?;
    assert_eq!(manifest["importFormat"], "imageSequence");
    let animation = &manifest["tracks"][0];
    assert_eq!(animation["cels"][0]["file"], "footage/A/frame-000000.png");
    assert_eq!(animation["cels"][1]["file"], "footage/A/frame-000001.png");
    assert_eq!(
        animation["exposures"],
        serde_json::json!([
            {"cel": 3, "start": 0, "end": 2},
            {"cel": 4, "start": 2, "end": 4},
            {"cel": 3, "start": 5, "end": 6}
        ])
    );
    assert!(manifest["tracks"][1].get("sequence").is_none());
    let blank = animation["sequence"]["blank"].as_str().unwrap();
    assert_eq!(blank, "footage/A/frame-000002.png");
    let mut reader = png::Decoder::new(BufReader::new(File::open(
        root.path().join("sequence").join(blank),
    )?))
    .read_info()?;
    assert_eq!((reader.info().width, reader.info().height), (16, 12));
    let mut pixels = [255; 16 * 12 * 4];
    reader.next_frame(&mut pixels)?;
    assert!(pixels.iter().skip(3).step_by(4).all(|&alpha| alpha == 0));
    let final_update = progress.last().unwrap();
    assert_eq!(final_update.completed, 9);
    assert_eq!(final_update.total, 9);
    assert_eq!(final_update.import_steps, 16);

    let mut document = Arc::into_inner(document).unwrap();
    let track = &mut document.metadata.tracks[0];
    track.exposures.truncate(1);
    let (manifest, _) = export("single", Arc::new(document))?;
    assert_eq!(
        manifest["tracks"][0]["sequence"]["blank"],
        "footage/A/frame-000001.png"
    );
    Ok(())
}

#[test]
fn supports_camera_preview_and_fixed_background_with_a_synthetic_camera() -> Result<()> {
    let root = TempDir::new()?;
    let clip = fixture_with_database(root.path(), install_camera)?;
    let document = Arc::new(Document::open(clip, None)?);
    assert_eq!(document.metadata.camera_size, Some([12, 8]));
    assert!(document.camera_outline(-1).is_none());
    assert!(document.camera_outline(6).is_none());
    let outline = document.camera_outline(1).unwrap();
    for (actual, expected) in outline.into_iter().zip([
        [2. / 24., 4. / 20.],
        [14. / 24., 4. / 20.],
        [14. / 24., 12. / 20.],
        [2. / 24., 12. / 20.],
    ]) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-9);
        }
    }
    let frame = Renderer::camera_preview(document.clone())?.frame(1)?;
    assert_eq!((frame.width, frame.height), (24, 20));
    let destination = root.path().join("camera");
    export_package(document, &destination, true)?;
    let manifest: Value = serde_json::from_reader(File::open(destination.join("manifest.json"))?)?;
    assert_eq!(manifest["camera"]["size"], serde_json::json!([12, 8]));
    assert!(manifest["tracks"][0].get("cameraFixed").is_none());
    assert_eq!(manifest["tracks"][1]["cameraFixed"], true);
    Ok(())
}

#[test]
fn camera_keyframes_control_the_viewfinder_and_export() -> Result<()> {
    let root = TempDir::new()?;
    let clip = fixture_with_database(root.path(), |db| {
        install_camera(db)?;
        db.execute_batch(
            "UPDATE Layer SET LayerUuid = 'camera' WHERE MainId = 8;
             UPDATE Track SET TrackNextIndex = 3 WHERE MainId = 2;
             ALTER TABLE Layer ADD COLUMN LayerOffsetX INTEGER;
             UPDATE Layer SET LayerOffsetX = 9 WHERE MainId = 3;
             UPDATE Layer SET LayerVisibility = 0 WHERE MainId = 5;",
        )?;
        let mixer = include_bytes!("../../../tests/fixtures/synthetic-camera.mixer");
        db.execute(
            "INSERT INTO Track VALUES (3, 0, 2005, 'camera', ?1, ?2)",
            rusqlite::params![mixer.as_slice(), i64::try_from(mixer.len())?],
        )?;
        Ok(())
    })?;
    let document = Arc::new(Document::open(&clip, None)?);
    assert!(
        document
            .metadata
            .warnings
            .iter()
            .any(|warning| warning.contains("animated camera-folder opacity"))
    );
    let left: Vec<_> = (0..6)
        .map(|frame| document.camera_outline(frame).unwrap()[0][0])
        .collect();
    for (actual, expected) in left.into_iter().zip([2.0, 3.5, 6.0, 8.0, 8.0, 2.0]) {
        assert!(
            (actual * 24.0 - expected).abs() < 1e-9,
            "{actual} vs {expected}"
        );
    }
    let mut renderer = Renderer::camera_preview(document)?;
    let first = renderer.camera_crop(0, 1200)?;
    let next = renderer.camera_crop(1, 1200)?;
    assert_eq!([first.width, first.height], [12, 8]);
    let visible_top =
        |image: &clip_core::Image| image.pixels().take(12).filter(|pixel| pixel[3] > 0).count();
    assert_ne!(visible_top(&first), visible_top(&next));
    let preview = renderer.camera_crop(1, 6)?;
    assert_eq!([preview.width, preview.height], [6, 4]);
    assert!(renderer.camera_crop(6, 1200).is_err());

    let mut fixed = Document::open(clip, None)?;
    fixed.metadata.tracks.retain(|track| track.kind == "static");
    let mut renderer = Renderer::camera_preview(Arc::new(fixed))?;
    let first = renderer.camera_crop(0, 1200)?;
    assert!(!first.is_empty());
    assert_eq!(first.rgba, renderer.camera_crop(1, 1200)?.rgba);
    Ok(())
}

#[test]
fn invalid_or_ambiguous_camera_configuration_has_a_warning() -> Result<()> {
    for (sql, expected) in [
        (
            "UPDATE Layer SET Camera2DResizableImageInfo = X'00' WHERE MainId = 8",
            "Unsupported CLIP 2D camera geometry",
        ),
        (
            "UPDATE Layer SET LayerType = 512 WHERE MainId = 5",
            "multiple visible 2D camera folders",
        ),
    ] {
        let root = TempDir::new()?;
        let clip = fixture_with_database(root.path(), |db| {
            install_camera(db)?;
            db.execute_batch(sql)?;
            Ok(())
        })?;
        let document = Document::open(clip, None)?;
        assert!(document.metadata.camera_size.is_none());
        assert!(
            document
                .metadata
                .warnings
                .iter()
                .any(|warning| warning.contains(expected))
        );
    }
    Ok(())
}

#[test]
fn rejects_invalid_document_relationships_and_timing() -> Result<()> {
    for (sql, expected) in [
        (
            "DELETE FROM Canvas; UPDATE Project SET ProjectCanvas = 0",
            "no canvas",
        ),
        ("UPDATE Project SET ProjectCanvas = 88", "canvas is missing"),
        ("UPDATE Canvas SET CanvasWidth = 0", "canvas dimensions"),
        (
            "UPDATE Canvas SET CanvasRootFolder = 99",
            "tree reference is missing",
        ),
        (
            "UPDATE Layer SET LayerNextIndex = 3 WHERE MainId = 4",
            "tree is cyclic",
        ),
        ("UPDATE TimeLine SET FrameRate = 0", "timeline timing"),
        ("UPDATE TimeLine SET FirstTrack = 99", "track is missing"),
        (
            "UPDATE Track SET TrackNextIndex = 1 WHERE MainId = 1",
            "chain is cyclic",
        ),
        (
            "UPDATE Track SET TrackActionMixerSize = 5 WHERE MainId = 1",
            "Unexpected CLIP action mixer size",
        ),
    ] {
        let root = TempDir::new()?;
        let clip = fixture_with_database(root.path(), |db| Ok(db.execute_batch(sql)?))?;
        match Document::open(clip, None) {
            Ok(_) => panic!("accepted invalid document: {sql}"),
            Err(error) => assert!(format!("{error:#}").contains(expected), "{error:#}"),
        }
    }

    let root = TempDir::new()?;
    let clip = fixture_with_database(root.path(), |db| {
        Ok(db.execute_batch("UPDATE Canvas SET CropFrameWidth = 0; DELETE FROM TimeLine;")?)
    })?;
    let doc = Arc::new(Document::open(&clip, None)?);
    assert_eq!(doc.metadata.timeline, "Still image");
    assert!(Renderer::new(doc, true).is_err());
    assert!(Document::open(clip, Some(99)).is_err());
    Ok(())
}

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_clip-render"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn cli_reports_metadata_and_writes_previews_packages_and_layers() -> Result<()> {
    let root = TempDir::new()?;
    let path = source(root.path())?;
    let dir = root.path();
    let name = path.file_name().unwrap().to_str().unwrap();
    let help = cli(dir, &["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8(help.stdout)?.contains("clip-render layers"));

    let inspect = cli(dir, &["inspect", name, "--timeline", "2"]);
    assert!(inspect.status.success());
    let metadata: Value = serde_json::from_slice(&inspect.stdout)?;
    assert_eq!(metadata["timeline"], "Alternate timeline");

    for (command, dest, args) in [
        ("frame", "frame.png", vec!["--frame", "2", "--crop"]),
        ("layer", "layer.png", vec!["--layer", "6"]),
        ("export", "animation", vec![]),
        ("layers", "layers", vec!["--crop"]),
    ] {
        let mut cmd = vec![command, name, dest];
        cmd.extend(args);
        let output = cli(dir, &cmd);
        assert!(
            output.status.success(),
            "{:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(dir.join(dest).exists());
    }
    let output = cli(dir, &["frame", name, "frame.png", "--frame", "2"]);
    assert!(!output.status.success());
    let output = cli(dir, &["invalid", name, "unused"]);
    assert!(String::from_utf8(output.stderr)?.contains("Unknown clip-render command"));
    let output = cli(dir, &["frame", name, "missing.png", "--bad-option"]);
    assert!(String::from_utf8(output.stderr)?.contains("Unexpected option"));
    let output = cli(dir, &["layer", name, "missing.png"]);
    assert!(String::from_utf8(output.stderr)?.contains("Use --layer ID"));
    let output = cli(dir, &["frame"]);
    assert!(String::from_utf8(output.stderr)?.contains("A .clip file is required"));
    let png = fs::read(dir.join("frame.png"))?;
    let reader = png::Decoder::new(Cursor::new(png)).read_info()?;
    assert_eq!((reader.info().width, reader.info().height), (16, 12));
    Ok(())
}

#[test]
fn reads_still_documents_without_an_optional_cut_bank_and_detects_a_missing_footer() -> Result<()> {
    let root = TempDir::new()?;
    let path = fixture_with_database(root.path(), |db| {
        db.execute_batch("DROP TABLE AnimationCutBank; DELETE FROM TimeLine;")?;
        Ok(())
    })?;
    let document = Document::open(&path, None)?;
    assert!(document.metadata.timelines.is_empty());
    assert_eq!(document.metadata.timeline, "Still image");

    let mut bytes = fs::read(&path)?;
    let footer = bytes.len() - 16;
    bytes[footer..footer + 8].copy_from_slice(b"CHNKTest");
    fs::write(&path, bytes)?;
    assert!(matches!(
        Document::open(&path, None),
        Err(error) if format!("{error:#}").contains("The CLIP footer is missing")
    ));
    Ok(())
}

#[test]
fn unsupported_camera_interpolation_preserves_the_other_tracks() -> Result<()> {
    let root = TempDir::new()?;
    let path = fixture_with_database(root.path(), |db| {
        install_camera(db)?;
        db.execute_batch(
            "UPDATE Layer SET LayerUuid = 'camera' WHERE MainId = 8;
             UPDATE Track SET TrackNextIndex = 3 WHERE MainId = 2;",
        )?;
        let mut mixer = include_bytes!("../../../tests/fixtures/synthetic-camera.mixer").to_vec();
        let offset = mixer
            .windows(6)
            .position(|bytes| bytes == b"Smooth")
            .unwrap();
        mixer[offset..offset + 6].copy_from_slice(b"Custom");
        let checksum = crc32fast::hash(&mixer[16..]).to_le_bytes();
        mixer[12..16].copy_from_slice(&checksum);
        db.execute(
            "INSERT INTO Track VALUES (3, 0, 2005, 'camera', ?1, ?2)",
            rusqlite::params![mixer.as_slice(), i64::try_from(mixer.len())?],
        )?;
        Ok(())
    })?;
    let document = Document::open(path, None)?;
    assert!(document.metadata.camera_size.is_none());
    assert_eq!(document.metadata.tracks[0].name, "A");
    assert!(
        document
            .metadata
            .warnings
            .iter()
            .any(|warning| warning.contains("Unsupported CLIP camera interpolation"))
    );
    Ok(())
}

#[test]
fn an_empty_cel_selection_curve_creates_no_exposures() -> Result<()> {
    let root = TempDir::new()?;
    let path = fixture_with_database(root.path(), |db| {
        let mut mixer: Vec<u8> = db.query_row(
            "SELECT TrackActionMixer FROM Track WHERE MainId = 1",
            [],
            |row| row.get(0),
        )?;
        for (field, new_name) in [(b"Frame".as_slice(), b"Other".as_slice()), (b"Tag", b"New")] {
            let offset = mixer
                .windows(field.len())
                .position(|name| name == field)
                .unwrap();
            mixer[offset..offset + field.len()].copy_from_slice(new_name);
        }
        let checksum = crc32fast::hash(&mixer[16..]);
        mixer[12..16].copy_from_slice(&checksum.to_le_bytes());
        db.execute(
            "UPDATE Track SET TrackActionMixer = ?1 WHERE MainId = 1",
            [&mixer],
        )?;
        Ok(())
    })?;
    let document = Document::open(path, None)?;
    assert_eq!(document.metadata.tracks[0].cels.len(), 2);
    assert!(document.metadata.tracks[0].exposures.is_empty());
    Ok(())
}

fn replace_external_data(
    clip: &Path,
    identifier: &[u8],
    replace: impl FnOnce(&[u8]) -> Vec<u8>,
) -> Result<()> {
    let mut bytes = fs::read(clip)?;
    let mut offset = 24;
    while offset + 16 <= bytes.len() {
        let length = u64::from_be_bytes(bytes[offset + 8..offset + 16].try_into()?) as usize;
        let body = offset + 16;
        let end = body + length;
        if &bytes[offset..offset + 8] == b"CHNKExta" {
            let id_length = u64::from_be_bytes(bytes[body..body + 8].try_into()?) as usize;
            let id_end = body + 8 + id_length;
            if &bytes[body + 8..id_end] == identifier {
                let data = replace(&bytes[id_end + 8..end]);
                let length = (id_end + 8 - body + data.len()) as u64;
                bytes[offset + 8..body].copy_from_slice(&length.to_be_bytes());
                bytes[id_end..id_end + 8].copy_from_slice(&(data.len() as u64).to_be_bytes());
                bytes.splice(id_end + 8..end, data);
                let size = bytes.len() as u64;
                bytes[8..16].copy_from_slice(&size.to_be_bytes());
                fs::write(clip, bytes)?;
                return Ok(());
            }
        }
        offset = end;
    }
    anyhow::bail!("Synthetic CLIP fixture is missing the requested external data.")
}

#[test]
fn undrawn_blocks_and_empty_vectors_remain_transparent() -> Result<()> {
    let root = TempDir::new()?;
    let path = source(root.path())?;
    replace_external_data(&path, b"first-tile", |data| {
        let mut data = data.to_vec();
        data[62..66].fill(0);
        data
    })?;
    replace_external_data(&path, b"vector", |_| Vec::new())?;
    let document = Arc::new(Document::open(path, None)?);
    let mut renderer = Renderer::new(document, false)?;
    assert!(renderer.layer(3)?.is_empty());
    assert!(renderer.layer(6)?.is_empty());
    Ok(())
}

#[test]
fn camera_without_keyframes_uses_the_saved_static_placement() -> Result<()> {
    let root = TempDir::new()?;
    let path = fixture_with_database(root.path(), |db| {
        install_camera(db)?;
        db.execute_batch(
            "UPDATE Layer SET LayerUuid = 'camera' WHERE MainId = 8;
             UPDATE Track SET TrackNextIndex = 3 WHERE MainId = 2;
             INSERT INTO Track VALUES (3, 0, 2005, 'camera', NULL, 0);",
        )?;
        Ok(())
    })?;
    let document = Document::open(path, None)?;
    assert_eq!(document.metadata.camera_size, Some([12, 8]));
    assert_eq!(document.camera_outline(0), document.camera_outline(5));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn cli_removes_the_partial_png_after_a_file_write_fails() -> Result<()> {
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;

    let root = TempDir::new()?;
    let clip = fixture_with_database(root.path(), |db| {
        let mut attribute: Vec<u8> = db.query_row(
            "SELECT Attribute FROM Offscreen WHERE MainId = 1",
            [],
            |row| row.get(0),
        )?;
        for (offset, value) in [(38, 1024_u32), (42, 1024), (46, 4), (50, 4)] {
            attribute[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
        }
        db.execute(
            "UPDATE Offscreen SET Attribute = ?1 WHERE MainId = 1",
            [&attribute],
        )?;
        db.execute_batch("UPDATE Canvas SET CanvasWidth = 1024, CanvasHeight = 1024;")?;
        Ok(())
    })?;

    let mut blocks = Vec::new();
    let mut random = 7_u32;
    for index in 0..16_u32 {
        let pixels: Vec<u8> = (0..256 * 256 * 5)
            .map(|_| {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                random as u8
            })
            .collect();
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&pixels)?;
        let compressed = encoder.finish()?;
        let length = compressed.len() as u32;
        for field in [112 + length, 19] {
            blocks.extend_from_slice(&field.to_be_bytes());
        }
        for unit in "BlockDataBeginChunk".encode_utf16() {
            blocks.extend_from_slice(&unit.to_be_bytes());
        }
        for field in [index, pixels.len() as u32, 256, 256, 1, length + 4] {
            blocks.extend_from_slice(&field.to_be_bytes());
        }
        blocks.extend_from_slice(&length.to_le_bytes());
        blocks.extend_from_slice(&compressed);
        blocks.extend_from_slice(&[0; 4]);
        for unit in "BlockDataEndChunk".encode_utf16() {
            blocks.extend_from_slice(&unit.to_be_bytes());
        }
    }
    replace_external_data(&clip, b"first-tile", |_| blocks)?;
    let complete = root.path().join("complete.png");
    let good = Command::new(env!("CARGO_BIN_EXE_clip-render"))
        .args(["layer"])
        .arg(&clip)
        .arg(&complete)
        .args(["--layer", "3"])
        .output()?;
    assert!(
        good.status.success(),
        "{}",
        String::from_utf8_lossy(&good.stderr)
    );
    assert!(complete.metadata()?.len() > 2 * 1024 * 1024);

    let partial = root.path().join("partial.png");
    let failure = Command::new("bash")
        .env("LC_ALL", "C")
        .args([
            "-c",
            "trap '' XFSZ; ulimit -f 2048; exec \"$@\"",
            "limited-output",
        ])
        .arg(env!("CARGO_BIN_EXE_clip-render"))
        .args(["layer"])
        .arg(&clip)
        .arg(&partial)
        .args(["--layer", "3"])
        .output()?;
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("File too large"));
    assert!(!partial.exists());
    Ok(())
}
