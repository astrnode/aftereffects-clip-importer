#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use anyhow::{Context, Result, ensure};
use clip_core::{
    Document, ExportResult, Metadata, Renderer, export_package, suggested_destination, write_png,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::{AppHandle, Emitter, State, WebviewWindow, WindowEvent, ipc::Response};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

#[cfg(target_os = "macos")]
const FOLDER_ACCESS_HELP: &str = " If macOS blocked a protected folder, allow access for Clip Bridge in System Settings > Privacy & Security > Files & Folders.";
#[cfg(not(target_os = "macos"))]
const FOLDER_ACCESS_HELP: &str = "";

#[derive(Deserialize)]
struct RequestFile {
    version: u32,
    result: PathBuf,
    project: Project,
}

#[derive(Deserialize)]
struct Project {
    name: String,
    path: Option<PathBuf>,
}

#[derive(Serialize)]
struct Reply<'a> {
    version: u32,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    script: Option<&'a Path>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'a str>,
}

struct Handoff {
    request: RequestFile,
    finished: bool,
}

impl Handoff {
    fn open(path: &Path) -> Result<Self> {
        let file = fs::File::open(path)
            .with_context(|| {
                format!("Could not read the After Effects request at {}", path.display())
            })
            .map_err(|error| {
                explain_permission(error, "Access to the After Effects request was denied. \
                    Close this window and run the updated Clip Bridge.jsx included with the app. \
                    If the issue persists, check that your account can read and write the request folder.")
            })?;
        let request: RequestFile = serde_json::from_reader(file).with_context(|| {
            format!("Invalid After Effects launch request at {}", path.display())
        })?;
        ensure!(
            request.version == 1
                && request.result.is_absolute()
                && request.result.parent() == path.parent()
                && request
                    .result
                    .file_name()
                    .is_some_and(|name| name == "result.json"),
            "Invalid After Effects launch request."
        );
        if let Some(project) = &request.project.path {
            ensure!(project.is_absolute(), "Invalid After Effects project path.");
        }
        Ok(Self {
            request,
            finished: false,
        })
    }

