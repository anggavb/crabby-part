//! Read-only WMI enrichment from `ROOT\Microsoft\Windows\Storage` (`MSFT_Disk`, `MSFT_Partition`).
//!
//! Does not use deprecated VDS APIs (`IVdsVolume*`).

use std::collections::HashMap;

use pm_model::{BusType, DiskInfo, PartitionInfo};
use wmi::{Variant, WMIConnection};

use crate::layout_math::map_wmi_bus_type;

const STORAGE_NAMESPACE: &str = r"ROOT\Microsoft\Windows\Storage";
const WMI_BUS_TYPE_SPACES: u16 = 16;

#[derive(Debug, Clone, Default)]
pub(crate) struct WmiDiskOverlay {
    pub number: u32,
    pub model: Option<String>,
    pub bus_type: Option<u16>,
    pub is_offline: Option<bool>,
    pub is_read_only: Option<bool>,
    pub is_storage_spaces: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct WmiPartitionOverlay {
    pub disk_number: u32,
    pub offset: Option<u64>,
    pub drive_letter: Option<char>,
    pub access_paths: Vec<String>,
    pub is_boot: Option<bool>,
    pub is_system: Option<bool>,
    pub is_active: Option<bool>,
    pub is_hidden: Option<bool>,
}

#[derive(Debug, Default)]
pub(crate) struct WmiStorageSnapshot {
    pub disks: HashMap<u32, WmiDiskOverlay>,
    pub partitions: Vec<WmiPartitionOverlay>,
}

/// Best-effort read-only query of `MSFT_Disk` and `MSFT_Partition`.
pub(crate) fn query_storage_snapshot() -> Option<WmiStorageSnapshot> {
    let conn = match WMIConnection::with_namespace_path(STORAGE_NAMESPACE) {
        Ok(conn) => conn,
        Err(err) => {
            tracing::warn!(error = %err, "failed to connect to WMI storage namespace");
            return None;
        }
    };

    let mut snapshot = WmiStorageSnapshot::default();

    let disk_query =
        "SELECT Number, FriendlyName, Model, IsOffline, IsReadOnly, BusType FROM MSFT_Disk";
    match conn.raw_query::<HashMap<String, Variant>>(disk_query) {
        Ok(rows) => {
            for row in rows {
                if let Some(overlay) = parse_disk_row(&row) {
                    snapshot.disks.insert(overlay.number, overlay);
                }
            }
        }
        Err(err) => {
            tracing::warn!(error = %err, "WMI MSFT_Disk query failed");
        }
    }

    let part_query = "SELECT DiskNumber, Offset, DriveLetter, AccessPaths, IsBoot, IsSystem, IsActive, IsHidden FROM MSFT_Partition";
    match conn.raw_query::<HashMap<String, Variant>>(part_query) {
        Ok(rows) => {
            for row in rows {
                if let Some(overlay) = parse_partition_row(&row) {
                    snapshot.partitions.push(overlay);
                }
            }
        }
        Err(err) => {
            tracing::warn!(error = %err, "WMI MSFT_Partition query failed");
        }
    }

    Some(snapshot)
}

pub(crate) fn apply_disk_overlay(disk: &mut DiskInfo, overlay: &WmiDiskOverlay) {
    if disk.model.is_empty()
        && let Some(model) = &overlay.model
        && !model.is_empty()
    {
        disk.model = model.clone();
    }
    if disk.bus == BusType::Unknown
        && let Some(code) = overlay.bus_type
    {
        disk.bus = map_wmi_bus_type(code);
    }
    if let Some(offline) = overlay.is_offline {
        disk.status.online = !offline;
    }
    if let Some(read_only) = overlay.is_read_only {
        disk.status.read_only = read_only;
    }
    if overlay.is_storage_spaces {
        disk.status.storage_spaces = true;
    }
}

pub(crate) fn apply_partition_overlay(
    disk_number: u32,
    part: &mut PartitionInfo,
    overlays: &[WmiPartitionOverlay],
) {
    let Some(overlay) = overlays
        .iter()
        .find(|ov| ov.disk_number == disk_number && ov.offset == Some(part.start_bytes))
    else {
        return;
    };

    if let Some(letter) = overlay.drive_letter {
        let root = format!("{letter}:\\");
        if !part
            .mount_paths
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&root))
        {
            part.mount_paths.push(root);
        }
    }
    for path in &overlay.access_paths {
        if !path.is_empty()
            && !part
                .mount_paths
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(path))
        {
            part.mount_paths.push(path.clone());
        }
    }

    if let Some(boot) = overlay.is_boot {
        part.flags.boot |= boot;
    }
    if let Some(system) = overlay.is_system {
        part.flags.system |= system;
    }
    if let Some(active) = overlay.is_active {
        part.flags.active |= active;
    }
    if let Some(hidden) = overlay.is_hidden {
        part.flags.hidden |= hidden;
    }
}

