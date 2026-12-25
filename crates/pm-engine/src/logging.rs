//! Structured session logging with daily/size rotation, sanitization, and in-memory ring buffer.

use std::collections::VecDeque;
use std::fmt::{self, Write as _};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::LookupSpan;

use crate::paths::AppPaths;
use crate::sanitizer::Sanitizer;

pub const DEFAULT_LOG_BUFFER_CAPACITY: usize = 1_000;
pub const DEFAULT_MAX_LOG_FILE_BYTES: u64 = 10 * 1024 * 1024;
pub const DEFAULT_MAX_LOG_FILES: usize = 14;

/// Log severity ordered from least to most verbose-free filtering (`Trace < ... < Error`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    fn from_tracing(level: &Level) -> Self {
        match *level {
            Level::TRACE => Self::Trace,
            Level::DEBUG => Self::Debug,
            Level::INFO => Self::Info,
            Level::WARN => Self::Warn,
            Level::ERROR => Self::Error,
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        };
        f.write_str(label)
    }
}

/// Structured, sanitized log record stored in the ring buffer and written to disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: LogLevel,
    pub target: String,
    pub message: String,
    pub fields: Vec<(String, String)>,
}

impl LogEntry {
    /// Formats this entry as a single structured text line without ANSI escapes.
    pub fn format_line(&self) -> String {
        let mut line = format!(
            "{} {} {} {}",
            self.timestamp, self.level, self.target, self.message
        );
        for (key, value) in &self.fields {
            let _ = write!(line, " {key}={value}");
        }
        line
    }
}

/// Thread-safe bounded ring buffer holding recent log entries for UI display.
#[derive(Debug, Clone)]
pub struct LogRingBuffer {
    inner: Arc<Mutex<VecDeque<LogEntry>>>,
    capacity: usize,
}

impl LogRingBuffer {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            inner: Arc::new(Mutex::new(VecDeque::with_capacity(capacity.min(256)))),
            capacity,
        }
    }

    pub fn push(&self, entry: LogEntry) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() == self.capacity {
            guard.pop_front();
        }
        guard.push_back(entry);
    }

    pub fn entries(&self) -> Vec<LogEntry> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.iter().cloned().collect()
    }

    pub fn entries_at_least(&self, min_level: LogLevel) -> Vec<LogEntry> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .filter(|entry| entry.level >= min_level)
            .cloned()
            .collect()
    }

    pub fn entries_with_level(&self, level: LogLevel) -> Vec<LogEntry> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .filter(|entry| entry.level == level)
            .cloned()
            .collect()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// Errors returned while initializing session logging.
#[derive(Debug, Error)]
pub enum LoggingError {
    #[error("failed to create log directory '{path}'")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to open log file in '{path}'")]
    OpenLogFile {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("global tracing subscriber is already initialized")]
    AlreadyInitialized,
}

/// Keeps the non-blocking log writer alive and exposes the live ring buffer.
pub struct LoggingGuard {
    buffer: LogRingBuffer,
    _file_guard: WorkerGuard,
    logs_dir: PathBuf,
}

impl LoggingGuard {
    pub fn buffer(&self) -> LogRingBuffer {
        self.buffer.clone()
    }

    pub fn logs_dir(&self) -> &Path {
        &self.logs_dir
    }
}

/// Initializes global structured logging into `<paths.logs_dir>/session_YYYY-MM-DD.log`.
pub fn init_logging(paths: &AppPaths) -> Result<LoggingGuard, LoggingError> {
    init_logging_with_options(
        &paths.logs_dir,
        DEFAULT_LOG_BUFFER_CAPACITY,
        DEFAULT_MAX_LOG_FILE_BYTES,
        DEFAULT_MAX_LOG_FILES,
        Sanitizer::from_env(),
    )
}

pub fn init_logging_with_options(
    logs_dir: &Path,
    buffer_capacity: usize,
    max_file_bytes: u64,
    max_files: usize,
    sanitizer: Sanitizer,
) -> Result<LoggingGuard, LoggingError> {
    let (layer, buffer, file_guard) = build_layer(
        logs_dir,
        buffer_capacity,
        max_file_bytes,
        max_files,
        sanitizer,
    )?;
    tracing_subscriber::registry()
        .with(layer)
        .try_init()
        .map_err(|_| LoggingError::AlreadyInitialized)?;

    Ok(LoggingGuard {
        buffer,
        _file_guard: file_guard,
        logs_dir: logs_dir.to_path_buf(),
    })
}

