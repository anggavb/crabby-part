//! Atomic JSON persistence for local CrabbyPart user settings.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::paths::unique_temp_suffix;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

pub const DEFAULT_ALIGNMENT_BYTES: u64 = MIB;
pub const DEFAULT_MOVE_CHUNK_BYTES: u64 = 16 * MIB;
pub const DEFAULT_MERGE_MARGIN_PERCENT: u8 = 5;
pub const DEFAULT_MERGE_MARGIN_MIN_BYTES: u64 = GIB;

/// UI display language preference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    System,
    Id,
    En,
}

/// Byte size formatting unit system.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitMode {
    #[default]
    Binary,
    Decimal,
}

/// Hash verification mode used when transferring files during partition merge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeHashMode {
    #[default]
    Full,
    Sample,
}

/// Persistent application settings stored as JSON in `config/settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub language: Language,
    pub unit_mode: UnitMode,
    pub alignment_bytes: u64,
    pub move_chunk_bytes: u64,
    pub verify_move_readback: bool,
    pub merge_hash_mode: MergeHashMode,
    pub merge_margin_percent: u8,
    pub merge_margin_min_bytes: u64,
    pub staging_dir_override: Option<PathBuf>,
    pub run_online_first: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: Language::default(),
            unit_mode: UnitMode::default(),
            alignment_bytes: DEFAULT_ALIGNMENT_BYTES,
            move_chunk_bytes: DEFAULT_MOVE_CHUNK_BYTES,
            verify_move_readback: true,
            merge_hash_mode: MergeHashMode::default(),
            merge_margin_percent: DEFAULT_MERGE_MARGIN_PERCENT,
            merge_margin_min_bytes: DEFAULT_MERGE_MARGIN_MIN_BYTES,
            staging_dir_override: None,
            run_online_first: false,
        }
    }
}

/// Result of loading settings with safe fallback metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsLoad {
    pub settings: AppSettings,
    pub status: SettingsLoadStatus,
}

/// Indicates whether settings were loaded from disk or fell back to defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsLoadStatus {
    Loaded,
    MissingUsedDefaults,
    CorruptUsedDefaults { reason: String },
}

