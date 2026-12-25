use std::collections::BTreeMap;

use pm_model::{BlockerReason, DEFAULT_ALIGNMENT_BYTES, Guid, PartitionInfo};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Default relative safety margin for partition merge (5%, FR-MRG-3).
pub const DEFAULT_MERGE_MARGIN_PERCENT: u64 = 5;

/// Default absolute minimum safety margin for partition merge (1 GiB, FR-MRG-3).
pub const DEFAULT_MERGE_MARGIN_MIN_BYTES: u64 = 1024 * 1024 * 1024;

/// Stable reference to a partition within a disk layout (never relies on drive letter, FR-PRE-6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PartitionRef {
    pub disk_number: u32,
    pub unique_guid: Option<Guid>,
    pub start_bytes: u64,
}

impl PartitionRef {
    #[must_use]
    pub const fn from_partition(disk_number: u32, part: &PartitionInfo) -> Self {
        Self {
            disk_number,
            unique_guid: part.gpt_unique_guid,
            start_bytes: part.start_bytes,
        }
    }

    #[must_use]
    pub(crate) fn matches(&self, disk_number: u32, part: &PartitionInfo) -> bool {
        if self.disk_number != disk_number {
            return false;
        }
        match self.unique_guid {
            Some(guid) => part.gpt_unique_guid == Some(guid),
            None => part.start_bytes == self.start_bytes,
        }
    }
}

/// Identifies an unallocated region on a disk by byte offset and length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UnallocatedRange {
    pub start: u64,
    pub length: u64,
}

impl UnallocatedRange {
    /// Exclusive end byte offset (`start + length`), or `None` on overflow.
    #[must_use]
    pub fn end(&self) -> Option<u64> {
        self.start.checked_add(self.length)
    }
}

/// High-level user operation queued for simulation and later compilation (FR-Q-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operation {
    Shrink {
        disk: u32,
        part: PartitionRef,
        new_size: u64,
        space_before: u64,
        space_after: u64,
    },
    Extend {
        disk: u32,
        part: PartitionRef,
        new_size: u64,
        unallocated_sources: Vec<UnallocatedRange>,
    },
    Merge {
        disk: u32,
        target: PartitionRef,
        unallocated_sources: Vec<UnallocatedRange>,
        source_part: Option<PartitionRef>,
        folder_name: Option<String>,
    },
    Move {
        disk: u32,
        part: PartitionRef,
        new_start: u64,
    },
}

/// Optional NTFS cluster and shrink limits supplied by platform probes (FR-SHR-3..5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PartitionConstraints {
    pub cluster_size_bytes: Option<u64>,
    pub min_online_size_bytes: Option<u64>,
    pub min_preos_size_bytes: Option<u64>,
}

/// Validated shrink bounds for a partition (online vs Pre-OS minimums).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShrinkBounds {
    pub effective_alignment: u64,
    pub min_online_bytes: u64,
    pub min_preos_bytes: u64,
    pub max_bytes: u64,
}

/// Planner configuration aligned with PRD defaults (FR-SHR-5, FR-MRG-3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannerConfig {
    pub alignment_bytes: u64,
    pub merge_margin_percent: u64,
    pub merge_margin_min_bytes: u64,
    pub allow_auto_extend_for_merge: bool,
    pub allow_preos_shrink_min: bool,
    pub constraints: BTreeMap<PartitionRef, PartitionConstraints>,
}

impl Default for PlannerConfig {
    fn default() -> Self {
        Self {
            alignment_bytes: DEFAULT_ALIGNMENT_BYTES,
            merge_margin_percent: DEFAULT_MERGE_MARGIN_PERCENT,
            merge_margin_min_bytes: DEFAULT_MERGE_MARGIN_MIN_BYTES,
            allow_auto_extend_for_merge: false,
            allow_preos_shrink_min: false,
            constraints: BTreeMap::new(),
        }
    }
}

/// Validation failure returned when an operation cannot be applied to the virtual layout.
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize)]
pub enum PlanError {
    #[error("operation targets disk {requested}, queue belongs to disk {expected}")]
    DiskMismatch { expected: u32, requested: u32 },

