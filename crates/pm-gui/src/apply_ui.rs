//! Pure adapters connecting `CompiledPlan` and `LayoutFingerprint` to Apply & Mismatch dialogs.
// Wired into the live MainWindow execution flow after tasks 014 and 019.
#![allow(dead_code)]

use pm_engine::UnitMode;
use pm_model::{DiskId, DiskLayout, LayoutFingerprint, PartitionInfo};
use pm_planner::{CompiledPlan, ExecutionMode, FixupKind, Primitive, VerifyKind};

use crate::settings_ui::format_capacity;

/// One row displayed in `ApplyDialog`'s compiled primitive list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyPrimitiveItem {
    pub step: String,
    pub summary: String,
    pub tag: &'static str,
}

/// Complete view-model summary for `ApplyDialog` (`#585`, `#1435`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplySummary {
    pub operation_count: usize,
    pub is_preos: bool,
    pub primitives: Vec<ApplyPrimitiveItem>,
    pub bytes_moved: u64,
    pub bytes_copied: u64,
    pub estimated_duration_secs: u64,
    pub warning_codes: Vec<&'static str>,
    pub high_risk_codes: Vec<&'static str>,
    pub has_high_risk: bool,
}

/// One row in the side-by-side comparison table of `FingerprintMismatchDialog` (`#1278`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FingerprintDiffRow {
    pub parameter: String,
    pub planned: String,
    pub current: String,
    pub matches: bool,
}

/// Result of checking live `DiskLayout` against `PlanFile.base_fingerprint` (`FR-Q-4`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FingerprintCheckResult {
    Matched,
    Mismatched {
        planned_hex: String,
        current_hex: String,
        rows: Vec<FingerprintDiffRow>,
    },
}

/// Returns `true` only when the mandatory backup checkbox is checked and the plan is non-empty.
pub const fn can_run_plan(summary: &ApplySummary, backup_confirmed: bool) -> bool {
    backup_confirmed && !summary.primitives.is_empty()
}

/// Builds an `ApplySummary` from a compiled plan and display unit mode.
pub fn build_apply_summary(
    plan: &CompiledPlan,
    unit_mode: UnitMode,
    operation_count: usize,
) -> ApplySummary {
    let primitives = plan
        .primitives
        .iter()
        .enumerate()
        .map(|(i, prim)| format_primitive(i + 1, prim, unit_mode))
        .collect();

    let warning_codes = plan.warnings.iter().map(|w| w.code()).collect();
    let high_risk_codes: Vec<&'static str> =
        plan.high_risk_warnings.iter().map(|w| w.code()).collect();
    let has_high_risk = !high_risk_codes.is_empty();

    ApplySummary {
        operation_count,
        is_preos: plan.mode == ExecutionMode::PreOs,
        primitives,
        bytes_moved: plan.estimate.bytes_moved,
        bytes_copied: plan.estimate.bytes_copied,
        estimated_duration_secs: plan.estimate.estimated_duration_secs,
        warning_codes,
        high_risk_codes,
        has_high_risk,
    }
}

/// Formats a rough duration estimate in seconds as a concise display label.
pub fn format_duration_estimate(secs: u64) -> String {
    if secs < 60 {
        return "< 1 min".to_owned();
    }
    let mins = secs.div_ceil(60);
    if mins < 60 {
        return format!("~{mins} min");
    }
    let hours = mins / 60;
    let rem = mins % 60;
    if rem == 0 {
        format!("~{hours} h")
    } else {
        format!("~{hours} h {rem} min")
    }
}

