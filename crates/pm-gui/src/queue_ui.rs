//! Queue controller, virtual layout overlay, and M2 Refresh/Apply guards for `MainWindow`.

use pm_engine::UnitMode;
use pm_model::{DiskLayout, LayoutItem};
use pm_planner::{
    CompileOptions, CompiledPlan, ExecutionMode, ItemChangeKind, Operation, OperationQueue,
    OperationStatus, PlannerConfig, compile_plan,
};

use crate::apply_ui::{FingerprintCheckResult, check_layout_fingerprint};
use crate::disk_view_ui::{LayoutItemView, build_layout_views, format_size};

/// View-model data for one queued operation card in the Pending Operations panel (`§3.6`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingOpView {
    pub index: usize,
    pub summary: String,
    pub detail: String,
    pub mode_badge: &'static str,
    pub invalid: bool,
}

/// Manages the active disk's `OperationQueue`, virtual layout overlay, and Refresh/Apply guards.
#[derive(Debug, Default)]
pub struct QueueController {
    queue: Option<OperationQueue>,
}

impl QueueController {
    pub const fn new() -> Self {
        Self { queue: None }
    }

    pub fn active_disk_number(&self) -> Option<u32> {
        self.queue.as_ref().map(|q| q.base_snapshot().disk.number)
    }

    pub fn pending_count(&self) -> usize {
        self.queue.as_ref().map_or(0, |q| q.entries().len())
    }

    pub fn can_undo(&self) -> bool {
        self.queue.as_ref().is_some_and(OperationQueue::can_undo)
    }

    pub fn can_redo(&self) -> bool {
        self.queue.as_ref().is_some_and(OperationQueue::can_redo)
    }

    pub fn has_invalid(&self) -> bool {
        self.queue.as_ref().is_some_and(OperationQueue::has_invalid)
    }

    pub fn needs_refresh_confirmation(&self) -> bool {
        self.pending_count() > 0
    }

    /// Pushes an operation against `base_layout`, replacing the queue if anchored to another disk.
    pub fn push_operation(
        &mut self,
        base_layout: &DiskLayout,
        config: PlannerConfig,
        op: Operation,
    ) -> Result<(), pm_planner::PlanError> {
        let same_disk = self
            .queue
            .as_ref()
            .is_some_and(|q| q.base_snapshot().disk.number == base_layout.disk.number);
        if !same_disk {
            self.queue = Some(OperationQueue::new(base_layout.clone(), config));
        }
        if let Some(q) = &mut self.queue {
            q.push(op)?;
        }
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        self.queue.as_mut().is_some_and(OperationQueue::undo)
    }

    pub fn redo(&mut self) -> bool {
        self.queue.as_mut().is_some_and(OperationQueue::redo)
    }

    pub fn remove_at(&mut self, index: usize) -> Option<Operation> {
        let removed = self.queue.as_mut()?.remove_at(index);
        if self.pending_count() == 0 && !self.can_redo() {
            self.queue = None;
        }
        removed
    }

    pub fn clear(&mut self) {
        self.queue = None;
    }

    /// Returns the live or virtual `DiskLayout` for the given disk.
    pub fn effective_layout(&self, base_layout: &DiskLayout) -> DiskLayout {
        if let Some(q) = &self.queue
            && q.base_snapshot().disk.number == base_layout.disk.number
            && !q.entries().is_empty()
        {
            q.virtual_layout().layout.clone()
        } else {
            base_layout.clone()
        }
    }

    /// Compiles the current queue to derive execution mode, warnings, primitives, and estimates.
    pub fn compile(&self, options: CompileOptions) -> Option<CompiledPlan> {
        let q = self.queue.as_ref()?;
        if q.entries().is_empty() || q.has_invalid() {
            return None;
        }
        compile_plan(q, options).ok()
    }

    /// Checks whether the active queue's base fingerprint still matches `live_layout` (`FR-Q-4`).
    pub fn verify_fingerprint_against(
        &self,
        live_layout: &DiskLayout,
        unit_mode: UnitMode,
    ) -> Option<FingerprintCheckResult> {
        let q = self.queue.as_ref()?;
        let planned_fp = q.base_fingerprint();
        Some(check_layout_fingerprint(
            q.base_snapshot(),
            &planned_fp,
            live_layout,
            unit_mode,
        ))
    }

