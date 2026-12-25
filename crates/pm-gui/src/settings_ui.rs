//! Pure conversion and validation helpers connecting `AppSettings` to Slint controls.

use std::path::PathBuf;

use pm_engine::{AppPaths, AppSettings, Language, MergeHashMode, UnitMode};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;

pub const ALIGNMENT_OPTIONS_BYTES: [u64; 3] = [MIB, 2 * MIB, 4 * MIB];
pub const MOVE_CHUNK_OPTIONS_BYTES: [u64; 4] = [4 * MIB, 8 * MIB, 16 * MIB, 32 * MIB];

/// Resolves the effective bundled translation code (`"id"` or `"en"`).
pub fn resolve_language(pref: Language, os_locale: Option<&str>) -> &'static str {
    match pref {
        Language::Id => "id",
        Language::En => "en",
        Language::System => match os_locale {
            Some(loc) if loc.to_ascii_lowercase().starts_with("id") => "id",
            _ => "en",
        },
    }
}

pub const fn language_to_index(lang: Language) -> i32 {
    match lang {
        Language::System => 0,
        Language::Id => 1,
        Language::En => 2,
    }
}

pub const fn language_from_index(idx: i32) -> Language {
    match idx {
        1 => Language::Id,
        2 => Language::En,
        _ => Language::System,
    }
}

pub const fn unit_mode_to_index(mode: UnitMode) -> i32 {
    match mode {
        UnitMode::Binary => 0,
        UnitMode::Decimal => 1,
    }
}

pub const fn unit_mode_from_index(idx: i32) -> UnitMode {
    match idx {
        1 => UnitMode::Decimal,
        _ => UnitMode::Binary,
    }
}

pub const fn merge_hash_to_index(mode: MergeHashMode) -> i32 {
    match mode {
        MergeHashMode::Full => 0,
        MergeHashMode::Sample => 1,
    }
}

pub const fn merge_hash_from_index(idx: i32) -> MergeHashMode {
    match idx {
        1 => MergeHashMode::Sample,
        _ => MergeHashMode::Full,
    }
}

pub fn alignment_to_index(bytes: u64) -> i32 {
    ALIGNMENT_OPTIONS_BYTES
        .iter()
        .position(|&opt| opt == bytes)
        .unwrap_or(0) as i32
}

pub fn alignment_from_index(idx: i32) -> u64 {
    ALIGNMENT_OPTIONS_BYTES
        .get(idx.max(0) as usize)
        .copied()
        .unwrap_or(MIB)
}

pub fn move_chunk_to_index(bytes: u64) -> i32 {
    MOVE_CHUNK_OPTIONS_BYTES
        .iter()
        .position(|&opt| opt == bytes)
        .unwrap_or(2) as i32
}

pub fn move_chunk_from_index(idx: i32) -> u64 {
    MOVE_CHUNK_OPTIONS_BYTES
        .get(idx.max(0) as usize)
        .copied()
        .unwrap_or(16 * MIB)
}

/// Formats a storage byte count using the selected binary (GiB) or decimal (GB) unit system.
pub fn format_capacity(bytes: u64, unit_mode: UnitMode) -> String {
    match unit_mode {
        UnitMode::Binary => format!("{:.1} GiB", bytes as f64 / GIB as f64),
        UnitMode::Decimal => format!("{:.1} GB", bytes as f64 / 1_000_000_000.0),
    }
}

/// Returns the short user-facing indicator for the active data storage location.
pub const fn data_location_label(paths: Option<&AppPaths>) -> &'static str {
    match paths {
        Some(p) if p.is_portable_dir_writable => "./data/",
        _ => "%LOCALAPPDATA%\\CrabbyPart",
    }
}

/// Draft settings values received from `SettingsDialog`.
#[derive(Debug, Clone)]
pub struct SettingsDraft {
    pub language_index: i32,
    pub unit_mode_index: i32,
    pub alignment_index: i32,
    pub move_chunk_index: i32,
    pub merge_hash_index: i32,
    pub merge_margin_percent: String,
    pub merge_margin_min_gib: String,
    pub staging_dir_override: String,
    pub verify_move_readback: bool,
    pub run_online_first: bool,
}

