use std::collections::{BTreeMap, BTreeSet};

use pm_model::{
    DiskInfo, DiskLayout, LayoutFingerprint, LayoutItem, MBR_MAX_PARTITION_BYTES, PartitionInfo,
    PartitionStyle, align_down, align_up, effective_alignment, evaluate_partition_capabilities,
};

use crate::types::{
    ItemChangeKind, Operation, OperationStatus, PartitionConstraints, PartitionRef, PlanError,
    PlannerConfig, QueuedOperation, ShrinkBounds, UnallocatedRange, VirtualDiskLayout,
    VirtualLayoutItem,
};

/// Computes online and Pre-OS shrink bounds for `part` using `base_alignment`
/// and optional cluster/probe constraints (FR-SHR-3..5).
pub fn compute_shrink_bounds(
    part: &PartitionInfo,
    constraints: PartitionConstraints,
    base_alignment: u64,
) -> Result<ShrinkBounds, PlanError> {
    let eff_align = resolve_alignment(base_alignment, constraints.cluster_size_bytes)?;
    let used = part.used_bytes.unwrap_or(0);
    let raw_preos = constraints.min_preos_size_bytes.unwrap_or(used).max(used);
    let raw_online = constraints
        .min_online_size_bytes
        .unwrap_or(raw_preos)
        .max(raw_preos);

    let min_preos_bytes = align_up(raw_preos, eff_align).ok_or(PlanError::ArithmeticOverflow)?;
    let min_online_bytes = align_up(raw_online, eff_align).ok_or(PlanError::ArithmeticOverflow)?;
    let max_bytes = align_down(part.size_bytes, eff_align).ok_or(PlanError::InvalidAlignment)?;

    Ok(ShrinkBounds {
        effective_alignment: eff_align,
        min_online_bytes,
        min_preos_bytes,
        max_bytes,
    })
}

/// Computes the maximum aligned size reachable by extending `part` with all
/// unallocated gaps on the same disk, respecting the MBR 2 TiB limit (FR-EXT-4).
pub fn compute_max_extend_size(
    disk: &DiskInfo,
    part: &PartitionInfo,
    layout: &DiskLayout,
    base_alignment: u64,
    cluster_size_bytes: Option<u64>,
) -> Result<u64, PlanError> {
    let eff_align = resolve_alignment(base_alignment, cluster_size_bytes)?;
    let mut total = part.size_bytes;
    for item in &layout.items {
        if let LayoutItem::Unallocated { length, .. } = item {
            let aligned_gap = align_down(*length, eff_align).ok_or(PlanError::InvalidAlignment)?;
            total = total
                .checked_add(aligned_gap)
                .ok_or(PlanError::ArithmeticOverflow)?;
        }
    }
    if disk.partition_style == PartitionStyle::Mbr {
        total = total.min(MBR_MAX_PARTITION_BYTES);
    }
    align_down(total, eff_align).ok_or(PlanError::InvalidAlignment)
}

/// Computes required target free space for merging a partition with `source_used_bytes`
/// using the larger of percentage margin and absolute minimum margin (FR-MRG-3).
#[must_use]
pub fn merge_required_space(source_used_bytes: u64, config: &PlannerConfig) -> Option<u64> {
    let pct_margin = source_used_bytes
        .checked_mul(config.merge_margin_percent)?
        .div_ceil(100);
    let margin = pct_margin.max(config.merge_margin_min_bytes);
    source_used_bytes.checked_add(margin)
}

#[derive(Debug, Clone)]
pub(crate) struct SimItem {
    pub(crate) item: LayoutItem,
    pub(crate) origin_idx: Option<usize>,
    pub(crate) merged_folder: Option<String>,
}

struct ApplyMeta {
    resolved_folder_name: Option<String>,
    auto_extended_bytes: u64,
}

/// Pending operation queue and virtual layout simulator for a single disk (FR-Q-1..2).
#[derive(Debug, Clone)]
pub struct OperationQueue {
    base_snapshot: DiskLayout,
    base_fingerprint: LayoutFingerprint,
    config: PlannerConfig,
    entries: Vec<QueuedOperation>,
    virtual_layout: VirtualDiskLayout,
    undo_history: Vec<Vec<Operation>>,
    redo_history: Vec<Vec<Operation>>,
}

impl OperationQueue {
    /// Creates an empty queue anchored to `base_snapshot`.
    #[must_use]
    pub fn new(base_snapshot: DiskLayout, config: PlannerConfig) -> Self {
        let base_fingerprint = LayoutFingerprint::from_layout(&base_snapshot);
        let virtual_layout = build_virtual_layout(&base_snapshot, &[]);
        Self {
            base_snapshot,
            base_fingerprint,
            config,
            entries: Vec::new(),
            virtual_layout,
            undo_history: Vec::new(),
            redo_history: Vec::new(),
        }
    }

    #[must_use]
    pub fn base_snapshot(&self) -> &DiskLayout {
        &self.base_snapshot
    }

    #[must_use]
    pub fn base_fingerprint(&self) -> LayoutFingerprint {
        self.base_fingerprint
    }

    #[must_use]
    pub fn config(&self) -> &PlannerConfig {
        &self.config
    }

    #[must_use]
    pub fn entries(&self) -> &[QueuedOperation] {
        &self.entries
    }

    #[must_use]
    pub fn virtual_layout(&self) -> &VirtualDiskLayout {
        &self.virtual_layout
    }

    #[must_use]
    pub fn has_invalid(&self) -> bool {
        self.entries
            .iter()
            .any(|e| matches!(e.status, OperationStatus::Invalid(_)))
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_history.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_history.is_empty()
    }

    /// Validates `op` against the current virtual layout and appends it if valid.
    pub fn push(&mut self, op: Operation) -> Result<(), PlanError> {
        let mut ops = self.current_operations();
        ops.push(op);
        let (entries, virtual_layout, last_err) = self.replay(&ops);
        if let Some(err) = last_err {
            return Err(err);
        }
        self.undo_history.push(self.current_operations());
        self.redo_history.clear();
        self.entries = entries;
        self.virtual_layout = virtual_layout;
        Ok(())
    }

    /// Reverts the last queue mutation (`push`, `remove_at`, or `clear`).
    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo_history.pop() else {
            return false;
        };
        self.redo_history.push(self.current_operations());
        self.apply_operations(&previous);
        true
    }

    /// Re-applies the last undone queue mutation.
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_history.pop() else {
            return false;
        };
        self.undo_history.push(self.current_operations());
        self.apply_operations(&next);
        true
    }

    /// Removes the operation at `index` and replays all remaining operations,
    /// keeping any broken dependent operations marked `OperationStatus::Invalid`.
    pub fn remove_at(&mut self, index: usize) -> Option<Operation> {
        if index >= self.entries.len() {
            return None;
        }
        let mut ops = self.current_operations();
        let removed = ops.remove(index);
        self.undo_history.push(self.current_operations());
        self.redo_history.clear();
        self.apply_operations(&ops);
        Some(removed)
    }

    /// Clears all pending operations and resets the virtual layout to `base_snapshot`.
    pub fn clear(&mut self) {
        if self.entries.is_empty() {
            return;
        }
        self.undo_history.push(self.current_operations());
        self.redo_history.clear();
        self.apply_operations(&[]);
    }

    fn current_operations(&self) -> Vec<Operation> {
        self.entries.iter().map(|e| e.operation.clone()).collect()
    }

    fn apply_operations(&mut self, ops: &[Operation]) {
        let (entries, virtual_layout, _) = self.replay(ops);
        self.entries = entries;
        self.virtual_layout = virtual_layout;
    }

    fn replay(
        &self,
        ops: &[Operation],
    ) -> (Vec<QueuedOperation>, VirtualDiskLayout, Option<PlanError>) {
        let mut items: Vec<SimItem> = self
            .base_snapshot
            .items
            .iter()
            .enumerate()
            .map(|(idx, item)| SimItem {
                item: item.clone(),
                origin_idx: Some(idx),
                merged_folder: None,
            })
            .collect();
        coalesce_unallocated(&mut items);

        let mut used_folders: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
        let mut entries = Vec::with_capacity(ops.len());
        let mut last_err = None;

        for (i, op) in ops.iter().enumerate() {
            let mut snapshot_items = items.clone();
            let mut snapshot_folders = used_folders.clone();
            match apply_operation(
                &self.base_snapshot.disk,
                &self.config,
                &mut snapshot_items,
                &mut snapshot_folders,
                op,
            ) {
                Ok(meta) => {
                    items = snapshot_items;
                    used_folders = snapshot_folders;
                    entries.push(QueuedOperation {
                        operation: op.clone(),
                        status: OperationStatus::Valid,
                        resolved_folder_name: meta.resolved_folder_name,
                        auto_extended_bytes: meta.auto_extended_bytes,
                    });
                    if i + 1 == ops.len() {
                        last_err = None;
                    }
                }
                Err(err) => {
                    if i + 1 == ops.len() {
                        last_err = Some(err.clone());
                    }
                    entries.push(QueuedOperation {
                        operation: op.clone(),
                        status: OperationStatus::Invalid(err),
                        resolved_folder_name: None,
                        auto_extended_bytes: 0,
                    });
                }
            }
        }

        let virtual_layout = build_virtual_layout(&self.base_snapshot, &items);
        (entries, virtual_layout, last_err)
    }
}

