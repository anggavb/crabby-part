//! Detects unacknowledged crash reports from previous sessions in `crash-reports/`.

use std::fs;
use std::io;
use std::path::PathBuf;

use pm_engine::{AppPaths, IssueReport};

const ACK_FILE_NAME: &str = "last_seen_crash.txt";

/// Finds the newest unacknowledged `crash_*.json` report, if any.
pub fn find_unacknowledged_crash_report(paths: &AppPaths) -> Option<(String, IssueReport)> {
    let entries = fs::read_dir(&paths.crash_reports_dir).ok()?;
    let last_seen = read_last_seen(paths);

    let mut candidates: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("crash_") && name.ends_with(".json") {
                Some((name, entry.path()))
            } else {
                None
            }
        })
        .collect();

    // Filenames embed sortable UTC timestamps (`crash_YYYY-MM-DDTHH-MM-SS...json`).
    candidates.sort_by(|a, b| b.0.cmp(&a.0));

    let (file_name, path) = candidates.into_iter().next()?;
    if last_seen.as_deref() == Some(file_name.as_str()) {
        return None;
    }

    let bytes = fs::read(path).ok()?;
    let report: IssueReport = serde_json::from_slice(&bytes).ok()?;
    Some((file_name, report))
}

/// Records that the user has seen/dismissed the given crash report filename.
pub fn acknowledge_crash_report(paths: &AppPaths, file_name: &str) -> io::Result<()> {
    fs::create_dir_all(&paths.config_dir)?;
    fs::write(paths.config_dir.join(ACK_FILE_NAME), file_name)
}

fn read_last_seen(paths: &AppPaths) -> Option<String> {
    let content = fs::read_to_string(paths.config_dir.join(ACK_FILE_NAME)).ok()?;
    let trimmed = content.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_engine::{IssueContext, ReportKind};

    fn temp_paths(label: &str) -> AppPaths {
        let dir = std::env::temp_dir().join(format!(
            "crabbypart-crash-watch-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let paths = AppPaths::new(dir, true);
        paths.ensure_dirs().expect("create temp dirs");
        paths
    }

    #[test]
    fn detects_new_crash_report_and_respects_acknowledgement() {
        let paths = temp_paths("ack");
        assert!(find_unacknowledged_crash_report(&paths).is_none());

        let report = IssueReport::new(
            ReportKind::Crash,
            "simulated panic",
            "boom",
            Some("frame 0".to_owned()),
            IssueContext::default(),
        );
        let (json_path, _) = report.save_to_crash_reports(&paths).expect("save report");
        let name = json_path
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .into_owned();

        let (found_name, found_report) =
            find_unacknowledged_crash_report(&paths).expect("report should be detected");
        assert_eq!(found_name, name);
        assert_eq!(found_report.kind, ReportKind::Crash);

        acknowledge_crash_report(&paths, &found_name).expect("acknowledge report");
        assert!(find_unacknowledged_crash_report(&paths).is_none());

        let _ = fs::remove_dir_all(&paths.root);
    }
}
