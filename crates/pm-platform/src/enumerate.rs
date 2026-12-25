//! Read-only physical disk and partition layout enumeration via Win32 IOCTLs + WMI enrichment.

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::mem::size_of;

use pm_model::{
    DiskId, DiskInfo, DiskLayout, DiskStatus, FileSystemKind, PartitionInfo, PartitionSafety,
    PartitionScheme, PartitionStyle,
};
use thiserror::Error;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, ERROR_PATH_NOT_FOUND,
    HANDLE,
};
use windows::Win32::Storage::FileSystem::STORAGE_BUS_TYPE;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DISK_GEOMETRY_EX, DRIVE_LAYOUT_INFORMATION_EX, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
    IOCTL_DISK_GET_DRIVE_LAYOUT_EX, IOCTL_STORAGE_QUERY_PROPERTY, PARTITION_INFORMATION_EX,
    PARTITION_STYLE_GPT, PARTITION_STYLE_MBR, PropertyStandardQuery,
    STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY,
    StorageAccessAlignmentProperty, StorageDeviceProperty,
};
use windows::core::GUID;

use crate::bitlocker::{BitLockerProbeState, probe_bitlocker_volumes};
use crate::handle::{SectorAlignedReader, open_physical_drive_read_only, read_exact_at};
use crate::integrity::{TableIntegrityReport, verify_gpt_integrity, verify_mbr_integrity};
use crate::layout_math::{
    build_layout_items, classify_mbr_partitions, detect_gpt_flags, detect_mbr_flags,
    is_ldm_partition, is_spaces_bus, map_bus_type, win_guid_to_model,
};
use crate::safety_probes::{SystemSafetySnapshot, probe_system_safety};
use crate::volume::{VolumeInfo, apply_volume_and_safety, enumerate_volumes};
use crate::wmi_storage::{
    WmiStorageSnapshot, apply_disk_overlay, apply_partition_overlay, query_storage_snapshot,
};

const DEFAULT_PROBE_DISK_COUNT: u32 = 32;
const MAX_LAYOUT_BUFFER_BYTES: usize = 16 * 1024 * 1024;
const FACILITY_WIN32_MASK: u32 = 0xFFFF_0000;
const FACILITY_WIN32_PREFIX: u32 = 0x8007_0000;

/// Combined read-only disk layout and structural integrity report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumeratedDisk {
    pub layout: DiskLayout,
    pub integrity: Option<TableIntegrityReport>,
}

/// Full read-only enumeration output including volume metadata and BitLocker probe status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumerationReport {
    pub disks: Vec<EnumeratedDisk>,
    pub volumes: Vec<VolumeInfo>,
    pub bitlocker_probe: BitLockerProbeState,
}

/// Errors produced by read-only disk enumeration.
#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("access denied opening disk {disk_number} (administrator privileges required)")]
    AccessDenied { disk_number: u32 },
    #[error("disk {disk_number} not found")]
    DiskNotFound { disk_number: u32 },
    #[error("Win32 error on disk {disk_number} during {operation} (code {code}): {message}")]
    Win32 {
        disk_number: u32,
        operation: &'static str,
        code: u32,
        message: String,
    },
    #[error("invalid or unsupported data returned for disk {disk_number}: {reason}")]
    InvalidData { disk_number: u32, reason: String },
}

/// Enumerates all accessible physical disks and their layouts strictly read-only.
pub fn enumerate_disks() -> Result<Vec<EnumeratedDisk>, PlatformError> {
    Ok(enumerate_disks_full()?.disks)
}

