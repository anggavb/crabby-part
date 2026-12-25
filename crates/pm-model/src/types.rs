use std::fmt;

use serde::{Deserialize, Serialize};

/// Canonical 16-byte GUID stored in RFC 4122 byte order (big-endian time fields).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        write!(
            f,
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            b[0],
            b[1],
            b[2],
            b[3],
            b[4],
            b[5],
            b[6],
            b[7],
            b[8],
            b[9],
            b[10],
            b[11],
            b[12],
            b[13],
            b[14],
            b[15]
        )
    }
}

/// Physical storage bus type reported by Windows storage properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BusType {
    #[default]
    Unknown,
    Sata,
    Nvme,
    Usb,
    Sas,
    Scsi,
    Virtual,
    Sd,
    Mmc,
    Other,
}

/// Classification of a disk's logical and physical sector sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SectorSizeKind {
    S512,
    S512e,
    S4Kn,
    Other { logical: u32, physical: u32 },
}

impl SectorSizeKind {
    #[must_use]
    pub const fn from_sizes(logical: u32, physical: u32) -> Self {
        match (logical, physical) {
            (512, 512) => Self::S512,
            (512, 4096) => Self::S512e,
            (4096, 4096) => Self::S4Kn,
            _ => Self::Other { logical, physical },
        }
    }
}

/// Partition table format of a physical disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PartitionStyle {
    Gpt,
    Mbr,
    Raw,
}

/// Persistent disk identifier used in layout fingerprints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiskId {
    None,
    MbrSignature(u32),
    GptGuid(Guid),
}

/// Operational and compatibility flags for a physical disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DiskStatus {
    pub online: bool,
    pub read_only: bool,
    pub dynamic: bool,
    pub storage_spaces: bool,
    pub removable: bool,
}

/// Metadata for a single physical disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskInfo {
    pub number: u32,
    pub model: String,
    pub bus: BusType,
    pub capacity_bytes: u64,
    pub logical_sector_size: u32,
    pub physical_sector_size: u32,
    pub partition_style: PartitionStyle,
    pub id: DiskId,
    pub status: DiskStatus,
}

impl DiskInfo {
    #[must_use]
    pub const fn sector_size_kind(&self) -> SectorSizeKind {
        SectorSizeKind::from_sizes(self.logical_sector_size, self.physical_sector_size)
    }
}

/// MBR/GPT partition scheme classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PartitionScheme {
    Primary,
    Extended,
    Logical,
}

/// Detected filesystem on a partition volume.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FileSystemKind {
    Ntfs,
    Fat32,
    Fat16,
    ExFat,
    ReFs,
    Ext4,
    Raw,
    Unknown,
    Other(String),
}

impl FileSystemKind {
    #[must_use]
    pub const fn is_ntfs(&self) -> bool {
        matches!(self, Self::Ntfs)
    }
}

/// Role and attribute flags for a partition (FR-ENUM-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PartitionFlags {
    pub system: bool,
    pub boot: bool,
    pub active: bool,
    pub esp: bool,
    pub msr: bool,
    pub recovery: bool,
    pub hidden: bool,
}

/// Volume-level safety and warning probe results (FR-ENUM-4, FR-ENUM-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PartitionSafety {
    pub bitlocker_encrypted: bool,
    pub dirty: bool,
    pub shadow_copies_present: bool,
    pub pagefile_present: bool,
    pub hiberfil_present: bool,
    pub winre_registered: bool,
    pub fast_startup_enabled: bool,
}

/// Metadata for a single partition on a disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartitionInfo {
    pub start_bytes: u64,
    pub size_bytes: u64,
    pub gpt_type_guid: Option<Guid>,
    pub gpt_unique_guid: Option<Guid>,
    pub mbr_type_id: Option<u8>,
    pub gpt_name: Option<String>,
    pub mount_paths: Vec<String>,
    pub label: Option<String>,
    pub filesystem: FileSystemKind,
    pub used_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub flags: PartitionFlags,
    pub scheme: PartitionScheme,
    #[serde(default)]
    pub safety: PartitionSafety,
}

impl PartitionInfo {
    /// Exclusive end byte offset (`start_bytes + size_bytes`), or `None` on overflow.
    #[must_use]
    pub fn end_bytes(&self) -> Option<u64> {
        self.start_bytes.checked_add(self.size_bytes)
    }

    /// First ASCII drive letter found among `mount_paths` (e.g. `"C:\\"` -> `'C'`).
    #[must_use]
    pub fn drive_letter(&self) -> Option<char> {
        self.mount_paths.iter().find_map(|path| {
            let bytes = path.as_bytes();
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                Some(bytes[0].to_ascii_uppercase() as char)
            } else {
                None
            }
        })
    }
}

