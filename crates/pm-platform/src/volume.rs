//! Read-only volume enumeration, disk extent mapping, NTFS metadata, and dirty-bit checks.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;

use pm_model::{FileSystemKind, PartitionInfo};
use windows::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, ERROR_NO_MORE_FILES, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    FindFirstVolumeW, FindNextVolumeW, GetDiskFreeSpaceExW, GetVolumeInformationW,
    GetVolumePathNamesForVolumeNameW,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DISK_EXTENT, FSCTL_GET_NTFS_VOLUME_DATA, FSCTL_IS_VOLUME_DIRTY, NTFS_VOLUME_DATA_BUFFER,
    VOLUME_DISK_EXTENTS,
};
use windows::core::PCWSTR;

use crate::bitlocker::{BitLockerProbeState, lookup_volume_encrypted};
use crate::handle::{OwnedVolumeFindHandle, open_volume_read_only};
use crate::safety_probes::{SystemSafetySnapshot, WinReLocation};

/// Canonical Win32 `CTL_CODE(IOCTL_VOLUME_BASE /* 'V' */, 0, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const VOLUME_IS_DIRTY_FLAG: u32 = 0x0000_0001;
const FACILITY_WIN32_MASK: u32 = 0xFFFF_0000;
const FACILITY_WIN32_PREFIX: u32 = 0x8007_0000;

/// Physical disk extent occupied by a volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeDiskExtent {
    pub disk_number: u32,
    pub start_bytes: u64,
    pub length_bytes: u64,
}

/// Core NTFS metadata returned by `FSCTL_GET_NTFS_VOLUME_DATA`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtfsVolumeMetadata {
    pub serial_number: i64,
    pub bytes_per_sector: u32,
    pub bytes_per_cluster: u32,
    pub total_clusters: u64,
    pub free_clusters: u64,
    pub bytes_per_mft_record: u32,
    pub mft_valid_data_length: u64,
}

/// Enumerated Windows volume including unmounted ESP/Recovery volumes without drive letters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    pub volume_guid_path: String,
    pub mount_paths: Vec<String>,
    pub label: Option<String>,
    pub filesystem: FileSystemKind,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub used_bytes: Option<u64>,
    pub ntfs: Option<NtfsVolumeMetadata>,
    pub dirty: bool,
    pub extents: Vec<VolumeDiskExtent>,
}

/// Enumerates all Windows volumes strictly read-only, including volumes without drive letters.
pub fn enumerate_volumes() -> Vec<VolumeInfo> {
    let mut name_buf = vec![0u16; 128];
    // SAFETY: `name_buf` is valid writable UTF-16 storage for `FindFirstVolumeW`.
    let Ok(first_handle) = (unsafe { FindFirstVolumeW(&mut name_buf) }) else {
        tracing::warn!("FindFirstVolumeW returned no volumes or failed");
        return Vec::new();
    };
    // SAFETY: `first_handle` is exclusively owned and closed via `FindVolumeClose`.
    let handle = unsafe { OwnedVolumeFindHandle::from_raw(first_handle) };

    let mut volumes = Vec::new();
    loop {
        let vol_path = decode_utf16_nul(&name_buf);
        if !vol_path.is_empty() {
            volumes.push(inspect_volume(&vol_path));
        }

        name_buf.fill(0);
        // SAFETY: `handle` is live and `name_buf` is valid writable storage.
        match unsafe { FindNextVolumeW(handle.as_raw(), &mut name_buf) } {
            Ok(()) => continue,
            Err(err) if extract_win32_code(err.code().0 as u32) == ERROR_NO_MORE_FILES.0 => break,
            Err(err) => {
                tracing::warn!(error = %err, "FindNextVolumeW stopped early");
                break;
            }
        }
    }

    volumes
}

/// Maps a Windows filesystem name string to [`FileSystemKind`].
#[must_use]
pub fn map_filesystem_kind(name: &str) -> FileSystemKind {
    match name.trim().to_ascii_uppercase().as_str() {
        "" => FileSystemKind::Unknown,
        "NTFS" => FileSystemKind::Ntfs,
        "FAT32" => FileSystemKind::Fat32,
        "FAT" | "FAT16" | "FAT12" => FileSystemKind::Fat16,
        "EXFAT" => FileSystemKind::ExFat,
        "REFS" => FileSystemKind::ReFs,
        "EXT4" => FileSystemKind::Ext4,
        "RAW" => FileSystemKind::Raw,
        other => FileSystemKind::Other(other.to_owned()),
    }
}