/// Enumerates physical disks along with raw volume metadata and explicit BitLocker probe status.
pub fn enumerate_disks_full() -> Result<EnumerationReport, PlatformError> {
    let wmi_snapshot = query_storage_snapshot();
    let volumes = enumerate_volumes();
    let bitlocker_probe = probe_bitlocker_volumes();
    let safety = probe_system_safety();

    let mut candidate_numbers: BTreeSet<u32> = (0..DEFAULT_PROBE_DISK_COUNT).collect();
    if let Some(snapshot) = &wmi_snapshot {
        candidate_numbers.extend(snapshot.disks.keys().copied());
    }

    let mut disks = Vec::new();
    for disk_number in candidate_numbers {
        match enumerate_single_disk(
            disk_number,
            wmi_snapshot.as_ref(),
            &volumes,
            &bitlocker_probe,
            &safety,
        ) {
            Ok(disk) => disks.push(disk),
            Err(PlatformError::DiskNotFound { .. }) => continue,
            Err(PlatformError::AccessDenied { .. }) => {
                return Err(PlatformError::AccessDenied { disk_number });
            }
            Err(err) => {
                tracing::warn!(disk = disk_number, error = %err, "skipping disk that failed read-only probe");
            }
        }
    }

    Ok(EnumerationReport {
        disks,
        volumes,
        bitlocker_probe,
    })
}

/// Enumerates a single physical disk strictly read-only by zero-based disk number.
pub fn enumerate_disk(disk_number: u32) -> Result<EnumeratedDisk, PlatformError> {
    let wmi_snapshot = query_storage_snapshot();
    let volumes = enumerate_volumes();
    let bitlocker_probe = probe_bitlocker_volumes();
    let safety = probe_system_safety();
    enumerate_single_disk(
        disk_number,
        wmi_snapshot.as_ref(),
        &volumes,
        &bitlocker_probe,
        &safety,
    )
}

fn enumerate_single_disk(
    disk_number: u32,
    wmi_snapshot: Option<&WmiStorageSnapshot>,
    volumes: &[VolumeInfo],
    bitlocker_probe: &BitLockerProbeState,
    safety: &SystemSafetySnapshot,
) -> Result<EnumeratedDisk, PlatformError> {
    let handle = open_physical_drive_read_only(disk_number).map_err(|err| {
        let code = extract_win32_code(err.code().0 as u32);
        if code == ERROR_ACCESS_DENIED.0 {
            PlatformError::AccessDenied { disk_number }
        } else if code == ERROR_FILE_NOT_FOUND.0 || code == ERROR_PATH_NOT_FOUND.0 {
            PlatformError::DiskNotFound { disk_number }
        } else {
            PlatformError::Win32 {
                disk_number,
                operation: "CreateFileW",
                code,
                message: err.message(),
            }
        }
    })?;

    let (capacity_bytes, logical_sector_size) = query_geometry(handle.as_raw(), disk_number)?;
    let device_props = query_device_property(handle.as_raw(), disk_number).unwrap_or_default();
    let physical_sector_size = query_physical_sector_size(handle.as_raw(), disk_number)
        .unwrap_or(logical_sector_size)
        .max(logical_sector_size);
    let parsed_layout = query_drive_layout(
        handle.as_raw(),
        disk_number,
        capacity_bytes,
        logical_sector_size,
    )?;

    let dynamic = parsed_layout.partitions.iter().any(is_ldm_partition);
    let mut disk = DiskInfo {
        number: disk_number,
        model: device_props.model,
        bus: map_bus_type(device_props.bus_type),
        capacity_bytes,
        logical_sector_size,
        physical_sector_size,
        partition_style: parsed_layout.style,
        id: parsed_layout.disk_id,
        status: DiskStatus {
            online: true,
            read_only: false,
            dynamic,
            storage_spaces: is_spaces_bus(device_props.bus_type),
            removable: device_props.removable,
        },
    };

    let mut partitions = parsed_layout.partitions;
    let disk_guid = match disk.id {
        DiskId::GptGuid(g) => Some(g),
        _ => None,
    };
    if let Some(snapshot) = wmi_snapshot {
        if let Some(overlay) = snapshot.disks.get(&disk_number) {
            apply_disk_overlay(&mut disk, overlay);
        }
        for part in &mut partitions {
            apply_partition_overlay(disk_number, part, &snapshot.partitions);
        }
    }
    for part in &mut partitions {
        apply_volume_and_safety(
            disk_number,
            disk_guid,
            part,
            volumes,
            bitlocker_probe,
            safety,
        );
    }

    let items = build_layout_items(
        parsed_layout.style,
        parsed_layout.usable_start,
        parsed_layout.usable_end,
        partitions,
    );

    let integrity = match parsed_layout.style {
        PartitionStyle::Gpt => {
            let mut reader =
                SectorAlignedReader::new(capacity_bytes, logical_sector_size as u64, |off, buf| {
                    read_exact_at(handle.as_raw(), off, buf)
                });
            Some(verify_gpt_integrity(
                &mut reader,
                logical_sector_size as u64,
            ))
        }
        PartitionStyle::Mbr => {
            let mut reader =
                SectorAlignedReader::new(capacity_bytes, logical_sector_size as u64, |off, buf| {
                    read_exact_at(handle.as_raw(), off, buf)
                });
            Some(verify_mbr_integrity(&mut reader, logical_sector_size))
        }
        PartitionStyle::Raw => None,
    };

    Ok(EnumeratedDisk {
        layout: DiskLayout::new(disk, items),
        integrity,
    })
}