/// Compares the live disk layout fingerprint against the planned base fingerprint (`FR-Q-4`).
///
/// Produces a detailed side-by-side diff table whenever they differ so execution stops
/// immediately before any write occurs.
pub fn check_layout_fingerprint(
    planned_layout: &DiskLayout,
    planned_fp: &LayoutFingerprint,
    current_layout: &DiskLayout,
    unit_mode: UnitMode,
) -> FingerprintCheckResult {
    let current_fp = LayoutFingerprint::from_layout(current_layout);
    if &current_fp == planned_fp {
        return FingerprintCheckResult::Matched;
    }

    let mut rows = Vec::new();
    let planned_id = format_disk_id(planned_layout.disk.id);
    let current_id = format_disk_id(current_layout.disk.id);
    rows.push(FingerprintDiffRow {
        parameter: "Disk ID".to_owned(),
        matches: planned_id == current_id,
        planned: planned_id,
        current: current_id,
    });

    let planned_style = format!("{:?}", planned_layout.disk.partition_style);
    let current_style = format!("{:?}", current_layout.disk.partition_style);
    rows.push(FingerprintDiffRow {
        parameter: "Table".to_owned(),
        matches: planned_style == current_style,
        planned: planned_style,
        current: current_style,
    });

    let planned_parts: Vec<&PartitionInfo> = planned_layout.partitions().collect();
    let current_parts: Vec<&PartitionInfo> = current_layout.partitions().collect();

    rows.push(FingerprintDiffRow {
        parameter: "Partitions".to_owned(),
        matches: planned_parts.len() == current_parts.len(),
        planned: planned_parts.len().to_string(),
        current: current_parts.len().to_string(),
    });

    let max_len = planned_parts.len().max(current_parts.len());
    for i in 0..max_len {
        let p = planned_parts.get(i).copied();
        let c = current_parts.get(i).copied();
        let planned_desc = p
            .map(|x| format_part_span(x, unit_mode))
            .unwrap_or_else(|| "—".to_owned());
        let current_desc = c
            .map(|x| format_part_span(x, unit_mode))
            .unwrap_or_else(|| "—".to_owned());
        let matches = matches!(
            (p, c),
            (Some(a), Some(b))
                if a.start_bytes == b.start_bytes
                    && a.size_bytes == b.size_bytes
                    && a.gpt_unique_guid == b.gpt_unique_guid
        );
        if !matches || i < 4 {
            let label = p
                .or(c)
                .and_then(|x| x.label.as_deref())
                .map(|l| format!("#{} {l}", i + 1))
                .unwrap_or_else(|| format!("Partition #{}", i + 1));
            rows.push(FingerprintDiffRow {
                parameter: label,
                planned: planned_desc,
                current: current_desc,
                matches,
            });
        }
    }

    FingerprintCheckResult::Mismatched {
        planned_hex: planned_fp.to_hex(),
        current_hex: current_fp.to_hex(),
        rows,
    }
}

fn format_disk_id(id: DiskId) -> String {
    match id {
        DiskId::None => "None".to_owned(),
        DiskId::MbrSignature(sig) => format!("MBR 0x{sig:08X}"),
        DiskId::GptGuid(g) => {
            let s = g.to_string();
            if s.len() > 14 {
                format!("{}…{}", &s[..8], &s[s.len() - 4..])
            } else {
                s
            }
        }
    }
}

fn format_part_span(part: &PartitionInfo, unit_mode: UnitMode) -> String {
    format!(
        "@{} ({})",
        format_capacity(part.start_bytes, unit_mode),
        format_capacity(part.size_bytes, unit_mode)
    )
}

