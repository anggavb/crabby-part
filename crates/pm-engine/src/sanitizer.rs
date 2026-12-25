//! Privacy sanitizer for logs, diagnostics archives, and crash reports.

use std::path::Path;

use serde_json::Value;

/// Placeholder substituted for redacted usernames, profile paths, or sensitive labels.
pub const REDACTED: &str = "<REDACTED>";

const SENSITIVE_JSON_KEYS: &[&str] = &[
    "label",
    "volume_label",
    "partition_label",
    "gpt_name",
    "username",
    "user",
    "owner",
];

/// Masks Windows user profile paths and optional sensitive labels.
#[derive(Debug, Clone, Default)]
pub struct Sanitizer {
    profile_rules: Vec<ProfileRule>,
}

#[derive(Debug, Clone)]
struct ProfileRule {
    needle: String,
    replacement: String,
}

impl Sanitizer {
    /// Builds a sanitizer initialized from the current `USERPROFILE` environment variable.
    pub fn from_env() -> Self {
        let user_profile = std::env::var("USERPROFILE").ok();
        Self::new(user_profile.as_deref())
    }

    /// Builds a sanitizer with an optional explicit user profile path (e.g. `C:\Users\Alice`).
    pub fn new(user_profile: Option<&str>) -> Self {
        let mut profile_rules = Vec::new();
        if let Some(raw) = user_profile {
            let trimmed = raw.trim().trim_end_matches(['\\', '/']);
            if !trimmed.is_empty() {
                push_profile_rule(&mut profile_rules, trimmed, "\\");
                let forward = trimmed.replace('\\', "/");
                if forward != trimmed {
                    push_profile_rule(&mut profile_rules, &forward, "/");
                }
                let escaped = trimmed.replace('\\', "\\\\");
                if escaped != trimmed {
                    push_profile_rule(&mut profile_rules, &escaped, "\\\\");
                }
            }
        }
        profile_rules.sort_by_key(|rule| std::cmp::Reverse(rule.needle.len()));
        Self { profile_rules }
    }

    /// Masks personal user paths inside arbitrary text.
    pub fn sanitize_text(&self, input: &str) -> String {
        let after_profiles = if self.profile_rules.is_empty() {
            input.to_owned()
        } else {
            self.apply_profile_rules(input)
        };
        redact_users_path_segments(&after_profiles)
    }

    /// Masks personal user paths inside a filesystem path for display or logging.
    pub fn sanitize_path(&self, path: &Path) -> String {
        self.sanitize_text(&path.to_string_lossy())
    }

    /// Returns `<REDACTED>` when `redact_labels` is true and `label` is non-empty.
    pub fn sanitize_label(&self, label: &str, redact_labels: bool) -> String {
        if redact_labels && !label.is_empty() {
            REDACTED.to_owned()
        } else {
            self.sanitize_text(label)
        }
    }

    /// Recursively sanitizes JSON string values and optionally redacts sensitive label keys.
    pub fn sanitize_json(&self, value: &Value, redact_labels: bool) -> Value {
        match value {
            Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
            Value::String(text) => Value::String(self.sanitize_text(text)),
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .map(|item| self.sanitize_json(item, redact_labels))
                    .collect(),
            ),
            Value::Object(map) => {
                let sanitized = map
                    .iter()
                    .map(|(key, val)| {
                        let is_sensitive = redact_labels
                            && SENSITIVE_JSON_KEYS
                                .iter()
                                .any(|sensitive| key.eq_ignore_ascii_case(sensitive));
                        let new_val = match val {
                            Value::String(text) if is_sensitive && !text.is_empty() => {
                                Value::String(REDACTED.to_owned())
                            }
                            other => self.sanitize_json(other, redact_labels),
                        };
                        (key.clone(), new_val)
                    })
                    .collect();
                Value::Object(sanitized)
            }
        }
    }

    fn apply_profile_rules(&self, input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        let mut idx = 0;

        while idx < input.len() {
            let rest = &input[idx..];
            let matched = self.profile_rules.iter().find_map(|rule| {
                let end_rel = match_prefix_ci(rest, &rule.needle)?;
                let after = rest[end_rel..].chars().next();
                if matches!(
                    after,
                    None | Some(
                        '\\' | '/'
                            | '"'
                            | '\''
                            | ')'
                            | ']'
                            | '>'
                            | ','
                            | ';'
                            | ' '
                            | '\t'
                            | '\r'
                            | '\n'
                    )
                ) {
                    Some((end_rel, rule.replacement.as_str()))
                } else {
                    None
                }
            });

            if let Some((end_rel, replacement)) = matched {
                out.push_str(replacement);
                idx += end_rel;
            } else if let Some(ch) = rest.chars().next() {
                out.push(ch);
                idx += ch.len_utf8();
            } else {
                break;
            }
        }

        out
    }
}

fn push_profile_rule(rules: &mut Vec<ProfileRule>, needle: &str, sep: &str) {
    let replacement = if let Some(pos) = needle.rfind(sep) {
        format!("{}{sep}{REDACTED}", &needle[..pos])
    } else {
        REDACTED.to_owned()
    };
    rules.push(ProfileRule {
        needle: needle.to_owned(),
        replacement,
    });
}

fn match_prefix_ci(haystack: &str, needle: &str) -> Option<usize> {
    let mut h_iter = haystack.char_indices();
    let mut n_iter = needle.chars();

    loop {
        match n_iter.next() {
            None => return h_iter.next().map(|(pos, _)| pos).or(Some(haystack.len())),
            Some(nc) => {
                let (_, hc) = h_iter.next()?;
                let eq = if nc.is_ascii() && hc.is_ascii() {
                    nc.eq_ignore_ascii_case(&hc)
                } else {
                    nc == hc
                };
                if !eq {
                    return None;
                }
            }
        }
    }
}