    /// Builds ordered pending operation cards for the right panel (`§3.6`).
    pub fn build_pending_views(
        &self,
        unit_mode: UnitMode,
        options: CompileOptions,
    ) -> (Vec<PendingOpView>, Option<ExecutionMode>) {
        let Some(q) = &self.queue else {
            return (Vec::new(), None);
        };
        let plan_mode = (!q.entries().is_empty() && !q.has_invalid())
            .then(|| compile_plan(q, options).ok().map(|p| p.mode))
            .flatten();

        let views = q
            .entries()
            .iter()
            .enumerate()
            .map(|(idx, entry)| {
                let (summary, detail, default_badge) =
                    format_operation_summary(&entry.operation, unit_mode);
                let (invalid, mode_badge, final_detail) = match &entry.status {
                    OperationStatus::Valid => {
                        let badge = match plan_mode {
                            Some(ExecutionMode::PreOs) => "Pre-OS",
                            Some(ExecutionMode::Online) => "Online",
                            None => default_badge,
                        };
                        (false, badge, detail)
                    }
                    OperationStatus::Invalid(err) => (true, "Invalid", err.to_string()),
                };
                PendingOpView {
                    index: idx,
                    summary,
                    detail: final_detail,
                    mode_badge,
                    invalid,
                }
            })
            .collect();

        (views, plan_mode)
    }

    /// Builds Disk Map / Table views, overlaying `VirtualDiskLayout` change badges when active.
    pub fn build_preview_items(
        &self,
        base_layout: &DiskLayout,
        unit_mode: UnitMode,
    ) -> (Vec<LayoutItemView>, Vec<&'static str>, bool, Vec<String>) {
        if let Some(q) = &self.queue
            && q.base_snapshot().disk.number == base_layout.disk.number
            && !q.entries().is_empty()
        {
            let vlayout = q.virtual_layout();
            let views = build_layout_views(&vlayout.layout, unit_mode);
            let badges: Vec<&'static str> = vlayout
                .items
                .iter()
                .map(|vi| match vi.change {
                    ItemChangeKind::Unchanged => "",
                    ItemChangeKind::Resized { old_size, new_size } => {
                        if new_size < old_size {
                            "Shrunk"
                        } else {
                            "Extended"
                        }
                    }
                    ItemChangeKind::Moved { .. } => "Moved",
                    ItemChangeKind::MovedAndResized { .. } => "Move+Resize",
                    ItemChangeKind::Merged { .. } => "Merged",
                    ItemChangeKind::New => "New",
                })
                .collect();
            let deleted: Vec<String> = vlayout
                .deleted_partitions
                .iter()
                .map(|p| {
                    p.drive_letter()
                        .map(|c| format!("{c}: {}", p.label.as_deref().unwrap_or("Partition")))
                        .or_else(|| p.label.clone())
                        .unwrap_or_else(|| format!("@{}", format_size(p.start_bytes, unit_mode)))
                })
                .collect();
            return (views, badges, true, deleted);
        }

        let views = build_layout_views(base_layout, unit_mode);
        let badges = vec![""; views.len()];
        (views, badges, false, Vec::new())
    }
}

/// Finds the first adjacent unallocated region immediately before and after `part`.
pub fn adjacent_unallocated(
    layout: &DiskLayout,
    part_index: usize,
) -> (
    Option<pm_planner::UnallocatedRange>,
    Option<pm_planner::UnallocatedRange>,
) {
    let left = if part_index > 0 {
        match layout.items.get(part_index - 1) {
            Some(LayoutItem::Unallocated { start, length }) => Some(pm_planner::UnallocatedRange {
                start: *start,
                length: *length,
            }),
            _ => None,
        }
    } else {
        None
    };
    let right = match layout.items.get(part_index + 1) {
        Some(LayoutItem::Unallocated { start, length }) => Some(pm_planner::UnallocatedRange {
            start: *start,
            length: *length,
        }),
        _ => None,
    };
    (left, right)
}

