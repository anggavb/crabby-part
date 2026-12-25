//! Pure domain model for CrabbyPart (no I/O, no unsafe code).

mod alignment;
mod capabilities;
mod fingerprint;
mod types;

pub use alignment::{
    DEFAULT_ALIGNMENT_BYTES, MBR_MAX_PARTITION_BYTES, UnitSystem, align_down, align_up,
    bytes_to_lba_ceil, bytes_to_lba_exact, bytes_to_lba_floor, effective_alignment, format_bytes,
    format_bytes_binary, format_bytes_decimal, lba_to_bytes,
};
pub use capabilities::{PartitionCapabilities, evaluate_partition_capabilities};
pub use fingerprint::LayoutFingerprint;
pub use types::{
    BlockerReason, BusType, DiskId, DiskInfo, DiskLayout, DiskStatus, FileSystemKind, Guid,
    LayoutItem, PartitionFlags, PartitionInfo, PartitionSafety, PartitionScheme, PartitionStyle,
    SectorSizeKind, WarningReason,
};
