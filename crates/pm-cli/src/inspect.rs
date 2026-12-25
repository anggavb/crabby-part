//! Formatting and sanitization for `pm-cli inspect` output (table and JSON).

use std::fmt::Write as _;

use pm_engine::Sanitizer;
use pm_model::{
    DiskLayout, LayoutItem, PartitionCapabilities, PartitionFlags, PartitionScheme, PartitionStyle,
    evaluate_partition_capabilities, format_bytes_binary,
};
use pm_platform::{BitLockerProbeState, EnumeratedDisk, EnumerationReport};
use serde::Serialize;

#[derive(Debug, Serialize)]
struct InspectOutput {
    bitlocker_probe_available: bool,
    bitlocker_probe_warning: Option<String>,
    disks: Vec<InspectDisk>,
}

#[derive(Debug, Serialize)]
struct InspectDisk {
    layout: DiskLayout,
    integrity_primary_ok: Option<bool>,
    integrity_backup_ok: Option<bool>,
    integrity_ebr_chain_ok: Option<bool>,
    integrity_issues: Vec<String>,
    partition_capabilities: Vec<PartitionCapabilities>,
}

/// Renders a concise human-readable table matching Disk Management metadata and safety codes.
pub fn format_table(report: &EnumerationReport, sanitized: bool, sanitizer: &Sanitizer) -> String {
    let mut out = String::new();

    if let BitLockerProbeState::Unavailable { reason } = &report.bitlocker_probe {
        let shown = if sanitized {
            sanitizer.sanitize_text(reason)
        } else {
            reason.clone()
        };
        let _ = writeln!(out, "WARNING: BitLocker probe unavailable: {shown}");
    }

    if report.disks.is_empty() {
        let _ = writeln!(out, "No accessible physical disks found.");
        return out;
    }

    for entry in &report.disks {
        let disk = &entry.layout.disk;
        let style = format_style(disk.partition_style);
        let status = format_disk_status(entry);
        let model = if sanitized {
            sanitizer.sanitize_text(&disk.model)
        } else {
            disk.model.clone()
        };
        let _ = writeln!(
            out,
            "\nDisk {}: {} | {:?} | {} | {}/{}B ({:?}) | {} | {}",
            disk.number,
            if model.is_empty() {
                "(unknown)"
            } else {
                &model
            },
            disk.bus,
            format_bytes_binary(disk.capacity_bytes),
            disk.logical_sector_size,
            disk.physical_sector_size,
            disk.sector_size_kind(),
            style,
            status,
        );

        if let Some(integrity) = &entry.integrity
            && !integrity.issues.is_empty()
        {
            for issue in &integrity.issues {
                let shown = if sanitized {
                    sanitizer.sanitize_text(issue)
                } else {
                    issue.clone()
                };
                let _ = writeln!(out, "  TABLE ISSUE: {shown}");
            }
        }

        let _ = writeln!(
            out,
            "  {:<14} {:<10} {:<9} {:<7} {:<10} {:<14} {:<18} Blockers/Warnings",
            "Offset", "Size", "Scheme", "FS", "Mount", "Label", "Flags"
        );
        for item in &entry.layout.items {
            match item {
                LayoutItem::Unallocated { start, length } => {
                    let _ = writeln!(
                        out,
                        "  {:<14} {:<10} {:<9} {:<7} {:<10} {:<14} {:<18} -",
                        format_bytes_binary(*start),
                        format_bytes_binary(*length),
                        "-",
                        "Unalloc",
                        "-",
                        "-",
                        "-"
                    );
                }
                LayoutItem::Partition(part) => {
                    let caps = evaluate_partition_capabilities(disk, part, &entry.layout);
                    let scheme = match part.scheme {
                        PartitionScheme::Primary => "Primary",
                        PartitionScheme::Extended => "Extended",
                        PartitionScheme::Logical => "Logical",
                    };
                    let mount_raw = part.mount_paths.first().map(String::as_str).unwrap_or("-");
                    let mount = if sanitized {
                        sanitizer.sanitize_text(mount_raw)
                    } else {
                        mount_raw.to_owned()
                    };
                    let label_raw = part.label.as_deref().unwrap_or("-");
                    let label = if label_raw == "-" {
                        "-".to_owned()
                    } else {
                        sanitizer.sanitize_label(label_raw, sanitized)
                    };
                    let flags = format_flags(part.flags);
                    let mut notes = Vec::new();
                    for b in &caps.blockers {
                        notes.push(format!("BLK:{}", b.code()));
                    }
                    for w in &caps.warnings {
                        notes.push(format!("WRN:{}", w.code()));
                    }
                    let notes_str = if notes.is_empty() {
                        "ok".to_owned()
                    } else {
                        notes.join(", ")
                    };
                    let _ = writeln!(
                        out,
                        "  {:<14} {:<10} {:<9} {:<7?} {:<10} {:<14} {:<18} {}",
                        format_bytes_binary(part.start_bytes),
                        format_bytes_binary(part.size_bytes),
                        scheme,
                        part.filesystem,
                        mount,
                        label,
                        flags,
                        notes_str,
                    );
                }
            }
        }
    }

    out
}

