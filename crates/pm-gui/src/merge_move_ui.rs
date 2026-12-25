//! Pure planner adapters, drag/snap math, and validation for Merge and Move/Resize dialogs.
// Wired into the live DiskMap/OperationQueue in tasks 014 and 019.
#![allow(dead_code)]

use pm_model::{
    DiskInfo, DiskLayout, MBR_MAX_PARTITION_BYTES, PartitionInfo, PartitionStyle, align_down,
    evaluate_partition_capabilities,
};
use pm_planner::{Operation, PartitionRef, PlannerConfig, UnallocatedRange, merge_required_space};

const MIB: u64 = 1024 * 1024;

/// Computed Merge preview state matching FigCraft `#484` and `#1132`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePreview {
    pub can_submit: bool,
    pub validation_error: Option<&'static str>,
    pub folder_name: String,
    pub target_free_bytes: u64,
    pub required_space_bytes: Option<u64>,
    pub shortfall_bytes: u64,
    pub can_auto_extend_target: bool,
    pub auto_extend_bytes: u64,
    pub estimated_copy_bytes: u64,
    pub estimated_move_bytes: u64,
    pub final_target_size_bytes: u64,
    pub shifted_barriers: Vec<String>,
    pub removes_source_drive_letter: Option<char>,
    pub source_protected: bool,
}

/// Generates a unique `Merged_<Label>` default folder name avoiding collisions.
pub fn suggest_merge_folder_name(source: &PartitionInfo, existing: &[&str]) -> String {
    let raw = source
        .label
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| source.gpt_name.as_deref().filter(|s| !s.trim().is_empty()))
        .unwrap_or("Partition");

    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let base = format!("Merged_{}", cleaned.trim_matches('_'));
    let base = if base == "Merged_" {
        "Merged_Partition".to_owned()
    } else {
        base
    };

    if !existing.iter().any(|e| e.eq_ignore_ascii_case(&base)) {
        return base;
    }
    for idx in 2..1000 {
        let candidate = format!("{base}_{idx}");
        if !existing.iter().any(|e| e.eq_ignore_ascii_case(&candidate)) {
            return candidate;
        }
    }
    base
}