pub(crate) fn resolve_alignment(
    base_alignment: u64,
    cluster_size: Option<u64>,
) -> Result<u64, PlanError> {
    match cluster_size {
        Some(cluster) => {
            effective_alignment(base_alignment, cluster).ok_or(PlanError::InvalidAlignment)
        }
        None if base_alignment > 0 => Ok(base_alignment),
        None => Err(PlanError::InvalidAlignment),
    }
}

pub(crate) fn current_disk_layout(disk: &DiskInfo, items: &[SimItem]) -> DiskLayout {
    DiskLayout::new(disk.clone(), items.iter().map(|s| s.item.clone()).collect())
}

pub(crate) fn find_partition(
    items: &[SimItem],
    disk_number: u32,
    pref: &PartitionRef,
) -> Option<usize> {
    items.iter().position(|s| match &s.item {
        LayoutItem::Partition(p) => pref.matches(disk_number, p),
        LayoutItem::Unallocated { .. } => false,
    })
}

pub(crate) fn constraints_for(
    config: &PlannerConfig,
    pref: &PartitionRef,
    part: &PartitionInfo,
) -> PartitionConstraints {
    config.constraints.get(pref).copied().unwrap_or_else(|| {
        if let Some(guid) = part.gpt_unique_guid {
            config
                .constraints
                .iter()
                .find(|(k, _)| k.disk_number == pref.disk_number && k.unique_guid == Some(guid))
                .map(|(_, v)| *v)
                .unwrap_or_default()
        } else {
            PartitionConstraints::default()
        }
    })
}

fn apply_operation(
    disk: &DiskInfo,
    config: &PlannerConfig,
    items: &mut Vec<SimItem>,
    used_folders: &mut BTreeMap<usize, BTreeSet<String>>,
    op: &Operation,
) -> Result<ApplyMeta, PlanError> {
    match op {
        Operation::Shrink {
            disk: op_disk,
            part,
            new_size,
            space_before,
            space_after,
        } => {
            check_disk(disk.number, *op_disk)?;
            apply_shrink(
                disk,
                config,
                items,
                part,
                *new_size,
                *space_before,
                *space_after,
            )
        }
        Operation::Extend {
            disk: op_disk,
            part,
            new_size,
            unallocated_sources,
        } => {
            check_disk(disk.number, *op_disk)?;
            apply_extend(disk, config, items, part, *new_size, unallocated_sources)
        }
        Operation::Merge {
            disk: op_disk,
            target,
            unallocated_sources,
            source_part,
            folder_name,
        } => {
            check_disk(disk.number, *op_disk)?;
            apply_merge(
                disk,
                config,
                items,
                used_folders,
                target,
                unallocated_sources,
                source_part.as_ref(),
                folder_name.as_deref(),
            )
        }
        Operation::Move {
            disk: op_disk,
            part,
            new_start,
        } => {
            check_disk(disk.number, *op_disk)?;
            apply_move(disk, config, items, part, *new_start)
        }
    }
}

fn check_disk(expected: u32, requested: u32) -> Result<(), PlanError> {
    if expected == requested {
        Ok(())
    } else {
        Err(PlanError::DiskMismatch {
            expected,
            requested,
        })
    }
}

fn apply_shrink(
    disk: &DiskInfo,
    config: &PlannerConfig,
    items: &mut Vec<SimItem>,
    part_ref: &PartitionRef,
    new_size: u64,
    space_before: u64,
    space_after: u64,
) -> Result<ApplyMeta, PlanError> {
    let idx = find_partition(items, disk.number, part_ref).ok_or(PlanError::PartitionNotFound)?;
    let layout = current_disk_layout(disk, items);
    let old_part = match &items[idx].item {
        LayoutItem::Partition(p) => p.clone(),
        LayoutItem::Unallocated { .. } => unreachable!(),
    };

    let caps = evaluate_partition_capabilities(disk, &old_part, &layout);
    if !caps.can_shrink {
        return Err(PlanError::OperationBlocked(caps.blockers));
    }

    let constraints = constraints_for(config, part_ref, &old_part);
    let bounds = compute_shrink_bounds(&old_part, constraints, config.alignment_bytes)?;
    let eff = bounds.effective_alignment;

    if new_size == 0 || new_size >= old_part.size_bytes {
        return Err(PlanError::InvalidShrinkSize {
            current: old_part.size_bytes,
            requested: new_size,
        });
    }
    if !new_size.is_multiple_of(eff) {
        return Err(PlanError::UnalignedValue {
            value: new_size,
            alignment: eff,
        });
    }
    if !space_before.is_multiple_of(eff) {
        return Err(PlanError::UnalignedValue {
            value: space_before,
            alignment: eff,
        });
    }
    let split_total = space_before
        .checked_add(new_size)
        .and_then(|v| v.checked_add(space_after))
        .ok_or(PlanError::ArithmeticOverflow)?;
    if split_total != old_part.size_bytes {
        return Err(PlanError::ShrinkSplitMismatch {
            current: old_part.size_bytes,
        });
    }

    let min_allowed = if config.allow_preos_shrink_min {
        bounds.min_preos_bytes
    } else {
        bounds.min_online_bytes
    };
    if new_size < min_allowed {
        return Err(PlanError::BelowMinimumSize {
            requested: new_size,
            min_online: bounds.min_online_bytes,
            min_preos: bounds.min_preos_bytes,
        });
    }

    let new_start = old_part
        .start_bytes
        .checked_add(space_before)
        .ok_or(PlanError::ArithmeticOverflow)?;
    let new_end = new_start
        .checked_add(new_size)
        .ok_or(PlanError::ArithmeticOverflow)?;

    let mut updated = old_part.clone();
    updated.start_bytes = new_start;
    updated.size_bytes = new_size;
    if let Some(used) = old_part.used_bytes {
        updated.free_bytes = new_size.checked_sub(used);
    }

    let origin_idx = items[idx].origin_idx;
    let merged_folder = items[idx].merged_folder.clone();

    let mut replacement = Vec::with_capacity(3);
    if space_before > 0 {
        replacement.push(SimItem {
            item: LayoutItem::Unallocated {
                start: old_part.start_bytes,
                length: space_before,
            },
            origin_idx: None,
            merged_folder: None,
        });
    }
    replacement.push(SimItem {
        item: LayoutItem::Partition(updated),
        origin_idx,
        merged_folder,
    });
    if space_after > 0 {
        replacement.push(SimItem {
            item: LayoutItem::Unallocated {
                start: new_end,
                length: space_after,
            },
            origin_idx: None,
            merged_folder: None,
        });
    }

    items.splice(idx..=idx, replacement);
    coalesce_unallocated(items);

    Ok(ApplyMeta {
        resolved_folder_name: None,
        auto_extended_bytes: 0,
    })
}