/// Either an allocated partition or an unallocated gap on a disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayoutItem {
    Partition(PartitionInfo),
    Unallocated { start: u64, length: u64 },
}

impl LayoutItem {
    #[must_use]
    pub const fn start(&self) -> u64 {
        match self {
            Self::Partition(p) => p.start_bytes,
            Self::Unallocated { start, .. } => *start,
        }
    }

    #[must_use]
    pub const fn length(&self) -> u64 {
        match self {
            Self::Partition(p) => p.size_bytes,
            Self::Unallocated { length, .. } => *length,
        }
    }

    /// Exclusive end byte offset (`start + length`), or `None` on overflow.
    #[must_use]
    pub fn end(&self) -> Option<u64> {
        self.start().checked_add(self.length())
    }
}

/// Conditions that block operations on a disk or partition (FR-ENUM-4, FR-MRG-5).
///
/// Variants act as stable localization keys for the GUI (`@tr()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BlockerReason {
    BitLockerEncrypted,
    DynamicDisk,
    StorageSpaces,
    VolumeDirty,
    NonNtfsFilesystem,
    DiskReadOnly,
    DiskOffline,
    SystemOrBootPartition,
    EspPartition,
    MsrPartition,
    WinReRecoveryPartition,
}

impl BlockerReason {
    /// Stable localization key for UI translation via `@tr()`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::BitLockerEncrypted => "blocker.bitlocker_encrypted",
            Self::DynamicDisk => "blocker.dynamic_disk",
            Self::StorageSpaces => "blocker.storage_spaces",
            Self::VolumeDirty => "blocker.volume_dirty",
            Self::NonNtfsFilesystem => "blocker.non_ntfs_filesystem",
            Self::DiskReadOnly => "blocker.disk_read_only",
            Self::DiskOffline => "blocker.disk_offline",
            Self::SystemOrBootPartition => "blocker.system_or_boot_partition",
            Self::EspPartition => "blocker.esp_partition",
            Self::MsrPartition => "blocker.msr_partition",
            Self::WinReRecoveryPartition => "blocker.winre_recovery_partition",
        }
    }
}

/// Conditions that allow planning/execution but require user warnings (FR-ENUM-5).
///
/// Variants act as stable localization keys for the GUI (`@tr()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WarningReason {
    FastStartupEnabled,
    ShadowCopiesPresent,
    PagefilePresent,
    HiberfilPresent,
    WinReRecoveryPartition,
    RemovableOrUsbDisk,
    MbrPartitionTable,
}

impl WarningReason {
    /// Stable localization key for UI translation via `@tr()`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::FastStartupEnabled => "warning.fast_startup_enabled",
            Self::ShadowCopiesPresent => "warning.shadow_copies_present",
            Self::PagefilePresent => "warning.pagefile_present",
            Self::HiberfilPresent => "warning.hiberfil_present",
            Self::WinReRecoveryPartition => "warning.winre_recovery_partition",
            Self::RemovableOrUsbDisk => "warning.removable_or_usb_disk",
            Self::MbrPartitionTable => "warning.mbr_partition_table",
        }
    }
}

/// Snapshot of a disk and its layout items ordered by byte offset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskLayout {
    pub disk: DiskInfo,
    pub items: Vec<LayoutItem>,
}

impl DiskLayout {
    /// Creates a `DiskLayout` with `items` sorted by ascending start offset.
    #[must_use]
    pub fn new(disk: DiskInfo, mut items: Vec<LayoutItem>) -> Self {
        items.sort_by_key(LayoutItem::start);
        Self { disk, items }
    }