/// Validates and computes a Merge preview (`FR-MRG-1..7`).
#[allow(clippy::too_many_arguments)]
pub fn evaluate_merge(
    disk: &DiskInfo,
    layout: &DiskLayout,
    target: &PartitionInfo,
    unallocated_sources: &[UnallocatedRange],
    source_part: Option<&PartitionInfo>,
    folder_override: Option<&str>,
    config: &PlannerConfig,
    auto_extend_target: bool,
) -> MergePreview {
    let target_caps = evaluate_partition_capabilities(disk, target, layout);
    let target_free = target.free_bytes.unwrap_or(0);
    let target_end = target.end_bytes().unwrap_or(target.start_bytes);

    let mut total_unalloc: u64 = 0;
    for u in unallocated_sources {
        total_unalloc = total_unalloc.saturating_add(u.length);
    }

    let (
        source_protected,
        source_used,
        source_size,
        removes_letter,
        folder_name,
        required_space,
        shortfall,
        can_auto_extend,
    ) = if let Some(src) = source_part {
        let src_caps = evaluate_partition_capabilities(disk, src, layout);
        let protected = !src_caps.can_merge_as_source;
        let used = src.used_bytes.unwrap_or(0);
        let req = merge_required_space(used, config);
        let short = req.map_or(0, |r| r.saturating_sub(target_free));
        let can_ext = short > 0 && total_unalloc >= short;
        let default_folder = suggest_merge_folder_name(src, &[]);
        let folder = folder_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or(default_folder, str::to_owned);
        (
            protected,
            used,
            src.size_bytes,
            src.drive_letter(),
            folder,
            req,
            short,
            can_ext,
        )
    } else {
        (false, 0, 0, None, String::new(), None, 0, false)
    };

    // Estimate partitions sitting between target and any selected item.
    let mut shifted_barriers = Vec::new();
    let mut estimated_move_bytes: u64 = 0;
    let mut spans: Vec<(u64, u64)> = unallocated_sources
        .iter()
        .filter_map(|u| u.end().map(|e| (u.start, e)))
        .collect();
    if let Some(src) = source_part
        && let Some(se) = src.end_bytes()
    {
        spans.push((src.start_bytes, se));
    }
    for (item_start, item_end) in spans {
        for p in layout.partitions() {
            if p.start_bytes == target.start_bytes
                || source_part.is_some_and(|s| s.start_bytes == p.start_bytes)
            {
                continue;
            }
            let Some(pe) = p.end_bytes() else {
                continue;
            };
            let between_right =
                item_start >= target_end && p.start_bytes >= target_end && pe <= item_start;
            let between_left = item_end <= target.start_bytes
                && p.start_bytes >= item_end
                && pe <= target.start_bytes;
            if between_right || between_left {
                let label = p
                    .drive_letter()
                    .map(|c| format!("{c}: {}", p.label.as_deref().unwrap_or("Volume")))
                    .or_else(|| p.label.clone())
                    .unwrap_or_else(|| format!("@{}", p.start_bytes));
                if !shifted_barriers.contains(&label) {
                    shifted_barriers.push(label);
                    estimated_move_bytes = estimated_move_bytes.saturating_add(p.size_bytes);
                }
            }
        }
    }

    let final_size = target
        .size_bytes
        .saturating_add(total_unalloc)
        .saturating_add(source_size);

    let validation_error = if !target_caps.can_merge_as_target {
        Some("merge_target_blocked")
    } else if unallocated_sources.is_empty() && source_part.is_none() {
        Some("merge_empty")
    } else if source_part.is_some_and(|s| s.start_bytes == target.start_bytes) {
        Some("merge_same_partition")
    } else if source_protected {
        Some("merge_source_protected")
    } else if source_part.is_some()
        && (target.free_bytes.is_none() || source_part.and_then(|s| s.used_bytes).is_none())
    {
        Some("merge_missing_space_info")
    } else if shortfall > 0 && !(auto_extend_target && can_auto_extend) {
        Some("merge_insufficient_target_space")
    } else if disk.partition_style == PartitionStyle::Mbr && final_size > MBR_MAX_PARTITION_BYTES {
        Some("merge_exceeds_mbr_limit")
    } else {
        None
    };

    let auto_extend_bytes = if auto_extend_target && can_auto_extend {
        shortfall
    } else {
        0
    };

    MergePreview {
        can_submit: validation_error.is_none(),
        validation_error,
        folder_name,
        target_free_bytes: target_free,
        required_space_bytes: required_space,
        shortfall_bytes: shortfall,
        can_auto_extend_target: can_auto_extend,
        auto_extend_bytes,
        estimated_copy_bytes: source_used,
        estimated_move_bytes,
        final_target_size_bytes: final_size,
        shifted_barriers,
        removes_source_drive_letter: removes_letter,
        source_protected,
    }
}

/// Builds a validated `Operation::Merge` from `MergePreview`.
pub fn build_merge_operation(
    disk_number: u32,
    target: &PartitionInfo,
    unallocated_sources: Vec<UnallocatedRange>,
    source_part: Option<&PartitionInfo>,
    preview: &MergePreview,
) -> Result<Operation, &'static str> {
    if let Some(err) = preview.validation_error {
        return Err(err);
    }
    Ok(Operation::Merge {
        disk: disk_number,
        target: PartitionRef::from_partition(disk_number, target),
        unallocated_sources,
        source_part: source_part.map(|s| PartitionRef::from_partition(disk_number, s)),
        folder_name: source_part.map(|_| preview.folder_name.clone()),
    })
}

/// Interactive drag handle for `MoveResizeDialog`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveResizeDragHandle {
    MoveWhole,
    ResizeLeft,
    ResizeRight,
}

/// State of the interactive Move/Resize bar enforcing `sum == total_window_bytes` and alignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveResizeState {
    pub total_window_bytes: u64,
    pub orig_start_bytes: u64,
    pub orig_before_bytes: u64,
    pub orig_size_bytes: u64,
    pub space_before_bytes: u64,
    pub size_bytes: u64,
    pub space_after_bytes: u64,
    pub alignment_bytes: u64,
    pub min_size_bytes: u64,
    pub is_non_ntfs: bool,
    pub is_winre_recovery: bool,
    pub is_mbr: bool,
    pub adj_left_range: Option<UnallocatedRange>,
    pub adj_right_range: Option<UnallocatedRange>,
}

