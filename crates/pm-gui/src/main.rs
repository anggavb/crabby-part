//! CrabbyPart desktop GUI application (Slint).

mod apply_ui;
mod crash_watch;
mod merge_move_ui;
mod settings_ui;
mod shrink_extend_ui;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use pm_engine::{
    AppPaths, AppSettings, IssueContext, IssueReport, Language, LogLevel, LogRingBuffer, ReportKind,
};
use settings_ui::{
    SettingsDraft, alignment_to_index, apply_settings_draft, data_location_label, format_capacity,
    language_to_index, merge_hash_to_index, move_chunk_to_index, resolve_language,
    unit_mode_to_index,
};

slint::include_modules!();

const GITHUB_REPO_URL: &str = "https://github.com/anggavb/crabby-part";
const GITHUB_ISSUES_URL: &str = "https://github.com/anggavb/crabby-part/issues";
const GIB: u64 = 1024 * 1024 * 1024;
const SAMPLE_CAPACITY_BYTES: u64 = 256 * GIB;

struct AppState {
    paths: Option<AppPaths>,
    settings: AppSettings,
    log_buffer: Option<LogRingBuffer>,
    pending_crash_file: Option<String>,
    active_report: IssueReport,
}

fn main() -> Result<(), slint::PlatformError> {
    let paths = AppPaths::resolve().ok();
    let log_guard = paths.as_ref().and_then(|p| {
        pm_engine::install_panic_hook(p.clone(), IssueContext::default);
        pm_engine::init_logging(p).ok()
    });
    let log_buffer = log_guard.as_ref().map(pm_engine::LoggingGuard::buffer);

    let settings = paths
        .as_ref()
        .and_then(|p| AppSettings::load(&p.settings_path()).ok())
        .map_or_else(AppSettings::default, |loaded| loaded.settings);

    let os_locale = sys_locale::get_locale();
    let active_lang = resolve_language(settings.language, os_locale.as_deref());
    apply_translation(active_lang);

    let detected_crash = paths
        .as_ref()
        .and_then(crash_watch::find_unacknowledged_crash_report);
    let (pending_crash_file, active_report, from_prev_session) = match detected_crash {
        Some((file_name, report)) => (Some(file_name), report, true),
        None => (None, default_issue_report(ReportKind::Bug), false),
    };

    let state = Rc::new(RefCell::new(AppState {
        paths,
        settings,
        log_buffer,
        pending_crash_file,
        active_report,
    }));

    let window = MainWindow::new()?;
    window.set_current_language(active_lang.into());
    window.set_app_version(env!("CARGO_PKG_VERSION").into());
    window.set_build_date(env!("CRABBYPART_BUILD_DATE").into());
    {
        let st = state.borrow();
        window.set_data_location(data_location_label(st.paths.as_ref()).into());
        window.set_unit_sample_label(
            format_capacity(SAMPLE_CAPACITY_BYTES, st.settings.unit_mode).into(),
        );
        sync_settings_to_window(&window, &st.settings);
        if from_prev_session {
            window.set_crash_is_crash(true);
            window.set_crash_from_previous_session(true);
            window.set_crash_markdown_preview(st.active_report.to_markdown().into());
            window.set_active_dialog(ActiveDialog::CrashReport);
        }
    }

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        language = active_lang,
        "CrabbyPart GUI started"
    );

    wire_language_and_links(&window, Rc::clone(&state));
    wire_settings_dialog(&window, Rc::clone(&state));
    wire_logs_dialog(&window, Rc::clone(&state));
    wire_crash_report_dialog(&window, Rc::clone(&state));
    wire_licenses_dialog(&window);

    let _keep_alive = log_guard;
    window.run()
}

fn wire_language_and_links(window: &MainWindow, state: Rc<RefCell<AppState>>) {
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_select_language(move |lang| {
            let (pref, code) = match lang.as_str() {
                "id" => (Language::Id, "id"),
                _ => (Language::En, "en"),
            };
            apply_translation(code);
            let mut st = state.borrow_mut();
            st.settings.language = pref;
            if let Some(p) = &st.paths
                && let Err(err) = st.settings.save(&p.settings_path())
            {
                tracing::warn!(error = %err, "failed to persist language preference");
            }
            if let Some(win) = weak.upgrade() {
                win.set_current_language(code.into());
                win.set_settings_language_index(language_to_index(pref));
            }
        });
    }

    {
        let weak = window.as_weak();
        window.on_open_repo(move || {
            let failed = open::that_detached(GITHUB_REPO_URL).is_err();
            if failed {
                tracing::warn!("failed to open GitHub repository URL");
            }
            if let Some(win) = weak.upgrade() {
                win.set_open_url_failed(failed);
            }
        });
    }

    {
        let weak = window.as_weak();
        window.on_open_issues(move || {
            let failed = pm_engine::open_issue_url(GITHUB_ISSUES_URL).is_err();
            if failed {
                tracing::warn!("failed to open GitHub issues URL");
            }
            if let Some(win) = weak.upgrade() {
                win.set_open_url_failed(failed);
            }
        });
    }
}

