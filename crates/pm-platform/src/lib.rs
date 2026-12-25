//! Isolated Win32 and WMI platform layer for CrabbyPart.
//!
//! All `unsafe` OS calls must live inside this crate behind safe, documented APIs.

#![allow(unsafe_code)]

mod privilege;

pub use privilege::{
    Privilege, PrivilegeError, PrivilegeOutcome, PrivilegeStatus, enable_privileges,
};
