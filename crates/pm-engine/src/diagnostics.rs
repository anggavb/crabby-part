//! Sanitized diagnostic archive (`.zip`) export for troubleshooting and opt-in bug reports.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::logging::format_utc_timestamp;
use crate::paths::{AppPaths, unique_temp_suffix};
use crate::sanitizer::Sanitizer;

const MAX_LOG_BYTES_PER_FILE: u64 = 5 * 1024 * 1024;

/// Anonymous runtime metadata embedded in diagnostic archives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticsMetadata {
    pub app_name: String,
    pub app_version: String,
    pub os_family: String,
    pub arch: String,
    pub windows_version: String,
    pub exported_at_utc: String,
    pub portable_mode: bool,
}

/// Errors produced while building a diagnostics `.zip` archive.
#[derive(Debug, Error)]
pub enum DiagnosticsError {
    #[error("failed to create diagnostics output directory '{path}'")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to serialize diagnostics JSON")]
    Serialize(#[from] serde_json::Error),
    #[error("failed to write temporary diagnostics archive '{path}'")]
    WriteTemp {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to build zip archive")]
    Zip(#[from] zip::result::ZipError),
    #[error("failed to read log directory or file '{path}'")]
    ReadLog {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to replace diagnostics archive '{path}'")]
    Replace {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Exports sanitized session logs, anonymous layout metadata, and app/OS versions to a `.zip`.
pub fn export_diagnostics_zip(
    paths: &AppPaths,
    layout_snapshot: &Value,
    output_path: &Path,
) -> Result<(), DiagnosticsError> {
    let sanitizer = Sanitizer::from_env();
    export_diagnostics_zip_with_sanitizer(paths, layout_snapshot, output_path, &sanitizer)
}

pub(crate) fn export_diagnostics_zip_with_sanitizer(
    paths: &AppPaths,
    layout_snapshot: &Value,
    output_path: &Path,
    sanitizer: &Sanitizer,
) -> Result<(), DiagnosticsError> {
    let parent = output_path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|source| DiagnosticsError::CreateDir {
        path: parent.to_path_buf(),
        source,
    })?;

    let file_name = output_path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_else(|| "diagnostics.zip".into());
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", unique_temp_suffix()));

    let write_result = write_diagnostics_archive(&tmp_path, paths, layout_snapshot, sanitizer);
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(source) = fs::rename(&tmp_path, output_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(DiagnosticsError::Replace {
            path: output_path.to_path_buf(),
            source,
        });
    }

    Ok(())
}

fn write_diagnostics_archive(
    tmp_path: &Path,
    paths: &AppPaths,
    layout_snapshot: &Value,
    sanitizer: &Sanitizer,
) -> Result<(), DiagnosticsError> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp_path)
        .map_err(|source| DiagnosticsError::WriteTemp {
            path: tmp_path.to_path_buf(),
            source,
        })?;

    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut zip = ZipWriter::new(file);

    let metadata = DiagnosticsMetadata {
        app_name: "CrabbyPart".to_owned(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        os_family: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        windows_version: detect_windows_version(),
        exported_at_utc: format_utc_timestamp(SystemTime::now()),
        portable_mode: paths.is_portable_dir_writable,
    };
    let metadata_json = serde_json::to_vec_pretty(&metadata)?;
    zip.start_file("metadata.json", options)?;
    zip.write_all(&metadata_json)
        .map_err(|source| DiagnosticsError::WriteTemp {
            path: tmp_path.to_path_buf(),
            source,
        })?;

    let sanitized_layout = sanitizer.sanitize_json(layout_snapshot, true);
    let layout_json = serde_json::to_vec_pretty(&sanitized_layout)?;
    zip.start_file("layout_snapshot.json", options)?;
    zip.write_all(&layout_json)
        .map_err(|source| DiagnosticsError::WriteTemp {
            path: tmp_path.to_path_buf(),
            source,
        })?;

    for log_path in collect_log_files(&paths.logs_dir)? {
        let Some(name) = log_path.file_name() else {
            continue;
        };
        let raw_text = read_tail_lossy(&log_path, MAX_LOG_BYTES_PER_FILE)?;
        let sanitized_text = sanitizer.sanitize_text(&raw_text);
        let entry_name = format!("logs/{}", name.to_string_lossy());
        zip.start_file(entry_name, options)?;
        zip.write_all(sanitized_text.as_bytes())
            .map_err(|source| DiagnosticsError::WriteTemp {
                path: tmp_path.to_path_buf(),
                source,
            })?;
    }

    let finished_file = zip.finish()?;
    finished_file
        .sync_all()
        .map_err(|source| DiagnosticsError::WriteTemp {
            path: tmp_path.to_path_buf(),
            source,
        })?;
    Ok(())
}

fn collect_log_files(logs_dir: &Path) -> Result<Vec<PathBuf>, DiagnosticsError> {
    if !logs_dir.exists() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    let entries = fs::read_dir(logs_dir).map_err(|source| DiagnosticsError::ReadLog {
        path: logs_dir.to_path_buf(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| DiagnosticsError::ReadLog {
            path: logs_dir.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("log") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn read_tail_lossy(path: &Path, max_bytes: u64) -> Result<String, DiagnosticsError> {
    let mut file = File::open(path).map_err(|source| DiagnosticsError::ReadLog {
        path: path.to_path_buf(),
        source,
    })?;
    let len = file
        .metadata()
        .map_err(|source| DiagnosticsError::ReadLog {
            path: path.to_path_buf(),
            source,
        })?
        .len();
    let mut buf = Vec::with_capacity(len.min(max_bytes) as usize);
    if len > max_bytes {
        file.seek(SeekFrom::End(-(max_bytes as i64)))
            .map_err(|source| DiagnosticsError::ReadLog {
                path: path.to_path_buf(),
                source,
            })?;
    }
    file.read_to_end(&mut buf)
        .map_err(|source| DiagnosticsError::ReadLog {
            path: path.to_path_buf(),
            source,
        })?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(windows)]
pub(crate) fn detect_windows_version() -> String {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = Command::new("cmd")
        .args(["/d", "/c", "ver"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match output {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if text.is_empty() {
                "unknown (windows)".to_owned()
            } else {
                text
            }
        }
        _ => "unknown (windows)".to_owned(),
    }
}

#[cfg(not(windows))]
pub(crate) fn detect_windows_version() -> String {
    format!("non-windows ({})", std::env::consts::OS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sanitizer::REDACTED;
    use serde_json::json;
    use zip::ZipArchive;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("crabbypart-diag-{label}-{}", unique_temp_suffix()));
            fs::create_dir_all(&path).expect("create temp test dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn export_diagnostics_zip_contains_sanitized_logs_layout_and_metadata() {
        let dir = TestDir::new("zip");
        let paths = AppPaths::new(dir.path().join("data"), true);
        paths.ensure_dirs().expect("create app dirs");

        let log_file = paths.logs_dir.join("session_2026-12-25.log");
        fs::write(
            &log_file,
            "2026-12-25T10:00:00.000Z INFO pm_engine reading C:\\Users\\Alice\\Docs\\secret.txt\n",
        )
        .expect("write log file");

        let layout = json!({
            "disk_count": 1,
            "partitions": [{
                "label": "Alice Photos",
                "gpt_name": "Personal Data",
                "filesystem": "NTFS",
                "mount_path": r"C:\Users\Alice\Mount"
            }]
        });

        let zip_path = dir.path().join("out").join("diagnostics.zip");
        let sanitizer = Sanitizer::new(Some(r"C:\Users\Alice"));
        export_diagnostics_zip_with_sanitizer(&paths, &layout, &zip_path, &sanitizer)
            .expect("export diagnostics zip");

        let file = File::open(&zip_path).expect("open zip");
        let mut archive = ZipArchive::new(file).expect("parse zip archive");

        let mut names = Vec::new();
        for i in 0..archive.len() {
            names.push(
                archive
                    .by_index(i)
                    .expect("entry")
                    .name()
                    .expect("entry name")
                    .into_owned(),
            );
        }
        names.sort();
        assert_eq!(
            names,
            vec![
                "layout_snapshot.json",
                "logs/session_2026-12-25.log",
                "metadata.json"
            ]
        );

        let mut metadata_raw = String::new();
        archive
            .by_name("metadata.json")
            .expect("metadata entry")
            .read_to_string(&mut metadata_raw)
            .expect("read metadata");
        let metadata: DiagnosticsMetadata =
            serde_json::from_str(&metadata_raw).expect("parse metadata");
        assert_eq!(metadata.app_name, "CrabbyPart");
        assert_eq!(metadata.app_version, env!("CARGO_PKG_VERSION"));
        assert!(!metadata.windows_version.is_empty());
        assert!(metadata.portable_mode);
        assert!(!metadata_raw.contains("Alice"));

        let mut layout_raw = String::new();
        archive
            .by_name("layout_snapshot.json")
            .expect("layout entry")
            .read_to_string(&mut layout_raw)
            .expect("read layout");
        assert!(!layout_raw.contains("Alice"));
        assert!(!layout_raw.contains("Personal Data"));
        assert!(layout_raw.contains(REDACTED));

        let mut log_raw = String::new();
        archive
            .by_name("logs/session_2026-12-25.log")
            .expect("log entry")
            .read_to_string(&mut log_raw)
            .expect("read log");
        assert!(!log_raw.contains("Alice"));
        assert!(log_raw.contains(r"C:\Users\<REDACTED>\Docs\secret.txt"));

        let out_entries: Vec<_> = fs::read_dir(zip_path.parent().expect("parent"))
            .expect("read out dir")
            .map(|e| e.expect("entry").file_name())
            .collect();
        assert_eq!(out_entries.len(), 1, "no temporary zip file should remain");
    }

    #[test]
    fn export_diagnostics_zip_succeeds_without_existing_logs() {
        let dir = TestDir::new("empty-logs");
        let paths = AppPaths::new(dir.path().join("data"), false);
        let zip_path = dir.path().join("diagnostics.zip");

        export_diagnostics_zip(&paths, &json!({"disks": []}), &zip_path)
            .expect("export without logs");

        let mut archive =
            ZipArchive::new(File::open(&zip_path).expect("open zip")).expect("parse zip");
        assert_eq!(archive.len(), 2);
        assert!(archive.by_name("metadata.json").is_ok());
        assert!(archive.by_name("layout_snapshot.json").is_ok());
    }
}
