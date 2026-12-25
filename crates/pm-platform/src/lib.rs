//! Isolated Win32 and WMI platform layer for CrabbyPart.
//!
//! All `unsafe` OS calls must live inside this crate behind safe, documented APIs.

#![allow(unsafe_code)]

mod bitlocker;
mod enumerate;
mod handle;
mod hotplug;
mod integrity;
mod layout_math;
mod privilege;
mod safety_probes;
mod volume;
mod wmi_storage;

pub use bitlocker::{
    BitLockerProbeState, BitLockerStatus, is_bitlocker_encrypted, lookup_volume_encrypted,
    probe_bitlocker_volumes,
};
pub use enumerate::{
    EnumeratedDisk, EnumerationReport, PlatformError, enumerate_disk, enumerate_disks,
    enumerate_disks_full,
};
pub use handle::OwnedHandle;
pub use hotplug::{DEFAULT_HOTPLUG_DEBOUNCE, HotPlugError, HotPlugWatcher, StorageEvent};
pub use integrity::{TableIntegrityReport, verify_gpt_integrity, verify_mbr_integrity};
pub use layout_math::{
    GPT_TYPE_ESP, GPT_TYPE_LDM_DATA, GPT_TYPE_LDM_METADATA, GPT_TYPE_MSR, GPT_TYPE_RECOVERY,
    build_layout_items, compute_unallocated_gaps, gpt_usable_byte_range,
};
pub use privilege::{
    Privilege, PrivilegeError, PrivilegeOutcome, PrivilegeStatus, enable_privileges,
};
pub use safety_probes::{SystemSafetySnapshot, WinReLocation, probe_system_safety};
pub use volume::{
    NtfsVolumeMetadata, VolumeDiskExtent, VolumeInfo, enumerate_volumes, map_filesystem_kind,
    match_volume_to_partition,
};