fn format_operation_summary(op: &Operation, unit_mode: UnitMode) -> (String, String, &'static str) {
    match op {
        Operation::Shrink {
            new_size,
            space_before,
            space_after,
            ..
        } => {
            let mode = if *space_before > 0 {
                "Pre-OS"
            } else {
                "Online"
            };
            (
                format!("Shrink → {}", format_size(*new_size, unit_mode)),
                format!(
                    "−{} / −{}",
                    format_size(*space_before, unit_mode),
                    format_size(*space_after, unit_mode)
                ),
                mode,
            )
        }
        Operation::Extend {
            new_size,
            unallocated_sources,
            ..
        } => {
            let added: u64 = unallocated_sources.iter().map(|s| s.length).sum();
            (
                format!("Extend → {}", format_size(*new_size, unit_mode)),
                format!("+{}", format_size(added, unit_mode)),
                "Online",
            )
        }
        Operation::Merge {
            unallocated_sources,
            source_part,
            folder_name,
            ..
        } => {
            let added: u64 = unallocated_sources.iter().map(|s| s.length).sum();
            let detail = match (source_part, folder_name) {
                (Some(_), Some(folder)) => format!("→ {folder}"),
                _ => format!("+{} unalloc", format_size(added, unit_mode)),
            };
            ("Merge".to_owned(), detail, "Pre-OS")
        }
        Operation::Move { new_start, .. } => (
            format!("Move → {}", format_size(*new_start, unit_mode)),
            "MoveRaw".to_owned(),
            "Pre-OS",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::{
        BusType, DiskId, DiskInfo, DiskStatus, FileSystemKind, Guid, PartitionFlags, PartitionInfo,
        PartitionSafety, PartitionScheme, PartitionStyle,
    };
    use pm_planner::{PartitionRef, UnallocatedRange};

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

    fn sample_layout() -> (DiskLayout, PartitionInfo, PartitionInfo) {
        let disk = DiskInfo {
            number: 0,
            model: "NVMe".to_owned(),
            bus: BusType::Nvme,
            capacity_bytes: 500 * GIB,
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
            used_bytes: Some(50 * GIB),
            free_bytes: Some(50 * GIB),
            flags: PartitionFlags {
                system: true,
                boot: true,
                ..PartitionFlags::default()
            },
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        };
        let d = PartitionInfo {
            start_bytes: 101 * GIB,
            size_bytes: 200 * GIB,
            gpt_type_guid: None,
            gpt_unique_guid: Some(Guid::from_bytes([11; 16])),
            mbr_type_id: None,
            gpt_name: Some("Data".to_owned()),
            mount_paths: vec!["D:\\".to_owned()],
            label: Some("Data".to_owned()),
            filesystem: FileSystemKind::Ntfs,
            used_bytes: Some(40 * GIB),
            free_bytes: Some(160 * GIB),
            flags: PartitionFlags::default(),
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        };
        let layout = DiskLayout::new(
            disk,
            vec![
                LayoutItem::Partition(c.clone()),
                LayoutItem::Partition(d.clone()),
                LayoutItem::Unallocated {
                    start: 301 * GIB,
                    length: 50 * GIB,
                },
            ],
        );
        (layout, c, d)
    }

    #[test]
    fn queue_push_undo_redo_remove_middle_and_virtual_preview() {
        let (layout, _c, d) = sample_layout();
        let mut ctl = QueueController::new();
        assert!(!ctl.needs_refresh_confirmation());

        // Push Shrink D: 200 -> 150 GiB
        ctl.push_operation(
            &layout,
            PlannerConfig::default(),
            Operation::Shrink {
                disk: 0,
                part: PartitionRef::from_partition(0, &d),
                new_size: 150 * GIB,
                space_before: 0,
                space_after: 50 * GIB,
            },
        )
        .expect("push shrink");
        assert!(ctl.needs_refresh_confirmation());
        assert!(ctl.can_undo());
        assert!(!ctl.can_redo());

        // Push Extend D: 150 -> 170 GiB using freed space
        ctl.push_operation(
            &layout,
            PlannerConfig::default(),
            Operation::Extend {
                disk: 0,
                part: PartitionRef::from_partition(0, &d),
                new_size: 170 * GIB,
                unallocated_sources: vec![UnallocatedRange {
                    start: 251 * GIB,
                    length: 20 * GIB,
                }],
            },
        )
        .expect("push extend");
        assert_eq!(ctl.pending_count(), 2);

        let (_views, badges, is_preview, _deleted) =
            ctl.build_preview_items(&layout, UnitMode::Binary);
        assert!(is_preview);
        assert!(badges.iter().any(|b| !b.is_empty()));

        // Undo & Redo
        assert!(ctl.undo());
        assert_eq!(ctl.pending_count(), 1);
        assert!(ctl.can_redo());
        assert!(ctl.redo());
        assert_eq!(ctl.pending_count(), 2);

        // Removing first op triggers replay and marks dependent Extend invalid
        assert!(ctl.remove_at(0).is_some());
        assert_eq!(ctl.pending_count(), 1);
        let (pending, _) = ctl.build_pending_views(UnitMode::Binary, CompileOptions::default());
        assert!(pending[0].invalid);
    }

    #[test]
    fn fingerprint_guard_catches_external_disk_change() {
        let (layout, _c, d) = sample_layout();
        let mut ctl = QueueController::new();
        ctl.push_operation(
            &layout,
            PlannerConfig::default(),
            Operation::Shrink {
                disk: 0,
                part: PartitionRef::from_partition(0, &d),
                new_size: 160 * GIB,
                space_before: 0,
                space_after: 40 * GIB,
            },
        )
        .expect("push shrink");

        assert_eq!(
            ctl.verify_fingerprint_against(&layout, UnitMode::Binary),
            Some(FingerprintCheckResult::Matched)
        );

        let mut changed = layout.clone();
        if let LayoutItem::Partition(ref mut p) = changed.items[1] {
            p.size_bytes -= GIB;
        }
        assert!(matches!(
            ctl.verify_fingerprint_against(&changed, UnitMode::Binary),
            Some(FingerprintCheckResult::Mismatched { .. })
        ));
    }
}
