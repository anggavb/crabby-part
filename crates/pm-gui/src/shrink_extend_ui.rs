//! Pure planner adapters, validation, and slider/input math for Shrink and Extend dialogs.
// Wired into the live DiskMap/OperationQueue in tasks 014 and 019.
#![allow(dead_code)]

use pm_engine::UnitMode;
use pm_model::{
    DiskInfo, DiskLayout, LayoutItem, MBR_MAX_PARTITION_BYTES, PartitionInfo, PartitionStyle,
    align_down, align_up,
};
use pm_planner::{
    Operation, PartitionConstraints, PartitionRef, PlanError, ShrinkBounds, UnallocatedRange,
    compute_max_extend_size, compute_shrink_bounds,
};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
const DECIMAL_MB: f64 = 1_000_000.0;
const DECIMAL_GB: f64 = 1_000_000_000.0;

/// Placement of freed unallocated space produced by a Shrink operation (FR-SHR-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpacePlacement {
    Right,
    Left,
    Split,
}

impl SpacePlacement {
    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Left,
            2 => Self::Split,
            _ => Self::Right,
        }
    }
}

/// Optional platform shrink estimates from task `026`; falls back to `used_bytes + margin`.
#[derive(Debug, Clone, Default)]
pub struct ShrinkEstimateInput {
    pub constraints: PartitionConstraints,
    pub msft_supported_min_bytes: Option<u64>,
    pub blocker_files: Vec<String>,
}

/// Computed Shrink preview state ready to bind into `ShrinkDialog`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShrinkPreview {
    pub bounds: ShrinkBounds,
    pub is_fallback_estimate: bool,
    pub msft_supported_min_bytes: Option<u64>,
    pub current_bytes: u64,
    pub used_bytes: u64,
    pub new_size_bytes: u64,
    pub space_before_bytes: u64,
    pub space_after_bytes: u64,
    pub requires_preos: bool,
    pub validation_error: Option<&'static str>,
}

/// Describes one barrier partition that will be shifted automatically during Extend (FR-EXT-2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarrierPartition {
    pub start_bytes: u64,
    pub label: String,
    pub size_bytes: u64,
    pub fs_label: String,
    pub shift_bytes: u64,
    pub shift_right: bool,
    pub is_non_ntfs: bool,
    pub is_recovery_active: bool,
    pub is_esp: bool,
    pub is_system_or_boot: bool,
}

/// Computed Extend preview state ready to bind into `ExtendDialog`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtendPreview {
    pub current_bytes: u64,
    pub new_size_bytes: u64,
    pub max_reachable_bytes: u64,
    pub effective_alignment: u64,
    pub selected_sources: Vec<UnallocatedRange>,
    pub has_non_adjacent_source: bool,
    pub barriers: Vec<BarrierPartition>,
    pub warns_active_recovery: bool,
    pub warns_esp: bool,
    pub warns_system_or_boot: bool,
    pub is_mbr: bool,
    pub validation_error: Option<&'static str>,
}

/// Parses a user-entered capacity string (`.` or `,` decimal separator) into bytes.
pub fn parse_size_input(raw: &str, unit_mode: UnitMode) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    let (num_str, multiplier) = if let Some(v) = lower.strip_suffix("gib") {
        (v, GIB as f64)
    } else if let Some(v) = lower.strip_suffix("mib") {
        (v, MIB as f64)
    } else if let Some(v) = lower.strip_suffix("gb") {
        (v, DECIMAL_GB)
    } else if let Some(v) = lower.strip_suffix("mb") {
        (v, DECIMAL_MB)
    } else {
        let default_mult = match unit_mode {
            UnitMode::Binary => GIB as f64,
            UnitMode::Decimal => DECIMAL_GB,
        };
        (lower.as_str(), default_mult)
    };

    let normalized = num_str.trim().replace(',', ".");
    let value: f64 = normalized.parse().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let bytes = value * multiplier;
    if !bytes.is_finite() || bytes > u64::MAX as f64 {
        return None;
    }
    Some(bytes.round() as u64)
}