fn format_primitive(index: usize, prim: &Primitive, unit_mode: UnitMode) -> ApplyPrimitiveItem {
    let (summary, tag) = match prim {
        Primitive::ShrinkNtfsEnd { target, new_size } => (
            format!(
                "ShrinkNtfsEnd — disk {} @{} → {}",
                target.disk_number,
                format_capacity(target.start_bytes, unit_mode),
                format_capacity(*new_size, unit_mode)
            ),
            "FSCTL",
        ),
        Primitive::GrowNtfsEnd { target, new_size } => (
            format!(
                "GrowNtfsEnd — disk {} @{} → {}",
                target.disk_number,
                format_capacity(target.start_bytes, unit_mode),
                format_capacity(*new_size, unit_mode)
            ),
            "FSCTL",
        ),
        Primitive::MoveRaw {
            target,
            old_start,
            new_start,
            length,
            is_non_ntfs,
        } => (
            format!(
                "MoveRaw — disk {} ({}) {} → {}{}",
                target.disk_number,
                format_capacity(*length, unit_mode),
                format_capacity(*old_start, unit_mode),
                format_capacity(*new_start, unit_mode),
                if *is_non_ntfs { " [raw]" } else { "" }
            ),
            "Journal",
        ),
        Primitive::DeletePartition { target } => (
            format!(
                "DeletePartition — disk {} @{}",
                target.disk_number,
                format_capacity(target.start_bytes, unit_mode)
            ),
            "Layout",
        ),
        Primitive::TransferFiles {
            source,
            target,
            dest_folder,
            hash_mode,
        } => (
            format!(
                "TransferFiles — disk {} @{} → {} ({dest_folder}, {hash_mode:?})",
                source.disk_number,
                format_capacity(source.start_bytes, unit_mode),
                format_capacity(target.start_bytes, unit_mode),
            ),
            "Backup",
        ),
        Primitive::Fixup { kind, target } => {
            let label = match kind {
                FixupKind::HiddenSectors => "HiddenSectors",
                FixupKind::MbrBcd => "MBR BCD",
                FixupKind::MbrMountedDevices => "MountedDevices",
                FixupKind::WinRe => "WinRE / ReAgent.xml",
                FixupKind::EspBcdboot => "ESP bcdboot",
                FixupKind::MbrActiveVbr => "MBR Active VBR",
                FixupKind::VerifyGptGuid => "Verify GPT GUID",
            };
            (
                format!("Fixup ({label}) — disk {}", target.disk_number),
                "Fixup",
            )
        }
        Primitive::Verify { target, kind } => {
            let label = match kind {
                VerifyKind::NtfsVolume => "NTFS chkdsk /scan",
                VerifyKind::MovedPartition => "Moved partition",
                VerifyKind::MergedData => "Merged file hashes",
            };
            (
                format!("Verify ({label}) — disk {}", target.disk_number),
                "Auto",
            )
        }
    };
    ApplyPrimitiveItem {
        step: format!("{index}."),
        summary,
        tag,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::{
        BusType, DiskInfo, DiskStatus, FileSystemKind, Guid, LayoutItem, PartitionFlags,
        PartitionSafety, PartitionScheme, PartitionStyle,
    };
    use pm_planner::{
        CompileOptions, Operation, OperationQueue, PartitionRef, PlannerConfig, compile_plan,
    };

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

    fn sample_system_extend_layout() -> (DiskLayout, PartitionInfo, PartitionInfo) {
        let disk = DiskInfo {
            number: 0,
            model: "NVMe".to_owned(),
            bus: BusType::Nvme,
            capacity_bytes: 300 * GIB,
            logical_sector_size: 512,
            physical_sector_size: 4096,
            partition_style: PartitionStyle::Gpt,
            id: DiskId::GptGuid(Guid::from_bytes([1; 16])),
            status: DiskStatus {
                online: true,
                ..DiskStatus::default()
            },
        };
        let c = PartitionInfo {
            start_bytes: GIB,
            size_bytes: 100 * GIB,
            gpt_type_guid: None,
            gpt_unique_guid: Some(Guid::from_bytes([10; 16])),
            mbr_type_id: None,
            gpt_name: Some("Windows".to_owned()),
            mount_paths: vec!["C:\\".to_owned()],
            label: Some("Windows".to_owned()),
            filesystem: FileSystemKind::Ntfs,
            used_bytes: Some(70 * GIB),
            free_bytes: Some(30 * GIB),
            flags: PartitionFlags {
                system: true,
                boot: true,
                ..PartitionFlags::default()
            },
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        };
        let rec = PartitionInfo {
            start_bytes: 101 * GIB,
            size_bytes: GIB,
            gpt_type_guid: None,
            gpt_unique_guid: Some(Guid::from_bytes([11; 16])),
            mbr_type_id: None,
            gpt_name: Some("Recovery".to_owned()),
            mount_paths: Vec::new(),
            label: Some("Recovery".to_owned()),
            filesystem: FileSystemKind::Ntfs,
            used_bytes: Some(500 * MIB),
            free_bytes: Some(524 * MIB),
            flags: PartitionFlags {
                recovery: true,
                ..PartitionFlags::default()
            },
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety {
                winre_registered: true,
                ..PartitionSafety::default()
            },
        };
        let layout = DiskLayout::new(
            disk,
            vec![
                LayoutItem::Partition(c.clone()),
                LayoutItem::Partition(rec.clone()),
                LayoutItem::Unallocated {
                    start: 102 * GIB,
                    length: 20 * GIB,
                },
            ],
        );
        (layout, c, rec)
    }

    #[test]
    fn apply_summary_maps_preos_high_risk_and_gates_backup_checkbox() {
        let (layout, c, _rec) = sample_system_extend_layout();
        let mut queue = OperationQueue::new(layout, PlannerConfig::default());
        queue
            .push(Operation::Extend {
                disk: 0,
                part: PartitionRef::from_partition(0, &c),
                new_size: 120 * GIB,
                unallocated_sources: vec![pm_planner::UnallocatedRange {
                    start: 102 * GIB,
                    length: 20 * GIB,
                }],
            })
            .expect("push extend");

        let plan = compile_plan(&queue, CompileOptions::default()).expect("compile plan");
        let summary = build_apply_summary(&plan, UnitMode::Binary, 1);

        assert!(summary.is_preos);
        assert!(summary.has_high_risk);
        assert!(!summary.primitives.is_empty());
        assert!(!can_run_plan(&summary, false));
        assert!(can_run_plan(&summary, true));
        assert_eq!(format_duration_estimate(30), "< 1 min");
        assert_eq!(format_duration_estimate(180), "~3 min");
        assert_eq!(format_duration_estimate(4320), "~1 h 12 min");
    }

    #[test]
    fn fingerprint_check_matches_identical_and_reports_diff_on_change() {
        let (planned, _c, _rec) = sample_system_extend_layout();
        let fp = LayoutFingerprint::from_layout(&planned);

        assert_eq!(
            check_layout_fingerprint(&planned, &fp, &planned, UnitMode::Binary),
            FingerprintCheckResult::Matched
        );

        let mut modified = planned.clone();
        if let LayoutItem::Partition(ref mut p) = modified.items[1] {
            p.start_bytes += 100 * MIB;
        }
        match check_layout_fingerprint(&planned, &fp, &modified, UnitMode::Binary) {
            FingerprintCheckResult::Matched => panic!("expected mismatch"),
            FingerprintCheckResult::Mismatched {
                planned_hex,
                current_hex,
                rows,
            } => {
                assert_ne!(planned_hex, current_hex);
                assert!(rows.iter().any(|r| !r.matches));
            }
        }
    }
}
