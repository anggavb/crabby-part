//! Shared execution engine used in both online Windows mode and Pre-OS (WinPE/WinRE).

pub mod paths;
pub mod settings;

pub use paths::{AppPaths, PathsError};
pub use settings::{
    AppSettings, DEFAULT_ALIGNMENT_BYTES, DEFAULT_MERGE_MARGIN_MIN_BYTES,
    DEFAULT_MERGE_MARGIN_PERCENT, DEFAULT_MOVE_CHUNK_BYTES, Language, MergeHashMode, SettingsError,
    SettingsLoad, SettingsLoadStatus, UnitMode,
};