/// Finds the volume whose disk extent matches `(disk_number, part.start_bytes)`.
pub fn match_volume_to_partition<'a>(
    disk_number: u32,
    part: &PartitionInfo,
    volumes: &'a [VolumeInfo],
) -> Option<&'a VolumeInfo> {
    volumes.iter().find(|vol| {
        vol.extents.iter().any(|ext| {
            ext.disk_number == disk_number
                && ext.start_bytes == part.start_bytes
                && (ext.length_bytes == 0 || ext.length_bytes <= part.size_bytes)
        })
    })
}

/// Enriches a partition with volume metadata, BitLocker encryption status, and warning flags.
pub(crate) fn apply_volume_and_safety(
    disk_number: u32,
    disk_guid: Option<pm_model::Guid>,
    part: &mut PartitionInfo,
    volumes: &[VolumeInfo],
    bitlocker: &BitLockerProbeState,
    safety: &SystemSafetySnapshot,
) {
    if let Some(vol) = match_volume_to_partition(disk_number, part, volumes) {
        for path in &vol.mount_paths {
            if !part
                .mount_paths
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(path))
            {
                part.mount_paths.push(path.clone());
            }
        }
        if part.label.is_none() {
            part.label = vol.label.clone();
        }
        if !matches!(vol.filesystem, FileSystemKind::Unknown) {
            part.filesystem = vol.filesystem.clone();
        }
        if let Some(free) = vol.free_bytes {
            part.free_bytes = Some(free);
        }
        if let Some(used) = vol.used_bytes {
            part.used_bytes = Some(used);
        }
        part.safety.dirty |= vol.dirty;

        let drive_letter = part.drive_letter();
        part.safety.bitlocker_encrypted |=
            lookup_volume_encrypted(bitlocker, &vol.volume_guid_path, drive_letter);

        let normalized_vol = vol
            .volume_guid_path
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        let vss_hit = safety.vss_volume_ids.contains(&normalized_vol)
            || drive_letter.is_some_and(|ch| safety.vss_drive_letters.contains(&ch));
        part.safety.shadow_copies_present |= vss_hit;

        let root_path = Path::new(&vol.volume_guid_path);
        part.safety.hiberfil_present |= root_path.join("hiberfil.sys").exists();
        part.safety.pagefile_present |= drive_letter
            .is_some_and(|ch| safety.pagefile_drives.contains(&ch))
            || (safety.pagefile_auto_managed && root_path.join("pagefile.sys").exists());
    } else if let Some(letter) = part.drive_letter() {
        part.safety.bitlocker_encrypted |= lookup_volume_encrypted(bitlocker, "", Some(letter));
        part.safety.shadow_copies_present |= safety.vss_drive_letters.contains(&letter);
        part.safety.pagefile_present |= safety.pagefile_drives.contains(&letter);
    }

    part.safety.fast_startup_enabled |= safety.fast_startup_enabled;

    if let Some(winre) = &safety.winre
        && is_winre_match(winre, disk_guid, part)
    {
        part.safety.winre_registered = true;
        part.flags.recovery = true;
    }

    if let Some(sys_drive) = safety.system_drive_letter
        && part.drive_letter() == Some(sys_drive)
    {
        part.flags.boot = true;
    }
}

pub(crate) fn is_winre_match(
    winre: &WinReLocation,
    disk_guid: Option<pm_model::Guid>,
    part: &PartitionInfo,
) -> bool {
    if !winre.enabled {
        return false;
    }
    let offset_match = winre.offset_bytes == Some(part.start_bytes);
    let guid_match = winre.disk_guid.is_some()
        && (winre.disk_guid == part.gpt_unique_guid
            || (winre.disk_guid == disk_guid && offset_match));
    offset_match && (winre.disk_guid.is_none() || guid_match)
}

