#![cfg(target_os = "linux")]

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    os::raw::c_long,
    path::Path,
    process::{Child, Command, ExitStatus},
    ptr, thread,
    time::{Duration, Instant},
};
use x11_dl::xlib;

#[test]
fn desktop_executable_shuts_down_a_valid_handoff_and_displays_an_invalid_request() -> Result<()> {
    if std::env::var_os("CLIP_IMPORTER_NATIVE_TESTS").is_none() {
        return Ok(());
    }
    let folder = tempfile::tempdir()?;
    let request = folder.path().join("request.json");
    let result = folder.path().join("result.json");
    fs::write(
        &request,
        serde_json::to_vec(&json!({
            "version": 1,
            "result": result,
            "project": { "name": "Synthetic project" },
        }))?,
    )?;

    launch_and_close(&request, 1)?;
    let reply: Value = serde_json::from_slice(&fs::read(result)?)?;
    assert_eq!(reply, json!({"version": 1, "status": "cancelled"}));
    launch_and_close(&folder.path().join("missing.json"), 2)?;
    Ok(())
}

fn launch_and_close(request: &Path, expected_windows: usize) -> Result<()> {
    let config = tempfile::tempdir()?;
    let mut app = Command::new(env!("CARGO_BIN_EXE_aftereffects-clip-importer"))
        .env("XDG_CONFIG_HOME", config.path().join("config"))
        .env("XDG_DATA_HOME", config.path().join("data"))
        .env("XDG_CACHE_HOME", config.path().join("cache"))
        .env("WEBKIT_DISABLE_DMABUF_RENDERER", "1")
        .args(["--ae-request"])
        .arg(request)
        .spawn()?;
    let outcome = close_windows(&mut app, expected_windows);
    if app.try_wait()?.is_none() {
        app.kill()?;
    }
    let status = app.wait()?;
    outcome?;
    ensure!(
        status.success(),
        "The desktop application exited with {status}."
    );
    Ok(())
}

fn close_windows(app: &mut Child, count: usize) -> Result<ExitStatus> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let process = app.id().to_string();
    while Instant::now() < deadline {
        if let Some(status) = app.try_wait()? {
            anyhow::bail!("The desktop application exited before opening its window ({status}).");
        }
        let windows = Command::new("xdotool")
            .args([
                "search",
                "--all",
                "--onlyvisible",
                "--pid",
                &process,
                "--name",
                "^After Effects Clip Importer$",
            ])
            .output()?;
        let windows: Vec<_> = String::from_utf8(windows.stdout)?
            .lines()
            .map(str::parse::<xlib::Window>)
            .collect::<Result<_, _>>()?;
        if windows.len() >= count {
            for id in windows.into_iter().rev() {
                send_close_event(id)?;
            }
            while Instant::now() < deadline {
                if let Some(status) = app.try_wait()? {
                    return Ok(status);
                }
                thread::sleep(Duration::from_millis(100));
            }
            anyhow::bail!("The desktop application did not exit after its windows closed.");
        }
        thread::sleep(Duration::from_millis(100));
    }
    anyhow::bail!("The expected desktop windows did not appear.");
}

fn send_close_event(window: xlib::Window) -> Result<()> {
    let x11 = xlib::Xlib::open().context("Load the X11 display library")?;
    // The test owns this connection to the disposable Xvfb display. Request a
    // normal window close so Tauri gets an exit event and writes the handoff reply.
    unsafe {
        let display = (x11.XOpenDisplay)(ptr::null());
        ensure!(!display.is_null(), "Connect to the Xvfb display.");
        let protocols = (x11.XInternAtom)(display, c"WM_PROTOCOLS".as_ptr(), xlib::False);
        let close = (x11.XInternAtom)(display, c"WM_DELETE_WINDOW".as_ptr(), xlib::False);
        let mut data = xlib::ClientMessageData::new();
        data.set_long(0, close as c_long);
        let mut event = xlib::XEvent {
            client_message: xlib::XClientMessageEvent {
                type_: xlib::ClientMessage,
                serial: 0,
                send_event: xlib::True,
                display,
                window,
                message_type: protocols,
                format: 32,
                data,
            },
        };
        let sent = (x11.XSendEvent)(display, window, xlib::False, 0, &mut event);
        (x11.XCloseDisplay)(display);
        ensure!(sent != 0, "Send the window-manager close request.");
    }
    Ok(())
}