fn build_layer(
    logs_dir: &Path,
    buffer_capacity: usize,
    max_file_bytes: u64,
    max_files: usize,
    sanitizer: Sanitizer,
) -> Result<(SanitizedLayer, LogRingBuffer, WorkerGuard), LoggingError> {
    fs::create_dir_all(logs_dir).map_err(|source| LoggingError::CreateDir {
        path: logs_dir.to_path_buf(),
        source,
    })?;

    let writer = DailySessionWriter::new(logs_dir.to_path_buf(), max_file_bytes, max_files)
        .map_err(|source| LoggingError::OpenLogFile {
            path: logs_dir.to_path_buf(),
            source,
        })?;
    let (non_blocking, guard) = tracing_appender::non_blocking(writer);
    let buffer = LogRingBuffer::new(buffer_capacity);
    let layer = SanitizedLayer {
        buffer: buffer.clone(),
        writer: non_blocking,
        sanitizer,
    };
    Ok((layer, buffer, guard))
}

struct SanitizedLayer {
    buffer: LogRingBuffer,
    writer: NonBlocking,
    sanitizer: Sanitizer,
}

impl<S> Layer<S> for SanitizedLayer
where
    S: Subscriber + for<'lookup> LookupSpan<'lookup>,
{
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);

        let metadata = event.metadata();
        let entry = LogEntry {
            timestamp: format_utc_timestamp(SystemTime::now()),
            level: LogLevel::from_tracing(metadata.level()),
            target: metadata.target().to_owned(),
            message: self.sanitizer.sanitize_text(&visitor.message),
            fields: visitor
                .fields
                .into_iter()
                .map(|(k, v)| (k, self.sanitizer.sanitize_text(&v)))
                .collect(),
        };

        let mut line = entry.format_line();
        line.push('\n');
        self.buffer.push(entry);

        let mut writer = self.writer.clone();
        let _ = writer.write_all(line.as_bytes());
    }
}

#[derive(Default)]
struct FieldVisitor {
    message: String,
    fields: Vec<(String, String)>,
}

impl FieldVisitor {
    fn record_value(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = value;
        } else {
            self.fields.push((field.name().to_owned(), value));
        }
    }
}

impl Visit for FieldVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.record_value(field, format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.record_value(field, value.to_owned());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.record_value(field, value.to_string());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.record_value(field, value.to_string());
    }

    fn record_i128(&mut self, field: &Field, value: i128) {
        self.record_value(field, value.to_string());
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        self.record_value(field, value.to_string());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.record_value(field, value.to_string());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.record_value(field, value.to_string());
    }
}

/// Daily + size-rotating file writer targeting `session_YYYY-MM-DD[_NNN].log`.
struct DailySessionWriter {
    logs_dir: PathBuf,
    max_file_bytes: u64,
    max_files: usize,
    current_date: String,
    current_part: usize,
    current_bytes: u64,
    file: File,
}

impl DailySessionWriter {
    fn new(logs_dir: PathBuf, max_file_bytes: u64, max_files: usize) -> io::Result<Self> {
        let current_date = format_utc_date(SystemTime::now());
        let (part, file, size) = open_session_file(&logs_dir, &current_date, 0, max_file_bytes)?;
        prune_old_session_logs(&logs_dir, max_files);
        Ok(Self {
            logs_dir,
            max_file_bytes: max_file_bytes.max(1),
            max_files,
            current_date,
            current_part: part,
            current_bytes: size,
            file,
        })
    }

    fn rotate_if_needed(&mut self, incoming_len: u64) -> io::Result<()> {
        let today = format_utc_date(SystemTime::now());
        let date_changed = today != self.current_date;
        let size_exceeded = self.current_bytes > 0
            && self.current_bytes.saturating_add(incoming_len) > self.max_file_bytes;

        if !date_changed && !size_exceeded {
            return Ok(());
        }

        let start_part = if date_changed {
            0
        } else {
            self.current_part + 1
        };
        let _ = self.file.flush();
        let (part, file, size) =
            open_session_file(&self.logs_dir, &today, start_part, self.max_file_bytes)?;
        self.current_date = today;
        self.current_part = part;
        self.current_bytes = size;
        self.file = file;
        prune_old_session_logs(&self.logs_dir, self.max_files);
        Ok(())
    }
}

impl Write for DailySessionWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.rotate_if_needed(buf.len() as u64)?;
        let written = self.file.write(buf)?;
        self.current_bytes = self.current_bytes.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn session_file_name(date: &str, part: usize) -> String {
    if part == 0 {
        format!("session_{date}.log")
    } else {
        format!("session_{date}_{part:03}.log")
    }
}

fn open_session_file(
    logs_dir: &Path,
    date: &str,
    start_part: usize,
    max_file_bytes: u64,
) -> io::Result<(usize, File, u64)> {
    let mut part = start_part;
    loop {
        let path = logs_dir.join(session_file_name(date, part));
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let size = file.metadata()?.len();
        if size == 0 || size < max_file_bytes || part == usize::MAX {
            return Ok((part, file, size));
        }
        part += 1;
    }
}

