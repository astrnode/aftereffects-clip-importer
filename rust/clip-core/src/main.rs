use anyhow::{Context, Result, bail};
use clip_core::{Document, Renderer, export_layers, export_package, write_png};
use std::{env, fs::OpenOptions, io::BufWriter, path::PathBuf, sync::Arc};

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args
        .next()
        .and_then(|s| s.into_string().ok())
        .unwrap_or_default();
    if command == "--help" || command.is_empty() {
        println!(
            "clip-render inspect <file.clip> [--timeline ID]\nclip-render frame <file.clip> <output.png> [--frame N] [--crop]\nclip-render export <file.clip> <new folder> [--crop]\nclip-render layers <file.clip> <new folder> [--crop]\nclip-render layer <file.clip> <output.png> --layer ID [--crop]"
        );
        return Ok(());
    }
    let path = PathBuf::from(args.next().context("A .clip file is required.")?);
    let destination = if command == "inspect" {
        None
    } else {
        Some(PathBuf::from(
            args.next().context("An output path is required.")?,
        ))
    };
    let mut timeline = None;
    let mut frame = None;
    let mut layer = None;
    let mut crop = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--crop") => crop = true,
            Some("--frame") => {
                frame = Some(
                    args.next()
                        .and_then(|s| s.into_string().ok())
                        .context("Missing frame number.")?
                        .parse()?,
                )
            }
            Some("--layer") => {
                layer = Some(
                    args.next()
                        .and_then(|s| s.into_string().ok())
                        .context("Missing layer ID.")?
                        .parse()?,
                )
            }
            Some("--timeline") => {
                timeline = Some(
                    args.next()
                        .and_then(|s| s.into_string().ok())
                        .context("Missing timeline ID.")?
                        .parse()?,
                )
            }
            _ => bail!("Unexpected option {arg:?}."),
        }
    }
    let doc = Arc::new(Document::open(path, timeline)?);
    match command.as_str() {
        "inspect" => println!("{}", serde_json::to_string_pretty(&doc.metadata)?),
        "export" => {
            let result = export_package(doc, &destination.unwrap(), crop)?;
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        "layers" => println!(
            "Exported {} CLIP layers.",
            export_layers(doc, &destination.unwrap(), crop)?
        ),
        "frame" | "layer" => {
            let frame = frame.unwrap_or(doc.metadata.current);
            let mut renderer = Renderer::new(doc, crop)?;
            let image = if command == "frame" {
                renderer.frame(frame)?
            } else {
                renderer.layer(layer.context("Use --layer ID.")?)?
            };
            let path = destination.unwrap();
            let file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path)?;
            if let Err(error) = write_png(&image, BufWriter::new(file)) {
                let _ = std::fs::remove_file(path);
                return Err(error);
            }
            for warning in renderer.warnings() {
                eprintln!("Warning: {warning}");
            }
        }
        _ => bail!("Unknown clip-render command. Run with --help."),
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("After Effects Clip Importer: {error:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
