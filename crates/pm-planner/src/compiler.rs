use std::collections::{BTreeMap, BTreeSet};

use pm_model::{
    DiskInfo, DiskLayout, LayoutFingerprint, LayoutItem, MBR_MAX_PARTITION_BYTES, PartitionInfo,
    PartitionStyle, WarningReason, align_down, align_up, evaluate_partition_capabilities,
};
use serde::{Deserialize, Serialize};

use crate::queue::{
    OperationQueue, SimItem, coalesce_unallocated, constraints_for, current_disk_layout,
    find_partition, merge_required_space, order_unallocated_sources, resolve_alignment,
    resolve_folder_name, shift_item_offset, validate_unallocated_sources,
};
use crate::types::{
    Operation, OperationStatus, PartitionRef, PlanError, PlannerConfig, UnallocatedRange,
};

/// Default sequential copy/move throughput used for duration estimates (200 MiB/s).
pub const DEFAULT_ESTIMATED_BYTES_PER_SEC: u64 = 200 * 1024 * 1024;

/// Verification hash mode for merge file transfers (`FR-MRG-3`, `F-10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HashMode {
    #[default]
    Full,
    Sampling,
}

/// Post-move fixup kinds required by Windows / firmware (§9.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FixupKind {
    HiddenSectors,
    MbrBcd,
    MbrMountedDevices,
    WinRe,
    EspBcdboot,
    MbrActiveVbr,
    VerifyGptGuid,
}

/// Verification step kinds emitted after mutating or moving partitions (`FR-SAFE-7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VerifyKind {
    NtfsVolume,
    MovedPartition,
    MergedData,
}

/// Low-level execution primitive compiled from user operations (§8).
///
/// All partition targets use `(disk_number, unique_guid, start_bytes)` — never
/// drive letters (`FR-PRE-6`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Primitive {
    ShrinkNtfsEnd {
        target: PartitionRef,
        new_size: u64,
    },
    GrowNtfsEnd {
        target: PartitionRef,
        new_size: u64,
    },
    MoveRaw {
        target: PartitionRef,
        old_start: u64,
        new_start: u64,
        length: u64,
        is_non_ntfs: bool,
    },
    DeletePartition {
        target: PartitionRef,
    },
    TransferFiles {
        source: PartitionRef,
        target: PartitionRef,
        dest_folder: String,
        hash_mode: HashMode,
    },
    Fixup {
        kind: FixupKind,
        target: PartitionRef,
    },
    Verify {
        target: PartitionRef,
        kind: VerifyKind,
    },
}

/// Execution mode required for a compiled plan (`FR-Q-5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionMode {
    Online,
    PreOs,
}

/// High-risk operations that require a prominent red banner in Dialog Apply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HighRiskWarning {
    MoveSystemOrBootPartition { target: PartitionRef },
    MoveEspPartition { target: PartitionRef },
    MoveWinReRecoveryPartition { target: PartitionRef },
    MoveMbrBootOrActivePartition { target: PartitionRef },
}

impl HighRiskWarning {
    /// Stable localization key for UI translation via `@tr()`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MoveSystemOrBootPartition { .. } => "high_risk.move_system_or_boot",
            Self::MoveEspPartition { .. } => "high_risk.move_esp",
            Self::MoveWinReRecoveryPartition { .. } => "high_risk.move_winre_recovery",
            Self::MoveMbrBootOrActivePartition { .. } => "high_risk.move_mbr_boot_or_active",
        }
    }
}

/// Options controlling compilation, execution mode, and estimates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompileOptions {
    /// When `false` (default, `FR-Q-5`), any single Pre-OS primitive promotes
    /// the entire plan to `ExecutionMode::PreOs`.
    pub run_online_first: bool,
    pub merge_hash_mode: HashMode,
    pub estimated_bytes_per_sec: u64,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            run_online_first: false,
            merge_hash_mode: HashMode::Full,
            estimated_bytes_per_sec: DEFAULT_ESTIMATED_BYTES_PER_SEC,
        }
    }
}