fn prune_old_session_logs(logs_dir: &Path, max_files: usize) {
    if max_files == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return;
    };
    let mut logs: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("session_") && name.ends_with(".log") {
                Some((name, entry.path()))
            } else {
                None
            }
        })
        .collect();
    if logs.len() <= max_files {
        return;
    }
    logs.sort_by(|a, b| a.0.cmp(&b.0));
    let remove_count = logs.len() - max_files;
    for (_, path) in logs.into_iter().take(remove_count) {
        let _ = fs::remove_file(path);
    }
}

/// Formats a `SystemTime` as UTC `YYYY-MM-DD`.
pub(crate) fn format_utc_date(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Formats a `SystemTime` as UTC RFC 3339 `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub(crate) fn format_utc_timestamp(time: SystemTime) -> String {
    let duration = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = duration.as_secs();
    let millis = duration.subsec_millis();
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = sod / 3_600;
    let min = (sod % 3_600) / 60;
    let sec = sod % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

/// Converts days since 1970-01-01 to `(year, month, day)` using Howard Hinnant's algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::unique_temp_suffix;
    use std::time::Duration;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("crabbypart-logs-{label}-{}", unique_temp_suffix()));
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
    fn utc_date_and_timestamp_handle_epoch_and_leap_day() {
        assert_eq!(format_utc_date(UNIX_EPOCH), "1970-01-01");
        assert_eq!(
            format_utc_timestamp(UNIX_EPOCH + Duration::from_millis(123)),
            "1970-01-01T00:00:00.123Z"
        );
        // 2024-02-29T12:34:56.789Z = 1709210096s
        let leap = UNIX_EPOCH + Duration::from_secs(1_709_210_096) + Duration::from_millis(789);
        assert_eq!(format_utc_date(leap), "2024-02-29");
        assert_eq!(format_utc_timestamp(leap), "2024-02-29T12:34:56.789Z");
    }

    #[test]
    fn ring_buffer_bounds_capacity_and_filters_levels() {
        let buffer = LogRingBuffer::new(3);
        for (level, msg) in [
            (LogLevel::Debug, "d1"),
            (LogLevel::Info, "i1"),
            (LogLevel::Warn, "w1"),
            (LogLevel::Error, "e1"),
        ] {
            buffer.push(LogEntry {
                timestamp: "2026-12-25T00:00:00.000Z".to_owned(),
                level,
                target: "pm_engine::test".to_owned(),
                message: msg.to_owned(),
                fields: Vec::new(),
            });
        }

        assert_eq!(buffer.len(), 3);
        let all_msgs: Vec<_> = buffer.entries().into_iter().map(|e| e.message).collect();
        assert_eq!(all_msgs, vec!["i1", "w1", "e1"]);

        let warns_and_up: Vec<_> = buffer
            .entries_at_least(LogLevel::Warn)
            .into_iter()
            .map(|e| e.message)
            .collect();
        assert_eq!(warns_and_up, vec!["w1", "e1"]);

        let only_info: Vec<_> = buffer
            .entries_with_level(LogLevel::Info)
            .into_iter()
            .map(|e| e.message)
            .collect();
        assert_eq!(only_info, vec!["i1"]);
    }

    #[test]
    fn layer_writes_sanitized_structured_entries_to_ring_buffer_and_rotating_files() {
        let dir = TestDir::new("layer");
        let sanitizer = Sanitizer::new(Some(r"C:\Users\Alice"));
        let (layer, buffer, file_guard) =
            build_layer(dir.path(), 10, 120, 3, sanitizer).expect("build layer");
        let subscriber = tracing_subscriber::registry().with(layer);

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                primitive = "MoveRaw",
                path = r"C:\Users\Alice\Docs\plan.json",
                "starting operation"
            );
            tracing::warn!(
                bytes = 4096_u64,
                "fallback path C:\\Users\\Bob\\Temp\\x.tmp"
            );
            tracing::error!("disk offline");
        });
        drop(file_guard);

        let entries = buffer.entries();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].level, LogLevel::Info);
        assert_eq!(entries[0].message, "starting operation");
        assert!(
            entries[0]
                .fields
                .contains(&("primitive".to_owned(), "MoveRaw".to_owned()))
        );
        assert!(entries[0].fields.contains(&(
            "path".to_owned(),
            r"C:\Users\<REDACTED>\Docs\plan.json".to_owned()
        )));
        assert!(!entries[1].message.contains("Bob"));
        assert!(entries[1].message.contains("<REDACTED>"));

        let mut log_files: Vec<_> = fs::read_dir(dir.path())
            .expect("read logs dir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        log_files.sort();
        assert!(!log_files.is_empty());
        assert!(log_files.len() <= 3, "old files should be pruned");
        for name in &log_files {
            assert!(name.starts_with("session_") && name.ends_with(".log"));
        }

        let combined: String = log_files
            .iter()
            .map(|name| fs::read_to_string(dir.path().join(name)).expect("read log file"))
            .collect();
        assert!(!combined.contains("Alice"));
        assert!(!combined.contains("Bob"));
        assert!(combined.contains("<REDACTED>"));
        assert!(combined.contains("disk offline"));
    }
}
