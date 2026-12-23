use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProgressMessage {
    pub message: String,
    pub percent: usize,
}

impl ProgressMessage {
    pub fn new(message: String, completed: usize, total: usize) -> Self {
        Self {
            message,
            // Completion is confirmed by the command's final receipt.
            percent: (completed.saturating_mul(100) / total.max(1)).min(99),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub(super) enum ImportUpdate {
    Progress {
        message: String,
        completed: usize,
        total: usize,
    },
    Complete,
    Deferred {
        message: String,
    },
    Error {
        message: String,
    },
}

pub(super) struct ImportProgressFile(PathBuf);

impl ImportProgressFile {
    pub fn create(path: PathBuf) -> Result<Self> {
        File::create_new(&path).context("Create After Effects progress file")?;
        Ok(Self(path))
    }

    pub fn cleanup(path: &Path) {
        let _ = fs::remove_file(path);
        if let Some(parent) = path.parent() {
            // The launcher consumes the request and result; remove the directory when empty.
            let _ = fs::remove_dir(parent);
        }
    }

    // After Effects appends complete JSON records as it creates the composition.
    pub fn wait(
        &self,
        timeout: Duration,
        mut progress: impl FnMut(String, usize, usize),
    ) -> Result<ImportUpdate> {
        let mut reader = BufReader::new(File::open(&self.0)?);
        let mut line = Vec::new();
        let mut last_update = Instant::now();
        loop {
            if reader.read_until(b'\n', &mut line)? != 0 && line.ends_with(b"\n") {
                let record = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&line);
                let update: ImportUpdate =
                    serde_json::from_slice(record).context("Read After Effects import progress")?;
                line.clear();
                last_update = Instant::now();
                match update {
                    ImportUpdate::Progress {
                        message,
                        completed,
                        total,
                    } => {
                        progress(message, completed, total);
                        continue;
                    }
                    terminal => return Ok(terminal),
                }
            }
            if last_update.elapsed() >= timeout {
                return Ok(ImportUpdate::Deferred {
                    message: "The package was sent. Check After Effects to finish the import."
                        .to_owned(),
                });
            }
            thread::sleep(Duration::from_millis(75));
        }
    }
}

impl Drop for ImportProgressFile {
    fn drop(&mut self) {
        Self::cleanup(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn progress_reassembles_partial_records_and_cleans_up() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("progress.jsonl");
        let file = ImportProgressFile::create(path.clone())?;
        assert!(ImportProgressFile::create(path.clone()).is_err());
        fs::write(
            &path,
            b"\xef\xbb\xbf{\"status\":\"progress\",\"message\":\"Importing footage\"",
        )?;
        let writer_path = path.clone();
        let writer = thread::spawn(move || -> Result<()> {
            thread::sleep(Duration::from_millis(10));
            let mut writer = fs::OpenOptions::new().append(true).open(writer_path)?;
            writeln!(writer, ",\"completed\":1,\"total\":2}}")?;
            writeln!(writer, "{{\"status\":\"complete\"}}")?;
            Ok(())
        });
        let mut updates = Vec::new();
        let terminal = file.wait(Duration::from_secs(2), |message, completed, total| {
            updates.push((message, completed, total));
        })?;
        writer.join().unwrap()?;
        assert!(matches!(terminal, ImportUpdate::Complete));
        assert_eq!(updates, vec![("Importing footage".to_owned(), 1, 2)]);
        drop(file);
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn progress_reports_errors_and_unavailable_host() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("progress.jsonl");
        let file = ImportProgressFile::create(path.clone())?;
        assert!(matches!(
            file.wait(Duration::ZERO, |_, _, _| {})?,
            ImportUpdate::Deferred { .. }
        ));
        fs::write(
            &path,
            b"{\"status\":\"error\",\"message\":\"Import failed\"}\n",
        )?;
        assert!(
            matches!(file.wait(Duration::ZERO, |_, _, _| {} )?, ImportUpdate::Error { message } if message == "Import failed")
        );
        fs::write(&path, b"invalid JSON\n")?;
        assert!(file.wait(Duration::ZERO, |_, _, _| {}).is_err());
        Ok(())
    }
}