/// Errors produced while reading or atomically saving settings.
#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("failed to read settings file '{path}'")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to create settings directory '{path}'")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to serialize settings as JSON")]
    Serialize(#[from] serde_json::Error),
    #[error("failed to write temporary settings file '{path}'")]
    WriteTemp {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to replace settings file '{path}'")]
    Replace {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

impl AppSettings {
    /// Loads settings from `path`, returning defaults when missing or corrupt.
    ///
    /// Unexpected filesystem errors (such as permission denial) are returned as `Err`.
    pub fn load(path: &Path) -> Result<SettingsLoad, SettingsError> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Ok(SettingsLoad {
                    settings: Self::default(),
                    status: SettingsLoadStatus::MissingUsedDefaults,
                });
            }
            Err(source) => {
                return Err(SettingsError::Read {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };

        match serde_json::from_slice::<Self>(&bytes) {
            Ok(settings) => Ok(SettingsLoad {
                settings,
                status: SettingsLoadStatus::Loaded,
            }),
            Err(err) => Ok(SettingsLoad {
                settings: Self::default(),
                status: SettingsLoadStatus::CorruptUsedDefaults {
                    reason: err.to_string(),
                },
            }),
        }
    }

    /// Atomically saves settings as pretty JSON via a synced sibling temp file and rename.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        let parent = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|source| SettingsError::CreateDir {
            path: parent.to_path_buf(),
            source,
        })?;

        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');

        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_else(|| "settings.json".into());
        let tmp_path = parent.join(format!(".{file_name}.{}.tmp", unique_temp_suffix()));

        let mut tmp_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|source| SettingsError::WriteTemp {
                path: tmp_path.clone(),
                source,
            })?;

        let write_result = tmp_file
            .write_all(&bytes)
            .and_then(|()| tmp_file.flush())
            .and_then(|()| tmp_file.sync_all());
        drop(tmp_file);

        if let Err(source) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(SettingsError::WriteTemp {
                path: tmp_path,
                source,
            });
        }

        if let Err(source) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(SettingsError::Replace {
                path: path.to_path_buf(),
                source,
            });
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "crabbypart-settings-{label}-{}",
                unique_temp_suffix()
            ));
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
    fn defaults_match_prd_and_task_spec() {
        let settings = AppSettings::default();
        assert_eq!(settings.language, Language::System);
        assert_eq!(settings.unit_mode, UnitMode::Binary);
        assert_eq!(settings.alignment_bytes, 1_048_576);
        assert_eq!(settings.move_chunk_bytes, 16 * 1_048_576);
        assert!(settings.verify_move_readback);
        assert_eq!(settings.merge_hash_mode, MergeHashMode::Full);
        assert_eq!(settings.merge_margin_percent, 5);
        assert_eq!(settings.merge_margin_min_bytes, 1_073_741_824);
        assert_eq!(settings.staging_dir_override, None);
        assert!(!settings.run_online_first);
    }

    #[test]
    fn missing_file_returns_defaults_with_missing_status() {
        let dir = TestDir::new("missing");
        let loaded = AppSettings::load(&dir.path().join("settings.json")).expect("load missing");
        assert_eq!(loaded.settings, AppSettings::default());
        assert_eq!(loaded.status, SettingsLoadStatus::MissingUsedDefaults);
    }

    #[test]
    fn atomic_save_round_trip_and_overwrite_leaves_no_temp_files() {
        let dir = TestDir::new("roundtrip");
        let path = dir.path().join("nested").join("settings.json");

        let first = AppSettings {
            language: Language::Id,
            unit_mode: UnitMode::Decimal,
            alignment_bytes: 4 * MIB,
            move_chunk_bytes: 32 * MIB,
            verify_move_readback: false,
            merge_hash_mode: MergeHashMode::Sample,
            merge_margin_percent: 10,
            merge_margin_min_bytes: 2 * GIB,
            staging_dir_override: Some(PathBuf::from(r"D:\CrabbyStaging")),
            run_online_first: true,
        };
        first.save(&path).expect("save first settings");

        let loaded_first = AppSettings::load(&path).expect("load first settings");
        assert_eq!(loaded_first.status, SettingsLoadStatus::Loaded);
        assert_eq!(loaded_first.settings, first);

        let second = AppSettings {
            language: Language::En,
            staging_dir_override: None,
            ..AppSettings::default()
        };
        second.save(&path).expect("overwrite settings");

        let loaded_second = AppSettings::load(&path).expect("load second settings");
        assert_eq!(loaded_second.status, SettingsLoadStatus::Loaded);
        assert_eq!(loaded_second.settings, second);

        let entries: Vec<_> = fs::read_dir(path.parent().expect("parent dir"))
            .expect("read config dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(entries.len(), 1, "no temporary file should remain");
        assert_eq!(entries[0], "settings.json");
    }

    #[test]
    fn partial_json_fills_missing_fields_from_defaults() {
        let dir = TestDir::new("partial");
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"language": "id", "run_online_first": true}"#)
            .expect("write partial json");

        let loaded = AppSettings::load(&path).expect("load partial");
        assert_eq!(loaded.status, SettingsLoadStatus::Loaded);
        assert_eq!(
            loaded.settings,
            AppSettings {
                language: Language::Id,
                run_online_first: true,
                ..AppSettings::default()
            }
        );
    }

    #[test]
    fn corrupt_json_empty_file_and_invalid_utf8_fall_back_to_defaults() {
        let dir = TestDir::new("corrupt");
        let path = dir.path().join("settings.json");

        for payload in [
            b"{ not valid json".as_slice(),
            b"".as_slice(),
            b"\xff\xfe\xfd".as_slice(),
            br#"{"alignment_bytes": "oops"}"#.as_slice(),
        ] {
            fs::write(&path, payload).expect("write corrupt payload");
            let loaded = AppSettings::load(&path).expect("recover from corrupt file");
            assert_eq!(loaded.settings, AppSettings::default());
            assert!(
                matches!(
                    loaded.status,
                    SettingsLoadStatus::CorruptUsedDefaults { .. }
                ),
                "expected corrupt fallback status"
            );
        }
    }
}