fn wire_settings_dialog(window: &MainWindow, state: Rc<RefCell<AppState>>) {
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_settings(move || {
            if let Some(win) = weak.upgrade() {
                let st = state.borrow();
                sync_settings_to_window(&win, &st.settings);
                win.set_settings_feedback(SettingsFeedback::Idle);
                win.set_active_dialog(ActiveDialog::Settings);
            }
        });
    }

    {
        let weak = window.as_weak();
        window.on_save_settings(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let draft = SettingsDraft {
                language_index: win.get_settings_language_index(),
                unit_mode_index: win.get_settings_unit_mode_index(),
                alignment_index: win.get_settings_alignment_index(),
                move_chunk_index: win.get_settings_move_chunk_index(),
                merge_hash_index: win.get_settings_merge_hash_index(),
                merge_margin_percent: win.get_settings_merge_margin_percent().to_string(),
                merge_margin_min_gib: win.get_settings_merge_margin_min_gib().to_string(),
                staging_dir_override: win.get_settings_staging_dir_override().to_string(),
                verify_move_readback: win.get_settings_verify_move_readback(),
                run_online_first: win.get_settings_run_online_first(),
            };

            let mut st = state.borrow_mut();
            let next = match apply_settings_draft(&st.settings, &draft) {
                Ok(updated) => updated,
                Err(_) => {
                    win.set_settings_feedback(SettingsFeedback::InvalidMargin);
                    return;
                }
            };

            if let Some(p) = &st.paths
                && let Err(err) = next.save(&p.settings_path())
            {
                tracing::warn!(error = %err, "failed to save settings");
                win.set_settings_feedback(SettingsFeedback::SaveFailed);
                return;
            }

            st.settings = next;
            let os_locale = sys_locale::get_locale();
            let active_lang = resolve_language(st.settings.language, os_locale.as_deref());
            apply_translation(active_lang);
            win.set_current_language(active_lang.into());
            win.set_unit_sample_label(
                format_capacity(SAMPLE_CAPACITY_BYTES, st.settings.unit_mode).into(),
            );
            win.set_settings_feedback(SettingsFeedback::Saved);
            tracing::info!(
                language = active_lang,
                unit_mode = ?st.settings.unit_mode,
                alignment_bytes = st.settings.alignment_bytes,
                "settings saved"
            );
        });
    }
}