    #[error("partition not found in virtual layout")]
    PartitionNotFound,

    #[error("operation blocked: {0:?}")]
    OperationBlocked(Vec<BlockerReason>),

    #[error("invalid alignment configuration")]
    InvalidAlignment,

    #[error("arithmetic overflow while computing layout geometry")]
    ArithmeticOverflow,

    #[error("offset or size {value} is not aligned to {alignment} bytes")]
    UnalignedValue { value: u64, alignment: u64 },

    #[error("shrink target size must be strictly smaller than current size {current}")]
    InvalidShrinkSize { current: u64, requested: u64 },

    #[error(
        "shrink space split mismatch: space_before + new_size + space_after != current size {current}"
    )]
    ShrinkSplitMismatch { current: u64 },

    #[error("requested size {requested} is below minimum (online={min_online}, preos={min_preos})")]
    BelowMinimumSize {
        requested: u64,
        min_online: u64,
        min_preos: u64,
    },

    #[error("extend target size {requested} must exceed current size {current}")]
    InvalidExtendSize { current: u64, requested: u64 },

    #[error("size {requested} exceeds MBR maximum partition size ({max} bytes)")]
    ExceedsMbrLimit { requested: u64, max: u64 },

    #[error("no unallocated source regions were selected")]
    NoUnallocatedSource,

    #[error("selected unallocated region [{start}..+{length}] is not available")]
    UnallocatedSourceNotFound { start: u64, length: u64 },

    #[error("selected unallocated regions overlap or are duplicated")]
    OverlappingUnallocatedSources,

    #[error("insufficient unallocated space: need {needed} bytes, selected {available} bytes")]
    InsufficientUnallocatedSpace { needed: u64, available: u64 },

    #[error("merge requires at least one unallocated region or a source partition")]
    EmptyMerge,

    #[error("cannot merge a partition with itself")]
    CannotMergeWithSelf,

    #[error("missing used/free byte counts required to validate partition merge")]
    MissingVolumeSpaceInfo,

    #[error("invalid merge destination folder name: {0}")]
    InvalidFolderName(String),

    #[error(
        "insufficient free space on merge target: need {required} bytes, available {available} bytes"
    )]
    InsufficientTargetSpace {
        required: u64,
        available: u64,
        needed_extra: u64,
    },

    #[error("move destination offset must differ from current start offset")]
    MoveNoOp,

    #[error("move destination is not within adjacent unallocated space")]
    MoveTargetNotAdjacentOrBlocked,

    #[error("unsupported plan schema version {0}")]
    UnsupportedPlanSchema(u32),

    #[error("plan file HMAC-SHA256 verification failed")]
    InvalidPlanHmac,

    #[error("plan serialization error: {0}")]
    SerializationError(String),
}

/// Validation status of an operation inside `OperationQueue`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperationStatus {
    Valid,
    Invalid(PlanError),
}

/// Operation entry stored in `OperationQueue` with its latest replay result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedOperation {
    pub operation: Operation,
    pub status: OperationStatus,
    /// Unique `Merged_<Label>` folder name resolved during replay for partition merges.
    pub resolved_folder_name: Option<String>,
    /// Extra bytes auto-extended onto the merge target when `allow_auto_extend_for_merge` is set.
    pub auto_extended_bytes: u64,
}

/// Visual change marker attached to each item in a simulated `VirtualDiskLayout`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemChangeKind {
    Unchanged,
    Resized {
        old_size: u64,
        new_size: u64,
    },
    Moved {
        old_start: u64,
        new_start: u64,
    },
    MovedAndResized {
        old_start: u64,
        new_start: u64,
        old_size: u64,
        new_size: u64,
    },
    Merged {
        folder_name: String,
    },
    New,
}

/// One layout item paired with its change annotation relative to `base_snapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualLayoutItem {
    pub item: pm_model::LayoutItem,
    pub change: ItemChangeKind,
}

/// Simulated disk layout with per-item change markers for UI preview (FR-Q-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualDiskLayout {
    pub layout: pm_model::DiskLayout,
    pub items: Vec<VirtualLayoutItem>,
    pub deleted_partitions: Vec<PartitionInfo>,
}