impl MoveResizeState {
    pub fn new(
        disk: &DiskInfo,
        part: &PartitionInfo,
        adj_left: Option<UnallocatedRange>,
        adj_right: Option<UnallocatedRange>,
        alignment_bytes: u64,
        min_size_bytes: u64,
    ) -> Self {
        let align = alignment_bytes.max(MIB);
        let before = adj_left.map_or(0, |r| r.length);
        let after = adj_right.map_or(0, |r| r.length);
        let total = before.saturating_add(part.size_bytes).saturating_add(after);
        let is_non_ntfs = !part.filesystem.is_ntfs();
        let effective_min = if is_non_ntfs {
            part.size_bytes
        } else {
            min_size_bytes.min(part.size_bytes)
        };
        Self {
            total_window_bytes: total,
            orig_start_bytes: part.start_bytes,
            orig_before_bytes: before,
            orig_size_bytes: part.size_bytes,
            space_before_bytes: before,
            size_bytes: part.size_bytes,
            space_after_bytes: after,
            alignment_bytes: align,
            min_size_bytes: effective_min,
            is_non_ntfs,
            is_winre_recovery: part.flags.recovery && part.safety.winre_registered,
            is_mbr: disk.partition_style == PartitionStyle::Mbr,
            adj_left_range: adj_left,
            adj_right_range: adj_right,
        }
    }

    /// Applies a normalized drag delta (`-1.0..=1.0` of total bar width) with snap-to-alignment.
    pub fn apply_drag_delta(&mut self, handle: MoveResizeDragHandle, delta_fraction: f32) {
        let delta_f64 = (self.total_window_bytes as f64) * f64::from(delta_fraction);
        let delta_bytes = delta_f64.round() as i128;

        match handle {
            MoveResizeDragHandle::MoveWhole => {
                let max_before = self.total_window_bytes.saturating_sub(self.size_bytes);
                let target = (self.space_before_bytes as i128 + delta_bytes)
                    .clamp(0, max_before as i128) as u64;
                let snapped = align_down(target, self.alignment_bytes)
                    .unwrap_or(0)
                    .min(max_before);
                self.space_before_bytes = snapped;
                self.space_after_bytes = max_before - snapped;
            }
            MoveResizeDragHandle::ResizeLeft => {
                if self.is_non_ntfs {
                    return;
                }
                let max_size = self
                    .total_window_bytes
                    .saturating_sub(self.space_after_bytes);
                let max_size = self.cap_mbr(max_size);
                let min_before = max_size.saturating_sub(max_size); // 0 unless MBR caps
                let max_before = self
                    .total_window_bytes
                    .saturating_sub(self.space_after_bytes)
                    .saturating_sub(self.min_size_bytes);
                let raw_before = (self.space_before_bytes as i128 + delta_bytes)
                    .clamp(min_before as i128, max_before as i128)
                    as u64;
                let snapped_before = align_down(raw_before, self.alignment_bytes)
                    .unwrap_or(0)
                    .min(max_before);
                let new_size = self
                    .total_window_bytes
                    .saturating_sub(self.space_after_bytes)
                    .saturating_sub(snapped_before);
                if new_size <= max_size {
                    self.space_before_bytes = snapped_before;
                    self.size_bytes = new_size;
                }
            }
            MoveResizeDragHandle::ResizeRight => {
                if self.is_non_ntfs {
                    return;
                }
                let max_size = self.cap_mbr(
                    self.total_window_bytes
                        .saturating_sub(self.space_before_bytes),
                );
                let raw_size = (self.size_bytes as i128 + delta_bytes)
                    .clamp(self.min_size_bytes as i128, max_size as i128)
                    as u64;
                let snapped_size = align_down(raw_size, self.alignment_bytes)
                    .unwrap_or(self.min_size_bytes)
                    .clamp(self.min_size_bytes, max_size);
                self.size_bytes = snapped_size;
                self.space_after_bytes = self
                    .total_window_bytes
                    .saturating_sub(self.space_before_bytes)
                    .saturating_sub(snapped_size);
            }
        }
    }

