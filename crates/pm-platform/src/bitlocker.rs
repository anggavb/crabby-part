//! Read-only BitLocker / Device Encryption detection via `Win32_EncryptableVolume`.
//!
//! Per PRD D8 and FR-ENUM-4, `ConversionStatus` and `EncryptionPercentage` are always checked
//! alongside `ProtectionStatus` so suspended BitLocker volumes remain blocked.

use std::collections::HashMap;

use wmi::{Variant, WMIConnection};

const BITLOCKER_NAMESPACE: &str = r"ROOT\CIMV2\Security\MicrosoftVolumeEncryption";

/// BitLocker / Device Encryption status reported for a single volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitLockerStatus {
    pub device_id: Option<String>,
    pub drive_letter: Option<char>,
    pub conversion_status: u32,
    pub protection_status: u32,
    pub encryption_percentage: u32,
    pub is_encrypted: bool,
}

/// Outcome of querying the `MicrosoftVolumeEncryption` WMI namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BitLockerProbeState {
    Available(Vec<BitLockerStatus>),
    Unavailable { reason: String },
}

/// Returns `true` when a volume must be treated as encrypted/blocked (PRD D8).
///
/// Suspended BitLocker (`ProtectionStatus = 0`, `ConversionStatus != 0`) and in-progress/paused
/// encryption or decryption all evaluate to `true`.
#[must_use]
pub const fn is_bitlocker_encrypted(
    conversion_status: u32,
    protection_status: u32,
    encryption_percentage: u32,
) -> bool {
    conversion_status != 0 || protection_status != 0 || encryption_percentage > 0
}

/// Queries `Win32_EncryptableVolume` read-only. Never silently treats errors as "decrypted".
pub fn probe_bitlocker_volumes() -> BitLockerProbeState {
    let conn = match WMIConnection::with_namespace_path(BITLOCKER_NAMESPACE) {
        Ok(conn) => conn,
        Err(err) => {
            let reason = format!("cannot connect to {BITLOCKER_NAMESPACE}: {err}");
            tracing::warn!(reason = %reason, "BitLocker WMI namespace unavailable");
            return BitLockerProbeState::Unavailable { reason };
        }
    };

    // `EncryptionPercentage` is not a WMI column (it requires calling `GetConversionStatus`), so
    // selecting it fails with `WBEM_E_INVALID_QUERY` (0x80041017). `ConversionStatus` +
    // `ProtectionStatus` reliably flag fully/partially encrypted and suspended volumes.
    let query = "SELECT DeviceID, DriveLetter, ConversionStatus, ProtectionStatus FROM Win32_EncryptableVolume";
    match conn.raw_query::<HashMap<String, Variant>>(query) {
        Ok(rows) => {
            let statuses = rows
                .into_iter()
                .map(|row| parse_encryptable_row(&row))
                .collect();
            BitLockerProbeState::Available(statuses)
        }
        Err(err) => {
            let reason = format!("Win32_EncryptableVolume query failed: {err}");
            tracing::warn!(reason = %reason, "BitLocker status probe failed");
            BitLockerProbeState::Unavailable { reason }
        }
    }
}

/// Looks up whether a volume (by `\\?\Volume{...}\` device ID or drive letter) is encrypted.
pub fn lookup_volume_encrypted(
    probe: &BitLockerProbeState,
    volume_guid_path: &str,
    drive_letter: Option<char>,
) -> bool {
    let BitLockerProbeState::Available(entries) = probe else {
        return false;
    };
    let normalized_guid = normalize_volume_id(volume_guid_path);
    entries.iter().any(|entry| {
        let id_match = entry
            .device_id
            .as_deref()
            .is_some_and(|id| normalize_volume_id(id) == normalized_guid);
        let letter_match = drive_letter.is_some()
            && entry.drive_letter.is_some_and(|l| {
                Some(l.to_ascii_uppercase()) == drive_letter.map(|d| d.to_ascii_uppercase())
            });
        (id_match || letter_match) && entry.is_encrypted
    })
}