fn query_geometry(handle: HANDLE, disk_number: u32) -> Result<(u64, u32), PlatformError> {
    let mut geometry = DISK_GEOMETRY_EX::default();
    let mut returned = 0u32;
    // SAFETY: `handle` is valid and `geometry` matches the fixed output struct expected by
    // `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`.
    unsafe {
        DeviceIoControl(
            handle,
            IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
            None,
            0,
            Some((&mut geometry as *mut DISK_GEOMETRY_EX).cast::<c_void>()),
            size_of::<DISK_GEOMETRY_EX>() as u32,
            Some(&mut returned),
            None,
        )
    }
    .map_err(|err| win32_err(disk_number, "IOCTL_DISK_GET_DRIVE_GEOMETRY_EX", err))?;

    let capacity_bytes =
        u64::try_from(geometry.DiskSize).map_err(|_| PlatformError::InvalidData {
            disk_number,
            reason: "negative DiskSize".to_owned(),
        })?;
    let logical_sector_size = geometry.Geometry.BytesPerSector;
    if logical_sector_size == 0 {
        return Err(PlatformError::InvalidData {
            disk_number,
            reason: "zero BytesPerSector".to_owned(),
        });
    }
    Ok((capacity_bytes, logical_sector_size))
}

struct DeviceProps {
    model: String,
    bus_type: STORAGE_BUS_TYPE,
    removable: bool,
}

impl Default for DeviceProps {
    fn default() -> Self {
        Self {
            model: String::new(),
            bus_type: STORAGE_BUS_TYPE(0),
            removable: false,
        }
    }
}

fn query_device_property(handle: HANDLE, disk_number: u32) -> Result<DeviceProps, PlatformError> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };

    let mut buf = vec![0u8; 1024];
    let returned = ioctl_query_property(handle, disk_number, &query, &mut buf)?;
    if returned < size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
        return Ok(DeviceProps::default());
    }

    // SAFETY: `buf` has at least `size_of::<STORAGE_DEVICE_DESCRIPTOR>()` bytes and we only read
    // scalar fields with `read_unaligned`.
    let desc = unsafe {
        buf.as_ptr()
            .cast::<STORAGE_DEVICE_DESCRIPTOR>()
            .read_unaligned()
    };
    let valid_len = returned.min(buf.len());
    let vendor = read_c_string(&buf[..valid_len], desc.VendorIdOffset as usize);
    let product = read_c_string(&buf[..valid_len], desc.ProductIdOffset as usize);
    let model = match (vendor.as_str(), product.as_str()) {
        ("", p) => p.to_owned(),
        (v, "") => v.to_owned(),
        (v, p) if p.to_ascii_lowercase().starts_with(&v.to_ascii_lowercase()) => p.to_owned(),
        (v, p) => format!("{v} {p}"),
    };

    Ok(DeviceProps {
        model,
        bus_type: desc.BusType,
        removable: desc.RemovableMedia != 0,
    })
}

fn query_physical_sector_size(handle: HANDLE, disk_number: u32) -> Result<u32, PlatformError> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageAccessAlignmentProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut buf = vec![0u8; size_of::<STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR>()];
    let returned = ioctl_query_property(handle, disk_number, &query, &mut buf)?;
    if returned < size_of::<STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR>() {
        return Err(PlatformError::InvalidData {
            disk_number,
            reason: "truncated STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR".to_owned(),
        });
    }
    // SAFETY: `buf` holds at least one full `STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR`.
    let desc = unsafe {
        buf.as_ptr()
            .cast::<STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR>()
            .read_unaligned()
    };
    Ok(desc.BytesPerPhysicalSector)
}