    /// Iterates over all partition items in the layout in stored order.
    pub fn partitions(&self) -> impl Iterator<Item = &PartitionInfo> {
        self.items.iter().filter_map(|item| match item {
            LayoutItem::Partition(p) => Some(p),
            LayoutItem::Unallocated { .. } => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_layout() -> DiskLayout {
        let disk = DiskInfo {
            number: 0,
            model: "NVMe Test Disk".to_owned(),
            bus: BusType::Nvme,
            capacity_bytes: 512 * 1024 * 1024 * 1024,
            logical_sector_size: 512,
            physical_sector_size: 4096,
            partition_style: PartitionStyle::Gpt,
            id: DiskId::GptGuid(Guid::from_bytes([
                0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54,
                0x32, 0x10,
            ])),
            status: DiskStatus {
                online: true,
                read_only: false,
                dynamic: false,
                storage_spaces: false,
                removable: false,
            },
        };
        let os = LayoutItem::Partition(PartitionInfo {
            start_bytes: 1024 * 1024,
            size_bytes: 100 * 1024 * 1024 * 1024,
            gpt_type_guid: Some(Guid::from_bytes([0xaa; 16])),
            gpt_unique_guid: Some(Guid::from_bytes([0xbb; 16])),
            mbr_type_id: None,
            gpt_name: Some("Basic data partition".to_owned()),
            mount_paths: vec!["c:\\".to_owned()],
            label: Some("Windows".to_owned()),
            filesystem: FileSystemKind::Ntfs,
            used_bytes: Some(40 * 1024 * 1024 * 1024),
            free_bytes: Some(60 * 1024 * 1024 * 1024),
            flags: PartitionFlags {
                system: true,
                boot: true,
                ..PartitionFlags::default()
            },
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        });
        let gap = LayoutItem::Unallocated {
            start: 1024 * 1024 + 100 * 1024 * 1024 * 1024,
            length: 10 * 1024 * 1024 * 1024,
        };
        DiskLayout::new(disk, vec![gap, os])
    }

    #[test]
    fn disk_layout_sorts_items_by_start_offset() {
        let layout = sample_layout();
        assert_eq!(layout.items.len(), 2);
        assert!(layout.items[0].start() < layout.items[1].start());
        assert_eq!(layout.partitions().count(), 1);
    }

    #[test]
    fn sector_size_classification_and_guid_display() {
        assert_eq!(SectorSizeKind::from_sizes(512, 512), SectorSizeKind::S512);
        assert_eq!(SectorSizeKind::from_sizes(512, 4096), SectorSizeKind::S512e);
        assert_eq!(SectorSizeKind::from_sizes(4096, 4096), SectorSizeKind::S4Kn);
        assert_eq!(
            SectorSizeKind::from_sizes(1024, 4096),
            SectorSizeKind::Other {
                logical: 1024,
                physical: 4096,
            }
        );

        let layout = sample_layout();
        assert_eq!(layout.disk.sector_size_kind(), SectorSizeKind::S512e);
        let guid = match layout.disk.id {
            DiskId::GptGuid(g) => g,
            _ => panic!("expected GPT GUID"),
        };
        assert_eq!(guid.to_string(), "01234567-89ab-cdef-fedc-ba9876543210");
    }

    #[test]
    fn partition_helpers_handle_drive_letter_and_overflow() {
        let layout = sample_layout();
        let part = layout.partitions().next().unwrap();
        assert_eq!(part.drive_letter(), Some('C'));
        assert_eq!(
            part.end_bytes(),
            Some(1024 * 1024 + 100 * 1024 * 1024 * 1024)
        );
        assert!(part.filesystem.is_ntfs());

        let mut overflowing = part.clone();
        overflowing.start_bytes = u64::MAX - 10;
        overflowing.size_bytes = 20;
        overflowing.mount_paths = vec!["\\Volume{1234}".to_owned()];
        assert_eq!(overflowing.end_bytes(), None);
        assert_eq!(overflowing.drive_letter(), None);
    }

    #[test]
    fn json_round_trip_preserves_domain_types() {
        let layout = sample_layout();
        let json = serde_json::to_string(&layout).unwrap();
        let decoded: DiskLayout = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, layout);

        let blockers = [
            BlockerReason::BitLockerEncrypted,
            BlockerReason::DynamicDisk,
            BlockerReason::StorageSpaces,
            BlockerReason::VolumeDirty,
            BlockerReason::NonNtfsFilesystem,
            BlockerReason::DiskReadOnly,
            BlockerReason::DiskOffline,
            BlockerReason::SystemOrBootPartition,
            BlockerReason::EspPartition,
            BlockerReason::MsrPartition,
            BlockerReason::WinReRecoveryPartition,
        ];
        let warnings = [
            WarningReason::FastStartupEnabled,
            WarningReason::ShadowCopiesPresent,
            WarningReason::PagefilePresent,
            WarningReason::HiberfilPresent,
            WarningReason::WinReRecoveryPartition,
            WarningReason::RemovableOrUsbDisk,
            WarningReason::MbrPartitionTable,
        ];

        assert_eq!(
            serde_json::from_str::<Vec<BlockerReason>>(&serde_json::to_string(&blockers).unwrap())
                .unwrap(),
            blockers
        );
        assert_eq!(
            serde_json::from_str::<Vec<WarningReason>>(&serde_json::to_string(&warnings).unwrap())
                .unwrap(),
            warnings
        );
    }
}
