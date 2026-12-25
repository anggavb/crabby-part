//! Opt-in crash/bug reporting, panic hook persistence, and GitHub Issues URL builder.

use std::backtrace::Backtrace;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::diagnostics::detect_windows_version;
use crate::logging::format_utc_timestamp;
use crate::paths::{AppPaths, unique_temp_suffix};
use crate::sanitizer::Sanitizer;

pub const GITHUB_ISSUES_NEW_URL: &str = "https://github.com/anggavb/crabby-part/issues/new";
pub const MAX_ISSUE_URL_LEN: usize = 6_000;
const MAX_TITLE_CHARS: usize = 160;
const TRUNCATION_NOTICE: &str = "\n\n---\n> _Report truncated to fit GitHub URL length limit. Please attach the exported diagnostics `.zip` (and paste the full Markdown report from CrabbyPart) before submitting._\n";

/// Classification mapped to GitHub Issue labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportKind {
    Crash,
    Bug,
}

impl ReportKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Crash => "crash",
            Self::Bug => "bug",
        }
    }
}

/// Optional runtime context attached when creating a crash or bug report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueContext {
    pub active_operation: Option<String>,
    pub active_primitive: Option<String>,
    pub error_code: Option<String>,
    pub layout_summary: Option<Value>,
}

/// Sanitized crash or bug report persisted locally and formatted for GitHub Issues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueReport {
    pub kind: ReportKind,
    pub title: String,
    pub app_version: String,
    pub windows_version: String,
    pub arch: String,
    pub timestamp_utc: String,
    pub active_operation: Option<String>,
    pub active_primitive: Option<String>,
    pub error_code: Option<String>,
    pub message: String,
    pub backtrace: Option<String>,
    pub layout_summary: Option<Value>,
}

