//! Deterministic operation queue, virtual layout simulator, and primitive compiler.

mod queue;
mod types;

pub use queue::{
    OperationQueue, compute_max_extend_size, compute_shrink_bounds, merge_required_space,
};
pub use types::{
    ItemChangeKind, Operation, OperationStatus, PartitionConstraints, PartitionRef, PlanError,
    PlannerConfig, QueuedOperation, ShrinkBounds, UnallocatedRange, VirtualDiskLayout,
    VirtualLayoutItem,
};
