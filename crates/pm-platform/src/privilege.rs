//! Safe wrapper for enabling Windows process token privileges.

use std::fmt;

use thiserror::Error;
use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_BACKUP_NAME,
    SE_MANAGE_VOLUME_NAME, SE_PRIVILEGE_ENABLED, SE_RESTORE_NAME, SE_SYSTEM_ENVIRONMENT_NAME,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::PCWSTR;

const ERROR_SUCCESS_CODE: u32 = 0;
const ERROR_NOT_ALL_ASSIGNED_CODE: u32 = 1300;
const FACILITY_WIN32_MASK: u32 = 0xFFFF_0000;
const FACILITY_WIN32_PREFIX: u32 = 0x8007_0000;

/// Windows privilege required for CrabbyPart operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Privilege {
    /// `SeBackupPrivilege` — read files/streams bypassing standard ACL checks during merge transfer.
    Backup,
    /// `SeRestorePrivilege` — restore files/ownership/ACLs during merge transfer.
    Restore,
    /// `SeManageVolumePrivilege` — perform volume management FSCTL operations.
    ManageVolume,
    /// `SeSystemEnvironmentPrivilege` — optional NVRAM firmware variable access for UEFI fixups.
    SystemEnvironment,
}

impl Privilege {
    /// Returns the canonical Win32 privilege name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Backup => "SeBackupPrivilege",
            Self::Restore => "SeRestorePrivilege",
            Self::ManageVolume => "SeManageVolumePrivilege",
            Self::SystemEnvironment => "SeSystemEnvironmentPrivilege",
        }
    }

    const fn as_pcwstr(self) -> PCWSTR {
        match self {
            Self::Backup => SE_BACKUP_NAME,
            Self::Restore => SE_RESTORE_NAME,
            Self::ManageVolume => SE_MANAGE_VOLUME_NAME,
            Self::SystemEnvironment => SE_SYSTEM_ENVIRONMENT_NAME,
        }
    }
}

impl fmt::Display for Privilege {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Result of attempting to enable a single [`Privilege`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrivilegeStatus {
    /// The privilege is enabled on the current process token.
    Enabled,
    /// The token does not hold the privilege (`ERROR_NOT_ALL_ASSIGNED`).
    NotAssigned,
    /// Enabling the privilege failed with a Win32 error code and message.
    Failed { code: u32, message: String },
}

/// Per-privilege outcome returned by [`enable_privileges`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivilegeOutcome {
    /// The requested privilege.
    pub privilege: Privilege,
    /// Outcome of enabling this privilege.
    pub status: PrivilegeStatus,
}

/// Fatal error returned when the current process token cannot be opened.
#[derive(Debug, Error)]
pub enum PrivilegeError {
    /// `OpenProcessToken` failed for the current process.
    #[error("failed to open current process token (code {code}): {message}")]
    OpenToken { code: u32, message: String },
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `OwnedHandle` exclusively owns the token handle returned by `OpenProcessToken`.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// Enables each requested privilege on the current process token.
///
/// Each privilege is adjusted individually so per-privilege outcomes are logged accurately.
/// `ERROR_NOT_ALL_ASSIGNED` and per-privilege failures are logged as warnings without panicking.
pub fn enable_privileges(
    privileges: &[Privilege],
) -> Result<Vec<PrivilegeOutcome>, PrivilegeError> {
    if privileges.is_empty() {
        return Ok(Vec::new());
    }

    let token = open_current_process_token()?;
    let mut outcomes = Vec::with_capacity(privileges.len());

    for &privilege in privileges {
        let status = enable_single_privilege(token.0, privilege);
        log_privilege_status(privilege, &status);
        outcomes.push(PrivilegeOutcome { privilege, status });
    }

    Ok(outcomes)
}

fn open_current_process_token() -> Result<OwnedHandle, PrivilegeError> {
    let mut token = HANDLE::default();
    // SAFETY: `GetCurrentProcess` returns a valid pseudo-handle and `token` points to valid memory.
    let result = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
    };
    if let Err(err) = result {
        return Err(PrivilegeError::OpenToken {
            code: extract_win32_code(err.code().0 as u32),
            message: err.message(),
        });
    }
    Ok(OwnedHandle(token))
}

fn enable_single_privilege(token: HANDLE, privilege: Privilege) -> PrivilegeStatus {
    let mut luid = LUID::default();
    // SAFETY: `privilege.as_pcwstr()` is a static null-terminated UTF-16 string and `luid` is valid.
    if let Err(err) =
        unsafe { LookupPrivilegeValueW(PCWSTR::null(), privilege.as_pcwstr(), &mut luid) }
    {
        return classify_adjust_error(extract_win32_code(err.code().0 as u32), err.message());
    }

    let state = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };

    // SAFETY: `token` is a valid owned process token with `TOKEN_ADJUST_PRIVILEGES`, and `state`
    // stays live for the duration of the call with `PrivilegeCount == 1`.
    match unsafe { AdjustTokenPrivileges(token, false, Some(&state), 0, None, None) } {
        Ok(()) => {
            // `AdjustTokenPrivileges` returns TRUE even when the token lacks a privilege;
            // `GetLastError()` must be inspected immediately to detect `ERROR_NOT_ALL_ASSIGNED`.
            // SAFETY: Calling `GetLastError` immediately retrieves the thread's last Win32 error.
            let code = unsafe { GetLastError() }.0;
            let message = if code == ERROR_SUCCESS_CODE {
                String::new()
            } else if code == ERROR_NOT_ALL_ASSIGNED_CODE {
                "The token does not hold the requested privilege".to_string()
            } else {
                format!("Win32 error {code}")
            };
            classify_adjust_error(code, message)
        }
        Err(err) => classify_adjust_error(extract_win32_code(err.code().0 as u32), err.message()),
    }
}

fn log_privilege_status(privilege: Privilege, status: &PrivilegeStatus) {
    match status {
        PrivilegeStatus::Enabled => {
            tracing::debug!(privilege = privilege.name(), "privilege enabled");
        }
        PrivilegeStatus::NotAssigned => {
            tracing::warn!(
                privilege = privilege.name(),
                code = ERROR_NOT_ALL_ASSIGNED_CODE,
                "privilege not assigned to process token"
            );
        }
        PrivilegeStatus::Failed { code, message } => {
            tracing::warn!(
                privilege = privilege.name(),
                code,
                error = %message,
                "failed to enable privilege"
            );
        }
    }
}

fn extract_win32_code(hresult: u32) -> u32 {
    if (hresult & FACILITY_WIN32_MASK) == FACILITY_WIN32_PREFIX {
        hresult & 0xFFFF
    } else {
        hresult
    }
}

fn classify_adjust_error(code: u32, message: String) -> PrivilegeStatus {
    match code {
        ERROR_SUCCESS_CODE => PrivilegeStatus::Enabled,
        ERROR_NOT_ALL_ASSIGNED_CODE => PrivilegeStatus::NotAssigned,
        other => PrivilegeStatus::Failed {
            code: other,
            message,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privilege_names_match_win32_constants() {
        assert_eq!(Privilege::Backup.name(), "SeBackupPrivilege");
        assert_eq!(Privilege::Restore.name(), "SeRestorePrivilege");
        assert_eq!(Privilege::ManageVolume.name(), "SeManageVolumePrivilege");
        assert_eq!(
            Privilege::SystemEnvironment.name(),
            "SeSystemEnvironmentPrivilege"
        );
    }

    #[test]
    fn classify_adjust_error_maps_success_not_assigned_and_failure() {
        assert_eq!(
            classify_adjust_error(0, String::new()),
            PrivilegeStatus::Enabled
        );
        assert_eq!(
            classify_adjust_error(ERROR_NOT_ALL_ASSIGNED_CODE, "not assigned".to_string()),
            PrivilegeStatus::NotAssigned
        );
        assert_eq!(
            classify_adjust_error(5, "access denied".to_string()),
            PrivilegeStatus::Failed {
                code: 5,
                message: "access denied".to_string(),
            }
        );
    }

    #[test]
    fn extract_win32_code_unwraps_hresult_from_win32() {
        assert_eq!(extract_win32_code(0x8007_0514), ERROR_NOT_ALL_ASSIGNED_CODE);
        assert_eq!(extract_win32_code(0x8007_0005), 5);
        assert_eq!(extract_win32_code(0x8000_4005), 0x8000_4005);
        assert_eq!(extract_win32_code(1300), 1300);
    }

    #[test]
    fn enable_privileges_handles_empty_slice() {
        let outcomes = enable_privileges(&[]).expect("empty request must succeed");
        assert!(outcomes.is_empty());
    }

    #[test]
    fn enable_privileges_does_not_panic_on_current_process() {
        let requested = [
            Privilege::Backup,
            Privilege::Restore,
            Privilege::ManageVolume,
            Privilege::SystemEnvironment,
        ];
        let outcomes = enable_privileges(&requested).expect("current process token must open");
        assert_eq!(outcomes.len(), requested.len());
        for (req, outcome) in requested.iter().zip(outcomes.iter()) {
            assert_eq!(outcome.privilege, *req);
        }
    }
}
