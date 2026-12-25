//! Isolated Win32 and WMI platform layer for CrabbyPart.
//!
//! All `unsafe` OS calls must live inside this crate behind safe, documented APIs.

#![allow(unsafe_code)]

mod enumerate;
mod handle;
mod integrity;
mod layout_math;
mod privilege;
mod wmi_storage;

pub use enumerate::{EnumeratedDisk, PlatformError, enumerate_disk, enumerate_disks};
pub use handle::OwnedHandle;
pub use integrity::{TableIntegrityReport, verify_gpt_integrity, verify_mbr_integrity};
pub use layout_math::{
    GPT_TYPE_ESP, GPT_TYPE_LDM_DATA, GPT_TYPE_LDM_METADATA, GPT_TYPE_MSR, GPT_TYPE_RECOVERY,
    build_layout_items, compute_unallocated_gaps, gpt_usable_byte_range,
};
pub use privilege::{
    Privilege, PrivilegeError, PrivilegeOutcome, PrivilegeStatus, enable_privileges,
};
