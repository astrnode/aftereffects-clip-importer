use super::*;
use std::{
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tauri::{
    DragDropEvent, Listener, PhysicalPosition, RunEvent,
    ipc::{CallbackFn, InvokeBody, InvokeResponse, InvokeResponseBody},
    webview::InvokeRequest,
};

fn xdotool(args: &[&str]) -> Result<String> {
    let output = Command::new("xdotool").args(args).output()?;
    ensure!(
        output.status.success(),
        "xdotool {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?)
}

fn visible_dialog(title: &str) -> Result<String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Ok(matches) = xdotool(&["search", "--onlyvisible", "--name", title])
            && let Some(window) = matches.lines().last()
        {
            return Ok(window.to_owned());
        }
        thread::sleep(Duration::from_millis(100));
    }
    anyhow::bail!("The dialog {title} did not appear.");
}

fn close_dialog(title: &str, key: &str) -> Result<()> {
    let window = visible_dialog(title)?;
    eprintln!("Using {title} dialog {window}");
    for _ in 0..8 {
        thread::sleep(Duration::from_millis(250));
        if !dialog_is_visible(title, &window) {
            return Ok(());
        }
        xdotool(&["windowfocus", &window, "key", "--clearmodifiers", key])?;
    }
    ensure!(
        !dialog_is_visible(title, &window),
        "The dialog {title} did not close."
    );
    Ok(())
}

fn dialog_is_visible(title: &str, window: &str) -> bool {
    xdotool(&["search", "--onlyvisible", "--name", title])
        .is_ok_and(|matches| matches.lines().any(|id| id == window))
}

fn select_path(title: &str, path: &Path) -> Result<()> {
    let window = visible_dialog(title)?;
    eprintln!("Using {title} dialog {window}");
    thread::sleep(Duration::from_millis(500));
    xdotool(&["windowfocus", &window, "key", "--clearmodifiers", "ctrl+l"])?;
    thread::sleep(Duration::from_millis(250));
    xdotool(&["key", "ctrl+a"])?;
    xdotool(&[
        "type",
        "--clearmodifiers",
        path.to_str().context("Test path is not UTF-8.")?,
    ])?;
    for _ in 0..8 {
        thread::sleep(Duration::from_millis(250));
        if !dialog_is_visible(title, &window) {
            return Ok(());
        }
        xdotool(&["windowfocus", &window, "key", "--clearmodifiers", "Return"])?;
    }
    ensure!(
        !dialog_is_visible(title, &window),
        "The dialog {title} did not accept the path."
    );
    Ok(())
}

fn verify_drag_events(app: &AppHandle, webview: &WebviewWindow) -> Result<()> {
    let window = webview.as_ref().window();
    let position = PhysicalPosition::new(5.0, 10.0);
    let paths = vec![PathBuf::from(FIXTURE)];
    let (events, received) = mpsc::channel();
    let drag = events.clone();
    app.listen("clip-drag", move |event| {
        let _ = drag.send(event.payload().to_owned());
    });
    app.listen("clip-drop", move |event| {
        let _ = events.send(event.payload().to_owned());
    });
    for event in [
        DragDropEvent::Enter {
            paths: paths.clone(),
            position,
        },
        DragDropEvent::Over { position },
        DragDropEvent::Leave,
        DragDropEvent::Drop { paths, position },
    ] {
        forward_window_event(&window, &WindowEvent::DragDrop(event));
    }
    for expected in ["true", "false", "false", &serde_json::to_string(FIXTURE)?] {
        assert_eq!(received.recv_timeout(Duration::from_secs(2))?, expected);
    }
    Ok(())
}

#[test]
fn native_viewer_selects_files_and_folders_and_replies_to_after_effects() -> Result<()> {
    if std::env::var_os("CLIP_IMPORTER_NATIVE_TESTS").is_none() {
        return Ok(());
    }
    let root = tempfile::tempdir()?;
    let destination = root.path().join("footage");
    fs::create_dir(&destination)?;
    let result = root.path().join("result.json");
    let request = root.path().join("request.json");
    write_request(&request, 1, &result, None)?;
    let (desktop, _) =
        launch([OsString::from("--ae-request"), request.into_os_string()].into_iter())?;
    let handoff = desktop.handoff.clone();
    let app = build_app(tauri::Builder::default().any_thread(), desktop, None)?;
    let (outcome, report) = mpsc::channel();
    let code = app.run_return(move |app, event| {
        if matches!(event, RunEvent::Ready) {
            let app = app.clone();
            let watchdog = app.clone();
            let outcome = outcome.clone();
            let destination = destination.clone();
            thread::spawn(move || {
                let complete = exercise_desktop(&app, &destination);
                if let Err(error) = &complete {
                    eprintln!("{error:#}");
                }
                let _ = outcome.send(complete);
                app.exit(0);
            });
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(75));
                watchdog.exit(1);
            });
        }
        finish_app(&handoff, event);
    });
    ensure!(
        code == 0,
        "The desktop event loop did not exit successfully."
    );
    report.recv_timeout(Duration::from_secs(2))??;
    let reply: Value = serde_json::from_reader(fs::File::open(result)?)?;
    assert_eq!(reply["status"], "ready");
    Ok(())
}