    /// Applies 3 synchronized numeric inputs; locks size unchanged when `is_non_ntfs`.
    pub fn apply_three_inputs(
        &mut self,
        before: u64,
        size: u64,
        after: u64,
    ) -> Result<(), &'static str> {
        let effective_size = if self.is_non_ntfs {
            self.orig_size_bytes
        } else {
            size
        };
        if !self.is_non_ntfs && effective_size < self.min_size_bytes {
            return Err("move_resize_below_minimum");
        }
        if self.is_mbr && effective_size > MBR_MAX_PARTITION_BYTES {
            return Err("move_resize_exceeds_mbr_limit");
        }
        let sum = before
            .checked_add(effective_size)
            .and_then(|v| v.checked_add(after))
            .ok_or("move_resize_overflow")?;
        if sum != self.total_window_bytes {
            return Err("move_resize_sum_mismatch");
        }
        self.space_before_bytes = before;
        self.size_bytes = effective_size;
        self.space_after_bytes = after;
        Ok(())
    }

    pub fn has_change(&self) -> bool {
        self.space_before_bytes != self.orig_before_bytes || self.size_bytes != self.orig_size_bytes
    }

    fn cap_mbr(&self, size: u64) -> u64 {
        if self.is_mbr {
            size.min(MBR_MAX_PARTITION_BYTES)
        } else {
            size
        }
    }
}