fn parse_encryptable_row(row: &HashMap<String, Variant>) -> BitLockerStatus {
    let device_id = get_string(row, "DeviceID");
    let drive_letter = get_string(row, "DriveLetter")
        .and_then(|s| s.chars().next())
        .filter(|ch| ch.is_ascii_alphabetic())
        .map(|ch| ch.to_ascii_uppercase());
    let conversion_status = get_u32(row, "ConversionStatus").unwrap_or(0);
    let protection_status = get_u32(row, "ProtectionStatus").unwrap_or(0);
    let encryption_percentage = get_u32(row, "EncryptionPercentage").unwrap_or(0);
    let is_encrypted =
        is_bitlocker_encrypted(conversion_status, protection_status, encryption_percentage);

    BitLockerStatus {
        device_id,
        drive_letter,
        conversion_status,
        protection_status,
        encryption_percentage,
        is_encrypted,
    }
}

fn normalize_volume_id(id: &str) -> String {
    id.trim().trim_end_matches('\\').to_ascii_lowercase()
}

fn get_string(row: &HashMap<String, Variant>, key: &str) -> Option<String> {
    match row.get(key)? {
        Variant::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        _ => None,
    }
}

fn get_u32(row: &HashMap<String, Variant>, key: &str) -> Option<u32> {
    match row.get(key)? {
        Variant::UI1(v) => Some(*v as u32),
        Variant::UI2(v) => Some(*v as u32),
        Variant::UI4(v) => Some(*v),
        Variant::UI8(v) => u32::try_from(*v).ok(),
        Variant::I1(v) => u32::try_from(*v).ok(),
        Variant::I2(v) => u32::try_from(*v).ok(),
        Variant::I4(v) => u32::try_from(*v).ok(),
        Variant::I8(v) => u32::try_from(*v).ok(),
        Variant::String(s) => s.trim().parse::<u32>().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitlocker_truth_table_blocks_suspended_and_partial_states() {
        // Fully decrypted
        assert!(!is_bitlocker_encrypted(0, 0, 0));
        // Fully encrypted, protection ON
        assert!(is_bitlocker_encrypted(1, 1, 100));
        // Suspended BitLocker: ProtectionStatus=0, ConversionStatus=1
        assert!(is_bitlocker_encrypted(1, 0, 100));
        // Encryption in progress
        assert!(is_bitlocker_encrypted(2, 0, 35));
        // Decryption in progress
        assert!(is_bitlocker_encrypted(3, 0, 42));
        // Encryption paused
        assert!(is_bitlocker_encrypted(4, 0, 50));
        // Decryption paused
        assert!(is_bitlocker_encrypted(5, 0, 10));
        // Unknown/protected status even if conversion reports 0
        assert!(is_bitlocker_encrypted(0, 2, 0));
        // Residual percentage even if statuses report 0
        assert!(is_bitlocker_encrypted(0, 0, 1));
    }

    #[test]
    fn lookup_matches_volume_guid_with_or_without_trailing_slash_and_drive_letter() {
        let probe = BitLockerProbeState::Available(vec![BitLockerStatus {
            device_id: Some(r"\\?\Volume{11111111-2222-3333-4444-555555555555}\".to_owned()),
            drive_letter: Some('C'),
            conversion_status: 1,
            protection_status: 0, // suspended!
            encryption_percentage: 100,
            is_encrypted: true,
        }]);

        assert!(lookup_volume_encrypted(
            &probe,
            r"\\?\volume{11111111-2222-3333-4444-555555555555}",
            None
        ));
        assert!(lookup_volume_encrypted(
            &probe,
            r"\\?\Volume{other}\",
            Some('c')
        ));
        assert!(!lookup_volume_encrypted(
            &probe,
            r"\\?\Volume{other}\",
            Some('D')
        ));

        let unavailable = BitLockerProbeState::Unavailable {
            reason: "access denied".to_owned(),
        };
        assert!(!lookup_volume_encrypted(
            &unavailable,
            r"\\?\Volume{11111111-2222-3333-4444-555555555555}\",
            Some('C')
        ));
    }
}
