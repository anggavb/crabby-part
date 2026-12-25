//! Deterministic operation queue, virtual layout simulator, and primitive compiler.

mod compiler;
mod plan;
mod queue;
mod types;

pub use compiler::{
    CompileOptions, CompiledPlan, DEFAULT_ESTIMATED_BYTES_PER_SEC, ExecutionMode, FixupKind,
    HashMode, HighRiskWarning, PlanEstimate, Primitive, VerifyKind, compile_plan,
};
pub use plan::{PLAN_SCHEMA_VERSION, PlanFile};
pub use queue::{
    OperationQueue, compute_max_extend_size, compute_shrink_bounds, merge_required_space,
};
pub use types::{
    ItemChangeKind, Operation, OperationStatus, PartitionConstraints, PartitionRef, PlanError,
    PlannerConfig, QueuedOperation, ShrinkBounds, UnallocatedRange, VirtualDiskLayout,
    VirtualLayoutItem,
};