/// Converts a modified `MoveResizeState` into a `pm_planner::Operation`.
pub fn build_move_resize_operation(
    disk_number: u32,
    part: &PartitionInfo,
    state: &MoveResizeState,
) -> Result<Operation, &'static str> {
    if !state.has_change() {
        return Err("move_resize_noop");
    }
    let part_ref = PartitionRef::from_partition(disk_number, part);

    if state.size_bytes == state.orig_size_bytes {
        let new_start = state
            .orig_start_bytes
            .saturating_sub(state.orig_before_bytes)
            .saturating_add(state.space_before_bytes);
        return Ok(Operation::Move {
            disk: disk_number,
            part: part_ref,
            new_start,
        });
    }

    if state.size_bytes < state.orig_size_bytes {
        let before_delta = state
            .space_before_bytes
            .saturating_sub(state.orig_before_bytes);
        let after_delta = (state.orig_size_bytes - state.size_bytes).saturating_sub(before_delta);
        return Ok(Operation::Shrink {
            disk: disk_number,
            part: part_ref,
            new_size: state.size_bytes,
            space_before: before_delta,
            space_after: after_delta,
        });
    }

    let mut sources = Vec::new();
    let left_used = state
        .orig_before_bytes
        .saturating_sub(state.space_before_bytes);
    if left_used > 0
        && let Some(left) = state.adj_left_range
        && let Some(left_end) = left.end()
    {
        sources.push(UnallocatedRange {
            start: left_end - left_used,
            length: left_used,
        });
    }
    let total_grow = state.size_bytes - state.orig_size_bytes;
    let right_used = total_grow.saturating_sub(left_used);
    if right_used > 0
        && let Some(right) = state.adj_right_range
    {
        sources.push(UnallocatedRange {
            start: right.start,
            length: right_used,
        });
    }
    Ok(Operation::Extend {
        disk: disk_number,
        part: part_ref,
        new_size: state.size_bytes,
        unallocated_sources: sources,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::{
        BusType, DiskId, DiskStatus, FileSystemKind, Guid, LayoutItem, PartitionFlags,
        PartitionSafety, PartitionScheme,
    };
    use pm_planner::{OperationQueue, OperationStatus};

    const GIB: u64 = 1024 * MIB;

    fn make_disk(style: PartitionStyle, cap: u64) -> DiskInfo {
        DiskInfo {
            number: 0,
            model: "Test Disk".to_owned(),
            bus: BusType::Nvme,
            capacity_bytes: cap,
            logical_sector_size: 512,
            physical_sector_size: 4096,
            partition_style: style,
            id: DiskId::GptGuid(Guid::from_bytes([2; 16])),
            status: DiskStatus {
                online: true,
                ..DiskStatus::default()
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_part(
        seed: u8,
        start: u64,
        size: u64,
        used: u64,
        fs: FileSystemKind,
        mount_paths: Vec<String>,
        label: &str,
        flags: PartitionFlags,
        winre: bool,
    ) -> PartitionInfo {
        PartitionInfo {
            start_bytes: start,
            size_bytes: size,
            gpt_type_guid: None,
            gpt_unique_guid: Some(Guid::from_bytes([seed; 16])),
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
                winre_registered: winre,
                ..PartitionSafety::default()
            },
        }
    }

    #[test]
    fn merge_us3_enough_space_and_short_with_auto_extend() {
        let disk = make_disk(PartitionStyle::Gpt, 500 * GIB);
        let c_enough = make_part(
            1,
            GIB,
            260 * GIB,
            162 * GIB, // free 98 GiB >= 92 + 4.6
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
        let d_src = make_part(
            2,
            261 * GIB,
            175 * GIB,
            92 * GIB,
            FileSystemKind::Ntfs,
            vec!["D:\\".to_owned()],
            "Data",
            PartitionFlags::default(),
            false,
        );
        let unalloc = UnallocatedRange {
            start: 436 * GIB,
            length: 40 * GIB,
        };
        let layout = DiskLayout::new(
            disk.clone(),
            vec![
                LayoutItem::Partition(c_enough.clone()),
                LayoutItem::Partition(d_src.clone()),
                LayoutItem::Unallocated {
                    start: unalloc.start,
                    length: unalloc.length,
                },
            ],
        );
        let cfg = PlannerConfig::default();

        let ok_preview = evaluate_merge(
            &disk,
            &layout,
            &c_enough,
            &[unalloc],
            Some(&d_src),
            None,
            &cfg,
            false,
        );
        assert!(ok_preview.can_submit);
        assert_eq!(ok_preview.folder_name, "Merged_Data");
        assert_eq!(ok_preview.removes_source_drive_letter, Some('D'));
        let op = build_merge_operation(0, &c_enough, vec![unalloc], Some(&d_src), &ok_preview)
            .expect("merge op");
        let mut queue = OperationQueue::new(layout, cfg.clone());
        queue.push(op).expect("push merge");
        assert_eq!(queue.entries()[0].status, OperationStatus::Valid);

        // Short target free space (64 GiB < 96.6 GiB) offers auto-extend via unallocated
        let mut c_short = c_enough.clone();
        c_short.used_bytes = Some(196 * GIB);
        c_short.free_bytes = Some(64 * GIB);
        let short_layout = DiskLayout::new(
            disk.clone(),
            vec![
                LayoutItem::Partition(c_short.clone()),
                LayoutItem::Partition(d_src.clone()),
                LayoutItem::Unallocated {
                    start: unalloc.start,
                    length: unalloc.length,
                },
            ],
        );
        let blocked = evaluate_merge(
            &disk,
            &short_layout,
            &c_short,
            &[unalloc],
            Some(&d_src),
            None,
            &cfg,
            false,
        );
        assert!(!blocked.can_submit);
        assert_eq!(
            blocked.validation_error,
            Some("merge_insufficient_target_space")
        );
        assert!(blocked.can_auto_extend_target);

        let auto_ok = evaluate_merge(
            &disk,
            &short_layout,
            &c_short,
            &[unalloc],
            Some(&d_src),
            None,
            &cfg,
            true,
        );
        assert!(auto_ok.can_submit);
        assert!(auto_ok.auto_extend_bytes > 0);
    }

    #[test]
    fn merge_us4_multi_unallocated_and_protected_source_rejection() {
        let disk = make_disk(PartitionStyle::Gpt, 300 * GIB);
        let c = make_part(
            1,
            GIB,
            100 * GIB,
            50 * GIB,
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
        let rec = make_part(
            2,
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
        let g1 = UnallocatedRange {
            start: 102 * GIB,
            length: 10 * GIB,
        };
        let g2 = UnallocatedRange {
            start: 122 * GIB,
            length: 20 * GIB,
        };
        let layout = DiskLayout::new(
            disk.clone(),
            vec![
                LayoutItem::Partition(c.clone()),
                LayoutItem::Partition(rec.clone()),
                LayoutItem::Unallocated {
                    start: g1.start,
                    length: g1.length,
                },
                LayoutItem::Unallocated {
                    start: g2.start,
                    length: g2.length,
                },
            ],
        );

        let multi = evaluate_merge(
            &disk,
            &layout,
            &c,
            &[g1, g2],
            None,
            None,
            &PlannerConfig::default(),
            false,
        );
        assert!(multi.can_submit);
        assert_eq!(multi.final_target_size_bytes, 130 * GIB);
        assert_eq!(multi.shifted_barriers, vec!["Recovery"]);

        let protected = evaluate_merge(
            &disk,
            &layout,
            &c,
            &[],
            Some(&rec),
            None,
            &PlannerConfig::default(),
            false,
        );
        assert!(!protected.can_submit);
        assert!(protected.source_protected);
        assert_eq!(protected.validation_error, Some("merge_source_protected"));
    }

    #[test]
    fn move_resize_non_ntfs_locks_resize_and_snaps_to_alignment() {
        let disk = make_disk(PartitionStyle::Gpt, 200 * GIB);
        let rec = make_part(
            5,
            21 * GIB,
            GIB,
            500 * MIB,
            FileSystemKind::Fat32,
            Vec::new(),
            "Recovery",
            PartitionFlags {
                recovery: true,
                ..PartitionFlags::default()
            },
            true,
        );
        let left = UnallocatedRange {
            start: GIB,
            length: 20 * GIB,
        };
        let right = UnallocatedRange {
            start: 22 * GIB,
            length: 20 * GIB,
        };
        let mut state = MoveResizeState::new(&disk, &rec, Some(left), Some(right), MIB, 0);
        assert!(state.is_non_ntfs);
        assert!(state.is_winre_recovery);

        // Resize handles are locked on non-NTFS
        state.apply_drag_delta(MoveResizeDragHandle::ResizeRight, 0.2);
        state.apply_drag_delta(MoveResizeDragHandle::ResizeLeft, -0.2);
        assert_eq!(state.size_bytes, GIB);

        // Move whole block snaps cleanly to 1 MiB alignment
        state.apply_drag_delta(MoveResizeDragHandle::MoveWhole, 0.25);
        assert_eq!(state.size_bytes, GIB);
        assert_eq!(state.space_before_bytes % MIB, 0);
        assert_eq!(
            state.space_before_bytes + state.size_bytes + state.space_after_bytes,
            state.total_window_bytes
        );

        let op = build_move_resize_operation(0, &rec, &state).expect("move op");
        assert!(matches!(op, Operation::Move { .. }));
    }

    #[test]
    fn move_resize_ntfs_resizes_and_validates_three_inputs() {
        let disk = make_disk(PartitionStyle::Gpt, 300 * GIB);
        let data = make_part(
            6,
            21 * GIB,
            100 * GIB,
            40 * GIB,
            FileSystemKind::Ntfs,
            vec!["D:\\".to_owned()],
            "Data",
            PartitionFlags::default(),
            false,
        );
        let left = UnallocatedRange {
            start: GIB,
            length: 20 * GIB,
        };
        let right = UnallocatedRange {
            start: 121 * GIB,
            length: 20 * GIB,
        };
        let mut state = MoveResizeState::new(&disk, &data, Some(left), Some(right), MIB, 45 * GIB);
        state
            .apply_three_inputs(10 * GIB, 120 * GIB, 10 * GIB)
            .expect("valid triple");
        let op = build_move_resize_operation(0, &data, &state).expect("extend op");
        assert!(matches!(op, Operation::Extend { new_size, .. } if new_size == 120 * GIB));

        assert_eq!(
            state
                .apply_three_inputs(10 * GIB, 30 * GIB, 100 * GIB)
                .unwrap_err(),
            "move_resize_below_minimum"
        );
        assert_eq!(
            state
                .apply_three_inputs(10 * GIB, 100 * GIB, 10 * GIB)
                .unwrap_err(),
            "move_resize_sum_mismatch"
        );
    }
}