/// Converts a slider fraction (`0.0..=1.0`) to an aligned byte size within `[min, max]`.
pub fn slider_to_bytes(fraction: f32, min_bytes: u64, max_bytes: u64, alignment: u64) -> u64 {
    if max_bytes <= min_bytes || alignment == 0 {
        return min_bytes;
    }
    let f = f64::from(fraction.clamp(0.0, 1.0));
    let span = (max_bytes - min_bytes) as f64;
    let raw = min_bytes.saturating_add((span * f).round() as u64);
    align_down(raw, alignment)
        .unwrap_or(min_bytes)
        .clamp(min_bytes, max_bytes)
}

/// Converts an aligned byte size to a slider fraction (`0.0..=1.0`).
pub fn bytes_to_slider(bytes: u64, min_bytes: u64, max_bytes: u64) -> f32 {
    if max_bytes <= min_bytes {
        return 0.0;
    }
    let clamped = bytes.clamp(min_bytes, max_bytes);
    ((clamped - min_bytes) as f64 / (max_bytes - min_bytes) as f64) as f32
}

/// Computes Shrink preview bounds, space placement, mode indicator, and real-time validation.
///
/// Before cluster analysis (task `026`) is available, applies a conservative fallback margin
/// (`used_bytes + max(5% of used, 1 GiB)`) for `min_online_bytes` while flagging
/// `is_fallback_estimate = true`.
pub fn evaluate_shrink(
    part: &PartitionInfo,
    estimate: &ShrinkEstimateInput,
    base_alignment: u64,
    requested_new_size: u64,
    placement: SpacePlacement,
    split_before: Option<u64>,
) -> Result<ShrinkPreview, PlanError> {
    let is_fallback_estimate = estimate.constraints.min_online_size_bytes.is_none()
        && estimate.constraints.min_preos_size_bytes.is_none();

    let used = part.used_bytes.unwrap_or(0);
    let effective_constraints = if is_fallback_estimate {
        let online_margin = (used / 20).max(GIB);
        PartitionConstraints {
            cluster_size_bytes: estimate.constraints.cluster_size_bytes,
            min_online_size_bytes: Some(used.saturating_add(online_margin).min(part.size_bytes)),
            min_preos_size_bytes: Some(used.min(part.size_bytes)),
        }
    } else {
        estimate.constraints
    };

    let bounds = compute_shrink_bounds(part, effective_constraints, base_alignment)?;
    let align = bounds.effective_alignment;
    let aligned_size = align_up(requested_new_size, align)
        .unwrap_or(part.size_bytes)
        .min(part.size_bytes);

    let (space_before, space_after, split_err) = if aligned_size >= part.size_bytes {
        (0, 0, Some("shrink_must_be_smaller"))
    } else {
        let freed = part.size_bytes - aligned_size;
        match placement {
            SpacePlacement::Right => (0, freed, None),
            SpacePlacement::Left => (freed, 0, None),
            SpacePlacement::Split => {
                let raw_before = split_before.unwrap_or(freed / 2);
                let aligned_before = align_down(raw_before, align).unwrap_or(0);
                if aligned_before > freed {
                    (freed, 0, Some("shrink_split_invalid"))
                } else {
                    (aligned_before, freed - aligned_before, None)
                }
            }
        }
    };

    let validation_error = split_err.or(if aligned_size < bounds.min_preos_bytes {
        Some("shrink_below_minimum")
    } else {
        None
    });

    let requires_preos = space_before > 0 || aligned_size < bounds.min_online_bytes;

    Ok(ShrinkPreview {
        bounds,
        is_fallback_estimate,
        msft_supported_min_bytes: estimate.msft_supported_min_bytes,
        current_bytes: part.size_bytes,
        used_bytes: used,
        new_size_bytes: aligned_size,
        space_before_bytes: space_before,
        space_after_bytes: space_after,
        requires_preos,
        validation_error,
    })
}

