//! Portable data directory resolution and standard subdirectory layout.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

const PORTABLE_DATA_DIR: &str = "data";
const FALLBACK_APP_DIR: &str = "CrabbyPart";
const LOGS_SUBDIR: &str = "logs";
const BACKUPS_SUBDIR: &str = "backups";
const CRASH_REPORTS_SUBDIR: &str = "crash-reports";
const CONFIG_SUBDIR: &str = "config";
const SETTINGS_FILE_NAME: &str = "settings.json";

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

/// Resolved application data directories for portable or fallback storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub root: PathBuf,
    pub logs_dir: PathBuf,
    pub backups_dir: PathBuf,
    pub crash_reports_dir: PathBuf,
    pub config_dir: PathBuf,
    pub is_portable_dir_writable: bool,
}

/// Errors produced while resolving or creating application data directories.
#[derive(Debug, Error)]
pub enum PathsError {
    #[error("failed to determine executable path")]
    CurrentExe(#[source] io::Error),
    #[error("executable path has no parent directory")]
    MissingExecutableDir,
    #[error("portable data directory is not writable and LOCALAPPDATA is not set")]
    LocalAppDataMissing,
    #[error("failed to create directory '{path}'")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

impl AppPaths {
    /// Builds an `AppPaths` value anchored at `root` without performing I/O.
    pub fn new(root: PathBuf, is_portable_dir_writable: bool) -> Self {
        let logs_dir = root.join(LOGS_SUBDIR);
        let backups_dir = root.join(BACKUPS_SUBDIR);
        let crash_reports_dir = root.join(CRASH_REPORTS_SUBDIR);
        let config_dir = root.join(CONFIG_SUBDIR);
        Self {
            root,
            logs_dir,
            backups_dir,
            crash_reports_dir,
            config_dir,
            is_portable_dir_writable,
        }
    }

    /// Resolves data directories from the running executable path and `LOCALAPPDATA`.
    ///
    /// Prefers `<exe_dir>/data/` when writable; otherwise falls back to
    /// `%LOCALAPPDATA%\CrabbyPart\`.
    pub fn resolve() -> Result<Self, PathsError> {
        let exe_path = std::env::current_exe().map_err(PathsError::CurrentExe)?;
        let exe_dir = exe_path.parent().ok_or(PathsError::MissingExecutableDir)?;
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .filter(|val| !val.is_empty())
            .map(PathBuf::from);
        Self::resolve_from(exe_dir, local_app_data.as_deref())
    }

    /// Resolves and ensures data directories using explicit base paths.
    pub fn resolve_from(exe_dir: &Path, local_app_data: Option<&Path>) -> Result<Self, PathsError> {
        let portable_root = exe_dir.join(PORTABLE_DATA_DIR);
        if let Some(paths) = try_prepare_portable(&portable_root) {
            return Ok(paths);
        }

        let fallback_base = local_app_data
            .filter(|path| !path.as_os_str().is_empty())
            .ok_or(PathsError::LocalAppDataMissing)?;
        let paths = Self::new(fallback_base.join(FALLBACK_APP_DIR), false);
        paths.ensure_dirs()?;
        Ok(paths)
    }

    /// Creates the root and all standard subdirectories if they do not exist.
    pub fn ensure_dirs(&self) -> Result<(), PathsError> {
        for dir in [
            &self.root,
            &self.logs_dir,
            &self.backups_dir,
            &self.crash_reports_dir,
            &self.config_dir,
        ] {
            fs::create_dir_all(dir).map_err(|source| PathsError::CreateDir {
                path: dir.clone(),
                source,
            })?;
        }
        Ok(())
    }

    /// Path to the JSON settings file inside `config/`.
    pub fn settings_path(&self) -> PathBuf {
        self.config_dir.join(SETTINGS_FILE_NAME)
    }
}

pub(crate) fn unique_temp_suffix() -> String {
    let pid = std::process::id();
    let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{pid}-{nanos}-{seq}")
}

fn try_prepare_portable(portable_root: &Path) -> Option<AppPaths> {
    let created_root = if portable_root.exists() {
        if !portable_root.is_dir() {
            return None;
        }
        false
    } else {
        fs::create_dir(portable_root).ok()?;
        true
    };

    if !probe_dir_writable(portable_root) {
        if created_root {
            let _ = fs::remove_dir(portable_root);
        }
        return None;
    }

    let paths = AppPaths::new(portable_root.to_path_buf(), true);
    if paths.ensure_dirs().is_err() {
        if created_root {
            cleanup_created_portable_dirs(&paths);
        }
        return None;
    }
    Some(paths)
}

fn cleanup_created_portable_dirs(paths: &AppPaths) {
    for dir in [
        &paths.logs_dir,
        &paths.backups_dir,
        &paths.crash_reports_dir,
        &paths.config_dir,
        &paths.root,
    ] {
        let _ = fs::remove_dir(dir);
    }
}

fn probe_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }

