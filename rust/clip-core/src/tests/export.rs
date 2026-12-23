use super::*;

#[test]
fn portable_names_handle_reserved_names_unicode_and_empty_titles() {
    assert_eq!(portable(" . "), "Untitled");
    assert_eq!(portable("LPT8.png"), "_LPT8.png");
    assert_eq!(portable("A/B?:test\n"), "A_B__test_");
    let title = format!("{}  next", "絵".repeat(33));
    assert_eq!(portable(&title), "絵".repeat(33));
    let mut taken = HashSet::from(["cel".to_owned(), "cel-2".to_owned()]);
    assert_eq!(unique("Cel".to_owned(), 2, &mut taken), "Cel-2-2");
}

#[test]
fn aborted_exports_clean_up_staged_files() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let destination = folder.path().join("example");
    let failure = stage(&destination, |stage| {
        fs::write(stage.join("frame.png"), b"partial image")?;
        anyhow::bail!("interrupted export");
    });
    assert!(failure.is_err());
    assert_eq!(folder.path().read_dir()?.count(), 0);
    assert!(!destination.exists());
    Ok(())
}

#[test]
fn package_keeps_empty_tracks_and_writes_portable_unicode_javascript() -> Result<()> {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/synthetic-timeline.clip");
    let mut document = Document::open(source, None)?;
    document.metadata.tracks[0].name = "絵🎞".to_owned();
    document.metadata.tracks[0].cels[0].name = "1".to_owned();
    let mut empty_track = document.metadata.tracks[0].clone();
    empty_track.name = "Empty".to_owned();
    empty_track.cels.clear();
    empty_track.exposures.clear();
    document.metadata.tracks.push(empty_track);
    let folder = tempfile::tempdir()?;
    let destination = folder.path().join("package");
    let mut progress = Vec::new();
    let result = export_package_with_progress(Arc::new(document), &destination, false, |update| {
        progress.push(update)
    })?;
    assert_eq!(progress.first().unwrap().completed, 0);
    assert_eq!(progress.last().unwrap().completed, result.count + 4);
    assert!(
        progress
            .windows(2)
            .all(|pair| pair[0].completed < pair[1].completed)
    );
    assert!(
        progress
            .iter()
            .all(|update| update.total == result.count + 4)
    );
    assert!(progress.iter().any(
        |update| update.message == format!("Exporting image {}/{}", result.count, result.count)
    ));
    let script = fs::read_to_string(result.script)?;
    assert!(script.contains(r"\u7d75\ud83c\udf9e"));
    let manifest: serde_json::Value =
        serde_json::from_reader(File::open(destination.join("manifest.json"))?)?;
    assert!(
        manifest["tracks"][0]["cels"][0]["file"]
            .as_str()
            .unwrap()
            .ends_with("-01.png")
    );
    assert_eq!(manifest["tracks"][3]["cels"], serde_json::json!([]));
    Ok(())
}

#[cfg(unix)]
#[test]
fn export_reservation_is_released_if_staged_files_cannot_be_committed() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir()?;
    let destination = folder.path().join("failed-export");
    let mut restricted = None;
    let result = stage(&destination, |staging| {
        fs::write(staging.join("previews.png"), b"example")?;
        fs::set_permissions(staging, fs::Permissions::from_mode(0o300))?;
        if fs::read_dir(staging).is_ok() {
            // A privileged account can read directories despite these permissions.
            fs::set_permissions(staging, fs::Permissions::from_mode(0o700))?;
            anyhow::bail!("The filesystem does not enforce these permissions.");
        }
        restricted = Some(staging.to_owned());
        Ok(())
    });
    assert!(result.is_err());
    if let Some(path) = restricted.filter(|path| path.is_dir()) {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    assert!(!destination.exists());
    Ok(())
}