/// Builds a validated `Operation::Shrink` from the current `ShrinkPreview`.
pub fn build_shrink_operation(
    disk_number: u32,
    part: &PartitionInfo,
    preview: &ShrinkPreview,
) -> Result<Operation, &'static str> {
    if let Some(err) = preview.validation_error {
        return Err(err);
    }
    Ok(Operation::Shrink {
        disk: disk_number,
        part: PartitionRef::from_partition(disk_number, part),
        new_size: preview.new_size_bytes,
        space_before: preview.space_before_bytes,
        space_after: preview.space_after_bytes,
    })
}

/// Computes Extend preview including selected unallocated sources, auto-shifted barriers,
/// safety warnings (active Recovery, ESP, System/Boot, MBR 2 TiB), and validation status.
pub fn evaluate_extend(
    disk: &DiskInfo,
    part: &PartitionInfo,
    layout: &DiskLayout,
    base_alignment: u64,
    cluster_size_bytes: Option<u64>,
    requested_new_size: u64,
) -> Result<ExtendPreview, PlanError> {
    let eff_align = match cluster_size_bytes {
        Some(cluster) => pm_model::effective_alignment(base_alignment, cluster),
        None => (base_alignment > 0).then_some(base_alignment),
    }
    .ok_or(PlanError::InvalidAlignment)?;

    let max_reachable =
        compute_max_extend_size(disk, part, layout, base_alignment, cluster_size_bytes)?;
    let is_mbr = disk.partition_style == PartitionStyle::Mbr;

    let part_end = part.end_bytes().ok_or(PlanError::ArithmeticOverflow)?;
    let mut validation_error = None;
    let new_size = requested_new_size;

    if new_size <= part.size_bytes {
        validation_error = Some("extend_must_be_larger");
    } else if is_mbr && new_size > MBR_MAX_PARTITION_BYTES {
        validation_error = Some("extend_exceeds_mbr_limit");
    } else if new_size > max_reachable {
        validation_error = Some("extend_exceeds_reachable");
    } else if !new_size.is_multiple_of(eff_align) {
        validation_error = Some("extend_unaligned");
    }

    let extra_needed = new_size.saturating_sub(part.size_bytes);
    let mut unalloc_candidates: Vec<(u64, UnallocatedRange)> = layout
        .items
        .iter()
        .filter_map(|item| match item {
            LayoutItem::Unallocated { start, length } if *length >= eff_align => {
                let end = start.checked_add(*length)?;
                let dist = if *start >= part_end {
                    start - part_end
                } else {
                    part.start_bytes.saturating_sub(end)
                };
                Some((
                    dist,
                    UnallocatedRange {
                        start: *start,
                        length: *length,
                    },
                ))
            }
            _ => None,
        })
        .collect();
    unalloc_candidates.sort_by_key(|(dist, range)| (*dist, range.start));

    let mut remaining = extra_needed;
    let mut selected_sources = Vec::new();
    let mut has_non_adjacent_source = false;
    for (dist, range) in unalloc_candidates {
        if remaining == 0 {
            break;
        }
        if dist > 0 {
            has_non_adjacent_source = true;
        }
        let take = align_down(range.length.min(remaining), eff_align).unwrap_or(0);
        if take > 0 {
            selected_sources.push(UnallocatedRange {
                start: range.start,
                length: take,
            });
            remaining = remaining.saturating_sub(take);
        }
    }

    if remaining > 0 && validation_error.is_none() {
        validation_error = Some("extend_exceeds_reachable");
    }

    let mut barriers = Vec::new();
    for src in &selected_sources {
        let Some(src_end) = src.end() else {
            continue;
        };
        if src.start >= part_end {
            for p in layout.partitions() {
                if p.start_bytes >= part_end && p.end_bytes().is_some_and(|pe| pe <= src.start) {
                    push_barrier(&mut barriers, p, src.length, true);
                }
            }
        } else if src_end <= part.start_bytes {
            for p in layout.partitions() {
                if p.start_bytes >= src_end
                    && p.end_bytes().is_some_and(|pe| pe <= part.start_bytes)
                {
                    push_barrier(&mut barriers, p, src.length, false);
                }
            }
        }
    }

    let warns_active_recovery = barriers.iter().any(|b| b.is_recovery_active);
    let warns_esp = barriers.iter().any(|b| b.is_esp);
    let warns_system_or_boot = barriers.iter().any(|b| b.is_system_or_boot);

    Ok(ExtendPreview {
        current_bytes: part.size_bytes,
        new_size_bytes: new_size,
        max_reachable_bytes: max_reachable,
        effective_alignment: eff_align,
        selected_sources,
        has_non_adjacent_source,
        barriers,
        warns_active_recovery,
        warns_esp,
        warns_system_or_boot,
        is_mbr,
        validation_error,
    })
}

