//! Shared execution engine used in both online Windows mode and Pre-OS (WinPE/WinRE).

pub mod diagnostics;
pub mod issue_report;
pub mod logging;
pub mod paths;
pub mod sanitizer;
pub mod settings;

pub use diagnostics::{DiagnosticsError, DiagnosticsMetadata, export_diagnostics_zip};
pub use issue_report::{
    GITHUB_ISSUES_NEW_URL, IssueContext, IssueReport, IssueReportError, MAX_ISSUE_URL_LEN,
    ReportKind, install_panic_hook, open_issue_url,
};
pub use logging::{
    DEFAULT_LOG_BUFFER_CAPACITY, DEFAULT_MAX_LOG_FILE_BYTES, DEFAULT_MAX_LOG_FILES, LogEntry,
    LogLevel, LogRingBuffer, LoggingError, LoggingGuard, init_logging, init_logging_with_options,
};
pub use paths::{AppPaths, PathsError};
pub use sanitizer::{REDACTED, Sanitizer};
pub use settings::{
    AppSettings, DEFAULT_ALIGNMENT_BYTES, DEFAULT_MERGE_MARGIN_MIN_BYTES,
    DEFAULT_MERGE_MARGIN_PERCENT, DEFAULT_MOVE_CHUNK_BYTES, Language, MergeHashMode, SettingsError,
    SettingsLoad, SettingsLoadStatus, UnitMode,
};
