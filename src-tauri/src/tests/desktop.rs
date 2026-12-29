use super::*;
use serde_json::{Value, json};
use tauri::{Manager, test};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tests/fixtures/synthetic-timeline.clip"
);

fn write_request(path: &Path, version: u32, result: &Path, project: Option<&Path>) -> Result<()> {
    serde_json::to_writer(
        fs::File::create(path)?,
        &json!({"version": version, "result": result, "project": {"name": "Synthetic", "path": project}}),
    )?;
    Ok(())
}

#[test]
fn desktop_commands_open_switch_preview_and_query_the_document() -> Result<()> {
    let app = test::mock_builder()
        .manage(Desktop::default())
        .build(test::mock_context(test::noop_assets()))?;
    let desktop = || app.state::<Desktop>();
    let initial = launch_info(desktop()).map_err(anyhow::Error::msg)?;
    assert!(initial.document.is_none());
    assert!(initial.project.is_none());

    tauri::async_runtime::block_on(async {
        assert!(
            render_preview(0, None, PreviewView::Canvas, desktop())
                .await
                .is_err()
        );
        assert!(select_timeline(2, desktop()).await.is_err());
        assert!(camera_outline(0, desktop()).await.is_err());
        assert!(
            open_clip(PathBuf::from("drawing.png"), desktop())
                .await
                .is_err()
        );
        let document = open_clip(PathBuf::from(FIXTURE), desktop()).await?;
        assert_eq!(document.timeline_id, 1);
        render_preview(2, None, PreviewView::Canvas, desktop()).await?;
        render_preview(2, Some(4), PreviewView::Canvas, desktop()).await?;
        render_preview(2, Some(4), PreviewView::Crop, desktop()).await?;
        assert!(
            render_preview(2, None, PreviewView::Camera, desktop())
                .await
                .is_err()
        );
        assert!(
            render_preview(2, None, PreviewView::CameraCrop, desktop())
                .await
                .is_err()
        );
        assert_eq!(camera_outline(2, desktop()).await?, None);
        assert_eq!(select_timeline(2, desktop()).await?.timeline_id, 2);
        assert!(select_timeline(47, desktop()).await.is_err());
        assert_eq!(launch_info(desktop())?.document.unwrap().timeline_id, 2);
        Ok::<(), String>(())
    })
    .map_err(anyhow::Error::msg)
}

#[test]
fn desktop_launch_validates_requests_and_handles_file_arguments() -> Result<()> {
    let (initial, startup_error) = launch(std::iter::empty())?;
    assert!(startup_error.is_none());
    assert!(initial.session.lock().unwrap().is_none());
    assert!(initial.handoff.lock().unwrap().is_none());

    let folder = tempfile::tempdir()?;
    let result = folder.path().join("result.json");
    let request = folder.path().join("request.json");
    let project = folder.path().join("example.aep");

    assert!(Handoff::open(&request).is_err());
    fs::write(&request, b"{")?;
    assert!(Handoff::open(&request).is_err());
    write_request(&request, 2, &result, None)?;
    assert!(Handoff::open(&request).is_err());
    write_request(&request, 1, &result, Some(Path::new("relative.aep")))?;
    assert!(Handoff::open(&request).is_err());
    write_request(&request, 1, &result, Some(&project))?;
    let (desktop, error) =
        launch([OsString::from("--ae-request"), request.into_os_string()].into_iter())?;
    assert!(error.is_none());
    let app = test::mock_builder()
        .manage(desktop.clone())
        .build(test::mock_context(test::noop_assets()))?;
    assert_eq!(
        launch_info(app.state())
            .map_err(anyhow::Error::msg)?
            .project
            .as_deref(),
        Some("Synthetic")
    );
    cancel_handoff(&desktop.handoff);
    let reply: Value = serde_json::from_reader(fs::File::open(&result)?)?;
    assert_eq!(reply, json!({"version": 1, "status": "cancelled"}));
    cancel_handoff(&desktop.handoff);
    assert!(
        launch_info(app.state())
            .map_err(anyhow::Error::msg)?
            .project
            .is_none()
    );

    assert!(launch([OsString::from("--ae-request")].into_iter()).is_err());
    assert!(
        launch([folder.path().join("missing.clip").into_os_string()].into_iter())?
            .1
            .is_some()
    );
    assert!(
        launch([OsString::from("--unknown")].into_iter())?
            .1
            .is_none()
    );
    assert!(
        launch([OsString::from(FIXTURE)].into_iter())?
            .0
            .session
            .lock()
            .unwrap()
            .is_some()
    );
    Ok(())
}