/// Renders structured JSON output, optionally scrubbing user paths and sensitive volume labels.
pub fn format_json(
    report: &EnumerationReport,
    sanitized: bool,
    sanitizer: &Sanitizer,
) -> anyhow::Result<String> {
    let (bitlocker_probe_available, bitlocker_probe_warning) = match &report.bitlocker_probe {
        BitLockerProbeState::Available(_) => (true, None),
        BitLockerProbeState::Unavailable { reason } => (false, Some(reason.clone())),
    };

    let disks = report
        .disks
        .iter()
        .map(|entry| {
            let partition_capabilities = entry
                .layout
                .partitions()
                .map(|part| {
                    evaluate_partition_capabilities(&entry.layout.disk, part, &entry.layout)
                })
                .collect();
            InspectDisk {
                layout: entry.layout.clone(),
                integrity_primary_ok: entry.integrity.as_ref().map(|i| i.primary_ok),
                integrity_backup_ok: entry.integrity.as_ref().and_then(|i| i.backup_ok),
                integrity_ebr_chain_ok: entry.integrity.as_ref().and_then(|i| i.ebr_chain_ok),
                integrity_issues: entry
                    .integrity
                    .as_ref()
                    .map(|i| i.issues.clone())
                    .unwrap_or_default(),
                partition_capabilities,
            }
        })
        .collect();

    let payload = InspectOutput {
        bitlocker_probe_available,
        bitlocker_probe_warning,
        disks,
    };
    let value = serde_json::to_value(&payload)?;
    let final_value = if sanitized {
        sanitizer.sanitize_json(&value, true)
    } else {
        value
    };
    Ok(serde_json::to_string_pretty(&final_value)?)
}

fn format_style(style: PartitionStyle) -> &'static str {
    match style {
        PartitionStyle::Gpt => "GPT",
        PartitionStyle::Mbr => "MBR",
        PartitionStyle::Raw => "RAW",
    }
}

fn format_disk_status(entry: &EnumeratedDisk) -> String {
    let s = &entry.layout.disk.status;
    let mut parts = Vec::new();
    parts.push(if s.online { "Online" } else { "Offline" });
    if s.read_only {
        parts.push("ReadOnly");
    }
    if s.dynamic {
        parts.push("Dynamic(LDM)");
    }
    if s.storage_spaces {
        parts.push("StorageSpaces");
    }
    if s.removable {
        parts.push("Removable");
    }
    parts.join(",")
}

fn format_flags(flags: PartitionFlags) -> String {
    let mut list = Vec::new();
    if flags.system {
        list.push("Sys");
    }
    if flags.boot {
        list.push("Boot");
    }
    if flags.active {
        list.push("Act");
    }
    if flags.esp {
        list.push("ESP");
    }
    if flags.msr {
        list.push("MSR");
    }
    if flags.recovery {
        list.push("Rec");
    }
    if flags.hidden {
        list.push("Hid");
    }
    if list.is_empty() {
        "-".to_owned()
    } else {
        list.join(",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_engine::REDACTED;
    use pm_model::{
        BusType, DiskId, DiskInfo, DiskStatus, FileSystemKind, PartitionInfo, PartitionSafety,
    };

    fn sample_report() -> EnumerationReport {
        let mib = 1024 * 1024u64;
        let disk = DiskInfo {
            number: 0,
            model: "NVMe SSD".to_owned(),
            bus: BusType::Nvme,
            capacity_bytes: 512 * 1024 * mib,
            logical_sector_size: 512,
            physical_sector_size: 4096,
            partition_style: PartitionStyle::Gpt,
            id: DiskId::None,
            status: DiskStatus {
                online: true,
                ..DiskStatus::default()
            },
        };
        let part = PartitionInfo {
            start_bytes: mib,
            size_bytes: 100 * 1024 * mib,
            gpt_type_guid: None,
            gpt_unique_guid: None,
            mbr_type_id: None,
            gpt_name: Some("Alice Private".to_owned()),
            mount_paths: vec![r"C:\Users\Alice\Mount".to_owned()],
            label: Some("Alice Secrets".to_owned()),
            filesystem: FileSystemKind::Ntfs,
            used_bytes: Some(40 * 1024 * mib),
            free_bytes: Some(60 * 1024 * mib),
            flags: PartitionFlags {
                boot: true,
                ..PartitionFlags::default()
            },
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety {
                bitlocker_encrypted: true,
                fast_startup_enabled: true,
                ..PartitionSafety::default()
            },
        };
        let items = vec![
            LayoutItem::Partition(part),
            LayoutItem::Unallocated {
                start: mib + 100 * 1024 * mib,
                length: 10 * 1024 * mib,
            },
        ];
        EnumerationReport {
            disks: vec![EnumeratedDisk {
                layout: DiskLayout::new(disk, items),
                integrity: None,
            }],
            volumes: Vec::new(),
            bitlocker_probe: BitLockerProbeState::Unavailable {
                reason: r"denied for C:\Users\Alice".to_owned(),
            },
        }
    }

    #[test]
    fn table_formatter_shows_blockers_warnings_and_sanitizes() {
        let sanitizer = Sanitizer::new(Some(r"C:\Users\Alice"));
        let report = sample_report();

        let table = format_table(&report, true, &sanitizer);
        assert!(table.contains("WARNING: BitLocker probe unavailable"));
        assert!(table.contains("BLK:blocker.bitlocker_encrypted"));
        assert!(table.contains("WRN:warning.fast_startup_enabled"));
        assert!(table.contains("Unalloc"));
        assert!(!table.contains("Alice"));
        assert!(table.contains(REDACTED));
    }

    #[test]
    fn json_formatter_sanitizes_user_paths_and_labels() {
        let sanitizer = Sanitizer::new(Some(r"C:\Users\Alice"));
        let report = sample_report();

        let json_raw = format_json(&report, true, &sanitizer).expect("format json");
        assert!(!json_raw.contains("Alice"));
        assert!(json_raw.contains(REDACTED));

        let parsed: serde_json::Value = serde_json::from_str(&json_raw).expect("parse json");
        assert_eq!(parsed["bitlocker_probe_available"], false);
        assert_eq!(parsed["disks"].as_array().expect("disks").len(), 1);
    }
}