/// Rough I/O volume and duration estimate for Dialog Apply (`FR-Q-3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PlanEstimate {
    pub bytes_moved: u64,
    pub bytes_copied: u64,
    pub total_io_bytes: u64,
    pub estimated_duration_secs: u64,
}

/// Compiled sequence of primitives, execution mode, warnings, and estimates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledPlan {
    pub base_fingerprint: LayoutFingerprint,
    pub mode: ExecutionMode,
    pub online_prefix_len: usize,
    pub primitives: Vec<Primitive>,
    pub warnings: Vec<WarningReason>,
    pub high_risk_warnings: Vec<HighRiskWarning>,
    pub estimate: PlanEstimate,
    pub final_layout: DiskLayout,
}

struct CompilerState<'a> {
    disk: &'a DiskInfo,
    config: &'a PlannerConfig,
    options: CompileOptions,
    items: Vec<SimItem>,
    used_folders: BTreeMap<usize, BTreeSet<String>>,
    primitives: Vec<Primitive>,
    primitive_needs_preos: Vec<bool>,
    warnings: Vec<WarningReason>,
    high_risk_warnings: Vec<HighRiskWarning>,
    bytes_moved: u64,
    bytes_copied: u64,
}

/// Compiles all valid operations in `queue` into an optimized primitive plan.
///
/// Fails if any queued operation is currently invalid (`OperationStatus::Invalid`).
pub fn compile_plan(
    queue: &OperationQueue,
    options: CompileOptions,
) -> Result<CompiledPlan, PlanError> {
    if let Some(invalid) = queue.entries().iter().find_map(|e| match &e.status {
        OperationStatus::Invalid(err) => Some(err.clone()),
        OperationStatus::Valid => None,
    }) {
        return Err(invalid);
    }

    let base = queue.base_snapshot();
    let mut items: Vec<SimItem> = base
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

    let mut state = CompilerState {
        disk: &base.disk,
        config: queue.config(),
        options,
        items,
        used_folders: BTreeMap::new(),
        primitives: Vec::new(),
        primitive_needs_preos: Vec::new(),
        warnings: Vec::new(),
        high_risk_warnings: Vec::new(),
        bytes_moved: 0,
        bytes_copied: 0,
    };

    for entry in queue.entries() {
        state.compile_operation(&entry.operation)?;
    }

    let any_preos = state.primitive_needs_preos.iter().any(|&p| p);
    let (mode, online_prefix_len) = if any_preos {
        let prefix = if options.run_online_first {
            state
                .primitive_needs_preos
                .iter()
                .take_while(|&&p| !p)
                .count()
        } else {
            0
        };
        (ExecutionMode::PreOs, prefix)
    } else {
        (ExecutionMode::Online, state.primitives.len())
    };

    let total_io_bytes = state.bytes_moved.saturating_add(state.bytes_copied);
    let bps = options.estimated_bytes_per_sec.max(1);
    let estimated_duration_secs = total_io_bytes.div_ceil(bps);

    Ok(CompiledPlan {
        base_fingerprint: queue.base_fingerprint(),
        mode,
        online_prefix_len,
        primitives: state.primitives,
        warnings: state.warnings,
        high_risk_warnings: state.high_risk_warnings,
        estimate: PlanEstimate {
            bytes_moved: state.bytes_moved,
            bytes_copied: state.bytes_copied,
            total_io_bytes,
            estimated_duration_secs,
        },
        final_layout: current_disk_layout(state.disk, &state.items),
    })
}

