//! CrabbyPart desktop GUI application (Slint).

use pm_engine::{AppPaths, AppSettings, IssueContext, IssueReport, Language, ReportKind};

slint::include_modules!();

const GITHUB_REPO_URL: &str = "https://github.com/anggavb/crabby-part";
const GITHUB_ISSUES_URL: &str = "https://github.com/anggavb/crabby-part/issues";

fn main() -> Result<(), slint::PlatformError> {
    let paths = AppPaths::resolve().ok();
    let _log_guard = paths.as_ref().and_then(|p| {
        pm_engine::install_panic_hook(p.clone(), IssueContext::default);
        pm_engine::init_logging(p).ok()
    });

    let mut settings = paths
        .as_ref()
        .and_then(|p| AppSettings::load(&p.settings_path()).ok())
        .map_or_else(AppSettings::default, |loaded| loaded.settings);

    let os_locale = sys_locale::get_locale();
    let active_lang = resolve_language(settings.language, os_locale.as_deref());
    apply_translation(active_lang);

    let window = MainWindow::new()?;
    window.set_current_language(active_lang.into());
    window.set_app_version(env!("CARGO_PKG_VERSION").into());
    window.set_build_date(env!("CRABBYPART_BUILD_DATE").into());

    {
        let weak = window.as_weak();
        let paths_for_save = paths.clone();
        window.on_select_language(move |lang| {
            let code = match lang.as_str() {
                "id" => {
                    settings.language = Language::Id;
                    "id"
                }
                _ => {
                    settings.language = Language::En;
                    "en"
                }
            };
            apply_translation(code);
            if let Some(p) = &paths_for_save
                && let Err(err) = settings.save(&p.settings_path())
            {
                tracing::warn!(error = %err, "failed to persist language preference");
            }
            if let Some(win) = weak.upgrade() {
                win.set_current_language(code.into());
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

    {
        let weak = window.as_weak();
        window.on_report_bug(move || {
            let report = IssueReport::new(
                ReportKind::Bug,
                "Bug report from CrabbyPart",
                "Please describe what happened and steps to reproduce.",
                None,
                IssueContext::default(),
            );
            let url = report.build_github_issue_url();
            let failed = pm_engine::open_issue_url(&url).is_err();
            if failed {
                tracing::warn!("failed to open pre-filled GitHub issue URL");
            }
            if let Some(win) = weak.upgrade() {
                win.set_open_url_failed(failed);
            }
        });
    }

    {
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

    window.run()
}

fn apply_translation(lang_code: &str) {
    if let Err(err) = slint::select_bundled_translation(lang_code) {
        tracing::warn!(lang = lang_code, error = ?err, "failed to select bundled translation");
    }
}

fn resolve_language(pref: Language, os_locale: Option<&str>) -> &'static str {
    match pref {
        Language::Id => "id",
        Language::En => "en",
        Language::System => match os_locale {
            Some(loc) if loc.to_ascii_lowercase().starts_with("id") => "id",
            _ => "en",
        },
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
    fn resolve_language_respects_overrides_and_os_locale() {
        assert_eq!(resolve_language(Language::Id, Some("en-US")), "id");
        assert_eq!(resolve_language(Language::En, Some("id-ID")), "en");
        assert_eq!(resolve_language(Language::System, Some("id-ID")), "id");
        assert_eq!(resolve_language(Language::System, Some("ID_ID")), "id");
        assert_eq!(resolve_language(Language::System, Some("en-US")), "en");
        assert_eq!(resolve_language(Language::System, Some("ja-JP")), "en");
        assert_eq!(resolve_language(Language::System, None), "en");
    }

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
}