fn inspect_volume(volume_guid_with_slash: &str) -> VolumeInfo {
    let mount_paths = query_volume_mount_paths(volume_guid_with_slash);
    let (label, filesystem) = query_volume_information(volume_guid_with_slash);
    let (total_bytes, free_bytes, used_bytes) = query_volume_space(volume_guid_with_slash);

    let no_slash = volume_guid_with_slash.trim_end_matches('\\');
    let extents = open_volume_read_only(no_slash, false)
        .ok()
        .map(|handle| query_volume_extents(handle.as_raw()))
        .unwrap_or_default();

    let (ntfs, dirty) = match open_volume_read_only(no_slash, true) {
        Ok(handle) => {
            let ntfs = if filesystem.is_ntfs() {
                query_ntfs_volume_data(handle.as_raw())
            } else {
                None
            };
            let dirty = query_volume_dirty(handle.as_raw());
            (ntfs, dirty)
        }
        Err(_) => (None, false),
    };

    VolumeInfo {
        volume_guid_path: volume_guid_with_slash.to_owned(),
        mount_paths,
        label,
        filesystem,
        total_bytes,
        free_bytes,
        used_bytes,
        ntfs,
        dirty,
        extents,
    }
}

fn query_volume_mount_paths(volume_guid_with_slash: &str) -> Vec<String> {
    let wide = to_wide(volume_guid_with_slash);
    let mut needed = 0u32;
    // SAFETY: Querying required buffer length for `volume_guid_with_slash`.
    let first =
        unsafe { GetVolumePathNamesForVolumeNameW(PCWSTR(wide.as_ptr()), None, &mut needed) };
    if first.is_ok() && needed == 0 {
        return Vec::new();
    }
    if let Err(err) = first
        && extract_win32_code(err.code().0 as u32) != ERROR_MORE_DATA.0
    {
        return Vec::new();
    }

    let mut buf = vec![0u16; needed.max(2) as usize];
    // SAFETY: `buf` has at least `needed` UTF-16 elements.
    if unsafe {
        GetVolumePathNamesForVolumeNameW(PCWSTR(wide.as_ptr()), Some(&mut buf), &mut needed)
    }
    .is_err()
    {
        return Vec::new();
    }
    decode_multi_sz(&buf)
}

fn query_volume_information(volume_guid_with_slash: &str) -> (Option<String>, FileSystemKind) {
    let wide = to_wide(volume_guid_with_slash);
    let mut label_buf = [0u16; 261];
    let mut fs_buf = [0u16; 64];
    // SAFETY: `wide` is null-terminated; output slices are valid writable buffers.
    let ok = unsafe {
        GetVolumeInformationW(
            PCWSTR(wide.as_ptr()),
            Some(&mut label_buf),
            None,
            None,
            None,
            Some(&mut fs_buf),
        )
    }
    .is_ok();
    if !ok {
        return (None, FileSystemKind::Unknown);
    }
    let label = decode_utf16_nul(&label_buf);
    let fs_name = decode_utf16_nul(&fs_buf);
    (
        (!label.is_empty()).then_some(label),
        map_filesystem_kind(&fs_name),
    )
}

fn query_volume_space(volume_guid_with_slash: &str) -> (Option<u64>, Option<u64>, Option<u64>) {
    let wide = to_wide(volume_guid_with_slash);
    let mut total = 0u64;
    let mut free = 0u64;
    // SAFETY: `wide` is null-terminated and output pointers reference valid stack integers.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            None,
            Some(&mut total),
            Some(&mut free),
        )
    }
    .is_ok();
    if !ok {
        return (None, None, None);
    }
    let used = total.checked_sub(free);
    (Some(total), Some(free), used)
}