/// Applies validated draft edits into an `AppSettings` value.
pub fn apply_settings_draft(
    base: &AppSettings,
    draft: &SettingsDraft,
) -> Result<AppSettings, &'static str> {
    let margin_pct: u8 = draft
        .merge_margin_percent
        .trim()
        .parse()
        .map_err(|_| "invalid_margin_percent")?;
    if margin_pct > 50 {
        return Err("invalid_margin_percent");
    }

    let margin_min_gib: u64 = draft
        .merge_margin_min_gib
        .trim()
        .parse()
        .map_err(|_| "invalid_margin_min")?;
    if margin_min_gib > 100 {
        return Err("invalid_margin_min");
    }
    let margin_min_bytes = margin_min_gib
        .checked_mul(GIB)
        .ok_or("invalid_margin_min")?;

    let trimmed_staging = draft.staging_dir_override.trim();
    let staging_dir_override = if trimmed_staging.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed_staging))
    };

    let mut next = base.clone();
    next.language = language_from_index(draft.language_index);
    next.unit_mode = unit_mode_from_index(draft.unit_mode_index);
    next.alignment_bytes = alignment_from_index(draft.alignment_index);
    next.move_chunk_bytes = move_chunk_from_index(draft.move_chunk_index);
    next.merge_hash_mode = merge_hash_from_index(draft.merge_hash_index);
    next.merge_margin_percent = margin_pct;
    next.merge_margin_min_bytes = margin_min_bytes;
    next.staging_dir_override = staging_dir_override;
    next.verify_move_readback = draft.verify_move_readback;
    next.run_online_first = draft.run_online_first;
    Ok(next)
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
    fn format_capacity_switches_between_binary_and_decimal() {
        let gib_256 = 256 * GIB;
        assert_eq!(format_capacity(gib_256, UnitMode::Binary), "256.0 GiB");
        assert_eq!(format_capacity(gib_256, UnitMode::Decimal), "274.9 GB");
    }

    #[test]
    fn apply_settings_draft_validates_bounds_and_updates_fields() {
        let base = AppSettings::default();
        let valid = SettingsDraft {
            language_index: 1,
            unit_mode_index: 1,
            alignment_index: 2,
            move_chunk_index: 3,
            merge_hash_index: 1,
            merge_margin_percent: "10".to_owned(),
            merge_margin_min_gib: "2".to_owned(),
            staging_dir_override: " D:\\Staging ".to_owned(),
            verify_move_readback: false,
            run_online_first: true,
        };
        let next = apply_settings_draft(&base, &valid).expect("valid draft");
        assert_eq!(next.language, Language::Id);
        assert_eq!(next.unit_mode, UnitMode::Decimal);
        assert_eq!(next.alignment_bytes, 4 * MIB);
        assert_eq!(next.move_chunk_bytes, 32 * MIB);
        assert_eq!(next.merge_hash_mode, MergeHashMode::Sample);
        assert_eq!(next.merge_margin_percent, 10);
        assert_eq!(next.merge_margin_min_bytes, 2 * GIB);
        assert_eq!(
            next.staging_dir_override,
            Some(PathBuf::from("D:\\Staging"))
        );
        assert!(!next.verify_move_readback);
        assert!(next.run_online_first);

        let bad_pct = SettingsDraft {
            merge_margin_percent: "80".to_owned(),
            ..valid.clone()
        };
        assert_eq!(
            apply_settings_draft(&base, &bad_pct).unwrap_err(),
            "invalid_margin_percent"
        );

        let bad_gib = SettingsDraft {
            merge_margin_min_gib: "abc".to_owned(),
            ..valid
        };
        assert_eq!(
            apply_settings_draft(&base, &bad_gib).unwrap_err(),
            "invalid_margin_min"
        );
    }
}