fn apply_extend(
    disk: &DiskInfo,
    config: &PlannerConfig,
    items: &mut Vec<SimItem>,
    part_ref: &PartitionRef,
    new_size: u64,
    sources: &[UnallocatedRange],
) -> Result<ApplyMeta, PlanError> {
    let target_idx =
        find_partition(items, disk.number, part_ref).ok_or(PlanError::PartitionNotFound)?;
    let layout = current_disk_layout(disk, items);
    let target = match &items[target_idx].item {
        LayoutItem::Partition(p) => p.clone(),
        LayoutItem::Unallocated { .. } => unreachable!(),
    };

    let caps = evaluate_partition_capabilities(disk, &target, &layout);
    if !caps.can_extend {
        return Err(PlanError::OperationBlocked(caps.blockers));
    }

    let constraints = constraints_for(config, part_ref, &target);
    let eff = resolve_alignment(config.alignment_bytes, constraints.cluster_size_bytes)?;

    if new_size <= target.size_bytes {
        return Err(PlanError::InvalidExtendSize {
            current: target.size_bytes,
            requested: new_size,
        });
    }
    if !new_size.is_multiple_of(eff) {
        return Err(PlanError::UnalignedValue {
            value: new_size,
            alignment: eff,
        });
    }
    if disk.partition_style == PartitionStyle::Mbr && new_size > MBR_MAX_PARTITION_BYTES {
        return Err(PlanError::ExceedsMbrLimit {
            requested: new_size,
            max: MBR_MAX_PARTITION_BYTES,
        });
    }
    if sources.is_empty() {
        return Err(PlanError::NoUnallocatedSource);
    }

    let delta = new_size - target.size_bytes;
    let validated = validate_unallocated_sources(items, sources)?;
    let available: u64 = validated
        .iter()
        .try_fold(0u64, |acc, r| acc.checked_add(r.length))
        .ok_or(PlanError::ArithmeticOverflow)?;
    if available < delta {
        return Err(PlanError::InsufficientUnallocatedSpace {
            needed: delta,
            available,
        });
    }

    absorb_unallocated(items, target_idx, &validated, delta, eff, None)?;

    Ok(ApplyMeta {
        resolved_folder_name: None,
        auto_extended_bytes: 0,
    })
}