    let probe_path = dir.join(format!(".crabbypart-probe-{}", unique_temp_suffix()));
    let mut file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_path)
    {
        Ok(file) => file,
        Err(_) => return false,
    };

    let wrote = file.write_all(b"ok").is_ok();
    drop(file);
    let removed = fs::remove_file(&probe_path).is_ok();
    wrote && removed
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("crabbypart-paths-{label}-{}", unique_temp_suffix()));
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
    fn writable_probe_succeeds_and_removes_probe_file() {
        let dir = TestDir::new("probe-ok");
        assert!(probe_dir_writable(dir.path()));
        let entries: Vec<_> = fs::read_dir(dir.path())
            .expect("read dir")
            .collect::<Result<_, _>>()
            .expect("dir entries");
        assert!(entries.is_empty(), "probe file must be deleted");
    }

    #[test]
    fn writable_probe_returns_false_for_file_path() {
        let dir = TestDir::new("probe-file");
        let file_path = dir.path().join("not-a-dir");
        fs::write(&file_path, b"x").expect("write marker file");
        assert!(!probe_dir_writable(&file_path));
    }

    #[test]
    fn resolve_prefers_portable_data_dir_and_creates_subdirs() {
        let exe_dir = TestDir::new("portable-exe");
        let local_app_data = TestDir::new("portable-local");

        let paths = AppPaths::resolve_from(exe_dir.path(), Some(local_app_data.path()))
            .expect("resolve portable paths");

        let expected_root = exe_dir.path().join("data");
        assert!(paths.is_portable_dir_writable);
        assert_eq!(paths.root, expected_root);
        assert_eq!(paths.logs_dir, expected_root.join("logs"));
        assert_eq!(paths.backups_dir, expected_root.join("backups"));
        assert_eq!(paths.crash_reports_dir, expected_root.join("crash-reports"));
        assert_eq!(paths.config_dir, expected_root.join("config"));
        assert_eq!(
            paths.settings_path(),
            expected_root.join("config").join("settings.json")
        );

        for dir in [
            &paths.root,
            &paths.logs_dir,
            &paths.backups_dir,
            &paths.crash_reports_dir,
            &paths.config_dir,
        ] {
            assert!(dir.is_dir(), "expected dir to exist: {}", dir.display());
        }
        assert!(!local_app_data.path().join("CrabbyPart").exists());

        let root_entries: Vec<_> = fs::read_dir(&paths.root)
            .expect("read portable root")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(root_entries.len(), 4, "no probe file should remain");
    }

    #[test]
    fn resolve_falls_back_to_local_app_data_when_portable_blocked() {
        let exe_dir = TestDir::new("blocked-exe");
        let local_app_data = TestDir::new("blocked-local");
        fs::write(exe_dir.path().join("data"), b"blocker").expect("create blocking file");

        let paths = AppPaths::resolve_from(exe_dir.path(), Some(local_app_data.path()))
            .expect("resolve fallback paths");

        let expected_root = local_app_data.path().join("CrabbyPart");
        assert!(!paths.is_portable_dir_writable);
        assert_eq!(paths.root, expected_root);
        assert!(paths.logs_dir.is_dir());
        assert!(paths.backups_dir.is_dir());
        assert!(paths.crash_reports_dir.is_dir());
        assert!(paths.config_dir.is_dir());
    }

    #[test]
    fn resolve_returns_error_when_portable_blocked_and_no_local_app_data() {
        let exe_dir = TestDir::new("missing-fallback");
        fs::write(exe_dir.path().join("data"), b"blocker").expect("create blocking file");

        let err = AppPaths::resolve_from(exe_dir.path(), None).expect_err("must fail");
        assert!(matches!(err, PathsError::LocalAppDataMissing));
    }

    #[test]
    fn resolve_succeeds_in_portable_mode_without_local_app_data() {
        let exe_dir = TestDir::new("portable-no-local");
        let paths = AppPaths::resolve_from(exe_dir.path(), None).expect("resolve portable");
        assert!(paths.is_portable_dir_writable);
        assert_eq!(paths.root, exe_dir.path().join("data"));
    }
}