fn push_barrier(barriers: &mut Vec<BarrierPartition>, p: &PartitionInfo, shift: u64, right: bool) {
    if let Some(existing) = barriers
        .iter_mut()
        .find(|b| b.start_bytes == p.start_bytes && b.size_bytes == p.size_bytes)
    {
        existing.shift_bytes = existing.shift_bytes.saturating_add(shift);
        return;
    }
    let label = p
        .drive_letter()
        .map(|ch| format!("{ch}: {}", p.label.as_deref().unwrap_or("Volume")))
        .or_else(|| p.label.clone())
        .or_else(|| p.gpt_name.clone())
        .unwrap_or_else(|| format!("@{}", p.start_bytes));
    let fs_label = format!("{:?}", p.filesystem);
    barriers.push(BarrierPartition {
        start_bytes: p.start_bytes,
        label,
        size_bytes: p.size_bytes,
        fs_label,
        shift_bytes: shift,
        shift_right: right,
        is_non_ntfs: !p.filesystem.is_ntfs(),
        is_recovery_active: p.flags.recovery && p.safety.winre_registered,
        is_esp: p.flags.esp,
        is_system_or_boot: p.flags.system || p.flags.boot,
    });
}

/// Builds a validated `Operation::Extend` from the current `ExtendPreview`.
pub fn build_extend_operation(
    disk_number: u32,
    part: &PartitionInfo,
    preview: &ExtendPreview,
) -> Result<Operation, &'static str> {
    if let Some(err) = preview.validation_error {
        return Err(err);
    }
    if preview.selected_sources.is_empty() {
        return Err("extend_no_source");
    }
    Ok(Operation::Extend {
        disk: disk_number,
        part: PartitionRef::from_partition(disk_number, part),
        new_size: preview.new_size_bytes,
        unallocated_sources: preview.selected_sources.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::{
        BusType, DiskId, DiskStatus, FileSystemKind, Guid, PartitionFlags, PartitionSafety,
        PartitionScheme,
    };
    use pm_planner::{OperationQueue, OperationStatus, PlannerConfig};

    fn make_disk(style: PartitionStyle, total_bytes: u64) -> DiskInfo {
        let id = match style {
            PartitionStyle::Gpt => DiskId::GptGuid(Guid::from_bytes([1; 16])),
            _ => DiskId::MbrSignature(0x1234_5678),
        };
        DiskInfo {
            number: 0,
            model: "Test NVMe".to_owned(),
            bus: BusType::Nvme,
            capacity_bytes: total_bytes,
            logical_sector_size: 512,
            physical_sector_size: 4096,
            partition_style: style,
            id,
            status: DiskStatus {
                online: true,
                ..DiskStatus::default()
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_part(
        guid_seed: u8,
        start: u64,
        size: u64,
        used: u64,
        fs: FileSystemKind,
        mount_paths: Vec<String>,
        label: &str,
        flags: PartitionFlags,
        winre_registered: bool,
    ) -> PartitionInfo {
        PartitionInfo {
            start_bytes: start,
            size_bytes: size,
            gpt_type_guid: None,
            gpt_unique_guid: Some(Guid::from_bytes([guid_seed; 16])),
            mbr_type_id: None,
            gpt_name: Some(label.to_owned()),
            mount_paths,
            label: Some(label.to_owned()),
            filesystem: fs,
            used_bytes: Some(used),
            free_bytes: Some(size.saturating_sub(used)),
            flags,
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety {
                winre_registered,
                ..PartitionSafety::default()
            },
        }
    }

    #[test]
    fn parse_size_input_handles_decimal_commas_and_units() {
        assert_eq!(parse_size_input("175", UnitMode::Binary), Some(175 * GIB));
        assert_eq!(
            parse_size_input("175,5 GiB", UnitMode::Decimal),
            Some((175.5 * GIB as f64).round() as u64)
        );
        assert_eq!(
            parse_size_input("200 GB", UnitMode::Binary),
            Some(200_000_000_000)
        );
        assert_eq!(parse_size_input("-10", UnitMode::Binary), None);
        assert_eq!(parse_size_input("", UnitMode::Binary), None);
    }

    #[test]
    fn slider_and_bytes_round_trip_aligned() {
        let min = 100 * GIB;
        let max = 200 * GIB;
        let mid = slider_to_bytes(0.5, min, max, MIB);
        assert_eq!(mid, 150 * GIB);
        assert!((bytes_to_slider(mid, min, max) - 0.5).abs() < 0.001);
    }

    #[test]
    fn shrink_us1_produces_valid_queued_operation_and_fallback_bounds() {
        let disk = make_disk(PartitionStyle::Gpt, 300 * GIB);
        let d_part = make_part(
            11,
            GIB,
            255 * GIB,
            92 * GIB,
            FileSystemKind::Ntfs,
            vec!["D:\\".to_owned()],
            "Data",
            PartitionFlags::default(),
            false,
        );
        let layout = DiskLayout::new(disk, vec![LayoutItem::Partition(d_part.clone())]);

        let preview = evaluate_shrink(
            &d_part,
            &ShrinkEstimateInput::default(),
            MIB,
            175 * GIB,
            SpacePlacement::Right,
            None,
        )
        .expect("shrink preview");
        assert!(preview.is_fallback_estimate);
        assert!(!preview.requires_preos);
        assert_eq!(preview.validation_error, None);
        assert_eq!(preview.space_before_bytes, 0);
        assert_eq!(preview.space_after_bytes, 80 * GIB);
        assert!(preview.bounds.min_online_bytes > preview.bounds.min_preos_bytes);

        let op = build_shrink_operation(0, &d_part, &preview).expect("shrink op");
        let mut queue = OperationQueue::new(layout, PlannerConfig::default());
        queue.push(op).expect("push shrink");
        assert_eq!(queue.entries()[0].status, OperationStatus::Valid);

        // Below minimum pre-OS disables submit
        let too_small = evaluate_shrink(
            &d_part,
            &ShrinkEstimateInput::default(),
            MIB,
            50 * GIB,
            SpacePlacement::Right,
            None,
        )
        .expect("preview");
        assert_eq!(too_small.validation_error, Some("shrink_below_minimum"));
        assert!(build_shrink_operation(0, &d_part, &too_small).is_err());

        // Split mode requires Pre-OS and splits freed space
        let split = evaluate_shrink(
            &d_part,
            &ShrinkEstimateInput::default(),
            MIB,
            175 * GIB,
            SpacePlacement::Split,
            Some(20 * GIB),
        )
        .expect("split preview");
        assert!(split.requires_preos);
        assert_eq!(split.space_before_bytes, 20 * GIB);
        assert_eq!(split.space_after_bytes, 60 * GIB);

        // Left mode requires Pre-OS and places all freed space before the partition
        let left = evaluate_shrink(
            &d_part,
            &ShrinkEstimateInput {
                blocker_files: vec!["$MFT".to_owned()],
                ..ShrinkEstimateInput::default()
            },
            MIB,
            175 * GIB,
            SpacePlacement::from_index(1),
            None,
        )
        .expect("left preview");
        assert!(left.requires_preos);
        assert_eq!(left.space_before_bytes, 80 * GIB);
        assert_eq!(left.space_after_bytes, 0);
    }

    #[test]
    fn extend_us2_detects_non_adjacent_source_and_recovery_esp_barriers() {
        let disk = make_disk(PartitionStyle::Gpt, 300 * GIB);
        let c_part = make_part(
            12,
            GIB,
            100 * GIB,
            80 * GIB,
            FileSystemKind::Ntfs,
            vec!["C:\\".to_owned()],
            "Windows",
            PartitionFlags {
                system: true,
                boot: true,
                ..PartitionFlags::default()
            },
            false,
        );
        let rec_part = make_part(
            13,
            101 * GIB,
            GIB,
            500 * MIB,
            FileSystemKind::Ntfs,
            Vec::new(),
            "Recovery",
            PartitionFlags {
                recovery: true,
                ..PartitionFlags::default()
            },
            true,
        );
        let fat_barrier = make_part(
            14,
            102 * GIB,
            512 * MIB,
            100 * MIB,
            FileSystemKind::Fat32,
            Vec::new(),
            "ESP",
            PartitionFlags {
                esp: true,
                ..PartitionFlags::default()
            },
            false,
        );
        let layout = DiskLayout::new(
            disk.clone(),
            vec![
                LayoutItem::Partition(c_part.clone()),
                LayoutItem::Partition(rec_part),
                LayoutItem::Partition(fat_barrier),
                LayoutItem::Unallocated {
                    start: 102 * GIB + 512 * MIB,
                    length: 40 * GIB,
                },
            ],
        );

        let preview =
            evaluate_extend(&disk, &c_part, &layout, MIB, None, 130 * GIB).expect("extend preview");
        assert_eq!(preview.validation_error, None);
        assert!(preview.has_non_adjacent_source);
        assert!(preview.warns_active_recovery);
        assert!(preview.warns_esp);
        assert_eq!(preview.barriers.len(), 2);
        assert!(preview.barriers.iter().any(|b| b.is_non_ntfs));

        let op = build_extend_operation(0, &c_part, &preview).expect("extend op");
        let mut queue = OperationQueue::new(layout, PlannerConfig::default());
        queue.push(op).expect("push extend");
        assert_eq!(queue.entries()[0].status, OperationStatus::Valid);
    }

    #[test]
    fn extend_flags_mbr_2tib_note_and_limit() {
        let disk = make_disk(PartitionStyle::Mbr, 3 * 1024 * GIB);
        let part = make_part(
            15,
            GIB,
            2000 * GIB,
            100 * GIB,
            FileSystemKind::Ntfs,
            vec!["D:\\".to_owned()],
            "BigData",
            PartitionFlags::default(),
            false,
        );
        let layout = DiskLayout::new(
            disk.clone(),
            vec![
                LayoutItem::Partition(part.clone()),
                LayoutItem::Unallocated {
                    start: 2001 * GIB,
                    length: 200 * GIB,
                },
            ],
        );
        let preview = evaluate_extend(&disk, &part, &layout, MIB, None, 2100 * GIB)
            .expect("mbr extend preview");
        assert!(preview.is_mbr);
        assert_eq!(preview.validation_error, Some("extend_exceeds_mbr_limit"));
        assert!(build_extend_operation(0, &part, &preview).is_err());
    }
}
