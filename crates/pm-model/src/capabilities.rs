use serde::{Deserialize, Serialize};

use crate::alignment::MBR_MAX_PARTITION_BYTES;
use crate::types::{
    BlockerReason, BusType, DiskInfo, DiskLayout, LayoutItem, PartitionInfo, PartitionStyle,
    WarningReason,
};

/// Evaluated operation eligibility, blockers, and warnings for a single partition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartitionCapabilities {
    pub can_shrink: bool,
    pub can_extend: bool,
    pub can_move: bool,
    pub can_merge_as_target: bool,
    pub can_merge_as_source: bool,
    pub blockers: Vec<BlockerReason>,
    pub warnings: Vec<WarningReason>,
}

/// Evaluates whether a partition can be shrunk, extended, moved, or merged,
/// returning all applicable blocker and warning codes (FR-ENUM-4, FR-ENUM-5,
/// FR-MRG-5, D8, D10).
#[must_use]
pub fn evaluate_partition_capabilities(
    disk: &DiskInfo,
    part: &PartitionInfo,
    layout: &DiskLayout,
) -> PartitionCapabilities {
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();

    if !disk.status.online {
        blockers.push(BlockerReason::DiskOffline);
    }
    if disk.status.read_only {
        blockers.push(BlockerReason::DiskReadOnly);
    }
    if disk.status.dynamic {
        blockers.push(BlockerReason::DynamicDisk);
    }
    if disk.status.storage_spaces {
        blockers.push(BlockerReason::StorageSpaces);
    }
    if part.safety.bitlocker_encrypted {
        blockers.push(BlockerReason::BitLockerEncrypted);
    }
    if part.safety.dirty {
        blockers.push(BlockerReason::VolumeDirty);
    }

    let hard_blocked = !blockers.is_empty();

    let is_ntfs = part.filesystem.is_ntfs();
    if !is_ntfs {
        blockers.push(BlockerReason::NonNtfsFilesystem);
    }

    let mut protected_source = false;
    if part.flags.system || part.flags.boot {
        blockers.push(BlockerReason::SystemOrBootPartition);
        protected_source = true;
    }
    if part.flags.esp {
        blockers.push(BlockerReason::EspPartition);
        protected_source = true;
    }
    if part.flags.msr {
        blockers.push(BlockerReason::MsrPartition);
        protected_source = true;
    }
    if part.safety.winre_registered {
        blockers.push(BlockerReason::WinReRecoveryPartition);
        protected_source = true;
    }

    if part.safety.fast_startup_enabled {
        warnings.push(WarningReason::FastStartupEnabled);
    }
    if part.safety.shadow_copies_present {
        warnings.push(WarningReason::ShadowCopiesPresent);
    }
    if part.safety.pagefile_present {
        warnings.push(WarningReason::PagefilePresent);
    }
    if part.safety.hiberfil_present {
        warnings.push(WarningReason::HiberfilPresent);
    }
    if part.safety.winre_registered {
        warnings.push(WarningReason::WinReRecoveryPartition);
    }
    if disk.status.removable || disk.bus == BusType::Usb {
        warnings.push(WarningReason::RemovableOrUsbDisk);
    }
    if disk.partition_style == PartitionStyle::Mbr {
        warnings.push(WarningReason::MbrPartitionTable);
    }

    let has_unallocated = layout
        .items
        .iter()
        .any(|item| matches!(item, LayoutItem::Unallocated { length, .. } if *length > 0));
    let at_mbr_limit =
        disk.partition_style == PartitionStyle::Mbr && part.size_bytes >= MBR_MAX_PARTITION_BYTES;

    let ntfs_allowed = is_ntfs && !hard_blocked;

    PartitionCapabilities {
        can_shrink: ntfs_allowed,
        can_extend: ntfs_allowed && has_unallocated && !at_mbr_limit,
        can_move: !hard_blocked && has_unallocated,
        can_merge_as_target: ntfs_allowed,
        can_merge_as_source: ntfs_allowed && !protected_source,
        blockers,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        DiskId, DiskStatus, FileSystemKind, Guid, PartitionFlags, PartitionSafety, PartitionScheme,
    };

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

    fn online_disk(style: PartitionStyle, bus: BusType) -> DiskInfo {
        DiskInfo {
            number: 0,
            model: "Test Disk".to_owned(),
            bus,
            capacity_bytes: 512 * GIB,
            logical_sector_size: 512,
            physical_sector_size: 512,
            partition_style: style,
            id: match style {
                PartitionStyle::Gpt => DiskId::GptGuid(Guid::from_bytes([1; 16])),
                PartitionStyle::Mbr => DiskId::MbrSignature(0x1122_3344),
                PartitionStyle::Raw => DiskId::None,
            },
            status: DiskStatus {
                online: true,
                read_only: false,
                dynamic: false,
                storage_spaces: false,
                removable: false,
            },
        }
    }

    fn ntfs_part() -> PartitionInfo {
        PartitionInfo {
            start_bytes: MIB,
            size_bytes: 100 * GIB,
            gpt_type_guid: None,
            gpt_unique_guid: None,
            mbr_type_id: None,
            gpt_name: None,
            mount_paths: vec!["D:\\".to_owned()],
            label: Some("Data".to_owned()),
            filesystem: FileSystemKind::Ntfs,
            used_bytes: Some(20 * GIB),
            free_bytes: Some(80 * GIB),
            flags: PartitionFlags::default(),
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        }
    }

    fn layout_with(disk: &DiskInfo, part: &PartitionInfo, free_gap: u64) -> DiskLayout {
        let mut items = vec![LayoutItem::Partition(part.clone())];
        if free_gap > 0 {
            items.push(LayoutItem::Unallocated {
                start: part.start_bytes + part.size_bytes,
                length: free_gap,
            });
        }
        DiskLayout::new(disk.clone(), items)
    }

    #[test]
    fn clean_ntfs_with_unallocated_allows_all_operations() {
        let disk = online_disk(PartitionStyle::Gpt, BusType::Nvme);
        let part = ntfs_part();
        let layout = layout_with(&disk, &part, 20 * GIB);
        let caps = evaluate_partition_capabilities(&disk, &part, &layout);

        assert!(caps.can_shrink);
        assert!(caps.can_extend);
        assert!(caps.can_move);
        assert!(caps.can_merge_as_target);
        assert!(caps.can_merge_as_source);
        assert!(caps.blockers.is_empty());
        assert!(caps.warnings.is_empty());
    }

    #[test]
    fn hard_blockers_disable_every_operation() {
        type Mutator = fn(&mut DiskInfo, &mut PartitionInfo);
        let cases: &[(&str, Mutator, BlockerReason)] = &[
            (
                "offline",
                |d, _| d.status.online = false,
                BlockerReason::DiskOffline,
            ),
            (
                "read_only",
                |d, _| d.status.read_only = true,
                BlockerReason::DiskReadOnly,
            ),
            (
                "dynamic",
                |d, _| d.status.dynamic = true,
                BlockerReason::DynamicDisk,
            ),
            (
                "storage_spaces",
                |d, _| d.status.storage_spaces = true,
                BlockerReason::StorageSpaces,
            ),
            (
                "bitlocker",
                |_, p| p.safety.bitlocker_encrypted = true,
                BlockerReason::BitLockerEncrypted,
            ),
            (
                "dirty",
                |_, p| p.safety.dirty = true,
                BlockerReason::VolumeDirty,
            ),
        ];

        for &(name, mutate, expected_blocker) in cases {
            let mut disk = online_disk(PartitionStyle::Gpt, BusType::Sata);
            let mut part = ntfs_part();
            mutate(&mut disk, &mut part);
            let layout = layout_with(&disk, &part, 10 * GIB);
            let caps = evaluate_partition_capabilities(&disk, &part, &layout);

            assert!(!caps.can_shrink, "{name}");
            assert!(!caps.can_extend, "{name}");
            assert!(!caps.can_move, "{name}");
            assert!(!caps.can_merge_as_target, "{name}");
            assert!(!caps.can_merge_as_source, "{name}");
            assert_eq!(caps.blockers, vec![expected_blocker], "{name}");
        }
    }

    #[test]
    fn non_ntfs_allows_move_only_unless_hard_blocked() {
        let disk = online_disk(PartitionStyle::Gpt, BusType::Nvme);
        let mut part = ntfs_part();
        part.filesystem = FileSystemKind::Fat32;
        let layout = layout_with(&disk, &part, 10 * GIB);
        let caps = evaluate_partition_capabilities(&disk, &part, &layout);

        assert!(!caps.can_shrink);
        assert!(!caps.can_extend);
        assert!(caps.can_move);
        assert!(!caps.can_merge_as_target);
        assert!(!caps.can_merge_as_source);
        assert_eq!(caps.blockers, vec![BlockerReason::NonNtfsFilesystem]);

        // Adding a hard blocker (dirty/bitlocker/offline) disables move too.
        part.safety.bitlocker_encrypted = true;
        let blocked = evaluate_partition_capabilities(&disk, &part, &layout);
        assert!(!blocked.can_move);
        assert!(
            blocked
                .blockers
                .contains(&BlockerReason::BitLockerEncrypted)
        );
        assert!(blocked.blockers.contains(&BlockerReason::NonNtfsFilesystem));
    }

    #[test]
    fn system_esp_msr_and_winre_block_merge_source_only() {
        type PartMutator = fn(&mut PartitionInfo);
        let cases: &[(&str, PartMutator, BlockerReason)] = &[
            (
                "system",
                |p| p.flags.system = true,
                BlockerReason::SystemOrBootPartition,
            ),
            (
                "boot",
                |p| p.flags.boot = true,
                BlockerReason::SystemOrBootPartition,
            ),
            ("esp", |p| p.flags.esp = true, BlockerReason::EspPartition),
            ("msr", |p| p.flags.msr = true, BlockerReason::MsrPartition),
            (
                "winre",
                |p| p.safety.winre_registered = true,
                BlockerReason::WinReRecoveryPartition,
            ),
        ];

        for &(name, mutate, expected_blocker) in cases {
            let disk = online_disk(PartitionStyle::Gpt, BusType::Nvme);
            let mut part = ntfs_part();
            part.mount_paths = vec!["C:\\".to_owned()];
            mutate(&mut part);
            let layout = layout_with(&disk, &part, 10 * GIB);
            let caps = evaluate_partition_capabilities(&disk, &part, &layout);

            assert!(caps.can_shrink, "{name}");
            assert!(caps.can_extend, "{name}");
            assert!(caps.can_move, "{name}");
            assert!(caps.can_merge_as_target, "{name}");
            assert!(!caps.can_merge_as_source, "{name}");
            assert!(caps.blockers.contains(&expected_blocker), "{name}");
        }

        // Unregistered Recovery flag alone does not block merge source (FR-MRG-5).
        let disk = online_disk(PartitionStyle::Gpt, BusType::Nvme);
        let mut part = ntfs_part();
        part.flags.recovery = true;
        let layout = layout_with(&disk, &part, 10 * GIB);
        let caps = evaluate_partition_capabilities(&disk, &part, &layout);
        assert!(caps.can_merge_as_source);
        assert!(
            !caps
                .warnings
                .contains(&WarningReason::WinReRecoveryPartition)
        );
    }

    #[test]
    fn no_unallocated_disables_extend_and_move_and_mbr_limit_caps_extend() {
        let gpt = online_disk(PartitionStyle::Gpt, BusType::Nvme);
        let part = ntfs_part();
        let no_gap = layout_with(&gpt, &part, 0);
        let caps = evaluate_partition_capabilities(&gpt, &part, &no_gap);
        assert!(caps.can_shrink);
        assert!(!caps.can_extend);
        assert!(!caps.can_move);
        assert!(caps.can_merge_as_target);
        assert!(caps.can_merge_as_source);

        // MBR disk at 2 TiB limit cannot extend even if unallocated exists.
        let mbr = online_disk(PartitionStyle::Mbr, BusType::Sata);
        let mut big = ntfs_part();
        big.size_bytes = MBR_MAX_PARTITION_BYTES;
        let mbr_layout = layout_with(&mbr, &big, 10 * GIB);
        let mbr_caps = evaluate_partition_capabilities(&mbr, &big, &mbr_layout);
        assert!(!mbr_caps.can_extend);
        assert!(mbr_caps.can_shrink);
        assert!(mbr_caps.can_move);
        assert!(
            mbr_caps
                .warnings
                .contains(&WarningReason::MbrPartitionTable)
        );
    }

    #[test]
    fn warnings_and_localization_codes_cover_all_fr_enum_5_cases() {
        let mut disk = online_disk(PartitionStyle::Mbr, BusType::Usb);
        disk.status.removable = true;
        let mut part = ntfs_part();
        part.safety = PartitionSafety {
            bitlocker_encrypted: false,
            dirty: false,
            shadow_copies_present: true,
            pagefile_present: true,
            hiberfil_present: true,
            winre_registered: true,
            fast_startup_enabled: true,
        };
        let layout = layout_with(&disk, &part, 10 * GIB);
        let caps = evaluate_partition_capabilities(&disk, &part, &layout);

        assert_eq!(
            caps.warnings,
            vec![
                WarningReason::FastStartupEnabled,
                WarningReason::ShadowCopiesPresent,
                WarningReason::PagefilePresent,
                WarningReason::HiberfilPresent,
                WarningReason::WinReRecoveryPartition,
                WarningReason::RemovableOrUsbDisk,
                WarningReason::MbrPartitionTable,
            ]
        );
        // Warnings alone do not block shrink/extend/move/merge-target.
        assert!(caps.can_shrink);
        assert!(caps.can_extend);
        assert!(caps.can_move);
        assert!(caps.can_merge_as_target);
        // winre_registered blocks merge as source.
        assert!(!caps.can_merge_as_source);

        for reason in caps.warnings {
            assert!(reason.code().starts_with("warning."));
        }
        for reason in [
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
        ] {
            assert!(reason.code().starts_with("blocker."));
        }
    }

    #[test]
    fn non_ntfs_esp_on_disk_with_unallocated_stays_movable_and_non_resizable() {
        let disk = online_disk(PartitionStyle::Gpt, BusType::Nvme);
        let mut esp = ntfs_part();
        esp.filesystem = FileSystemKind::Fat32;
        esp.flags.esp = true;
        let layout = layout_with(&disk, &esp, 100 * MIB);
        let caps = evaluate_partition_capabilities(&disk, &esp, &layout);

        assert!(caps.can_move);
        assert!(!caps.can_shrink);
        assert!(!caps.can_extend);
        assert!(!caps.can_merge_as_target);
        assert!(!caps.can_merge_as_source);
        assert_eq!(
            caps.blockers,
            vec![
                BlockerReason::NonNtfsFilesystem,
                BlockerReason::EspPartition
            ]
        );
    }

    #[test]
    fn json_round_trip_without_safety_field_uses_defaults() {
        let raw = r#"{
            "start_bytes": 1048576,
            "size_bytes": 10485760,
            "gpt_type_guid": null,
            "gpt_unique_guid": null,
            "mbr_type_id": null,
            "gpt_name": null,
            "mount_paths": [],
            "label": null,
            "filesystem": "Ntfs",
            "used_bytes": null,
            "free_bytes": null,
            "flags": {
                "system": false,
                "boot": false,
                "active": false,
                "esp": false,
                "msr": false,
                "recovery": false,
                "hidden": false
            },
            "scheme": "Primary"
        }"#;
        let parsed: PartitionInfo = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.safety, PartitionSafety::default());
    }
}