fn parse_disk_row(row: &HashMap<String, Variant>) -> Option<WmiDiskOverlay> {
    let number = u32::try_from(get_u64(row, "Number")?).ok()?;
    let model = get_string(row, "FriendlyName").or_else(|| get_string(row, "Model"));
    let bus_type = get_u64(row, "BusType").and_then(|v| u16::try_from(v).ok());
    let is_storage_spaces = bus_type == Some(WMI_BUS_TYPE_SPACES);
    Some(WmiDiskOverlay {
        number,
        model,
        bus_type,
        is_offline: get_bool(row, "IsOffline"),
        is_read_only: get_bool(row, "IsReadOnly"),
        is_storage_spaces,
    })
}

fn parse_partition_row(row: &HashMap<String, Variant>) -> Option<WmiPartitionOverlay> {
    let disk_number = u32::try_from(get_u64(row, "DiskNumber")?).ok()?;
    let drive_letter = get_char(row, "DriveLetter");
    Some(WmiPartitionOverlay {
        disk_number,
        offset: get_u64(row, "Offset"),
        drive_letter,
        access_paths: get_string_vec(row, "AccessPaths"),
        is_boot: get_bool(row, "IsBoot"),
        is_system: get_bool(row, "IsSystem"),
        is_active: get_bool(row, "IsActive"),
        is_hidden: get_bool(row, "IsHidden"),
    })
}

fn get_u64(row: &HashMap<String, Variant>, key: &str) -> Option<u64> {
    match row.get(key)? {
        Variant::UI1(v) => Some(*v as u64),
        Variant::UI2(v) => Some(*v as u64),
        Variant::UI4(v) => Some(*v as u64),
        Variant::UI8(v) => Some(*v),
        Variant::I1(v) => u64::try_from(*v).ok(),
        Variant::I2(v) => u64::try_from(*v).ok(),
        Variant::I4(v) => u64::try_from(*v).ok(),
        Variant::I8(v) => u64::try_from(*v).ok(),
        Variant::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn get_bool(row: &HashMap<String, Variant>, key: &str) -> Option<bool> {
    match row.get(key)? {
        Variant::Bool(v) => Some(*v),
        _ => None,
    }
}

fn get_string(row: &HashMap<String, Variant>, key: &str) -> Option<String> {
    match row.get(key)? {
        Variant::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        _ => None,
    }
}

fn get_char(row: &HashMap<String, Variant>, key: &str) -> Option<char> {
    match row.get(key)? {
        Variant::UI2(code) if *code != 0 => char::from_u32(*code as u32)
            .filter(|ch| ch.is_ascii_alphabetic())
            .map(|ch| ch.to_ascii_uppercase()),
        Variant::String(s) => s
            .chars()
            .next()
            .filter(|ch| ch.is_ascii_alphabetic())
            .map(|ch| ch.to_ascii_uppercase()),
        _ => None,
    }
}

fn get_string_vec(row: &HashMap<String, Variant>, key: &str) -> Vec<String> {
    match row.get(key) {
        Some(Variant::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Variant::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::{
        DiskId, DiskStatus, FileSystemKind, PartitionFlags, PartitionSafety, PartitionScheme,
        PartitionStyle,
    };

    #[test]
    fn applies_wmi_disk_and_partition_overlays() {
        let mut disk = DiskInfo {
            number: 1,
            model: String::new(),
            bus: BusType::Unknown,
            capacity_bytes: 100,
            logical_sector_size: 512,
            physical_sector_size: 512,
            partition_style: PartitionStyle::Gpt,
            id: DiskId::None,
            status: DiskStatus {
                online: true,
                ..DiskStatus::default()
            },
        };
        let disk_ov = WmiDiskOverlay {
            number: 1,
            model: Some("Storage Space".to_owned()),
            bus_type: Some(WMI_BUS_TYPE_SPACES),
            is_offline: Some(false),
            is_read_only: Some(true),
            is_storage_spaces: true,
        };
        apply_disk_overlay(&mut disk, &disk_ov);
        assert_eq!(disk.model, "Storage Space");
        assert!(disk.status.online);
        assert!(disk.status.read_only);
        assert!(disk.status.storage_spaces);

        let mut part = PartitionInfo {
            start_bytes: 1024 * 1024,
            size_bytes: 10 * 1024 * 1024,
            gpt_type_guid: None,
            gpt_unique_guid: None,
            mbr_type_id: None,
            gpt_name: None,
            mount_paths: Vec::new(),
            label: None,
            filesystem: FileSystemKind::Unknown,
            used_bytes: None,
            free_bytes: None,
            flags: PartitionFlags::default(),
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        };
        let overlays = [WmiPartitionOverlay {
            disk_number: 1,
            offset: Some(1024 * 1024),
            drive_letter: Some('C'),
            access_paths: vec!["C:\\".to_owned(), r"\\?\Volume{abc}\".to_owned()],
            is_boot: Some(true),
            is_system: Some(true),
            is_active: Some(false),
            is_hidden: Some(false),
        }];
        apply_partition_overlay(1, &mut part, &overlays);
        assert_eq!(part.drive_letter(), Some('C'));
        assert_eq!(part.mount_paths.len(), 2);
        assert!(part.flags.boot && part.flags.system);
    }
}