/// Errors produced while saving a report or launching the browser.
#[derive(Debug, Error)]
pub enum IssueReportError {
    #[error("failed to create crash-reports directory '{path}'")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to serialize issue report JSON")]
    Serialize(#[from] serde_json::Error),
    #[error("failed to write temporary issue report '{path}'")]
    WriteTemp {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to replace issue report '{path}'")]
    Replace {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("refusing to open unexpected URL outside repository issues")]
    InvalidIssueUrl,
    #[error("failed to open default browser")]
    OpenBrowser(#[source] io::Error),
}

impl IssueReport {
    /// Creates a sanitized report using environment-derived user profile rules.
    pub fn new(
        kind: ReportKind,
        title: impl Into<String>,
        message: impl Into<String>,
        backtrace: Option<String>,
        context: IssueContext,
    ) -> Self {
        let sanitizer = Sanitizer::from_env();
        Self::new_with_sanitizer(kind, title, message, backtrace, context, &sanitizer)
    }

    pub(crate) fn new_with_sanitizer(
        kind: ReportKind,
        title: impl Into<String>,
        message: impl Into<String>,
        backtrace: Option<String>,
        context: IssueContext,
        sanitizer: &Sanitizer,
    ) -> Self {
        let report = Self {
            kind,
            title: title.into(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            windows_version: detect_windows_version(),
            arch: std::env::consts::ARCH.to_owned(),
            timestamp_utc: format_utc_timestamp(SystemTime::now()),
            active_operation: context.active_operation,
            active_primitive: context.active_primitive,
            error_code: context.error_code,
            message: message.into(),
            backtrace,
            layout_summary: context.layout_summary,
        };
        report.sanitize(sanitizer)
    }

    /// Builds a sanitized crash report from a panic hook invocation with a forced backtrace.
    pub fn from_panic_info(info: &PanicHookInfo<'_>, context: IssueContext) -> Self {
        let sanitizer = Sanitizer::from_env();
        Self::from_panic_info_with_sanitizer(info, context, &sanitizer)
    }

    pub(crate) fn from_panic_info_with_sanitizer(
        info: &PanicHookInfo<'_>,
        context: IssueContext,
        sanitizer: &Sanitizer,
    ) -> Self {
        let payload = panic_payload_message(info);
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
            .unwrap_or_else(|| "unknown location".to_owned());
        let title = format!("[Crash] {}", truncate_chars(&payload, 90));
        let message = format!("panic at {location}: {payload}");
        let backtrace = Backtrace::force_capture().to_string();
        Self::new_with_sanitizer(
            ReportKind::Crash,
            title,
            message,
            Some(backtrace),
            context,
            sanitizer,
        )
    }

    /// Returns a copy with all text fields and anonymous layout summary sanitized.
    pub fn sanitize(&self, sanitizer: &Sanitizer) -> Self {
        Self {
            kind: self.kind,
            title: truncate_chars(&sanitizer.sanitize_text(&self.title), MAX_TITLE_CHARS),
            app_version: self.app_version.clone(),
            windows_version: sanitizer.sanitize_text(&self.windows_version),
            arch: self.arch.clone(),
            timestamp_utc: self.timestamp_utc.clone(),
            active_operation: self
                .active_operation
                .as_deref()
                .map(|s| sanitizer.sanitize_text(s)),
            active_primitive: self
                .active_primitive
                .as_deref()
                .map(|s| sanitizer.sanitize_text(s)),
            error_code: self
                .error_code
                .as_deref()
                .map(|s| sanitizer.sanitize_text(s)),
            message: sanitizer.sanitize_text(&self.message),
            backtrace: self
                .backtrace
                .as_deref()
                .map(|s| sanitizer.sanitize_text(s)),
            layout_summary: self
                .layout_summary
                .as_ref()
                .map(|val| sanitizer.sanitize_json(val, true)),
        }
    }

    /// Formats this report as Markdown suitable for preview, clipboard copy, or GitHub Issues.
    pub fn to_markdown(&self) -> String {
        let mut md = String::new();
        let _ = writeln!(md, "## Summary\n");
        let _ = writeln!(md, "{}", self.message);
        let _ = writeln!(md, "\n## Environment\n");
        let _ = writeln!(md, "| Field | Value |");
        let _ = writeln!(md, "|---|---|");
        let _ = writeln!(md, "| Type | `{}` |", self.kind.label());
        let _ = writeln!(md, "| CrabbyPart | `{}` |", self.app_version);
        let _ = writeln!(md, "| Windows | `{}` |", self.windows_version);
        let _ = writeln!(md, "| Architecture | `{}` |", self.arch);
        let _ = writeln!(md, "| Timestamp (UTC) | `{}` |", self.timestamp_utc);
        if let Some(op) = &self.active_operation {
            let _ = writeln!(md, "| Active Operation | `{op}` |");
        }
        if let Some(primitive) = &self.active_primitive {
            let _ = writeln!(md, "| Active Primitive | `{primitive}` |");
        }
        if let Some(code) = &self.error_code {
            let _ = writeln!(md, "| Error Code | `{code}` |");
        }

        if let Some(bt) = &self.backtrace
            && !bt.trim().is_empty()
        {
            let _ = writeln!(md, "\n## Backtrace\n");
            let _ = writeln!(md, "```text\n{}\n```", bt.trim_end());
        }

        if let Some(layout) = &self.layout_summary {
            let rendered = serde_json::to_string_pretty(layout).unwrap_or_else(|_| "{}".to_owned());
            let _ = writeln!(md, "\n## Anonymous Layout Summary\n");
            let _ = writeln!(md, "```json\n{rendered}\n```");
        }

        md
    }

    /// Builds a pre-filled GitHub Issues URL truncated safely to `<= MAX_ISSUE_URL_LEN` bytes.
    pub fn build_github_issue_url(&self) -> String {
        let sanitizer = Sanitizer::from_env();
        let clean = self.sanitize(&sanitizer);
        let enc_title = encode_query_component(&clean.title);
        let enc_label = encode_query_component(clean.kind.label());
        let prefix = format!("{GITHUB_ISSUES_NEW_URL}?title={enc_title}&labels={enc_label}&body=");

        let full_body = clean.to_markdown();
        let enc_full_body = encode_query_component(&full_body);
        if prefix.len() + enc_full_body.len() <= MAX_ISSUE_URL_LEN {
            return format!("{prefix}{enc_full_body}");
        }

        let enc_notice = encode_query_component(TRUNCATION_NOTICE);
        let budget = MAX_ISSUE_URL_LEN.saturating_sub(prefix.len() + enc_notice.len());
        let truncated_body = truncate_to_encoded_len(&full_body, budget);
        let enc_truncated = encode_query_component(truncated_body);
        format!("{prefix}{enc_truncated}{enc_notice}")
    }

    /// Persists sanitized JSON and Markdown copies into `<paths.crash_reports_dir>/`.
    pub fn save_to_crash_reports(
        &self,
        paths: &AppPaths,
    ) -> Result<(PathBuf, PathBuf), IssueReportError> {
        let sanitizer = Sanitizer::from_env();
        self.save_to_crash_reports_with_sanitizer(paths, &sanitizer)
    }

    pub(crate) fn save_to_crash_reports_with_sanitizer(
        &self,
        paths: &AppPaths,
        sanitizer: &Sanitizer,
    ) -> Result<(PathBuf, PathBuf), IssueReportError> {
        fs::create_dir_all(&paths.crash_reports_dir).map_err(|source| {
            IssueReportError::CreateDir {
                path: paths.crash_reports_dir.clone(),
                source,
            }
        })?;

        let clean = self.sanitize(sanitizer);
        let stamp = clean.timestamp_utc.replace([':', '.'], "-");
        let stem = format!("{}_{}_{}", clean.kind.label(), stamp, unique_temp_suffix());
        let json_path = paths.crash_reports_dir.join(format!("{stem}.json"));
        let md_path = paths.crash_reports_dir.join(format!("{stem}.md"));

        let mut json_bytes = serde_json::to_vec_pretty(&clean)?;
        json_bytes.push(b'\n');
        let md_bytes = clean.to_markdown().into_bytes();

        write_bytes_atomic(&json_path, &json_bytes)?;
        write_bytes_atomic(&md_path, &md_bytes)?;
        Ok((json_path, md_path))
    }
}

/// Opens a validated CrabbyPart GitHub Issues URL in the user's default browser.
pub fn open_issue_url(url: &str) -> Result<(), IssueReportError> {
    if !url.starts_with("https://github.com/anggavb/crabby-part/issues") {
        return Err(IssueReportError::InvalidIssueUrl);
    }
    open::that_detached(url).map_err(IssueReportError::OpenBrowser)
}

/// Installs a panic hook that persists sanitized crash reports locally before chaining.
///
/// Performs no network requests and never embeds credentials or sends telemetry.
pub fn install_panic_hook<F>(paths: AppPaths, context_provider: F)
where
    F: Fn() -> IssueContext + Send + Sync + 'static,
{
    let prev_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let context = panic::catch_unwind(AssertUnwindSafe(&context_provider)).unwrap_or_default();
        let report = IssueReport::from_panic_info(info, context);
        match report.save_to_crash_reports(&paths) {
            Ok((json_path, _md_path)) => {
                let display_path = Sanitizer::from_env().sanitize_path(&json_path);
                let _ = writeln!(
                    io::stderr(),
                    "CrabbyPart saved a sanitized crash report to: {display_path}"
                );
                let _ = writeln!(
                    io::stderr(),
                    "You can optionally report it at {GITHUB_ISSUES_NEW_URL}"
                );
            }
            Err(err) => {
                let _ = writeln!(
                    io::stderr(),
                    "CrabbyPart failed to save crash report: {err}"
                );
            }
        }
        prev_hook(info);
    }));
}

fn panic_payload_message(info: &PanicHookInfo<'_>) -> String {
    if let Some(msg) = info.payload().downcast_ref::<&str>() {
        (*msg).to_owned()
    } else if let Some(msg) = info.payload().downcast_ref::<String>() {
        msg.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    text.chars().take(max_chars).collect()
}

fn encode_query_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &byte in input.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn encoded_char_len(ch: char) -> usize {
    let mut buf = [0u8; 4];
    let bytes = ch.encode_utf8(&mut buf).as_bytes();
    bytes
        .iter()
        .map(|&b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                1
            } else {
                3
            }
        })
        .sum()
}