    fn reply(
        &mut self,
        status: &'static str,
        script: Option<&Path>,
        message: Option<&str>,
    ) -> Result<()> {
        ensure!(
            !self.finished,
            "This After Effects import has already ended."
        );
        let target = &self.request.result;
        let mut file =
            tempfile::NamedTempFile::new_in(target.parent().context("Missing result folder.")?)?;
        serde_json::to_writer(
            &mut file,
            &Reply {
                version: 1,
                status,
                script,
                message,
            },
        )?;
        file.flush()?;
        file.persist_noclobber(target)?;
        self.finished = true;
        Ok(())
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum PreviewView {
    Canvas,
    Crop,
    Camera,
}

struct Session {
    document: Arc<Document>,
    preview: Option<(PreviewView, Renderer)>,
}

impl Session {
    fn open(path: &Path, timeline: Option<i64>) -> Result<Self> {
        ensure!(
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("clip")),
            "Choose a Clip Studio Paint .clip file."
        );
        Ok(Self {
            document: Arc::new(Document::open(path, timeline).map_err(|error| {
                explain_permission(error, format!(
                    "Access was denied while opening the .clip file. \
                    Use Open .clip to select it, or move it to a folder you can read.{FOLDER_ACCESS_HELP}"
                ))
            })?),
            preview: None,
        })
    }

    fn preview(&mut self, frame: i32, cel: Option<i64>, view: PreviewView) -> Result<Vec<u8>> {
        if !self
            .preview
            .as_ref()
            .is_some_and(|(current, _)| *current == view)
        {
            let renderer = match view {
                PreviewView::Camera => Renderer::camera_preview(self.document.clone())?,
                PreviewView::Canvas | PreviewView::Crop => {
                    Renderer::new(self.document.clone(), view == PreviewView::Crop)?
                }
            };
            self.preview = Some((view, renderer));
        }
        let (_, renderer) = self
            .preview
            .as_mut()
            .context("The preview renderer is unavailable.")?;
        let image = match cel {
            Some(id) => renderer.asset(id)?,
            None => Arc::new(renderer.frame(frame)?),
        };
        let scaled = image.preview(1200);
        let mut png = Vec::new();
        write_png(scaled.as_ref().unwrap_or(&image), &mut png)?;
        Ok(png)
    }
}

#[derive(Default, Clone)]
struct Desktop {
    session: Arc<Mutex<Option<Session>>>,
    handoff: Arc<Mutex<Option<Handoff>>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LaunchInfo {
    project: Option<String>,
    document: Option<Metadata>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportReceipt {
    #[serde(flatten)]
    result: ExportResult,
    sent_to_after_effects: bool,
    handoff_error: Option<String>,
}

fn message(error: impl std::fmt::Display) -> String {
    format!("{error:#}")
}

fn explain_permission(error: anyhow::Error, help: impl Into<String>) -> anyhow::Error {
    if error.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
    }) {
        error.context(help.into())
    } else {
        error
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(message)?
        .map_err(message)
}

#[tauri::command]
fn launch_info(desktop: State<Desktop>) -> Result<LaunchInfo, String> {
    let project = desktop
        .handoff
        .lock()
        .map_err(message)?
        .as_ref()
        .filter(|handoff| !handoff.finished)
        .map(|handoff| handoff.request.project.name.clone());
    let document = desktop
        .session
        .lock()
        .map_err(message)?
        .as_ref()
        .map(|session| session.document.metadata.clone());
    Ok(LaunchInfo { project, document })
}

#[tauri::command]
async fn choose_clip(app: AppHandle, window: WebviewWindow) -> Result<Option<PathBuf>, String> {
    blocking(move || {
        let file = app
            .dialog()
            .file()
            .set_parent(&window)
            .add_filter("Clip Studio Paint", &["clip"])
            .blocking_pick_file();
        file.map(|path| path.into_path().map_err(Into::into))
            .transpose()
    })
    .await
}

#[tauri::command]
async fn open_clip(path: PathBuf, desktop: State<'_, Desktop>) -> Result<Metadata, String> {
    let desktop = desktop.inner().clone();
    blocking(move || {
        let session = Session::open(&path, None)?;
        let metadata = session.document.metadata.clone();
        *desktop
            .session
            .lock()
            .map_err(|_| anyhow::anyhow!("Viewer state is unavailable."))? = Some(session);
        Ok(metadata)
    })
    .await
}

#[tauri::command]
async fn select_timeline(id: i64, desktop: State<'_, Desktop>) -> Result<Metadata, String> {
    let desktop = desktop.inner().clone();
    blocking(move || {
        let mut opened = desktop
            .session
            .lock()
            .map_err(|_| anyhow::anyhow!("Viewer state is unavailable."))?;
        let old = opened.as_ref().context("Open a .clip file first.")?;
        let session = Session::open(&old.document.path, Some(id))?;
        let metadata = session.document.metadata.clone();
        *opened = Some(session);
        Ok(metadata)
    })
    .await
}

#[tauri::command]
async fn render_preview(
    frame: i32,
    cel: Option<i64>,
    view: PreviewView,
    desktop: State<'_, Desktop>,
) -> Result<Response, String> {
    let desktop = desktop.inner().clone();
    blocking(move || {
        let mut session = desktop
            .session
            .lock()
            .map_err(|_| anyhow::anyhow!("Viewer state is unavailable."))?;
        let session = session.as_mut().context("Open a .clip file first.")?;
        Ok(Response::new(session.preview(frame, cel, view)?))
    })
    .await
}

#[tauri::command]
async fn camera_outline(
    frame: i32,
    desktop: State<'_, Desktop>,
) -> Result<Option<[[f64; 2]; 4]>, String> {
    let desktop = desktop.inner().clone();
    blocking(move || {
        let session = desktop
            .session
            .lock()
            .map_err(|_| anyhow::anyhow!("Viewer state is unavailable."))?;
        let session = session.as_ref().context("Open a .clip file first.")?;
        Ok(session.document.camera_outline(frame))
    })
    .await
}

#[tauri::command]
async fn export_animation(
    crop: bool,
    desktop: State<'_, Desktop>,
    app: AppHandle,
    window: WebviewWindow,
) -> Result<Option<ExportReceipt>, String> {
    let desktop = desktop.inner().clone();
    blocking(move || {
        let document = desktop
            .session
            .lock()
            .map_err(|_| anyhow::anyhow!("Viewer state is unavailable."))?
            .as_ref()
            .context("Open a .clip file first.")?
            .document
            .clone();
        let mut picker = app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choose where to keep the After Effects footage");
        if let Some(folder) = document.path.parent() {
            picker = picker.set_directory(folder);
        }
        let Some(parent) = picker.blocking_pick_folder() else {
            return Ok(None);
        };
        let destination = suggested_destination(&parent.into_path()?, &document.metadata.name);
        let result = export_package(document, &destination, crop).map_err(|error| {
            explain_permission(error, format!(
                "Access was denied while exporting to {}. Choose a folder you can write to and retry.{FOLDER_ACCESS_HELP}",
                destination.display()
            ))
        })?;
        let mut sent_to_after_effects = false;
        let mut handoff_error = None;
        if let Some(handoff) = desktop
            .handoff
            .lock()
            .map_err(|_| anyhow::anyhow!("After Effects handoff is unavailable."))?
            .as_mut()
            .filter(|handoff| !handoff.finished)
        {
            match handoff.reply("ready", Some(&result.script), None) {
                Ok(()) => sent_to_after_effects = true,
                Err(error) => {
                    handoff_error = Some(message(explain_permission(
                        error,
                        format!(
                            "Clip Bridge saved the package. Access to the After Effects response was denied. \
                            Check that your account can write in the folder containing {} before starting a new import.",
                            handoff.request.result.display()
                        ),
                    )));
                }
            }
        }
        Ok(Some(ExportReceipt {
            result,
            sent_to_after_effects,
            handoff_error,
        }))
    })
    .await
}

fn launch() -> Result<(Desktop, Option<String>)> {
    let mut args = std::env::args_os().skip(1);
    let desktop = Desktop::default();
    let mut startup_error = None;
    if let Some(first) = args.next() {
        if first == "--ae-request" {
            let path = PathBuf::from(args.next().context("Missing After Effects request file.")?);
            let request = Handoff::open(&path)?;
            let mut handoff = desktop
                .handoff
                .lock()
                .map_err(|_| anyhow::anyhow!("After Effects handoff is unavailable."))?;
            *handoff = Some(request);
        } else if Path::new(&first)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("clip"))
        {
            match Session::open(Path::new(&first), None) {
                Ok(session) => {
                    *desktop
                        .session
                        .lock()
                        .map_err(|_| anyhow::anyhow!("Viewer state is unavailable."))? =
                        Some(session);
                }
                Err(error) => startup_error = Some(message(error)),
            }
        }
    }
    Ok((desktop, startup_error))
}

fn main() {
    let (desktop, startup_error) = match launch() {
        Ok(context) => context,
        Err(error) => (Desktop::default(), Some(message(error))),
    };
    let handoff = desktop.handoff.clone();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(desktop)
        .setup(move |app| {
            if let Some(error) = startup_error {
                app.dialog()
                    .message(error)
                    .title("Clip Bridge")
                    .kind(MessageDialogKind::Error)
                    .show(|_| {});
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            launch_info,
            choose_clip,
            open_clip,
            select_timeline,
            render_preview,
            camera_outline,
            export_animation
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(event) = event {
                use tauri::DragDropEvent;
                match event {
                    DragDropEvent::Enter { .. } => {
                        let _ = window.emit("clip-drag", true);
                    }
                    DragDropEvent::Leave => {
                        let _ = window.emit("clip-drag", false);
                    }
                    DragDropEvent::Drop { paths, .. } => {
                        let _ = window.emit("clip-drag", false);
                        if let Some(path) = paths.first() {
                            let _ = window.emit("clip-drop", path);
                        }
                    }
                    _ => {}
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("Build the Clip Bridge desktop app");
    app.run(move |_, event| {
        if matches!(event, tauri::RunEvent::Exit)
            && let Ok(mut active) = handoff.lock()
            && let Some(handoff) = active.as_mut().filter(|handoff| !handoff.finished)
        {
            let _ = handoff.reply("cancelled", None, None);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Handoff, explain_permission, message};
    use anyhow::Context;
    use std::{fs, io};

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
            .join("アニメ - Clip Bridge/Import into After Effects.jsx");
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
}