fn invoke(
    app: &AppHandle,
    window: &WebviewWindow,
    command: &str,
    arguments: Value,
) -> Result<InvokeResponseBody> {
    let (send, receive) = mpsc::sync_channel(1);
    window.as_ref().clone().on_message(
        InvokeRequest {
            cmd: command.to_owned(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse()?,
            body: InvokeBody::Json(arguments),
            headers: Default::default(),
            invoke_key: app.invoke_key().to_owned(),
        },
        Box::new(move |_, _, response, _, _| {
            let _ = send.send(response);
        }),
    );
    match receive.recv_timeout(Duration::from_secs(15))? {
        InvokeResponse::Ok(body) => Ok(body),
        InvokeResponse::Err(error) => anyhow::bail!("{command}: {}", error.0),
    }
}

fn exercise_desktop(app: &AppHandle, destination: &Path) -> Result<()> {
    let window = app
        .get_webview_window("main")
        .context("Missing desktop window.")?;
    verify_drag_events(app, &window)?;
    let invoke = |command, arguments| invoke(app, &window, command, arguments);
    let no_args = json!({});
    let crop = json!({"crop": true});
    let initial: Value = invoke("launch_info", no_args.clone())?.deserialize()?;
    assert_eq!(initial["project"], "Synthetic");
    assert!(initial["document"].is_null());
    assert!(invoke("export_animation", crop.clone()).is_err());

    let cancel = thread::spawn(|| close_dialog("^Open File$", "Escape"));
    let selection: Option<PathBuf> = invoke("choose_clip", no_args.clone())?.deserialize()?;
    cancel.join().expect("dialog driver")?;
    ensure!(selection.is_none(), "Opening a file was not cancelled.");

    let fixture = fs::canonicalize(FIXTURE)?;
    let source = fixture.clone();
    let choose = thread::spawn(move || select_path("^Open File$", &source));
    let selection: Option<PathBuf> = invoke("choose_clip", no_args)?.deserialize()?;
    choose.join().expect("dialog driver")?;
    ensure!(
        selection.as_deref() == Some(fixture.as_path()),
        "The chosen fixture path changed."
    );
    let info: Value = invoke("open_clip", json!({"path": fixture}))?.deserialize()?;
    assert_eq!(info["timelineId"], 1);
    let another: Value = invoke("select_timeline", json!({"id": 2}))?.deserialize()?;
    assert_eq!(another["timelineId"], 2);
    invoke("select_timeline", json!({"id": 1}))?;
    let preview = invoke("render_preview", json!({"frame": 2, "view": "canvas"}))?;
    assert!(
        matches!(preview, InvokeResponseBody::Raw(bytes) if bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
    );
    let outline: Value = invoke("camera_outline", json!({"frame": 2}))?.deserialize()?;
    assert!(outline.is_null());

    const SAVE: &str = "^Choose where to keep the After Effects footage$";
    let cancel = thread::spawn(|| close_dialog(SAVE, "Escape"));
    let cancelled: Value = invoke("export_animation", crop.clone())?.deserialize()?;
    cancel.join().expect("dialog driver")?;
    ensure!(cancelled.is_null(), "Export was not cancelled.");

    let folder = destination.to_owned();
    let choose = thread::spawn(move || select_path(SAVE, &folder));
    let receipt: Value =
        invoke("export_animation", json!({"crop": true, "operationId": 1}))?.deserialize()?;
    choose.join().expect("dialog driver")?;
    let script = PathBuf::from(
        receipt["script"]
            .as_str()
            .context("No package was exported.")?,
    );
    assert!(script.starts_with(destination));
    assert!(script.is_file());
    assert_eq!(receipt["sentToAfterEffects"], true);
    Ok(())
}