#[test]
fn desktop_export_keeps_the_package_if_the_handoff_fails() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let request = folder.path().join("request.json");
    let result = folder.path().join("result.json");
    let destination = folder.path().join("output");
    fs::create_dir(&destination)?;
    write_request(&request, 1, &result, None)?;
    let (desktop, _) =
        launch([OsString::from("--ae-request"), request.into_os_string()].into_iter())?;
    let document = Arc::new(Document::open(FIXTURE, None)?);

    fs::write(&result, b"existing")?;
    let receipt = export_to(
        &desktop,
        document.clone(),
        &destination,
        true,
        ImportScope::default(),
        ImportFormat::default(),
        |_| {},
    )?;
    assert!(receipt.result.script.is_file());
    assert!(!receipt.sent_to_after_effects);
    assert!(receipt.handoff_error.is_some());
    assert_eq!(fs::read(&result)?, b"existing");

    fs::remove_file(&result)?;
    let receipt = export_to(
        &desktop,
        document.clone(),
        &destination,
        true,
        ImportScope::default(),
        ImportFormat::default(),
        |_| {},
    )?;
    assert!(receipt.sent_to_after_effects);
    assert!(receipt.handoff_error.is_none());
    assert_ne!(fs::read(&result)?, b"existing");
    let receipt = export_to(
        &desktop,
        document.clone(),
        &destination,
        true,
        ImportScope::default(),
        ImportFormat::default(),
        |_| {},
    )?;
    assert!(!receipt.sent_to_after_effects);
    assert!(receipt.handoff_error.is_none());
    assert!(
        export_to(
            &desktop,
            document,
            &destination.join("missing"),
            false,
            ImportScope::default(),
            ImportFormat::default(),
            |_| {}
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn desktop_export_reports_progress_until_after_effects_finishes() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let handoff = folder.path().join("handoff");
    fs::create_dir(&handoff)?;
    let request = handoff.join("request.json");
    let result = handoff.join("result.json");
    let progress_path = handoff.join("progress.jsonl");
    serde_json::to_writer(
        fs::File::create(&request)?,
        &json!({
            "version": 1, "result": result, "progress": progress_path,
            "project": {"name": "Synthetic"},
        }),
    )?;
    let (desktop, _) = launch(
        [
            OsString::from("--ae-request"),
            request.clone().into_os_string(),
        ]
        .into_iter(),
    )?;
    let destination = folder.path().join("output");
    fs::create_dir(&destination)?;
    let document = Arc::new(Document::open(FIXTURE, None)?);
    let host = std::thread::spawn(move || -> Result<()> {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !result.exists() {
            ensure!(
                std::time::Instant::now() < deadline,
                "After Effects did not receive the export"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let ready: Value = serde_json::from_reader(fs::File::open(&result)?)?;
        assert_eq!(ready["status"], "ready");
        fs::remove_file(result)?;
        fs::remove_file(request)?;
        fs::write(
            progress_path,
            concat!(
                "{\"status\":\"progress\",\"message\":\"Creating composition\",\"completed\":0,\"total\":4}\n",
                "{\"status\":\"progress\",\"message\":\"Importing footage 1/2\",\"completed\":2,\"total\":4}\n",
                "{\"status\":\"complete\"}\n",
            ),
        )?;
        Ok(())
    });
    let mut updates = Vec::new();
    let receipt = export_to(
        &desktop,
        document,
        &destination,
        false,
        ImportScope::default(),
        ImportFormat::default(),
        |progress| updates.push(progress),
    )?;
    host.join().expect("simulated After Effects")?;
    assert!(receipt.sent_to_after_effects);
    assert!(matches!(
        receipt.import_status,
        Some(ImportUpdate::Complete)
    ));
    assert!(receipt.result.script.exists());
    assert!(
        updates
            .iter()
            .any(|update| update.message.starts_with("Exporting image"))
    );
    assert!(
        updates
            .iter()
            .any(|update| update.message == "Importing footage 1/2")
    );
    assert!(
        updates
            .windows(2)
            .all(|pair| pair[0].percent <= pair[1].percent)
    );
    assert!(updates.iter().all(|update| update.percent < 100));
    assert!(!handoff.exists());
    Ok(())
}

#[test]
fn handoff_validates_progress_paths_and_cleans_owned_progress_on_exit() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let request = folder.path().join("request.json");
    let result = folder.path().join("result.json");
    let progress = folder.path().join("progress.jsonl");
    let mut payload = json!({
        "version": 1, "result": result, "progress": folder.path().join("unexpected.jsonl"),
        "project": {"name": "Synthetic"},
    });
    serde_json::to_writer(fs::File::create(&request)?, &payload)?;
    assert!(Handoff::open(&request).is_err());

    payload["progress"] = serde_json::to_value(&progress)?;
    serde_json::to_writer(fs::File::create(&request)?, &payload)?;
    let mut handoff = Handoff::open(&request)?;
    let _file = ImportProgressFile::create(progress.clone())?;
    handoff.owns_progress_file = true;
    handoff.reply(
        "ready",
        Some(&folder.path().join("Import into After Effects.jsx")),
        None,
    )?;
    let active = Mutex::new(Some(handoff));
    finish_app(&active, tauri::RunEvent::Exit);
    assert!(!progress.exists());
    assert!(result.exists());
    Ok(())
}

#[test]
fn desktop_export_still_sends_the_package_if_progress_cannot_be_created() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let request = folder.path().join("request.json");
    let result = folder.path().join("result.json");
    let progress = folder.path().join("progress.jsonl");
    serde_json::to_writer(
        fs::File::create(&request)?,
        &json!({
            "version": 1, "result": result, "progress": progress,
            "project": {"name": "Synthetic"},
        }),
    )?;
    fs::write(&progress, "existing")?;
    let (desktop, _) =
        launch([OsString::from("--ae-request"), request.into_os_string()].into_iter())?;
    let document = Arc::new(Document::open(FIXTURE, None)?);
    let destination = folder.path().join("output");
    fs::create_dir(&destination)?;
    let receipt = export_to(
        &desktop,
        document,
        &destination,
        false,
        ImportScope::default(),
        ImportFormat::default(),
        |_| {},
    )?;
    assert!(receipt.sent_to_after_effects);
    assert!(matches!(
        receipt.import_status,
        Some(ImportUpdate::Deferred { .. })
    ));
    assert!(receipt.result.script.exists());
    finish_app(&desktop.handoff, tauri::RunEvent::Exit);
    assert_eq!(fs::read_to_string(progress)?, "existing");
    Ok(())
}

#[test]
fn handoff_commits_only_one_result() -> anyhow::Result<()> {
    let folder = tempfile::tempdir()?;
    let result = folder.path().join("result.json");
    let request = folder.path().join("request.json");
    serde_json::to_writer(
        fs::File::create(&request)?,
        &serde_json::json!({
            "version": 1,
            "result": result,
            "project": { "name": "Untitled Project", "path": null },
        }),
    )?;
    let mut handoff = Handoff::open(&request)?;
    let script = folder
        .path()
        .join("アニメ - After Effects Clip Importer/Import into After Effects.jsx");
    handoff.reply("ready", Some(&script), None)?;
    assert!(handoff.reply("cancelled", None, None).is_err());
    let actual: serde_json::Value = serde_json::from_reader(std::fs::File::open(result)?)?;
    assert_eq!(
        actual,
        serde_json::json!({"version": 1, "status": "ready", "script": script})
    );
    assert_eq!(folder.path().read_dir()?.count(), 2);
    Ok(())
}

#[test]
fn permission_guidance_keeps_the_underlying_error() {
    #[cfg(unix)]
    let denied = io::Error::from_raw_os_error(1);
    #[cfg(not(unix))]
    let denied = io::Error::from(io::ErrorKind::PermissionDenied);
    let error = Err::<(), _>(denied)
        .context("Could not open the request")
        .unwrap_err();
    let shown = message(explain_permission(error, "Run the updated launcher."));
    assert!(shown.starts_with("Run the updated launcher."));
    assert!(shown.contains("Could not open the request"));

    let missing = io::Error::from(io::ErrorKind::NotFound);
    let shown = message(explain_permission(
        missing.into(),
        "Run the updated launcher.",
    ));
    assert!(!shown.contains("Run the updated launcher."));
}

#[cfg(target_os = "linux")]
#[path = "native_linux.rs"]
mod native_linux;

#[test]
fn desktop_commands_report_unavailable_viewer_state() -> Result<()> {
    let desktop = Desktop::default();
    let session = desktop.session.clone();
    let _ = std::thread::spawn(move || {
        let _locked = session.lock().unwrap();
        panic!("simulate an interrupted render");
    })
    .join();
    let app = test::mock_builder()
        .manage(desktop)
        .build(test::mock_context(test::noop_assets()))?;
    tauri::async_runtime::block_on(async {
        let state = || app.state::<Desktop>();
        let errors = [
            open_clip(PathBuf::from(FIXTURE), state()).await.err(),
            select_timeline(2, state()).await.err(),
            render_preview(0, None, PreviewView::Canvas, state())
                .await
                .err(),
            camera_outline(0, state()).await.err(),
        ];
        assert!(
            errors
                .iter()
                .all(|error| error.as_deref() == Some("Viewer state is unavailable."))
        );
    });
    Ok(())
}

#[cfg(unix)]
#[test]
fn handoff_can_retry_after_the_script_path_cannot_be_serialized() -> Result<()> {
    use std::os::unix::ffi::OsStringExt;
    let folder = tempfile::tempdir()?;
    let request = folder.path().join("request.json");
    let result = folder.path().join("result.json");
    write_request(&request, 1, &result, None)?;

    let mut handoff = Handoff::open(&request)?;
    let invalid = folder.path().join(OsString::from_vec(vec![0xff]));
    assert!(handoff.reply("ready", Some(&invalid), None).is_err());
    assert!(!result.exists());
    assert!(!handoff.finished);

    let script = folder.path().join("Import into After Effects.jsx");
    handoff.reply("ready", Some(&script), None)?;
    assert!(result.is_file());
    Ok(())
}