fn query_volume_extents(handle: HANDLE) -> Vec<VolumeDiskExtent> {
    let header_offset = std::mem::offset_of!(VOLUME_DISK_EXTENTS, Extents);
    let extent_size = size_of::<DISK_EXTENT>();
    let mut buf_size = header_offset + 8 * extent_size;

    let (buf, returned) = loop {
        let mut buf = vec![0u64; buf_size.div_ceil(size_of::<u64>())];
        let mut returned = 0u32;
        // SAFETY: `buf` is 8-byte aligned and sized for `buf_size` bytes.
        let res = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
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
                if (extract_win32_code(err.code().0 as u32) == ERROR_MORE_DATA.0
                    || extract_win32_code(err.code().0 as u32) == ERROR_INSUFFICIENT_BUFFER.0)
                    && buf_size < 1024 * 1024 =>
            {
                buf_size *= 2;
            }
            Err(_) => return Vec::new(),
        }
    };

    if returned < header_offset {
        return Vec::new();
    }
    let ptr = buf.as_ptr().cast::<u8>();
    // SAFETY: `buf` is 8-byte aligned and holds at least `header_offset` bytes.
    let count = unsafe { ptr.cast::<VOLUME_DISK_EXTENTS>().read() }.NumberOfDiskExtents as usize;
    let max_entries = returned.saturating_sub(header_offset) / extent_size;

    let mut extents = Vec::with_capacity(count.min(max_entries));
    for idx in 0..count.min(max_entries) {
        // SAFETY: `idx < max_entries`, offset stays inside aligned `buf`.
        let ext = unsafe {
            ptr.add(header_offset + idx * extent_size)
                .cast::<DISK_EXTENT>()
                .read()
        };
        if ext.StartingOffset >= 0 && ext.ExtentLength >= 0 {
            extents.push(VolumeDiskExtent {
                disk_number: ext.DiskNumber,
                start_bytes: ext.StartingOffset as u64,
                length_bytes: ext.ExtentLength as u64,
            });
        }
    }
    extents
}

fn query_ntfs_volume_data(handle: HANDLE) -> Option<NtfsVolumeMetadata> {
    let mut data = NTFS_VOLUME_DATA_BUFFER::default();
    let mut returned = 0u32;
    // SAFETY: `data` matches the fixed output struct for `FSCTL_GET_NTFS_VOLUME_DATA`.
    unsafe {
        DeviceIoControl(
            handle,
            FSCTL_GET_NTFS_VOLUME_DATA,
            None,
            0,
            Some((&mut data as *mut NTFS_VOLUME_DATA_BUFFER).cast::<c_void>()),
            size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
            Some(&mut returned),
            None,
        )
    }
    .ok()?;

    Some(NtfsVolumeMetadata {
        serial_number: data.VolumeSerialNumber,
        bytes_per_sector: data.BytesPerSector,
        bytes_per_cluster: data.BytesPerCluster,
        total_clusters: u64::try_from(data.TotalClusters).unwrap_or(0),
        free_clusters: u64::try_from(data.FreeClusters).unwrap_or(0),
        bytes_per_mft_record: data.BytesPerFileRecordSegment,
        mft_valid_data_length: u64::try_from(data.MftValidDataLength).unwrap_or(0),
    })
}

fn query_volume_dirty(handle: HANDLE) -> bool {
    let mut flags: u32 = 0;
    let mut returned = 0u32;
    // SAFETY: `flags` is valid writable memory matching the 4-byte `FSCTL_IS_VOLUME_DIRTY` output.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_IS_VOLUME_DIRTY,
            None,
            0,
            Some((&mut flags as *mut u32).cast::<c_void>()),
            size_of::<u32>() as u32,
            Some(&mut returned),
            None,
        )
    }
    .is_ok();
    ok && returned >= 4 && (flags & VOLUME_IS_DIRTY_FLAG) != 0
}