fn ioctl_query_property(
    handle: HANDLE,
    disk_number: u32,
    query: &STORAGE_PROPERTY_QUERY,
    out_buf: &mut [u8],
) -> Result<usize, PlatformError> {
    let mut returned = 0u32;
    // SAFETY: `handle` is valid, `query` stays live, and `out_buf` is valid for `out_buf.len()`.
    unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((query as *const STORAGE_PROPERTY_QUERY).cast::<c_void>()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(out_buf.as_mut_ptr().cast::<c_void>()),
            out_buf.len() as u32,
            Some(&mut returned),
            None,
        )
    }
    .map_err(|err| win32_err(disk_number, "IOCTL_STORAGE_QUERY_PROPERTY", err))?;
    Ok(returned as usize)
}

struct ParsedDriveLayout {
    style: PartitionStyle,
    disk_id: DiskId,
    usable_start: u64,
    usable_end: u64,
    partitions: Vec<PartitionInfo>,
}

fn query_drive_layout(
    handle: HANDLE,
    disk_number: u32,
    capacity_bytes: u64,
    logical_sector_size: u32,
) -> Result<ParsedDriveLayout, PlatformError> {
    let entry_size = size_of::<PARTITION_INFORMATION_EX>();
    let header_offset = std::mem::offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry);
    let mut buf_size = header_offset + 128 * entry_size;

    let (buf, returned) = loop {
        let mut buf = vec![0u64; buf_size.div_ceil(size_of::<u64>())];
        let mut returned = 0u32;
        // SAFETY: `buf` is 8-byte aligned and large enough for `buf_size` bytes.
        let res = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_DISK_GET_DRIVE_LAYOUT_EX,
                None,
                0,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                buf_size as u32,
                Some(&mut returned),
                None,
            )
        };
        match res {
            Ok(()) => break (buf, returned as usize),
            Err(err)
                if extract_win32_code(err.code().0 as u32) == ERROR_INSUFFICIENT_BUFFER.0
                    && buf_size < MAX_LAYOUT_BUFFER_BYTES =>
            {
                buf_size = (buf_size * 2).min(MAX_LAYOUT_BUFFER_BYTES);
            }
            Err(err) => {
                return Err(win32_err(
                    disk_number,
                    "IOCTL_DISK_GET_DRIVE_LAYOUT_EX",
                    err,
                ));
            }
        }
    };

    let bytes_ptr = buf.as_ptr().cast::<u8>();
    if returned < size_of::<DRIVE_LAYOUT_INFORMATION_EX>() {
        return Err(PlatformError::InvalidData {
            disk_number,
            reason: "truncated DRIVE_LAYOUT_INFORMATION_EX".to_owned(),
        });
    }

    // SAFETY: `buf` is 8-byte aligned and contains at least `header_offset` header bytes.
    let layout_hdr = unsafe { bytes_ptr.cast::<DRIVE_LAYOUT_INFORMATION_EX>().read() };
    let max_entries = returned.saturating_sub(header_offset) / entry_size;
    let count = (layout_hdr.PartitionCount as usize).min(max_entries);

    let (style, disk_id, usable_start, usable_end) =
        if layout_hdr.PartitionStyle == PARTITION_STYLE_GPT.0 as u32 {
            // SAFETY: Tag confirmed `PARTITION_STYLE_GPT`.
            let gpt = unsafe { layout_hdr.Anonymous.Gpt };
            let start = u64::try_from(gpt.StartingUsableOffset).unwrap_or(0);
            let len = u64::try_from(gpt.UsableLength).unwrap_or(0);
            let end = start.saturating_add(len).min(capacity_bytes);
            (
                PartitionStyle::Gpt,
                DiskId::GptGuid(win_guid_to_model(gpt.DiskId)),
                start,
                end,
            )
        } else if layout_hdr.PartitionStyle == PARTITION_STYLE_MBR.0 as u32 {
            // SAFETY: Tag confirmed `PARTITION_STYLE_MBR`.
            let mbr = unsafe { layout_hdr.Anonymous.Mbr };
            (
                PartitionStyle::Mbr,
                DiskId::MbrSignature(mbr.Signature),
                logical_sector_size as u64,
                capacity_bytes,
            )
        } else {
            return Ok(ParsedDriveLayout {
                style: PartitionStyle::Raw,
                disk_id: DiskId::None,
                usable_start: 0,
                usable_end: capacity_bytes,
                partitions: Vec::new(),
            });
        };

    let mut partitions = Vec::new();
    for idx in 0..count {
        // SAFETY: `idx < count <= max_entries`, so offset stays inside `buf` and is aligned.
        let entry = unsafe {
            bytes_ptr
                .add(header_offset + idx * entry_size)
                .cast::<PARTITION_INFORMATION_EX>()
                .read()
        };
        if entry.StartingOffset < 0 || entry.PartitionLength <= 0 {
            continue;
        }
        let start_bytes = entry.StartingOffset as u64;
        let size_bytes = entry.PartitionLength as u64;

        if style == PartitionStyle::Gpt && entry.PartitionStyle == PARTITION_STYLE_GPT {
            // SAFETY: Tag confirmed `PARTITION_STYLE_GPT`.
            let gpt = unsafe { entry.Anonymous.Gpt };
            if gpt.PartitionType == GUID::zeroed() {
                continue;
            }
            let type_guid = win_guid_to_model(gpt.PartitionType);
            let unique_guid = win_guid_to_model(gpt.PartitionId);
            let gpt_name = decode_utf16_nul(&gpt.Name);
            partitions.push(PartitionInfo {
                start_bytes,
                size_bytes,
                gpt_type_guid: Some(type_guid),
                gpt_unique_guid: Some(unique_guid),
                mbr_type_id: None,
                gpt_name: (!gpt_name.is_empty()).then_some(gpt_name),
                mount_paths: Vec::new(),
                label: None,
                filesystem: FileSystemKind::Unknown,
                used_bytes: None,
                free_bytes: None,
                flags: detect_gpt_flags(type_guid, gpt.Attributes.0),
                scheme: PartitionScheme::Primary,
                safety: PartitionSafety::default(),
            });
        } else if style == PartitionStyle::Mbr && entry.PartitionStyle == PARTITION_STYLE_MBR {
            // SAFETY: Tag confirmed `PARTITION_STYLE_MBR`.
            let mbr = unsafe { entry.Anonymous.Mbr };
            if mbr.PartitionType == 0 {
                continue;
            }
            partitions.push(PartitionInfo {
                start_bytes,
                size_bytes,
                gpt_type_guid: None,
                gpt_unique_guid: None,
                mbr_type_id: Some(mbr.PartitionType),
                gpt_name: None,
                mount_paths: Vec::new(),
                label: None,
                filesystem: FileSystemKind::Unknown,
                used_bytes: None,
                free_bytes: None,
                flags: detect_mbr_flags(mbr.PartitionType, mbr.BootIndicator != 0),
                scheme: PartitionScheme::Primary,
                safety: PartitionSafety::default(),
            });
        }
    }

    let partitions = if style == PartitionStyle::Mbr {
        classify_mbr_partitions(partitions)
    } else {
        partitions.sort_by_key(|p| (p.start_bytes, p.size_bytes));
        partitions
    };

    Ok(ParsedDriveLayout {
        style,
        disk_id,
        usable_start,
        usable_end,
        partitions,
    })
}

fn read_c_string(buf: &[u8], offset: usize) -> String {
    if offset == 0 || offset >= buf.len() {
        return String::new();
    }
    let slice = &buf[offset..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).trim().to_owned()
}

fn decode_utf16_nul(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end]).trim().to_owned()
}

fn extract_win32_code(hresult: u32) -> u32 {
    if (hresult & FACILITY_WIN32_MASK) == FACILITY_WIN32_PREFIX {
        hresult & 0xFFFF
    } else {
        hresult
    }
}

fn win32_err(
    disk_number: u32,
    operation: &'static str,
    err: windows::core::Error,
) -> PlatformError {
    PlatformError::Win32 {
        disk_number,
        operation,
        code: extract_win32_code(err.code().0 as u32),
        message: err.message(),
    }
}