#[allow(clippy::too_many_arguments)]
fn apply_merge(
    disk: &DiskInfo,
    config: &PlannerConfig,
    items: &mut Vec<SimItem>,
    used_folders: &mut BTreeMap<usize, BTreeSet<String>>,
    target_ref: &PartitionRef,
    sources: &[UnallocatedRange],
    source_part_ref: Option<&PartitionRef>,
    folder_name: Option<&str>,
) -> Result<ApplyMeta, PlanError> {
    if sources.is_empty() && source_part_ref.is_none() {
        return Err(PlanError::EmptyMerge);
    }

    let mut target_idx =
        find_partition(items, disk.number, target_ref).ok_or(PlanError::PartitionNotFound)?;
    let layout = current_disk_layout(disk, items);
    let target = match &items[target_idx].item {
        LayoutItem::Partition(p) => p.clone(),
        LayoutItem::Unallocated { .. } => unreachable!(),
    };

    let target_caps = evaluate_partition_capabilities(disk, &target, &layout);
    if !target_caps.can_merge_as_target {
        return Err(PlanError::OperationBlocked(target_caps.blockers));
    }

    let constraints = constraints_for(config, target_ref, &target);
    let eff = resolve_alignment(config.alignment_bytes, constraints.cluster_size_bytes)?;

    let validated_sources = if sources.is_empty() {
        Vec::new()
    } else {
        validate_unallocated_sources(items, sources)?
    };

    let Some(src_ref) = source_part_ref else {
        // Unallocated-only merge (FR-MRG-2): absorb as much aligned space as selected.
        let mut total_take = 0u64;
        for r in &validated_sources {
            let aligned = align_down(r.length, eff).ok_or(PlanError::InvalidAlignment)?;
            total_take = total_take
                .checked_add(aligned)
                .ok_or(PlanError::ArithmeticOverflow)?;
        }
        if total_take == 0 {
            return Err(PlanError::NoUnallocatedSource);
        }
        let target_new_size = target
            .size_bytes
            .checked_add(total_take)
            .ok_or(PlanError::ArithmeticOverflow)?;
        if disk.partition_style == PartitionStyle::Mbr && target_new_size > MBR_MAX_PARTITION_BYTES
        {
            return Err(PlanError::ExceedsMbrLimit {
                requested: target_new_size,
                max: MBR_MAX_PARTITION_BYTES,
            });
        }
        absorb_unallocated(items, target_idx, &validated_sources, total_take, eff, None)?;
        return Ok(ApplyMeta {
            resolved_folder_name: None,
            auto_extended_bytes: 0,
        });
    };

    // Partition merge (FR-MRG-3..5).
    let mut source_idx =
        find_partition(items, disk.number, src_ref).ok_or(PlanError::PartitionNotFound)?;
    if source_idx == target_idx {
        return Err(PlanError::CannotMergeWithSelf);
    }

    let source = match &items[source_idx].item {
        LayoutItem::Partition(p) => p.clone(),
        LayoutItem::Unallocated { .. } => unreachable!(),
    };
    let source_caps = evaluate_partition_capabilities(disk, &source, &layout);
    if !source_caps.can_merge_as_source {
        return Err(PlanError::OperationBlocked(source_caps.blockers));
    }

    let source_used = source.used_bytes.ok_or(PlanError::MissingVolumeSpaceInfo)?;
    let mut target_free = target.free_bytes.ok_or(PlanError::MissingVolumeSpaceInfo)?;
    let required =
        merge_required_space(source_used, config).ok_or(PlanError::ArithmeticOverflow)?;

    let target_key = items[target_idx].origin_idx.unwrap_or(target_idx);
    let resolved_folder = resolve_folder_name(
        folder_name,
        source.label.as_deref(),
        used_folders.entry(target_key).or_default(),
    )?;

    // Absorb explicitly selected unallocated sources first so they can help satisfy space.
    let mut tracked_src = Some(source_idx);
    if !validated_sources.is_empty() {
        let mut selected_take = 0u64;
        for r in &validated_sources {
            let aligned = align_down(r.length, eff).ok_or(PlanError::InvalidAlignment)?;
            selected_take = selected_take
                .checked_add(aligned)
                .ok_or(PlanError::ArithmeticOverflow)?;
        }
        if selected_take > 0 {
            let next_size = target
                .size_bytes
                .checked_add(selected_take)
                .ok_or(PlanError::ArithmeticOverflow)?;
            if disk.partition_style == PartitionStyle::Mbr && next_size > MBR_MAX_PARTITION_BYTES {
                return Err(PlanError::ExceedsMbrLimit {
                    requested: next_size,
                    max: MBR_MAX_PARTITION_BYTES,
                });
            }
            target_idx = absorb_unallocated(
                items,
                target_idx,
                &validated_sources,
                selected_take,
                eff,
                tracked_src.as_mut(),
            )?;
            source_idx = tracked_src.expect("tracked source remains present");
            target_free = target_free
                .checked_add(selected_take)
                .ok_or(PlanError::ArithmeticOverflow)?;
        }
    }

    // Optional auto-extend from remaining disk unallocated space when target is short.
    let mut auto_extended_bytes = 0u64;
    if target_free < required {
        let needed = required - target_free;
        if !config.allow_auto_extend_for_merge {
            return Err(PlanError::InsufficientTargetSpace {
                required,
                available: target_free,
                needed_extra: needed,
            });
        }
        let target_size_now = match &items[target_idx].item {
            LayoutItem::Partition(p) => p.size_bytes,
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let extra_sources: Vec<UnallocatedRange> = items
            .iter()
            .filter_map(|s| match s.item {
                LayoutItem::Unallocated { start, length } if length >= eff => {
                    Some(UnallocatedRange { start, length })
                }
                _ => None,
            })
            .collect();
        let mut max_extra = 0u64;
        for r in &extra_sources {
            let aligned = align_down(r.length, eff).ok_or(PlanError::InvalidAlignment)?;
            max_extra = max_extra
                .checked_add(aligned)
                .ok_or(PlanError::ArithmeticOverflow)?;
        }
        if disk.partition_style == PartitionStyle::Mbr {
            let mbr_headroom = MBR_MAX_PARTITION_BYTES.saturating_sub(target_size_now);
            max_extra = max_extra.min(align_down(mbr_headroom, eff).unwrap_or(0));
        }
        if max_extra < needed {
            let available = target_free
                .checked_add(max_extra)
                .ok_or(PlanError::ArithmeticOverflow)?;
            return Err(PlanError::InsufficientTargetSpace {
                required,
                available,
                needed_extra: required - available,
            });
        }
        let take = align_up(needed, eff).ok_or(PlanError::ArithmeticOverflow)?;
        if take > max_extra {
            let available = target_free
                .checked_add(max_extra)
                .ok_or(PlanError::ArithmeticOverflow)?;
            return Err(PlanError::InsufficientTargetSpace {
                required,
                available,
                needed_extra: required - available,
            });
        }
        target_idx = absorb_unallocated(
            items,
            target_idx,
            &extra_sources,
            take,
            eff,
            tracked_src.as_mut(),
        )?;
        source_idx = tracked_src.expect("tracked source remains present");
        target_free = target_free
            .checked_add(take)
            .ok_or(PlanError::ArithmeticOverflow)?;
        auto_extended_bytes = take;
    }

    // Account for copied data on target before deleting source.
    if let LayoutItem::Partition(t) = &mut items[target_idx].item {
        let new_used = t
            .used_bytes
            .unwrap_or(0)
            .checked_add(source_used)
            .ok_or(PlanError::ArithmeticOverflow)?;
        t.used_bytes = Some(new_used);
        t.free_bytes = target_free.checked_sub(source_used);
    }
    items[target_idx].merged_folder = Some(resolved_folder.clone());

    // Delete source partition -> Unallocated, then absorb its freed space into target.
    let (freed_start, freed_len) = match &items[source_idx].item {
        LayoutItem::Partition(s) => (s.start_bytes, s.size_bytes),
        LayoutItem::Unallocated { .. } => unreachable!(),
    };
    let target_size_now = match &items[target_idx].item {
        LayoutItem::Partition(t) => t.size_bytes,
        LayoutItem::Unallocated { .. } => unreachable!(),
    };
    let absorb_len = align_down(freed_len, eff).ok_or(PlanError::InvalidAlignment)?;
    let final_size = target_size_now
        .checked_add(absorb_len)
        .ok_or(PlanError::ArithmeticOverflow)?;
    if disk.partition_style == PartitionStyle::Mbr && final_size > MBR_MAX_PARTITION_BYTES {
        return Err(PlanError::ExceedsMbrLimit {
            requested: final_size,
            max: MBR_MAX_PARTITION_BYTES,
        });
    }

    items[source_idx] = SimItem {
        item: LayoutItem::Unallocated {
            start: freed_start,
            length: freed_len,
        },
        origin_idx: None,
        merged_folder: None,
    };
    // Record target identity before coalescing shifts indices.
    let target_origin = items[target_idx].origin_idx;
    let target_start_before_coalesce = items[target_idx].item.start();
    coalesce_unallocated(items);

    if absorb_len > 0 {
        let updated_target_idx = items
            .iter()
            .position(|s| {
                matches!(&s.item, LayoutItem::Partition(p) if p.start_bytes == target_start_before_coalesce)
                    && s.origin_idx == target_origin
            })
            .ok_or(PlanError::PartitionNotFound)?;
        let freed_range = UnallocatedRange {
            start: freed_start,
            length: freed_len,
        };
        absorb_unallocated(
            items,
            updated_target_idx,
            &[freed_range],
            absorb_len,
            eff,
            None,
        )?;
    }

    Ok(ApplyMeta {
        resolved_folder_name: Some(resolved_folder),
        auto_extended_bytes,
    })
}

fn apply_move(
    disk: &DiskInfo,
    config: &PlannerConfig,
    items: &mut Vec<SimItem>,
    part_ref: &PartitionRef,
    new_start: u64,
) -> Result<ApplyMeta, PlanError> {
    let idx = find_partition(items, disk.number, part_ref).ok_or(PlanError::PartitionNotFound)?;
    let layout = current_disk_layout(disk, items);
    let old_part = match &items[idx].item {
        LayoutItem::Partition(p) => p.clone(),
        LayoutItem::Unallocated { .. } => unreachable!(),
    };

    let caps = evaluate_partition_capabilities(disk, &old_part, &layout);
    if !caps.can_move {
        return Err(PlanError::OperationBlocked(caps.blockers));
    }
    if new_start == old_part.start_bytes {
        return Err(PlanError::MoveNoOp);
    }

    let constraints = constraints_for(config, part_ref, &old_part);
    let eff = resolve_alignment(config.alignment_bytes, constraints.cluster_size_bytes)?;
    if !new_start.is_multiple_of(eff) {
        return Err(PlanError::UnalignedValue {
            value: new_start,
            alignment: eff,
        });
    }

    let old_end = old_part.end_bytes().ok_or(PlanError::ArithmeticOverflow)?;
    let new_end = new_start
        .checked_add(old_part.size_bytes)
        .ok_or(PlanError::ArithmeticOverflow)?;

    let (replace_start_idx, min_start) = if idx > 0 {
        if let LayoutItem::Unallocated { start, length } = items[idx - 1].item {
            if start.checked_add(length) == Some(old_part.start_bytes) {
                (idx - 1, start)
            } else {
                (idx, old_part.start_bytes)
            }
        } else {
            (idx, old_part.start_bytes)
        }
    } else {
        (idx, old_part.start_bytes)
    };

    let (replace_end_idx, max_end) = if idx + 1 < items.len() {
        if let LayoutItem::Unallocated { start, length } = items[idx + 1].item {
            if start == old_end {
                (
                    idx + 1,
                    start
                        .checked_add(length)
                        .ok_or(PlanError::ArithmeticOverflow)?,
                )
            } else {
                (idx, old_end)
            }
        } else {
            (idx, old_end)
        }
    } else {
        (idx, old_end)
    };

    if new_start < min_start || new_end > max_end {
        return Err(PlanError::MoveTargetNotAdjacentOrBlocked);
    }

    let mut moved = old_part;
    moved.start_bytes = new_start;

    let mut replacement = Vec::with_capacity(3);
    if new_start > min_start {
        replacement.push(SimItem {
            item: LayoutItem::Unallocated {
                start: min_start,
                length: new_start - min_start,
            },
            origin_idx: None,
            merged_folder: None,
        });
    }
    replacement.push(SimItem {
        item: LayoutItem::Partition(moved),
        origin_idx: items[idx].origin_idx,
        merged_folder: items[idx].merged_folder.clone(),
    });
    if max_end > new_end {
        replacement.push(SimItem {
            item: LayoutItem::Unallocated {
                start: new_end,
                length: max_end - new_end,
            },
            origin_idx: None,
            merged_folder: None,
        });
    }

    items.splice(replace_start_idx..=replace_end_idx, replacement);
    coalesce_unallocated(items);

    Ok(ApplyMeta {
        resolved_folder_name: None,
        auto_extended_bytes: 0,
    })
}

pub(crate) fn validate_unallocated_sources(
    items: &[SimItem],
    sources: &[UnallocatedRange],
) -> Result<Vec<UnallocatedRange>, PlanError> {
    let mut sorted = sources.to_vec();
    sorted.sort_by_key(|r| (r.start, r.length));

    for (i, r) in sorted.iter().enumerate() {
        let r_end = r.end().ok_or(PlanError::ArithmeticOverflow)?;
        if r.length == 0 {
            return Err(PlanError::UnallocatedSourceNotFound {
                start: r.start,
                length: r.length,
            });
        }
        if i > 0 {
            let prev_end = sorted[i - 1].end().ok_or(PlanError::ArithmeticOverflow)?;
            if r.start < prev_end {
                return Err(PlanError::OverlappingUnallocatedSources);
            }
        }
        let contained = items.iter().any(|s| match s.item {
            LayoutItem::Unallocated { start, length } => start
                .checked_add(length)
                .is_some_and(|end| r.start >= start && r_end <= end),
            LayoutItem::Partition(_) => false,
        });
        if !contained {
            return Err(PlanError::UnallocatedSourceNotFound {
                start: r.start,
                length: r.length,
            });
        }
    }
    Ok(sorted)
}

/// Orders candidate unallocated gaps to avoid moving ESP/system/boot partitions
/// and minimize total bytes moved (FR-MOV-6).
pub(crate) fn order_unallocated_sources(
    items: &[SimItem],
    target_idx: usize,
    sources: &[UnallocatedRange],
) -> Result<Vec<UnallocatedRange>, PlanError> {
    let target = match &items[target_idx].item {
        LayoutItem::Partition(p) => p,
        LayoutItem::Unallocated { .. } => return Err(PlanError::PartitionNotFound),
    };
    let target_start = target.start_bytes;
    let target_end = target.end_bytes().ok_or(PlanError::ArithmeticOverflow)?;
    let target_critical = target.flags.esp || target.flags.system || target.flags.boot;

    let mut ordered = sources.to_vec();
    ordered.sort_by_key(|r| {
        if r.start >= target_end {
            let mut crosses_critical = false;
            let mut move_bytes = 0u64;
            for item in items {
                if let LayoutItem::Partition(p) = &item.item
                    && p.start_bytes >= target_end
                    && p.end_bytes().is_some_and(|e| e <= r.start)
                {
                    if p.flags.esp || p.flags.system || p.flags.boot {
                        crosses_critical = true;
                    }
                    move_bytes = move_bytes.saturating_add(p.size_bytes);
                }
            }
            (crosses_critical, move_bytes, r.start - target_end)
        } else {
            let r_end = r.start.saturating_add(r.length);
            // Pulling a left gap also shifts the target partition itself left.
            let mut crosses_critical = target_critical;
            let mut move_bytes = target.size_bytes;
            for item in items {
                if let LayoutItem::Partition(p) = &item.item
                    && p.start_bytes >= r_end
                    && p.end_bytes().is_some_and(|e| e <= target_start)
                {
                    if p.flags.esp || p.flags.system || p.flags.boot {
                        crosses_critical = true;
                    }
                    move_bytes = move_bytes.saturating_add(p.size_bytes);
                }
            }
            (
                crosses_critical,
                move_bytes,
                target_start.saturating_sub(r_end),
            )
        }
    });
    Ok(ordered)
}

/// Pulls exactly `delta` bytes from `sources` into `items[target_idx]`, shifting
/// intermediate barrier items cleanly without overlap or byte loss.
fn absorb_unallocated(
    items: &mut Vec<SimItem>,
    mut target_idx: usize,
    sources: &[UnallocatedRange],
    delta: u64,
    eff_align: u64,
    mut tracked_idx: Option<&mut usize>,
) -> Result<usize, PlanError> {
    let target_end = items[target_idx]
        .item
        .end()
        .ok_or(PlanError::ArithmeticOverflow)?;

    let ordered = order_unallocated_sources(items, target_idx, sources)?;

    let mut remaining = delta;
    let mut plan: Vec<UnallocatedRange> = Vec::new();
    for r in ordered {
        if remaining == 0 {
            break;
        }
        let aligned_len = align_down(r.length, eff_align).ok_or(PlanError::InvalidAlignment)?;
        let take = aligned_len.min(remaining);
        if take == 0 {
            continue;
        }
        let slice = if r.start >= target_end {
            UnallocatedRange {
                start: r.start,
                length: take,
            }
        } else {
            let r_end = r.end().ok_or(PlanError::ArithmeticOverflow)?;
            UnallocatedRange {
                start: r_end - take,
                length: take,
            }
        };
        plan.push(slice);
        remaining -= take;
    }

    if remaining > 0 {
        return Err(PlanError::InsufficientUnallocatedSpace {
            needed: delta,
            available: delta - remaining,
        });
    }

    // Track the target partition across index shifts by origin + current start.
    // Note: keep a mutable list of pending gap slices so shifting intermediate
    // gaps updates both `items` and the not-yet-applied slices in `plan`.
    for i in 0..plan.len() {
        let slice = plan[i];
        let t_start = items[target_idx].item.start();
        let t_end = items[target_idx]
            .item
            .end()
            .ok_or(PlanError::ArithmeticOverflow)?;
        let slice_end = slice.end().ok_or(PlanError::ArithmeticOverflow)?;

        let gap_idx = items
            .iter()
            .position(|s| match s.item {
                LayoutItem::Unallocated { start, length } => start
                    .checked_add(length)
                    .is_some_and(|end| slice.start >= start && slice_end <= end),
                LayoutItem::Partition(_) => false,
            })
            .ok_or(PlanError::UnallocatedSourceNotFound {
                start: slice.start,
                length: slice.length,
            })?;

        let (gap_start, gap_len) = match items[gap_idx].item {
            LayoutItem::Unallocated { start, length } => (start, length),
            LayoutItem::Partition(_) => unreachable!(),
        };
        let gap_end = gap_start
            .checked_add(gap_len)
            .ok_or(PlanError::ArithmeticOverflow)?;

        if slice.start >= t_end {
            // Pull right gap leftward across [t_end, slice.start) -> shift intermediates right.
            let take = slice.length;
            if let LayoutItem::Partition(t) = &mut items[target_idx].item {
                t.size_bytes = t
                    .size_bytes
                    .checked_add(take)
                    .ok_or(PlanError::ArithmeticOverflow)?;
                if let Some(free) = t.free_bytes {
                    t.free_bytes = free.checked_add(take);
                }
            }
            for item in items.iter_mut().take(gap_idx).skip(target_idx + 1) {
                shift_item_offset(&mut item.item, take, true)?;
            }
            for pending in plan.iter_mut().skip(i + 1) {
                if pending.start >= t_end && pending.start < slice.start {
                    pending.start = pending
                        .start
                        .checked_add(take)
                        .ok_or(PlanError::ArithmeticOverflow)?;
                }
            }
            let mut gap_replacement = Vec::with_capacity(2);
            if slice.start > gap_start {
                gap_replacement.push(SimItem {
                    item: LayoutItem::Unallocated {
                        start: gap_start + take,
                        length: slice.start - gap_start,
                    },
                    origin_idx: None,
                    merged_folder: None,
                });
            }
            if gap_end > slice_end {
                gap_replacement.push(SimItem {
                    item: LayoutItem::Unallocated {
                        start: slice_end,
                        length: gap_end - slice_end,
                    },
                    origin_idx: None,
                    merged_folder: None,
                });
            }
            let old_len = items.len();
            items.splice(gap_idx..=gap_idx, gap_replacement);
            if let Some(src_idx) = tracked_idx.as_deref_mut()
                && *src_idx > gap_idx
            {
                *src_idx = (*src_idx + items.len()) - old_len;
            }
        } else {
            // Pull left gap rightward across [slice_end, t_start) -> shift intermediates left.
            let take = slice.length;
            if let LayoutItem::Partition(t) = &mut items[target_idx].item {
                t.start_bytes = t
                    .start_bytes
                    .checked_sub(take)
                    .ok_or(PlanError::ArithmeticOverflow)?;
                t.size_bytes = t
                    .size_bytes
                    .checked_add(take)
                    .ok_or(PlanError::ArithmeticOverflow)?;
                if let Some(free) = t.free_bytes {
                    t.free_bytes = free.checked_add(take);
                }
            }
            for item in items.iter_mut().take(target_idx).skip(gap_idx + 1) {
                shift_item_offset(&mut item.item, take, false)?;
            }
            for pending in plan.iter_mut().skip(i + 1) {
                if pending.start >= slice_end && pending.start < t_start {
                    pending.start = pending
                        .start
                        .checked_sub(take)
                        .ok_or(PlanError::ArithmeticOverflow)?;
                }
            }
            let mut gap_replacement = Vec::with_capacity(2);
            if slice.start > gap_start {
                gap_replacement.push(SimItem {
                    item: LayoutItem::Unallocated {
                        start: gap_start,
                        length: slice.start - gap_start,
                    },
                    origin_idx: None,
                    merged_folder: None,
                });
            }
            if gap_end > slice_end {
                gap_replacement.push(SimItem {
                    item: LayoutItem::Unallocated {
                        start: slice_end - take,
                        length: gap_end - slice_end,
                    },
                    origin_idx: None,
                    merged_folder: None,
                });
            }
            let old_len = items.len();
            items.splice(gap_idx..=gap_idx, gap_replacement);
            let new_len = items.len();
            target_idx = (target_idx + new_len) - old_len;
            if let Some(src_idx) = tracked_idx.as_deref_mut()
                && *src_idx > gap_idx
            {
                *src_idx = (*src_idx + new_len) - old_len;
            }
        }
    }

    // Re-locate target and tracked source after coalescing adjacent empty gaps.
    let target_start_final = items[target_idx].item.start();
    let target_origin_final = items[target_idx].origin_idx;
    let tracked_identity = tracked_idx
        .as_deref()
        .map(|&si| (items[si].item.start(), items[si].origin_idx));

    coalesce_unallocated(items);

    let new_target_idx = items
        .iter()
        .position(|s| {
            matches!(&s.item, LayoutItem::Partition(p) if p.start_bytes == target_start_final)
                && s.origin_idx == target_origin_final
        })
        .ok_or(PlanError::PartitionNotFound)?;

    if let (Some(src_idx), Some((s_start, s_origin))) = (tracked_idx, tracked_identity) {
        *src_idx = items
            .iter()
            .position(|s| {
                matches!(&s.item, LayoutItem::Partition(p) if p.start_bytes == s_start)
                    && s.origin_idx == s_origin
            })
            .ok_or(PlanError::PartitionNotFound)?;
    }

    Ok(new_target_idx)
}

pub(crate) fn shift_item_offset(
    item: &mut LayoutItem,
    delta: u64,
    right: bool,
) -> Result<(), PlanError> {
    let offset = match item {
        LayoutItem::Partition(p) => &mut p.start_bytes,
        LayoutItem::Unallocated { start, .. } => start,
    };
    *offset = if right {
        offset.checked_add(delta)
    } else {
        offset.checked_sub(delta)
    }
    .ok_or(PlanError::ArithmeticOverflow)?;
    Ok(())
}

pub(crate) fn coalesce_unallocated(items: &mut Vec<SimItem>) {
    items.sort_by_key(|s| s.item.start());
    let mut merged: Vec<SimItem> = Vec::with_capacity(items.len());
    for entry in items.drain(..) {
        match (&mut merged.last_mut().map(|m| &mut m.item), &entry.item) {
            (
                Some(LayoutItem::Unallocated {
                    start: prev_start,
                    length: prev_len,
                }),
                LayoutItem::Unallocated { start, length },
            ) if prev_start.checked_add(*prev_len) == Some(*start) => {
                *prev_len = prev_len.saturating_add(*length);
                if let Some(last) = merged.last_mut() {
                    last.origin_idx = None;
                }
            }
            _ => merged.push(entry),
        }
    }
    *items = merged;
}

pub(crate) fn resolve_folder_name(
    requested: Option<&str>,
    source_label: Option<&str>,
    used: &mut BTreeSet<String>,
) -> Result<String, PlanError> {
    let base = match requested.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => {
            if !is_valid_folder_name(name) {
                return Err(PlanError::InvalidFolderName(name.to_owned()));
            }
            name.to_owned()
        }
        None => {
            let label = sanitize_label(source_label.unwrap_or("Partition"));
            format!("Merged_{label}")
        }
    };

    if used.insert(base.to_ascii_lowercase()) {
        return Ok(base);
    }
    let mut suffix = 2u32;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.to_ascii_lowercase()) {
            return Ok(candidate);
        }
        suffix += 1;
    }
}