fn wire_logs_dialog(window: &MainWindow, state: Rc<RefCell<AppState>>) {
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_logs(move || {
            if let Some(win) = weak.upgrade() {
                let filter_idx = win.get_logs_filter_index();
                let text = format_logs_snapshot(state.borrow().log_buffer.as_ref(), filter_idx);
                win.set_logs_text(text.into());
                win.set_logs_feedback(LogsFeedback::Idle);
                win.set_active_dialog(ActiveDialog::Logs);
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_logs_filter_changed(move |idx| {
            if let Some(win) = weak.upgrade() {
                win.set_logs_filter_index(idx);
                let text = format_logs_snapshot(state.borrow().log_buffer.as_ref(), idx);
                win.set_logs_text(text.into());
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_logs_folder(move || {
            let result = state
                .borrow()
                .paths
                .as_ref()
                .ok_or(())
                .and_then(|p| open::that_detached(&p.logs_dir).map_err(|_| ()));
            if let Some(win) = weak.upgrade()
                && result.is_err()
            {
                win.set_logs_feedback(LogsFeedback::Failed);
            }
        });
    }

    {
        let weak = window.as_weak();
        window.on_copy_logs(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let status = match copy_to_clipboard(win.get_logs_text().as_str()) {
                Ok(()) => LogsFeedback::Copied,
                Err(err) => {
                    tracing::warn!(error = %err, "failed to copy logs");
                    LogsFeedback::Failed
                }
            };
            win.set_logs_feedback(status);
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_export_diagnostics(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let paths = state.borrow().paths.clone();
            match export_diagnostics_to_root(paths.as_ref()) {
                Ok(out_path) => {
                    win.set_logs_export_path(out_path.into());
                    win.set_logs_feedback(LogsFeedback::Exported);
                }
                Err(()) => win.set_logs_feedback(LogsFeedback::Failed),
            }
        });
    }
}

fn wire_crash_report_dialog(window: &MainWindow, state: Rc<RefCell<AppState>>) {
    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_open_bug_report(move || {
            if let Some(win) = weak.upgrade() {
                let mut st = state.borrow_mut();
                if st.pending_crash_file.is_none() {
                    st.active_report = default_issue_report(ReportKind::Bug);
                    win.set_crash_is_crash(false);
                    win.set_crash_from_previous_session(false);
                } else {
                    win.set_crash_is_crash(st.active_report.kind == ReportKind::Crash);
                    win.set_crash_from_previous_session(true);
                }
                win.set_crash_markdown_preview(st.active_report.to_markdown().into());
                win.set_crash_feedback(CrashFeedback::Idle);
                win.set_active_dialog(ActiveDialog::CrashReport);
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_crash_kind_changed(move |is_crash| {
            let mut st = state.borrow_mut();
            st.active_report.kind = if is_crash {
                ReportKind::Crash
            } else {
                ReportKind::Bug
            };
            if let Some(win) = weak.upgrade() {
                win.set_crash_is_crash(is_crash);
                win.set_crash_markdown_preview(st.active_report.to_markdown().into());
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_crash_export_zip(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let paths = state.borrow().paths.clone();
            match export_diagnostics_to_root(paths.as_ref()) {
                Ok(out_path) => {
                    win.set_crash_export_path(out_path.into());
                    win.set_crash_feedback(CrashFeedback::Exported);
                }
                Err(()) => win.set_crash_feedback(CrashFeedback::Failed),
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_crash_copy_markdown(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let md = state.borrow().active_report.to_markdown();
            let status = match copy_to_clipboard(&md) {
                Ok(()) => CrashFeedback::Copied,
                Err(err) => {
                    tracing::warn!(error = %err, "failed to copy issue markdown");
                    CrashFeedback::Failed
                }
            };
            win.set_crash_feedback(status);
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_crash_submit_github(move || {
            let url = state.borrow().active_report.build_github_issue_url();
            let failed = pm_engine::open_issue_url(&url).is_err();
            if failed {
                tracing::warn!("failed to open pre-filled GitHub issue URL");
            }
            if let Some(win) = weak.upgrade()
                && failed
            {
                win.set_crash_feedback(CrashFeedback::Failed);
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_crash_dismissed(move || {
            let mut st = state.borrow_mut();
            let pending = st.pending_crash_file.take();
            if let (Some(paths), Some(file_name)) = (st.paths.as_ref(), pending)
                && let Err(err) = crash_watch::acknowledge_crash_report(paths, &file_name)
            {
                tracing::warn!(error = %err, "failed to acknowledge crash report");
            }
            if let Some(win) = weak.upgrade() {
                win.set_crash_from_previous_session(false);
                win.set_active_dialog(ActiveDialog::None);
            }
        });
    }
}

fn wire_licenses_dialog(window: &MainWindow) {
    let weak = window.as_weak();
    window.on_copy_licenses(move || {
        let status = match copy_to_clipboard(&format_licenses_clipboard_text()) {
            Ok(()) => CopyStatus::Copied,
            Err(err) => {
                tracing::warn!(error = %err, "failed to copy license list to clipboard");
                CopyStatus::Failed
            }
        };
        if let Some(win) = weak.upgrade() {
            win.set_license_copy_status(status);
        }
    });
}

fn sync_settings_to_window(window: &MainWindow, settings: &AppSettings) {
    window.set_settings_language_index(language_to_index(settings.language));
    window.set_settings_unit_mode_index(unit_mode_to_index(settings.unit_mode));
    window.set_settings_alignment_index(alignment_to_index(settings.alignment_bytes));
    window.set_settings_move_chunk_index(move_chunk_to_index(settings.move_chunk_bytes));
    window.set_settings_merge_hash_index(merge_hash_to_index(settings.merge_hash_mode));
    window.set_settings_merge_margin_percent(settings.merge_margin_percent.to_string().into());
    window.set_settings_merge_margin_min_gib(
        (settings.merge_margin_min_bytes / GIB).to_string().into(),
    );
    window.set_settings_staging_dir_override(
        settings
            .staging_dir_override
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
            .into(),
    );
    window.set_settings_verify_move_readback(settings.verify_move_readback);
    window.set_settings_run_online_first(settings.run_online_first);
}

fn format_logs_snapshot(buffer: Option<&LogRingBuffer>, filter_index: i32) -> String {
    let Some(buf) = buffer else {
        return String::new();
    };
    let entries = match filter_index {
        1 => buf.entries_at_least(LogLevel::Info),
        2 => buf.entries_at_least(LogLevel::Warn),
        3 => buf.entries_at_least(LogLevel::Error),
        _ => buf.entries(),
    };
    entries
        .into_iter()
        .map(|entry| entry.format_line())
        .collect::<Vec<_>>()
        .join("\n")
}

fn export_diagnostics_to_root(paths: Option<&AppPaths>) -> Result<String, ()> {
    let Some(paths) = paths else {
        return Err(());
    };
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let output_path = paths
        .crash_reports_dir
        .join(format!("crabbypart-diagnostics-{secs}.zip"));
    let layout_snapshot = serde_json::json!({ "disks": [] });
    pm_engine::export_diagnostics_zip(paths, &layout_snapshot, &output_path).map_err(|err| {
        tracing::warn!(error = %err, "failed to export diagnostics zip");
    })?;
    Ok(output_path.display().to_string())
}

fn default_issue_report(kind: ReportKind) -> IssueReport {
    IssueReport::new(
        kind,
        "Bug report from CrabbyPart",
        "Please describe what happened and steps to reproduce.",
        None,
        IssueContext::default(),
    )
}

fn apply_translation(lang_code: &str) {
    if let Err(err) = slint::select_bundled_translation(lang_code) {
        tracing::warn!(lang = lang_code, error = ?err, "failed to select bundled translation");
    }
}

fn copy_to_clipboard(text: &str) -> Result<(), arboard::Error> {
    let mut clipboard = arboard::Clipboard::new()?;
    clipboard.set_text(text)
}

fn format_licenses_clipboard_text() -> String {
    [
        "CrabbyPart — Third-Party Licenses (cargo-deny verified)",
        "",
        "- slint (GUI framework): LicenseRef-Slint-Royalty-free-2.0 (Attribution: Made with Slint)",
        "- windows (Win32 API bindings): MIT OR Apache-2.0",
        "- wmi (Storage Management WMI): MIT OR Apache-2.0",
        "- gptman / mbrman (read-only): MIT",
        "- blake3 (hash verification): CC0-1.0 OR Apache-2.0",
        "- serde / thiserror / tracing: MIT OR Apache-2.0",
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licenses_clipboard_text_lists_required_crates_and_attribution() {
        let text = format_licenses_clipboard_text();
        for needle in [
            "slint",
            "Made with Slint",
            "windows",
            "wmi",
            "gptman",
            "mbrman",
            "blake3",
            "serde",
            "thiserror",
            "tracing",
        ] {
            assert!(text.contains(needle), "missing {needle} in clipboard text");
        }
    }

    #[test]
    fn format_logs_snapshot_filters_by_level_index() {
        let buf = LogRingBuffer::new(8);
        for (level, msg) in [
            (LogLevel::Debug, "dbg"),
            (LogLevel::Info, "inf"),
            (LogLevel::Warn, "wrn"),
            (LogLevel::Error, "err"),
        ] {
            buf.push(pm_engine::LogEntry {
                timestamp: "2026-12-25T00:00:00.000Z".to_owned(),
                level,
                target: "pm_gui".to_owned(),
                message: msg.to_owned(),
                fields: Vec::new(),
            });
        }
        assert!(format_logs_snapshot(Some(&buf), 0).contains("dbg"));
        assert!(!format_logs_snapshot(Some(&buf), 1).contains("dbg"));
        assert!(format_logs_snapshot(Some(&buf), 1).contains("inf"));
        assert!(!format_logs_snapshot(Some(&buf), 2).contains("inf"));
        assert!(format_logs_snapshot(Some(&buf), 2).contains("wrn"));
        assert!(!format_logs_snapshot(Some(&buf), 3).contains("wrn"));
        assert!(format_logs_snapshot(Some(&buf), 3).contains("err"));
    }
}