/// Redacts `<sep>Users<sep><name>` segments across Windows, forward-slash, and JSON-escaped paths.
fn redact_users_path_segments(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if let Some((sep_len, users_end)) = match_users_marker(bytes, i) {
            out.push_str(&input[i..users_end]);
            let rest = &input[users_end..];
            let seg_len = measure_username_segment(rest, sep_len == 2);
            if seg_len == 0 {
                i = users_end;
                continue;
            }
            let segment = &rest[..seg_len];
            if segment == REDACTED {
                out.push_str(segment);
            } else {
                out.push_str(REDACTED);
            }
            i = users_end + seg_len;
        } else {
            let ch = input[i..].chars().next().expect("valid utf-8 boundary");
            out.push(ch);
            i += ch.len_utf8();
        }
    }

    out
}

/// Matches `\Users\`, `/Users/`, or `\\Users\\` starting at `pos` when not preceded by an ASCII alphanumeric.
fn match_users_marker(bytes: &[u8], pos: usize) -> Option<(usize, usize)> {
    let (sep_len, sep_byte) = match_sep(bytes, pos)?;
    if pos > 0 && bytes[pos - 1].is_ascii_alphanumeric() {
        return None;
    }

    let word_start = pos + sep_len;
    let word_end = word_start + 5;
    if word_end > bytes.len() || !bytes[word_start..word_end].eq_ignore_ascii_case(b"users") {
        return None;
    }

    let (tail_len, tail_byte) = match_sep(bytes, word_end)?;
    if tail_byte != sep_byte || tail_len != sep_len {
        return None;
    }

    Some((sep_len, word_end + tail_len))
}

fn match_sep(bytes: &[u8], pos: usize) -> Option<(usize, u8)> {
    match bytes.get(pos) {
        Some(b'\\') if bytes.get(pos + 1) == Some(&b'\\') => Some((2, b'\\')),
        Some(b'\\') => Some((1, b'\\')),
        Some(b'/') => Some((1, b'/')),
        _ => None,
    }
}

fn measure_username_segment(rest: &str, json_escaped: bool) -> usize {
    if rest.starts_with(REDACTED) {
        return REDACTED.len();
    }

    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if !json_escaped || bytes.get(i + 1) != Some(&b'u') => break,
            b'/' | b'"' | b'\'' | b'\r' | b'\n' | b')' | b']' | b'>' | b',' | b';' => break,
            _ => {}
        }
        i += 1;
    }

    while i > 0 && bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redacts_windows_forward_slash_and_json_escaped_user_paths() {
        let sanitizer = Sanitizer::new(Some(r"C:\Users\Alice"));

        assert_eq!(
            sanitizer.sanitize_text(r"open C:\Users\Alice\Documents\plan.json failed"),
            r"open C:\Users\<REDACTED>\Documents\plan.json failed"
        );
        assert_eq!(
            sanitizer.sanitize_text("open C:/Users/Bob Smith/Desktop/notes.txt"),
            "open C:/Users/<REDACTED>/Desktop/notes.txt"
        );
        assert_eq!(
            sanitizer.sanitize_text(r#"{"path":"C:\\Users\\Alice\\AppData\\Local"}"#),
            r#"{"path":"C:\\Users\\<REDACTED>\\AppData\\Local"}"#
        );
        assert_eq!(
            sanitizer.sanitize_text(r"C:\Users\OS IT APP-HCP FS 04\scoop\persist"),
            r"C:\Users\<REDACTED>\scoop\persist"
        );
    }

    #[test]
    fn redacts_custom_profile_prefix_and_is_idempotent() {
        let sanitizer = Sanitizer::new(Some(r"D:\Profiles\Alice"));
        let once = sanitizer.sanitize_text(r"loading D:\Profiles\Alice\config.json");
        assert_eq!(once, r"loading D:\Profiles\<REDACTED>\config.json");
        assert_eq!(sanitizer.sanitize_text(&once), once);

        let redacted_users = r"C:\Users\<REDACTED>\Documents\a.txt";
        assert_eq!(sanitizer.sanitize_text(redacted_users), redacted_users);
    }

    #[test]
    fn leaves_non_user_paths_untouched() {
        let sanitizer = Sanitizer::new(Some(r"C:\Users\Alice"));
        for text in [
            r"C:\Windows\System32\drivers\ntfs.sys",
            r"D:\Projects\CrabbyPart\data\logs",
            r"C:\Program Files\Users Guide\readme.txt",
            r"C:\FakeUsers\Alice\file.txt",
        ] {
            assert_eq!(sanitizer.sanitize_text(text), text);
        }
    }

    #[test]
    fn sanitize_json_redacts_paths_and_sensitive_labels() {
        let sanitizer = Sanitizer::new(Some(r"C:\Users\Alice"));
        let raw = json!({
            "disks": [{
                "model": "NVMe SSD",
                "partitions": [{
                    "label": "Alice Private Docs",
                    "gpt_name": "Personal Backup",
                    "mount_path": r"C:\Users\Alice\Mount",
                    "filesystem": "NTFS"
                }]
            }]
        });

        let sanitized = sanitizer.sanitize_json(&raw, true);
        assert_eq!(sanitized["disks"][0]["model"], "NVMe SSD");
        assert_eq!(sanitized["disks"][0]["partitions"][0]["label"], REDACTED);
        assert_eq!(sanitized["disks"][0]["partitions"][0]["gpt_name"], REDACTED);
        assert_eq!(
            sanitized["disks"][0]["partitions"][0]["mount_path"],
            r"C:\Users\<REDACTED>\Mount"
        );
        assert_eq!(sanitized["disks"][0]["partitions"][0]["filesystem"], "NTFS");
    }
}