fn is_valid_folder_name(name: &str) -> bool {
    if matches!(name, "." | "..") {
        return false;
    }
    !name.chars().any(|c| {
        matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()
    })
}

fn sanitize_label(label: &str) -> String {
    let sanitized: String = label
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = sanitized.trim_matches('_');
    if trimmed.is_empty() {
        "Partition".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn build_virtual_layout(base: &DiskLayout, sim_items: &[SimItem]) -> VirtualDiskLayout {
    let mut effective_items: Vec<SimItem> = if sim_items.is_empty() {
        base.items
            .iter()
            .enumerate()
            .map(|(idx, item)| SimItem {
                item: item.clone(),
                origin_idx: Some(idx),
                merged_folder: None,
            })
            .collect()
    } else {
        sim_items.to_vec()
    };
    coalesce_unallocated(&mut effective_items);

    let mut surviving_origins = BTreeSet::new();
    let mut items = Vec::with_capacity(effective_items.len());
    let mut raw_items = Vec::with_capacity(effective_items.len());

    for sim in &effective_items {
        let change = match &sim.item {
            LayoutItem::Partition(p) => {
                if let Some(origin) = sim.origin_idx {
                    surviving_origins.insert(origin);
                    if let Some(folder_name) = &sim.merged_folder {
                        ItemChangeKind::Merged {
                            folder_name: folder_name.clone(),
                        }
                    } else if let Some(LayoutItem::Partition(orig)) = base.items.get(origin) {
                        let moved = p.start_bytes != orig.start_bytes;
                        let resized = p.size_bytes != orig.size_bytes;
                        match (moved, resized) {
                            (false, false) => ItemChangeKind::Unchanged,
                            (true, false) => ItemChangeKind::Moved {
                                old_start: orig.start_bytes,
                                new_start: p.start_bytes,
                            },
                            (false, true) => ItemChangeKind::Resized {
                                old_size: orig.size_bytes,
                                new_size: p.size_bytes,
                            },
                            (true, true) => ItemChangeKind::MovedAndResized {
                                old_start: orig.start_bytes,
                                new_start: p.start_bytes,
                                old_size: orig.size_bytes,
                                new_size: p.size_bytes,
                            },
                        }
                    } else {
                        ItemChangeKind::New
                    }
                } else {
                    ItemChangeKind::New
                }
            }
            LayoutItem::Unallocated { start, length } => {
                let matched_base = base.items.iter().any(|b| {
                    matches!(b, LayoutItem::Unallocated { start: bs, length: bl } if bs == start && bl == length)
                });
                if matched_base {
                    ItemChangeKind::Unchanged
                } else {
                    ItemChangeKind::New
                }
            }
        };

        raw_items.push(sim.item.clone());
        items.push(VirtualLayoutItem {
            item: sim.item.clone(),
            change,
        });
    }

    let deleted_partitions = base
        .items
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| match item {
            LayoutItem::Partition(p) if !surviving_origins.contains(&idx) => Some(p.clone()),
            _ => None,
        })
        .collect();

    VirtualDiskLayout {
        layout: DiskLayout::new(base.disk.clone(), raw_items),
        items,
        deleted_partitions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::{
        BlockerReason, BusType, DiskId, DiskStatus, FileSystemKind, Guid, PartitionFlags,
        PartitionSafety, PartitionScheme,
    };

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

    fn gpt_disk() -> DiskInfo {
        DiskInfo {
            number: 0,
            model: "NVMe SSD".to_owned(),
            bus: BusType::Nvme,
            capacity_bytes: 512 * GIB,
            logical_sector_size: 512,
            physical_sector_size: 4096,
            partition_style: PartitionStyle::Gpt,
            id: DiskId::GptGuid(Guid::from_bytes([0x10; 16])),
            status: DiskStatus {
                online: true,
                read_only: false,
                dynamic: false,
                storage_spaces: false,
                removable: false,
            },
        }
    }

    fn part(
        guid_byte: u8,
        start: u64,
        size: u64,
        fs: FileSystemKind,
        label: &str,
        used: Option<u64>,
        flags: PartitionFlags,
    ) -> PartitionInfo {
        PartitionInfo {
            start_bytes: start,
            size_bytes: size,
            gpt_type_guid: None,
            gpt_unique_guid: Some(Guid::from_bytes([guid_byte; 16])),
            mbr_type_id: None,
            gpt_name: Some(label.to_owned()),
            mount_paths: Vec::new(),
            label: Some(label.to_owned()),
            filesystem: fs,
            used_bytes: used,
            free_bytes: used.and_then(|u| size.checked_sub(u)),
            flags,
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        }
    }

    fn standard_layout() -> DiskLayout {
        // [ESP 100 MiB][C: 100 GiB][Recovery 850 MiB][D: 100 GiB][Unalloc 50 GiB]
        let esp = part(
            1,
            MIB,
            100 * MIB,
            FileSystemKind::Fat32,
            "ESP",
            Some(32 * MIB),
            PartitionFlags {
                esp: true,
                ..PartitionFlags::default()
            },
        );
        let c_start = 101 * MIB;
        let c = part(
            2,
            c_start,
            100 * GIB,
            FileSystemKind::Ntfs,
            "Windows",
            Some(60 * GIB),
            PartitionFlags {
                system: true,
                boot: true,
                ..PartitionFlags::default()
            },
        );
        let rec_start = c_start + 100 * GIB;
        let mut rec = part(
            3,
            rec_start,
            850 * MIB,
            FileSystemKind::Ntfs,
            "Recovery",
            Some(600 * MIB),
            PartitionFlags {
                recovery: true,
                hidden: true,
                ..PartitionFlags::default()
            },
        );
        rec.safety.winre_registered = true;
        let d_start = rec_start + 850 * MIB;
        let d = part(
            4,
            d_start,
            100 * GIB,
            FileSystemKind::Ntfs,
            "Data",
            Some(20 * GIB),
            PartitionFlags::default(),
        );
        let unalloc_start = d_start + 100 * GIB;
        DiskLayout::new(
            gpt_disk(),
            vec![
                LayoutItem::Partition(esp),
                LayoutItem::Partition(c),
                LayoutItem::Partition(rec),
                LayoutItem::Partition(d),
                LayoutItem::Unallocated {
                    start: unalloc_start,
                    length: 50 * GIB,
                },
            ],
        )
    }

    fn assert_no_overlap_and_conserved(base: &DiskLayout, virt: &VirtualDiskLayout) {
        let items = &virt.layout.items;
        for w in items.windows(2) {
            assert_eq!(w[0].end(), Some(w[1].start()), "gap/overlap between {w:?}");
        }
        let base_total: u64 = base.items.iter().map(LayoutItem::length).sum();
        let virt_total: u64 = items.iter().map(LayoutItem::length).sum();
        assert_eq!(base_total, virt_total);
    }

    #[test]
    fn shrink_validates_online_vs_preos_and_cluster_alignment() {
        let base = standard_layout();
        let d = base.partitions().nth(3).unwrap().clone();
        let d_ref = PartitionRef::from_partition(0, &d);
        let mut config = PlannerConfig::default();
        config.constraints.insert(
            d_ref,
            PartitionConstraints {
                cluster_size_bytes: Some(2 * MIB),
                min_online_size_bytes: Some(50 * GIB),
                min_preos_size_bytes: Some(30 * GIB),
            },
        );

        let mut q = OperationQueue::new(base.clone(), config.clone());
        // Unaligned to 2 MiB cluster multiple.
        let err = q
            .push(Operation::Shrink {
                disk: 0,
                part: d_ref,
                new_size: 80 * GIB + MIB,
                space_before: 0,
                space_after: 20 * GIB - MIB,
            })
            .unwrap_err();
        assert!(matches!(err, PlanError::UnalignedValue { alignment, .. } if alignment == 2 * MIB));

        // Between Pre-OS min (30 GiB) and online min (50 GiB): rejected online.
        let err = q
            .push(Operation::Shrink {
                disk: 0,
                part: d_ref,
                new_size: 40 * GIB,
                space_before: 20 * GIB,
                space_after: 40 * GIB,
            })
            .unwrap_err();
        assert!(matches!(
            err,
            PlanError::BelowMinimumSize {
                min_online,
                min_preos,
                ..
            } if min_online == 50 * GIB && min_preos == 30 * GIB
        ));

        // Allowed when Pre-OS shrink minimum is enabled; split before/after works.
        config.allow_preos_shrink_min = true;
        let mut q_preos = OperationQueue::new(base.clone(), config);
        q_preos
            .push(Operation::Shrink {
                disk: 0,
                part: d_ref,
                new_size: 40 * GIB,
                space_before: 20 * GIB,
                space_after: 40 * GIB,
            })
            .unwrap();
        assert_no_overlap_and_conserved(&base, q_preos.virtual_layout());
        let d_after = q_preos
            .virtual_layout()
            .layout
            .partitions()
            .find(|p| p.gpt_unique_guid == d.gpt_unique_guid)
            .unwrap();
        assert_eq!(d_after.start_bytes, d.start_bytes + 20 * GIB);
        assert_eq!(d_after.size_bytes, 40 * GIB);
        assert_eq!(d_after.free_bytes, Some(20 * GIB));
        assert!(matches!(
            q_preos
                .virtual_layout()
                .items
                .iter()
                .find(|i| matches!(&i.item, LayoutItem::Partition(p) if p.gpt_unique_guid == d.gpt_unique_guid))
                .unwrap()
                .change,
            ItemChangeKind::MovedAndResized { .. }
        ));
    }

    #[test]
    fn extend_c_past_recovery_and_d_shifts_barriers_without_overlap() {
        let base = standard_layout();
        let c = base.partitions().nth(1).unwrap().clone();
        let rec = base.partitions().nth(2).unwrap().clone();
        let d = base.partitions().nth(3).unwrap().clone();
        let gap = match base.items[4] {
            LayoutItem::Unallocated { start, length } => UnallocatedRange { start, length },
            _ => unreachable!(),
        };

        let mut q = OperationQueue::new(base.clone(), PlannerConfig::default());
        let c_ref = PartitionRef::from_partition(0, &c);
        let max_c = compute_max_extend_size(&base.disk, &c, &base, MIB, None).unwrap();
        assert_eq!(max_c, 150 * GIB);

        q.push(Operation::Extend {
            disk: 0,
            part: c_ref,
            new_size: 130 * GIB,
            unallocated_sources: vec![gap],
        })
        .unwrap();

        let vl = q.virtual_layout();
        assert_no_overlap_and_conserved(&base, vl);
        let c_after = vl
            .layout
            .partitions()
            .find(|p| p.gpt_unique_guid == c.gpt_unique_guid)
            .unwrap();
        let rec_after = vl
            .layout
            .partitions()
            .find(|p| p.gpt_unique_guid == rec.gpt_unique_guid)
            .unwrap();
        let d_after = vl
            .layout
            .partitions()
            .find(|p| p.gpt_unique_guid == d.gpt_unique_guid)
            .unwrap();
        assert_eq!(c_after.size_bytes, 130 * GIB);
        assert_eq!(rec_after.start_bytes, rec.start_bytes + 30 * GIB);
        assert_eq!(d_after.start_bytes, d.start_bytes + 30 * GIB);
    }

    #[test]
    fn extend_enforces_mbr_2_tib_limit() {
        let mut disk = gpt_disk();
        disk.partition_style = PartitionStyle::Mbr;
        disk.id = DiskId::MbrSignature(0xdead_beef);
        disk.capacity_bytes = 3 * 1024 * GIB;

        let p = PartitionInfo {
            start_bytes: MIB,
            size_bytes: 2 * 1024 * GIB - 10 * MIB,
            gpt_type_guid: None,
            gpt_unique_guid: None,
            mbr_type_id: Some(0x07),
            gpt_name: None,
            mount_paths: Vec::new(),
            label: Some("Big".to_owned()),
            filesystem: FileSystemKind::Ntfs,
            used_bytes: Some(100 * GIB),
            free_bytes: Some(2 * 1024 * GIB - 10 * MIB - 100 * GIB),
            flags: PartitionFlags::default(),
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        };
        let gap = UnallocatedRange {
            start: MIB + p.size_bytes,
            length: 100 * GIB,
        };
        let base = DiskLayout::new(
            disk.clone(),
            vec![
                LayoutItem::Partition(p.clone()),
                LayoutItem::Unallocated {
                    start: gap.start,
                    length: gap.length,
                },
            ],
        );

        let max_size = compute_max_extend_size(&disk, &p, &base, MIB, None).unwrap();
        assert_eq!(max_size, align_down(MBR_MAX_PARTITION_BYTES, MIB).unwrap());

        let mut q = OperationQueue::new(base, PlannerConfig::default());
        let err = q
            .push(Operation::Extend {
                disk: 0,
                part: PartitionRef::from_partition(0, &p),
                new_size: 2 * 1024 * GIB,
                unallocated_sources: vec![gap],
            })
            .unwrap_err();
        assert!(matches!(err, PlanError::ExceedsMbrLimit { .. }));
    }

    #[test]
    fn merge_protects_sources_checks_margin_auto_extends_and_dedups_folder() {
        let base = standard_layout();
        let c = base.partitions().nth(1).unwrap().clone();
        let rec = base.partitions().nth(2).unwrap().clone();
        let d = base.partitions().nth(3).unwrap().clone();
        let c_ref = PartitionRef::from_partition(0, &c);
        let rec_ref = PartitionRef::from_partition(0, &rec);
        let d_ref = PartitionRef::from_partition(0, &d);

        // Protected source (system C: or WinRE Recovery) cannot be merge source (FR-MRG-5).
        let mut q = OperationQueue::new(base.clone(), PlannerConfig::default());
        assert!(matches!(
            q.push(Operation::Merge {
                disk: 0,
                target: d_ref,
                unallocated_sources: Vec::new(),
                source_part: Some(c_ref),
                folder_name: None,
            })
            .unwrap_err(),
            PlanError::OperationBlocked(b) if b.contains(&BlockerReason::SystemOrBootPartition)
        ));
        assert!(matches!(
            q.push(Operation::Merge {
                disk: 0,
                target: d_ref,
                unallocated_sources: Vec::new(),
                source_part: Some(rec_ref),
                folder_name: None,
            })
            .unwrap_err(),
            PlanError::OperationBlocked(b) if b.contains(&BlockerReason::WinReRecoveryPartition)
        ));

        // Merge D: into C: (C: is allowed as target even though system/boot).
        q.push(Operation::Merge {
            disk: 0,
            target: c_ref,
            unallocated_sources: Vec::new(),
            source_part: Some(d_ref),
            folder_name: None,
        })
        .unwrap();
        assert_no_overlap_and_conserved(&base, q.virtual_layout());
        assert_eq!(
            q.entries()[0].resolved_folder_name.as_deref(),
            Some("Merged_Data")
        );
        assert_eq!(q.virtual_layout().deleted_partitions.len(), 1);
        assert_eq!(
            q.virtual_layout().deleted_partitions[0].gpt_unique_guid,
            d.gpt_unique_guid
        );
        let c_after = q
            .virtual_layout()
            .layout
            .partitions()
            .find(|p| p.gpt_unique_guid == c.gpt_unique_guid)
            .unwrap();
        assert_eq!(c_after.size_bytes, 200 * GIB);
        assert_eq!(c_after.used_bytes, Some(80 * GIB));

        // Margin check + auto-extend: C: has 10 GiB free, D: uses 20 GiB -> needs 21 GiB (5% margin).
        let mut tight = standard_layout();
        if let LayoutItem::Partition(p) = &mut tight.items[1] {
            p.used_bytes = Some(90 * GIB);
            p.free_bytes = Some(10 * GIB);
        }
        let mut q_tight = OperationQueue::new(tight.clone(), PlannerConfig::default());
        assert!(matches!(
            q_tight
                .push(Operation::Merge {
                    disk: 0,
                    target: c_ref,
                    unallocated_sources: Vec::new(),
                    source_part: Some(d_ref),
                    folder_name: Some("FromD".to_owned()),
                })
                .unwrap_err(),
            PlanError::InsufficientTargetSpace { .. }
        ));

        let auto_cfg = PlannerConfig {
            allow_auto_extend_for_merge: true,
            ..PlannerConfig::default()
        };
        let mut q_auto = OperationQueue::new(tight.clone(), auto_cfg);
        q_auto
            .push(Operation::Merge {
                disk: 0,
                target: c_ref,
                unallocated_sources: Vec::new(),
                source_part: Some(d_ref),
                folder_name: Some("FromD".to_owned()),
            })
            .unwrap();
        assert_eq!(q_auto.entries()[0].auto_extended_bytes, 11 * GIB);
        assert_no_overlap_and_conserved(&tight, q_auto.virtual_layout());

        // Duplicate folder name resolution with two source partitions.
        let mut two_src = standard_layout();
        let unalloc_start = two_src.items[4].start();
        two_src.items.pop();
        let e = part(
            5,
            unalloc_start,
            20 * GIB,
            FileSystemKind::Ntfs,
            "Data",
            Some(2 * GIB),
            PartitionFlags::default(),
        );
        two_src.items.push(LayoutItem::Partition(e.clone()));
        two_src.items.push(LayoutItem::Unallocated {
            start: unalloc_start + 20 * GIB,
            length: 30 * GIB,
        });
        let e_ref = PartitionRef::from_partition(0, &e);
        let mut q_dup = OperationQueue::new(two_src, PlannerConfig::default());
        q_dup
            .push(Operation::Merge {
                disk: 0,
                target: c_ref,
                unallocated_sources: Vec::new(),
                source_part: Some(d_ref),
                folder_name: None,
            })
            .unwrap();
        q_dup
            .push(Operation::Merge {
                disk: 0,
                target: c_ref,
                unallocated_sources: Vec::new(),
                source_part: Some(e_ref),
                folder_name: None,
            })
            .unwrap();
        assert_eq!(
            q_dup.entries()[0].resolved_folder_name.as_deref(),
            Some("Merged_Data")
        );
        assert_eq!(
            q_dup.entries()[1].resolved_folder_name.as_deref(),
            Some("Merged_Data_2")
        );
    }

    #[test]
    fn move_allows_non_ntfs_adjacent_only_and_rejects_jump_over_barrier() {
        let disk = gpt_disk();
        let fat = part(
            9,
            100 * MIB,
            500 * MIB,
            FileSystemKind::Fat32,
            "FAT",
            Some(100 * MIB),
            PartitionFlags::default(),
        );
        let barrier = part(
            10,
            600 * MIB,
            100 * MIB,
            FileSystemKind::Ntfs,
            "Barrier",
            Some(10 * MIB),
            PartitionFlags::default(),
        );
        let base = DiskLayout::new(
            disk,
            vec![
                LayoutItem::Unallocated {
                    start: MIB,
                    length: 99 * MIB,
                },
                LayoutItem::Partition(fat.clone()),
                LayoutItem::Partition(barrier),
                LayoutItem::Unallocated {
                    start: 700 * MIB,
                    length: 500 * MIB,
                },
            ],
        );
        let mut q = OperationQueue::new(base.clone(), PlannerConfig::default());
        let fat_ref = PartitionRef::from_partition(0, &fat);

        // Moving past barrier is rejected.
        assert_eq!(
            q.push(Operation::Move {
                disk: 0,
                part: fat_ref,
                new_start: 700 * MIB,
            })
            .unwrap_err(),
            PlanError::MoveTargetNotAdjacentOrBlocked
        );

        // Moving left into adjacent unallocated keeps size fixed.
        q.push(Operation::Move {
            disk: 0,
            part: fat_ref,
            new_start: 50 * MIB,
        })
        .unwrap();
        assert_no_overlap_and_conserved(&base, q.virtual_layout());
        let moved = q.virtual_layout().layout.partitions().next().unwrap();
        assert_eq!(moved.start_bytes, 50 * MIB);
        assert_eq!(moved.size_bytes, 500 * MIB);
    }

    #[test]
    fn undo_redo_clear_and_remove_at_replay_mark_dependents_invalid() {
        let base = standard_layout();
        let c = base.partitions().nth(1).unwrap().clone();
        let d = base.partitions().nth(3).unwrap().clone();
        let c_ref = PartitionRef::from_partition(0, &c);
        let d_ref = PartitionRef::from_partition(0, &d);

        let mut q = OperationQueue::new(base.clone(), PlannerConfig::default());
        // Op 0: Shrink D: right by 40 GiB (creating 40 GiB more gap -> total 90 GiB at end).
        q.push(Operation::Shrink {
            disk: 0,
            part: d_ref,
            new_size: 60 * GIB,
            space_before: 0,
            space_after: 40 * GIB,
        })
        .unwrap();
        let new_gap = match q.virtual_layout().layout.items[4] {
            LayoutItem::Unallocated { start, length } => UnallocatedRange { start, length },
            _ => unreachable!(),
        };
        assert_eq!(new_gap.length, 90 * GIB);

        // Op 1: Extend C: by 80 GiB (depends on the freed 40 GiB from Op 0).
        q.push(Operation::Extend {
            disk: 0,
            part: c_ref,
            new_size: 180 * GIB,
            unallocated_sources: vec![new_gap],
        })
        .unwrap();
        assert!(!q.has_invalid());

        // Removing Op 0 invalidates Op 1 during replay.
        let removed = q.remove_at(0).unwrap();
        assert!(matches!(removed, Operation::Shrink { .. }));
        assert!(q.has_invalid());
        assert!(matches!(
            q.entries()[0].status,
            OperationStatus::Invalid(PlanError::UnallocatedSourceNotFound { .. })
        ));

        // Undo restores Op 0 + Op 1 as valid; redo removes Op 0 again.
        assert!(q.undo());
        assert_eq!(q.entries().len(), 2);
        assert!(!q.has_invalid());
        assert!(q.redo());
        assert_eq!(q.entries().len(), 1);
        assert!(q.has_invalid());

        q.clear();
        assert!(q.entries().is_empty());
        assert_eq!(q.virtual_layout().layout, base);
        assert_eq!(q.base_fingerprint(), LayoutFingerprint::from_layout(&base));
    }

    #[test]
    fn operations_round_trip_through_json() {
        let base = standard_layout();
        let d = base.partitions().nth(3).unwrap().clone();
        let op = Operation::Shrink {
            disk: 0,
            part: PartitionRef::from_partition(0, &d),
            new_size: 80 * GIB,
            space_before: 10 * GIB,
            space_after: 10 * GIB,
        };
        let json = serde_json::to_string(&op).unwrap();
        let decoded: Operation = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, op);
    }
}