impl CompilerState<'_> {
    fn emit(&mut self, primitive: Primitive, needs_preos: bool) {
        self.primitives.push(primitive);
        self.primitive_needs_preos.push(needs_preos);
    }

    fn record_warnings(&mut self, part: &PartitionInfo) {
        let layout = current_disk_layout(self.disk, &self.items);
        let caps = evaluate_partition_capabilities(self.disk, part, &layout);
        for w in caps.warnings {
            if !self.warnings.contains(&w) {
                self.warnings.push(w);
            }
        }
    }

    fn record_high_risk(&mut self, warning: HighRiskWarning) {
        if !self.high_risk_warnings.contains(&warning) {
            self.high_risk_warnings.push(warning);
        }
    }

    fn compile_operation(&mut self, op: &Operation) -> Result<(), PlanError> {
        match op {
            Operation::Shrink {
                disk,
                part,
                new_size,
                space_before,
                space_after,
            } => {
                if *disk != self.disk.number {
                    return Err(PlanError::DiskMismatch {
                        expected: self.disk.number,
                        requested: *disk,
                    });
                }
                self.compile_shrink(part, *new_size, *space_before, *space_after)
            }
            Operation::Extend {
                disk,
                part,
                new_size,
                unallocated_sources,
            } => {
                if *disk != self.disk.number {
                    return Err(PlanError::DiskMismatch {
                        expected: self.disk.number,
                        requested: *disk,
                    });
                }
                self.compile_extend(part, *new_size, unallocated_sources)
            }
            Operation::Merge {
                disk,
                target,
                unallocated_sources,
                source_part,
                folder_name,
            } => {
                if *disk != self.disk.number {
                    return Err(PlanError::DiskMismatch {
                        expected: self.disk.number,
                        requested: *disk,
                    });
                }
                self.compile_merge(
                    target,
                    unallocated_sources,
                    source_part.as_ref(),
                    folder_name.as_deref(),
                )
            }
            Operation::Move {
                disk,
                part,
                new_start,
            } => {
                if *disk != self.disk.number {
                    return Err(PlanError::DiskMismatch {
                        expected: self.disk.number,
                        requested: *disk,
                    });
                }
                self.compile_move(part, *new_start)
            }
        }
    }

    fn compile_shrink(
        &mut self,
        part_ref: &PartitionRef,
        new_size: u64,
        space_before: u64,
        space_after: u64,
    ) -> Result<(), PlanError> {
        let idx = find_partition(&self.items, self.disk.number, part_ref)
            .ok_or(PlanError::PartitionNotFound)?;
        let old_part = match &self.items[idx].item {
            LayoutItem::Partition(p) => p.clone(),
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let constraints = constraints_for(self.config, part_ref, &old_part);
        let below_online_min = constraints
            .min_online_size_bytes
            .is_some_and(|min_on| new_size < min_on);
        let shrink_needs_preos = self.config.allow_preos_shrink_min
            || below_online_min
            || old_part.safety.pagefile_present
            || old_part.safety.hiberfil_present;

        self.record_warnings(&old_part);

        let old_ref = PartitionRef::from_partition(self.disk.number, &old_part);
        self.emit(
            Primitive::ShrinkNtfsEnd {
                target: old_ref,
                new_size,
            },
            shrink_needs_preos,
        );

        let new_start = old_part
            .start_bytes
            .checked_add(space_before)
            .ok_or(PlanError::ArithmeticOverflow)?;
        let new_end = new_start
            .checked_add(new_size)
            .ok_or(PlanError::ArithmeticOverflow)?;

        // First shrink partition size in-place from the right so the freed space becomes unallocated.
        let mut shrunk = old_part.clone();
        shrunk.size_bytes = new_size;
        if let Some(used) = old_part.used_bytes {
            shrunk.free_bytes = new_size.checked_sub(used);
        }
        let origin_idx = self.items[idx].origin_idx;
        let merged_folder = self.items[idx].merged_folder.clone();
        let right_freed = space_before
            .checked_add(space_after)
            .ok_or(PlanError::ArithmeticOverflow)?;
        let shrunk_end = old_part
            .start_bytes
            .checked_add(new_size)
            .ok_or(PlanError::ArithmeticOverflow)?;

        let mut replacement = vec![SimItem {
            item: LayoutItem::Partition(shrunk.clone()),
            origin_idx,
            merged_folder,
        }];
        if right_freed > 0 {
            replacement.push(SimItem {
                item: LayoutItem::Unallocated {
                    start: shrunk_end,
                    length: right_freed,
                },
                origin_idx: None,
                merged_folder: None,
            });
        }
        self.items.splice(idx..=idx, replacement);
        coalesce_unallocated(&mut self.items);

        if space_before > 0 {
            let cur_idx = find_partition(&self.items, self.disk.number, &old_ref)
                .ok_or(PlanError::PartitionNotFound)?;
            self.emit_move_raw(cur_idx, new_start)?;
            // Re-split left/right unallocated cleanly matches [old_start..new_start] + [new_end..].
            let _ = new_end;
        } else {
            self.emit(
                Primitive::Verify {
                    target: PartitionRef::from_partition(self.disk.number, &shrunk),
                    kind: VerifyKind::NtfsVolume,
                },
                shrink_needs_preos,
            );
        }
        Ok(())
    }

    fn compile_move(&mut self, part_ref: &PartitionRef, new_start: u64) -> Result<(), PlanError> {
        let idx = find_partition(&self.items, self.disk.number, part_ref)
            .ok_or(PlanError::PartitionNotFound)?;
        self.emit_move_raw(idx, new_start)
    }

    fn compile_extend(
        &mut self,
        part_ref: &PartitionRef,
        new_size: u64,
        sources: &[UnallocatedRange],
    ) -> Result<(), PlanError> {
        let target_idx = find_partition(&self.items, self.disk.number, part_ref)
            .ok_or(PlanError::PartitionNotFound)?;
        let target = match &self.items[target_idx].item {
            LayoutItem::Partition(p) => p.clone(),
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let constraints = constraints_for(self.config, part_ref, &target);
        let eff = resolve_alignment(self.config.alignment_bytes, constraints.cluster_size_bytes)?;
        let validated = validate_unallocated_sources(&self.items, sources)?;
        let delta =
            new_size
                .checked_sub(target.size_bytes)
                .ok_or(PlanError::InvalidExtendSize {
                    current: target.size_bytes,
                    requested: new_size,
                })?;

        self.absorb_with_primitives(target_idx, &validated, delta, eff, None)?;
        Ok(())
    }

    fn compile_merge(
        &mut self,
        target_ref: &PartitionRef,
        sources: &[UnallocatedRange],
        source_part_ref: Option<&PartitionRef>,
        folder_name: Option<&str>,
    ) -> Result<(), PlanError> {
        let mut target_idx = find_partition(&self.items, self.disk.number, target_ref)
            .ok_or(PlanError::PartitionNotFound)?;
        let target = match &self.items[target_idx].item {
            LayoutItem::Partition(p) => p.clone(),
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let constraints = constraints_for(self.config, target_ref, &target);
        let eff = resolve_alignment(self.config.alignment_bytes, constraints.cluster_size_bytes)?;
        let validated_sources = if sources.is_empty() {
            Vec::new()
        } else {
            validate_unallocated_sources(&self.items, sources)?
        };

        let Some(src_ref) = source_part_ref else {
            let mut total_take = 0u64;
            for r in &validated_sources {
                let aligned = align_down(r.length, eff).ok_or(PlanError::InvalidAlignment)?;
                total_take = total_take
                    .checked_add(aligned)
                    .ok_or(PlanError::ArithmeticOverflow)?;
            }
            self.absorb_with_primitives(target_idx, &validated_sources, total_take, eff, None)?;
            return Ok(());
        };

        let mut source_idx = find_partition(&self.items, self.disk.number, src_ref)
            .ok_or(PlanError::PartitionNotFound)?;
        let source = match &self.items[source_idx].item {
            LayoutItem::Partition(p) => p.clone(),
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let source_used = source.used_bytes.ok_or(PlanError::MissingVolumeSpaceInfo)?;
        let mut target_free = target.free_bytes.ok_or(PlanError::MissingVolumeSpaceInfo)?;
        let required =
            merge_required_space(source_used, self.config).ok_or(PlanError::ArithmeticOverflow)?;

        let target_key = self.items[target_idx].origin_idx.unwrap_or(target_idx);
        let resolved_folder = resolve_folder_name(
            folder_name,
            source.label.as_deref(),
            self.used_folders.entry(target_key).or_default(),
        )?;

        self.record_warnings(&target);
        self.record_warnings(&source);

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
                target_idx = self.absorb_with_primitives(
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

        if target_free < required && self.config.allow_auto_extend_for_merge {
            let needed = required - target_free;
            let extra_sources: Vec<UnallocatedRange> = self
                .items
                .iter()
                .filter_map(|s| match s.item {
                    LayoutItem::Unallocated { start, length } if length >= eff => {
                        Some(UnallocatedRange { start, length })
                    }
                    _ => None,
                })
                .collect();
            let take = align_up(needed, eff).ok_or(PlanError::ArithmeticOverflow)?;
            target_idx = self.absorb_with_primitives(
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
        }

        let current_target = match &self.items[target_idx].item {
            LayoutItem::Partition(p) => p.clone(),
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let current_source = match &self.items[source_idx].item {
            LayoutItem::Partition(p) => p.clone(),
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let cur_target_ref = PartitionRef::from_partition(self.disk.number, &current_target);
        let cur_source_ref = PartitionRef::from_partition(self.disk.number, &current_source);
        let transfer_needs_preos = current_target.safety.pagefile_present
            || current_target.safety.hiberfil_present
            || current_source.safety.pagefile_present
            || current_source.safety.hiberfil_present;

        // Mandatory FR-MRG-3 order: TransferFiles -> Verify -> DeletePartition -> Move/Grow.
        self.emit(
            Primitive::TransferFiles {
                source: cur_source_ref,
                target: cur_target_ref,
                dest_folder: resolved_folder.clone(),
                hash_mode: self.options.merge_hash_mode,
            },
            transfer_needs_preos,
        );
        self.bytes_copied = self.bytes_copied.saturating_add(source_used);
        self.emit(
            Primitive::Verify {
                target: cur_target_ref,
                kind: VerifyKind::MergedData,
            },
            transfer_needs_preos,
        );

        if let LayoutItem::Partition(t) = &mut self.items[target_idx].item {
            let new_used = t
                .used_bytes
                .unwrap_or(0)
                .checked_add(source_used)
                .ok_or(PlanError::ArithmeticOverflow)?;
            t.used_bytes = Some(new_used);
            t.free_bytes = target_free.checked_sub(source_used);
        }
        self.items[target_idx].merged_folder = Some(resolved_folder);

        let (freed_start, freed_len) = (current_source.start_bytes, current_source.size_bytes);
        let target_size_now = match &self.items[target_idx].item {
            LayoutItem::Partition(t) => t.size_bytes,
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let absorb_len = align_down(freed_len, eff).ok_or(PlanError::InvalidAlignment)?;
        let final_size = target_size_now
            .checked_add(absorb_len)
            .ok_or(PlanError::ArithmeticOverflow)?;
        if self.disk.partition_style == PartitionStyle::Mbr && final_size > MBR_MAX_PARTITION_BYTES
        {
            return Err(PlanError::ExceedsMbrLimit {
                requested: final_size,
                max: MBR_MAX_PARTITION_BYTES,
            });
        }

        self.emit(
            Primitive::DeletePartition {
                target: cur_source_ref,
            },
            transfer_needs_preos,
        );

        self.items[source_idx] = SimItem {
            item: LayoutItem::Unallocated {
                start: freed_start,
                length: freed_len,
            },
            origin_idx: None,
            merged_folder: None,
        };
        let target_origin = self.items[target_idx].origin_idx;
        let target_start = self.items[target_idx].item.start();
        coalesce_unallocated(&mut self.items);

        if absorb_len > 0 {
            let updated_target_idx = self
                .items
                .iter()
                .position(|s| {
                    matches!(&s.item, LayoutItem::Partition(p) if p.start_bytes == target_start)
                        && s.origin_idx == target_origin
                })
                .ok_or(PlanError::PartitionNotFound)?;
            let freed_range = UnallocatedRange {
                start: freed_start,
                length: freed_len,
            };
            self.absorb_with_primitives(updated_target_idx, &[freed_range], absorb_len, eff, None)?;
        }

        Ok(())
    }

    fn absorb_with_primitives(
        &mut self,
        mut target_idx: usize,
        sources: &[UnallocatedRange],
        delta: u64,
        eff_align: u64,
        mut tracked_idx: Option<&mut usize>,
    ) -> Result<usize, PlanError> {
        let target_end = self.items[target_idx]
            .item
            .end()
            .ok_or(PlanError::ArithmeticOverflow)?;
        let ordered = order_unallocated_sources(&self.items, target_idx, sources)?;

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

        for i in 0..plan.len() {
            let slice = plan[i];
            let t_start = self.items[target_idx].item.start();
            let t_end = self.items[target_idx]
                .item
                .end()
                .ok_or(PlanError::ArithmeticOverflow)?;
            let slice_end = slice.end().ok_or(PlanError::ArithmeticOverflow)?;

            let gap_idx = self
                .items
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

            let (gap_start, gap_len) = match self.items[gap_idx].item {
                LayoutItem::Unallocated { start, length } => (start, length),
                LayoutItem::Partition(_) => unreachable!(),
            };
            let gap_end = gap_start
                .checked_add(gap_len)
                .ok_or(PlanError::ArithmeticOverflow)?;
            let take = slice.length;

            if slice.start >= t_end {
                // Move barriers strictly in reverse order (rightmost first) to prevent any overlap.
                for b_idx in (target_idx + 1..gap_idx).rev() {
                    if matches!(self.items[b_idx].item, LayoutItem::Partition(_)) {
                        let old_s = self.items[b_idx].item.start();
                        let new_s = old_s
                            .checked_add(take)
                            .ok_or(PlanError::ArithmeticOverflow)?;
                        self.emit_move_raw_at_index(b_idx, new_s, Some((gap_start, gap_end)))?;
                    } else {
                        shift_item_offset(&mut self.items[b_idx].item, take, true)?;
                    }
                }
                for pending in plan.iter_mut().skip(i + 1) {
                    if pending.start >= t_end && pending.start < slice.start {
                        pending.start = pending
                            .start
                            .checked_add(take)
                            .ok_or(PlanError::ArithmeticOverflow)?;
                    }
                }
                // Remove consumed gap slice before growing target right.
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
                let old_len = self.items.len();
                self.items.splice(gap_idx..=gap_idx, gap_replacement);
                if let Some(src_idx) = tracked_idx.as_deref_mut()
                    && *src_idx > gap_idx
                {
                    *src_idx = (*src_idx + self.items.len()) - old_len;
                }
                self.emit_grow_end(target_idx, take)?;
            } else {
                // Move barriers strictly in forward order (leftmost first), then move target left, then grow.
                for b_idx in (gap_idx + 1)..target_idx {
                    if matches!(self.items[b_idx].item, LayoutItem::Partition(_)) {
                        let old_s = self.items[b_idx].item.start();
                        let new_s = old_s
                            .checked_sub(take)
                            .ok_or(PlanError::ArithmeticOverflow)?;
                        self.emit_move_raw_at_index(b_idx, new_s, Some((gap_start, gap_end)))?;
                    } else {
                        shift_item_offset(&mut self.items[b_idx].item, take, false)?;
                    }
                }
                for pending in plan.iter_mut().skip(i + 1) {
                    if pending.start >= slice_end && pending.start < t_start {
                        pending.start = pending
                            .start
                            .checked_sub(take)
                            .ok_or(PlanError::ArithmeticOverflow)?;
                    }
                }
                let target_new_start = self.items[target_idx]
                    .item
                    .start()
                    .checked_sub(take)
                    .ok_or(PlanError::ArithmeticOverflow)?;
                self.emit_move_raw_at_index(
                    target_idx,
                    target_new_start,
                    Some((gap_start, gap_end)),
                )?;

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
                let old_len = self.items.len();
                self.items.splice(gap_idx..=gap_idx, gap_replacement);
                let new_len = self.items.len();
                target_idx = (target_idx + new_len) - old_len;
                if let Some(src_idx) = tracked_idx.as_deref_mut()
                    && *src_idx > gap_idx
                {
                    *src_idx = (*src_idx + new_len) - old_len;
                }
                self.emit_grow_end(target_idx, take)?;
            }
        }

        let target_start_final = self.items[target_idx].item.start();
        let target_origin_final = self.items[target_idx].origin_idx;
        let tracked_identity = tracked_idx
            .as_deref()
            .map(|&si| (self.items[si].item.start(), self.items[si].origin_idx));

        coalesce_unallocated(&mut self.items);

        let new_target_idx = self
            .items
            .iter()
            .position(|s| {
                matches!(&s.item, LayoutItem::Partition(p) if p.start_bytes == target_start_final)
                    && s.origin_idx == target_origin_final
            })
            .ok_or(PlanError::PartitionNotFound)?;

        if let (Some(src_idx), Some((s_start, s_origin))) = (tracked_idx, tracked_identity) {
            *src_idx = self
                .items
                .iter()
                .position(|s| {
                    matches!(&s.item, LayoutItem::Partition(p) if p.start_bytes == s_start)
                        && s.origin_idx == s_origin
                })
                .ok_or(PlanError::PartitionNotFound)?;
        }

        Ok(new_target_idx)
    }

    fn emit_grow_end(&mut self, target_idx: usize, delta: u64) -> Result<(), PlanError> {
        let part = match &mut self.items[target_idx].item {
            LayoutItem::Partition(p) => p,
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let new_size = part
            .size_bytes
            .checked_add(delta)
            .ok_or(PlanError::ArithmeticOverflow)?;
        part.size_bytes = new_size;
        if let Some(free) = part.free_bytes {
            part.free_bytes = free.checked_add(delta);
        }
        let target_snapshot = part.clone();
        let target_ref = PartitionRef::from_partition(self.disk.number, &target_snapshot);
        let needs_preos =
            target_snapshot.safety.pagefile_present || target_snapshot.safety.hiberfil_present;
        self.record_warnings(&target_snapshot);
        self.emit(
            Primitive::GrowNtfsEnd {
                target: target_ref,
                new_size,
            },
            needs_preos,
        );
        self.emit(
            Primitive::Verify {
                target: target_ref,
                kind: VerifyKind::NtfsVolume,
            },
            needs_preos,
        );
        Ok(())
    }

    /// Emits `MoveRaw` for an adjacent-move operation, updating adjacent unallocated gaps.
    fn emit_move_raw(&mut self, idx: usize, new_start: u64) -> Result<(), PlanError> {
        let old_part = match &self.items[idx].item {
            LayoutItem::Partition(p) => p.clone(),
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let old_end = old_part.end_bytes().ok_or(PlanError::ArithmeticOverflow)?;
        let new_end = new_start
            .checked_add(old_part.size_bytes)
            .ok_or(PlanError::ArithmeticOverflow)?;

        self.emit_move_raw_at_index(idx, new_start, None)?;

        let (replace_start_idx, min_start) = if idx > 0 {
            if let LayoutItem::Unallocated { start, length } = self.items[idx - 1].item {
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

        let (replace_end_idx, max_end) = if idx + 1 < self.items.len() {
            if let LayoutItem::Unallocated { start, length } = self.items[idx + 1].item {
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

        let moved_item = self.items[idx].clone();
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
        replacement.push(moved_item);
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
        self.items
            .splice(replace_start_idx..=replace_end_idx, replacement);
        coalesce_unallocated(&mut self.items);
        Ok(())
    }

    /// Emits `MoveRaw` + mandatory fixups + verify for `self.items[idx]`, verifying
    /// the destination does not overlap any other partition.
    fn emit_move_raw_at_index(
        &mut self,
        idx: usize,
        new_start: u64,
        _reserved_gap: Option<(u64, u64)>,
    ) -> Result<(), PlanError> {
        let old_part = match &self.items[idx].item {
            LayoutItem::Partition(p) => p.clone(),
            LayoutItem::Unallocated { .. } => unreachable!(),
        };
        let new_end = new_start
            .checked_add(old_part.size_bytes)
            .ok_or(PlanError::ArithmeticOverflow)?;

        for (other_idx, other) in self.items.iter().enumerate() {
            if other_idx == idx {
                continue;
            }
            if let LayoutItem::Partition(op) = &other.item {
                let op_end = op.end_bytes().ok_or(PlanError::ArithmeticOverflow)?;
                if new_start < op_end && op.start_bytes < new_end {
                    return Err(PlanError::MoveTargetNotAdjacentOrBlocked);
                }
            }
        }

        let old_ref = PartitionRef::from_partition(self.disk.number, &old_part);
        let is_non_ntfs = !old_part.filesystem.is_ntfs();
        let needs_preos = old_part.flags.system
            || old_part.flags.boot
            || old_part.flags.esp
            || old_part.flags.msr
            || old_part.safety.winre_registered
            || old_part.safety.pagefile_present
            || old_part.safety.hiberfil_present;

        self.record_warnings(&old_part);
        if old_part.flags.system || old_part.flags.boot {
            self.record_high_risk(HighRiskWarning::MoveSystemOrBootPartition { target: old_ref });
        }
        if old_part.flags.esp {
            self.record_high_risk(HighRiskWarning::MoveEspPartition { target: old_ref });
        }
        if old_part.safety.winre_registered {
            self.record_high_risk(HighRiskWarning::MoveWinReRecoveryPartition { target: old_ref });
        }
        if self.disk.partition_style == PartitionStyle::Mbr
            && (old_part.flags.system || old_part.flags.boot || old_part.flags.active)
        {
            self.record_high_risk(HighRiskWarning::MoveMbrBootOrActivePartition {
                target: old_ref,
            });
        }

        self.emit(
            Primitive::MoveRaw {
                target: old_ref,
                old_start: old_part.start_bytes,
                new_start,
                length: old_part.size_bytes,
                is_non_ntfs,
            },
            needs_preos,
        );
        self.bytes_moved = self.bytes_moved.saturating_add(old_part.size_bytes);

        if let LayoutItem::Partition(p) = &mut self.items[idx].item {
            p.start_bytes = new_start;
        }
        let new_ref = PartitionRef {
            disk_number: self.disk.number,
            unique_guid: old_part.gpt_unique_guid,
            start_bytes: new_start,
        };

        // Mandatory post-move fixups (§9.4).
        if !is_non_ntfs {
            self.emit(
                Primitive::Fixup {
                    kind: FixupKind::HiddenSectors,
                    target: new_ref,
                },
                needs_preos,
            );
        }
        if self.disk.partition_style == PartitionStyle::Mbr {
            if old_part.flags.system || old_part.flags.boot {
                self.emit(
                    Primitive::Fixup {
                        kind: FixupKind::MbrBcd,
                        target: new_ref,
                    },
                    needs_preos,
                );
            }
            if !old_part.mount_paths.is_empty() {
                self.emit(
                    Primitive::Fixup {
                        kind: FixupKind::MbrMountedDevices,
                        target: new_ref,
                    },
                    needs_preos,
                );
            }
            if old_part.flags.active {
                self.emit(
                    Primitive::Fixup {
                        kind: FixupKind::MbrActiveVbr,
                        target: new_ref,
                    },
                    needs_preos,
                );
            }
        }
        if old_part.safety.winre_registered {
            self.emit(
                Primitive::Fixup {
                    kind: FixupKind::WinRe,
                    target: new_ref,
                },
                needs_preos,
            );
        }
        if old_part.flags.esp {
            self.emit(
                Primitive::Fixup {
                    kind: FixupKind::EspBcdboot,
                    target: new_ref,
                },
                needs_preos,
            );
        }
        if self.disk.partition_style == PartitionStyle::Gpt {
            self.emit(
                Primitive::Fixup {
                    kind: FixupKind::VerifyGptGuid,
                    target: new_ref,
                },
                needs_preos,
            );
        }

        self.emit(
            Primitive::Verify {
                target: new_ref,
                kind: VerifyKind::MovedPartition,
            },
            needs_preos,
        );
        Ok(())
    }
}