fn truncate_to_encoded_len(input: &str, max_encoded_len: usize) -> &str {
    let mut encoded = 0;
    let mut end = 0;
    for (idx, ch) in input.char_indices() {
        let ch_len = encoded_char_len(ch);
        if encoded + ch_len > max_encoded_len {
            break;
        }
        encoded += ch_len;
        end = idx + ch.len_utf8();
    }
    &input[..end]
}

fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), IssueReportError> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_else(|| "report".into());
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", unique_temp_suffix()));

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
        .map_err(|source| IssueReportError::WriteTemp {
            path: tmp_path.clone(),
            source,
        })?;

    let write_res = file
        .write_all(bytes)
        .and_then(|()| file.flush())
        .and_then(|()| file.sync_all());
    drop(file);

    if let Err(source) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(IssueReportError::WriteTemp {
            path: tmp_path,
            source,
        });
    }

    if let Err(source) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(IssueReportError::Replace {
            path: path.to_path_buf(),
            source,
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sanitizer::REDACTED;
    use serde_json::json;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("crabbypart-issue-{label}-{}", unique_temp_suffix()));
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
    fn sanitizes_backtrace_paths_and_labels_in_report_and_markdown() {
        let sanitizer = Sanitizer::new(Some(r"C:\Users\Alice"));
        let report = IssueReport::new_with_sanitizer(
            ReportKind::Crash,
            r"Crash reading C:\Users\Alice\data\plan.json",
            r"panic at C:\Users\Alice\src\main.rs:10:5: boom",
            Some(
                "0: pm_engine::move_raw at C:\\Users\\Alice\\src\\move.rs:42\n\
                 1: core::panic at C:\\Users\\Bob\\rust\\core.rs:9"
                    .to_owned(),
            ),
            IssueContext {
                active_operation: Some("Extend C:".to_owned()),
                active_primitive: Some("MoveRaw".to_owned()),
                error_code: Some("0x00000005".to_owned()),
                layout_summary: Some(json!({
                    "disks": [{
                        "label": "Alice Secrets",
                        "mount_path": r"C:\Users\Alice\Mount",
                        "size_bytes": 500_000_000_000_u64
                    }]
                })),
            },
            &sanitizer,
        );

        let md = report.to_markdown();
        assert!(!report.title.contains("Alice"));
        assert!(!md.contains("Alice"));
        assert!(!md.contains("Bob"));
        assert!(md.contains(REDACTED));
        assert!(md.contains("| Type | `crash` |"));
        assert!(md.contains("MoveRaw"));
        assert!(md.contains("0x00000005"));
    }

    #[test]
    fn builds_encoded_url_with_bug_and_crash_labels() {
        let sanitizer = Sanitizer::new(Some(r"C:\Users\Alice"));
        let bug = IssueReport::new_with_sanitizer(
            ReportKind::Bug,
            "UI glitch & spacing 100%",
            "button misaligned\nsecond line",
            None,
            IssueContext::default(),
            &sanitizer,
        );
        let url = bug.build_github_issue_url();
        assert!(url.starts_with("https://github.com/anggavb/crabby-part/issues/new?title="));
        assert!(url.contains("&labels=bug&body="));
        assert!(url.contains("UI%20glitch%20%26%20spacing%20100%25"));
        assert!(url.len() <= MAX_ISSUE_URL_LEN);

        let crash = IssueReport::new_with_sanitizer(
            ReportKind::Crash,
            "Crash test",
            "boom",
            None,
            IssueContext::default(),
            &sanitizer,
        );
        assert!(
            crash
                .build_github_issue_url()
                .contains("&labels=crash&body=")
        );
    }

    #[test]
    fn truncates_oversized_url_and_appends_zip_instruction() {
        let sanitizer = Sanitizer::new(None);
        let huge_backtrace = "frame_with_unicode_🦀_and_spaces ".repeat(400);
        let report = IssueReport::new_with_sanitizer(
            ReportKind::Crash,
            "Huge crash",
            "overflow",
            Some(huge_backtrace),
            IssueContext::default(),
            &sanitizer,
        );
        let url = report.build_github_issue_url();
        assert!(
            url.len() <= MAX_ISSUE_URL_LEN,
            "url length {} exceeded {}",
            url.len(),
            MAX_ISSUE_URL_LEN
        );
        let encoded_hint = encode_query_component("diagnostics `.zip`");
        assert!(
            url.contains(&encoded_hint),
            "truncated URL must remind user to attach diagnostics .zip"
        );
    }

    #[test]
    fn saves_sanitized_json_and_markdown_reports_locally() {
        let dir = TestDir::new("persist");
        let paths = AppPaths::new(dir.path().join("data"), true);
        let sanitizer = Sanitizer::new(Some(r"C:\Users\Alice"));
        let report = IssueReport::new_with_sanitizer(
            ReportKind::Crash,
            "Panic test",
            r"panic at C:\Users\Alice\main.rs:1:1",
            Some(r"at C:\Users\Alice\worker.rs:7".to_owned()),
            IssueContext::default(),
            &sanitizer,
        );

        let (json_path, md_path) = report
            .save_to_crash_reports_with_sanitizer(&paths, &sanitizer)
            .expect("save crash report");
        assert!(json_path.is_file());
        assert!(md_path.is_file());

        let json_raw = fs::read_to_string(&json_path).expect("read json");
        let md_raw = fs::read_to_string(&md_path).expect("read md");
        assert!(!json_raw.contains("Alice"));
        assert!(!md_raw.contains("Alice"));
        assert!(json_raw.contains(REDACTED));
        assert!(md_raw.contains(REDACTED));

        let parsed: IssueReport = serde_json::from_str(&json_raw).expect("parse saved json");
        assert_eq!(parsed.kind, ReportKind::Crash);

        let entries: Vec<_> = fs::read_dir(&paths.crash_reports_dir)
            .expect("read crash reports dir")
            .collect::<Result<_, _>>()
            .expect("entries");
        assert_eq!(entries.len(), 2, "no temp files should remain");
    }

    #[test]
    fn rejects_unexpected_external_url() {
        let err = open_issue_url("https://example.com/phishing").expect_err("must reject");
        assert!(matches!(err, IssueReportError::InvalidIssueUrl));
    }
}