fn extract_win32_code(hresult: u32) -> u32 {
    if (hresult & FACILITY_WIN32_MASK) == FACILITY_WIN32_PREFIX {
        hresult & 0xFFFF
    } else {
        hresult
    }
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn decode_utf16_nul(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn decode_multi_sz(units: &[u16]) -> Vec<String> {
    let mut items = Vec::new();
    let mut start = 0;
    for (idx, &u) in units.iter().enumerate() {
        if u == 0 {
            if idx > start {
                items.push(String::from_utf16_lossy(&units[start..idx]));
            } else {
                break;
            }
            start = idx + 1;
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitlocker::BitLockerStatus;
    use pm_model::{PartitionFlags, PartitionSafety, PartitionScheme};

    fn base_partition(start: u64, size: u64, flags: PartitionFlags) -> PartitionInfo {
        PartitionInfo {
            start_bytes: start,
            size_bytes: size,
            gpt_type_guid: None,
            gpt_unique_guid: None,
            mbr_type_id: None,
            gpt_name: None,
            mount_paths: Vec::new(),
            label: None,
            filesystem: FileSystemKind::Unknown,
            used_bytes: None,
            free_bytes: None,
            flags,
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        }
    }

    #[test]
    fn matches_unmounted_esp_and_recovery_volumes_by_disk_extent() {
        let mib = 1024 * 1024u64;
        let volumes = vec![
            VolumeInfo {
                volume_guid_path: r"\\?\Volume{esp-guid}\".to_owned(),
                mount_paths: Vec::new(), // unmounted!
                label: Some("SYSTEM".to_owned()),
                filesystem: FileSystemKind::Fat32,
                total_bytes: Some(100 * mib),
                free_bytes: Some(60 * mib),
                used_bytes: Some(40 * mib),
                ntfs: None,
                dirty: false,
                extents: vec![VolumeDiskExtent {
                    disk_number: 0,
                    start_bytes: mib,
                    length_bytes: 100 * mib,
                }],
            },
            VolumeInfo {
                volume_guid_path: r"\\?\Volume{rec-guid}\".to_owned(),
                mount_paths: Vec::new(),
                label: Some("Recovery".to_owned()),
                filesystem: FileSystemKind::Ntfs,
                total_bytes: Some(500 * mib),
                free_bytes: Some(100 * mib),
                used_bytes: Some(400 * mib),
                ntfs: None,
                dirty: true,
                extents: vec![VolumeDiskExtent {
                    disk_number: 0,
                    start_bytes: 200 * mib,
                    length_bytes: 500 * mib,
                }],
            },
        ];

        let mut esp = base_partition(
            mib,
            100 * mib,
            PartitionFlags {
                esp: true,
                system: true,
                ..PartitionFlags::default()
            },
        );
        let mut recovery = base_partition(200 * mib, 500 * mib, PartitionFlags::default());

        let bitlocker = BitLockerProbeState::Available(vec![BitLockerStatus {
            device_id: Some(r"\\?\Volume{rec-guid}\".to_owned()),
            drive_letter: None,
            conversion_status: 1,
            protection_status: 0,
            encryption_percentage: 100,
            is_encrypted: true,
        }]);
        let safety = SystemSafetySnapshot {
            fast_startup_enabled: true,
            winre: Some(WinReLocation {
                enabled: true,
                offset_bytes: Some(200 * mib),
                disk_guid: None,
                partition_offset_hint: Some(200 * mib),
                disk_number: None,
                partition_number: None,
            }),
            ..SystemSafetySnapshot::default()
        };

        apply_volume_and_safety(0, None, &mut esp, &volumes, &bitlocker, &safety);
        assert_eq!(esp.filesystem, FileSystemKind::Fat32);
        assert_eq!(esp.label.as_deref(), Some("SYSTEM"));
        assert!(esp.flags.esp && esp.flags.system);
        assert!(!esp.safety.bitlocker_encrypted);
        assert!(esp.safety.fast_startup_enabled);

        apply_volume_and_safety(0, None, &mut recovery, &volumes, &bitlocker, &safety);
        assert_eq!(recovery.filesystem, FileSystemKind::Ntfs);
        assert!(recovery.safety.dirty);
        assert!(recovery.safety.bitlocker_encrypted);
        assert!(recovery.safety.winre_registered);
        assert!(recovery.flags.recovery);
    }

    #[test]
    fn maps_filesystem_names_cleanly() {
        assert_eq!(map_filesystem_kind("NTFS"), FileSystemKind::Ntfs);
        assert_eq!(map_filesystem_kind("fat32"), FileSystemKind::Fat32);
        assert_eq!(map_filesystem_kind("exFAT"), FileSystemKind::ExFat);
        assert_eq!(map_filesystem_kind("ReFS"), FileSystemKind::ReFs);
        assert_eq!(map_filesystem_kind(""), FileSystemKind::Unknown);
        assert_eq!(
            map_filesystem_kind("UDF"),
            FileSystemKind::Other("UDF".to_owned())
        );
    }
}
