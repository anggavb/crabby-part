//! Pure mapping from `pm_platform::EnumeratedDisk` to MainWindow Disk List, Map, Table & Detail.

use pm_engine::UnitMode;
use pm_model::{
    BusType, DiskLayout, FileSystemKind, LayoutItem, PartitionInfo, PartitionScheme,
    PartitionStyle, SectorSizeKind, evaluate_partition_capabilities,
};
use pm_platform::EnumeratedDisk;

const KIB: f64 = 1024.0;
const MIB: f64 = 1024.0 * KIB;
const GIB: f64 = 1024.0 * MIB;
const MIN_MAP_WEIGHT: f32 = 0.06;

/// Disk-level blocker banner category matching `#1173` and `#1403`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskBlockerKind {
    None,
    BitLocker,
    Offline,
    ReadOnly,
    Dynamic,
    StorageSpaces,
}

/// View-model data for one card in the left Disk List (`§3.3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskCardView {
    pub disk_number: u32,
    pub model: String,
    pub bus_label: &'static str,
    pub capacity_label: String,
    pub sector_label: String,
    pub style_label: &'static str,
    pub status_badge: &'static str,
    pub blocker_kind: DiskBlockerKind,
}

/// View-model data for one item in both the Graphical Disk Map (`§3.4`) and Partition Table (`§3.5`).
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutItemView {
    pub item_index: usize,
    pub is_unallocated: bool,
    pub mount_path: String,
    pub label: String,
    pub fs_label: String,
    pub capacity_label: String,
    pub used_label: String,
    pub free_label: String,
    pub scheme_label: &'static str,
    pub offset_range_label: String,
    pub flags_label: String,
    pub used_ratio: f32,
    pub weight: f32,
    /// `0=mint`, `1=coral`, `2=lavender`, `3=neutral`.
    pub tone_index: i32,
    pub status_icon: &'static str,
    pub status_text: &'static str,
    pub tooltip_reason: String,
    pub blocked: bool,
    pub blocker_hint: String,
    pub can_shrink: bool,
    pub can_extend: bool,
    pub can_merge: bool,
    pub can_move: bool,
}

/// View-model metadata for `PartitionDetailDialog` (`#967`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartitionDetailView {
    pub title: String,
    pub offset_range: String,
    pub partition_guid: String,
    pub cluster_sector_bitlocker: String,
    pub ntfs_dirty_flags: String,
    pub bounds_compare: String,
}

/// Formats bytes concisely following `AppSettings.unit_mode` (MiB/GiB or MB/GB).
pub fn format_size(bytes: u64, unit_mode: UnitMode) -> String {
    match unit_mode {
        UnitMode::Binary => {
            if bytes >= GIB as u64 {
                format!("{:.1} GiB", bytes as f64 / GIB)
            } else if bytes >= MIB as u64 {
                format!("{:.0} MiB", bytes as f64 / MIB)
            } else {
                format!("{:.0} KiB", bytes as f64 / KIB)
            }
        }
        UnitMode::Decimal => {
            if bytes >= 1_000_000_000 {
                format!("{:.1} GB", bytes as f64 / 1_000_000_000.0)
            } else if bytes >= 1_000_000 {
                format!("{:.0} MB", bytes as f64 / 1_000_000.0)
            } else {
                format!("{:.0} KB", bytes as f64 / 1_000.0)
            }
        }
    }
}

/// Computes normalized proportional Disk Map weights with a minimum click width clamp
/// so tiny partitions (ESP, MSR, Recovery) remain easy to click (`FR-ENUM-3`).
pub fn compute_block_weights(lengths: &[u64], min_weight: f32) -> Vec<f32> {
    if lengths.is_empty() {
        return Vec::new();
    }
    let total: f64 = lengths.iter().map(|&v| v as f64).sum();
    if total <= 0.0 {
        let eq = 1.0 / lengths.len() as f32;
        return vec![eq; lengths.len()];
    }

    let clamped_min = min_weight.clamp(0.0, 1.0 / lengths.len() as f32);
    let mut weights: Vec<f32> = lengths
        .iter()
        .map(|&len| ((len as f64 / total) as f32).max(clamped_min))
        .collect();
    let sum: f32 = weights.iter().sum();
    if sum > 0.0 {
        for w in &mut weights {
            *w /= sum;
        }
    }
    weights
}

/// Determines the highest-priority disk-level blocker banner for `#1173` / `#1403`.
pub fn detect_disk_blocker(layout: &DiskLayout) -> DiskBlockerKind {
    if !layout.disk.status.online {
        DiskBlockerKind::Offline
    } else if layout.disk.status.dynamic {
        DiskBlockerKind::Dynamic
    } else if layout.disk.status.storage_spaces {
        DiskBlockerKind::StorageSpaces
    } else if layout.disk.status.read_only {
        DiskBlockerKind::ReadOnly
    } else if layout.partitions().any(|p| p.safety.bitlocker_encrypted) {
        DiskBlockerKind::BitLocker
    } else {
        DiskBlockerKind::None
    }
}

/// Converts enumerated disks into left-panel `DiskCardView` records.
pub fn build_disk_cards(disks: &[EnumeratedDisk], unit_mode: UnitMode) -> Vec<DiskCardView> {
    disks
        .iter()
        .map(|entry| {
            let d = &entry.layout.disk;
            let blocker_kind = detect_disk_blocker(&entry.layout);
            let status_badge = match blocker_kind {
                DiskBlockerKind::Offline => "Offline",
                DiskBlockerKind::Dynamic => "LDM",
                DiskBlockerKind::StorageSpaces => "Spaces",
                DiskBlockerKind::ReadOnly => "Read-only",
                DiskBlockerKind::BitLocker => "BitLocker",
                DiskBlockerKind::None => "Online",
            };
            DiskCardView {
                disk_number: d.number,
                model: if d.model.trim().is_empty() {
                    format!("Disk {}", d.number)
                } else {
                    d.model.clone()
                },
                bus_label: bus_label(d.bus),
                capacity_label: format_size(d.capacity_bytes, unit_mode),
                sector_label: sector_label(d.sector_size_kind()),
                style_label: style_label(d.partition_style),
                status_badge,
                blocker_kind,
            }
        })
        .collect()
}

/// Converts a disk layout's items into synchronized Disk Map & Partition Table rows.
pub fn build_layout_views(layout: &DiskLayout, unit_mode: UnitMode) -> Vec<LayoutItemView> {
    let lengths: Vec<u64> = layout.items.iter().map(LayoutItem::length).collect();
    let weights = compute_block_weights(&lengths, MIN_MAP_WEIGHT);

    layout
        .items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let weight = weights[idx];
            match item {
                LayoutItem::Unallocated { start, length } => {
                    let end = start.saturating_add(*length);
                    LayoutItemView {
                        item_index: idx,
                        is_unallocated: true,
                        mount_path: "—".to_owned(),
                        label: "Unallocated".to_owned(),
                        fs_label: "—".to_owned(),
                        capacity_label: format_size(*length, unit_mode),
                        used_label: "—".to_owned(),
                        free_label: format_size(*length, unit_mode),
                        scheme_label: "Gap",
                        offset_range_label: format!(
                            "{} – {}",
                            format_size(*start, unit_mode),
                            format_size(end, unit_mode)
                        ),
                        flags_label: "—".to_owned(),
                        used_ratio: 0.0,
                        weight,
                        tone_index: 3,
                        status_icon: "",
                        status_text: "Free",
                        tooltip_reason: String::new(),
                        blocked: true,
                        blocker_hint: "Unallocated".to_owned(),
                        can_shrink: false,
                        can_extend: false,
                        can_merge: false,
                        can_move: false,
                    }
                }
                LayoutItem::Partition(p) => build_partition_view(layout, idx, p, weight, unit_mode),
            }
        })
        .collect()
}

fn build_partition_view(
    layout: &DiskLayout,
    idx: usize,
    p: &PartitionInfo,
    weight: f32,
    unit_mode: UnitMode,
) -> LayoutItemView {
    let caps = evaluate_partition_capabilities(&layout.disk, p, layout);
    let end = p.end_bytes().unwrap_or(p.start_bytes);
    let mount_path = p
        .drive_letter()
        .map(|c| format!("{c}:"))
        .or_else(|| {
            p.mount_paths
                .iter()
                .find(|m| {
                    let t = m.trim();
                    !t.is_empty()
                        && t.get(..11)
                            .is_none_or(|prefix| !prefix.eq_ignore_ascii_case(r"\\?\Volume{"))
                })
                .cloned()
        })
        .unwrap_or_else(|| "—".to_owned());
    let label = p
        .label
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| p.gpt_name.as_deref().filter(|s| !s.trim().is_empty()))
        .unwrap_or("Partition")
        .to_owned();
    let used_label = p
        .used_bytes
        .map(|v| format_size(v, unit_mode))
        .unwrap_or_else(|| "—".to_owned());
    let free_label = p
        .free_bytes
        .map(|v| format_size(v, unit_mode))
        .unwrap_or_else(|| "—".to_owned());
    let used_ratio = match (p.used_bytes, p.size_bytes) {
        (Some(used), size) if size > 0 => (used as f64 / size as f64).clamp(0.0, 1.0) as f32,
        _ => 0.0,
    };

    let has_hard_blocker = !caps.can_shrink && !caps.can_extend && !caps.can_move;
    let (status_icon, status_text) = if has_hard_blocker {
        ("⛔", "Blocked")
    } else if !caps.warnings.is_empty() || !caps.blockers.is_empty() {
        ("⚠", "Warn")
    } else {
        ("✓", "OK")
    };

    let mut reasons: Vec<&'static str> = caps.blockers.iter().map(|b| b.code()).collect();
    reasons.extend(caps.warnings.iter().map(|w| w.code()));
    let tooltip_reason = reasons.join(", ");

    let blocker_hint = if p.safety.bitlocker_encrypted {
        "BitLocker".to_owned()
    } else if let Some(first) = caps.blockers.first() {
        first.code().to_owned()
    } else {
        String::new()
    };

    let tone_index = if p.flags.system || p.flags.boot || p.flags.esp || p.flags.recovery {
        1
    } else if p.filesystem.is_ntfs() {
        0
    } else {
        2
    };

    LayoutItemView {
        item_index: idx,
        is_unallocated: false,
        mount_path,
        label,
        fs_label: fs_label(&p.filesystem),
        capacity_label: format_size(p.size_bytes, unit_mode),
        used_label,
        free_label,
        scheme_label: scheme_label(p.scheme),
        offset_range_label: format!(
            "{} – {}",
            format_size(p.start_bytes, unit_mode),
            format_size(end, unit_mode)
        ),
        flags_label: format_flags(p),
        used_ratio,
        weight,
        tone_index,
        status_icon,
        status_text,
        tooltip_reason,
        blocked: has_hard_blocker,
        blocker_hint,
        can_shrink: caps.can_shrink,
        can_extend: caps.can_extend,
        can_merge: caps.can_merge_as_target,
        can_move: caps.can_move,
    }
}

/// Builds `PartitionDetailDialog` (`#967`) metadata from a real `DiskLayout` item.
pub fn build_partition_detail(
    layout: &DiskLayout,
    item_index: usize,
    unit_mode: UnitMode,
) -> Option<PartitionDetailView> {
    let item = layout.items.get(item_index)?;
    let sector = u64::from(layout.disk.logical_sector_size.max(1));
    match item {
        LayoutItem::Unallocated { start, length } => {
            let end = start.saturating_add(*length);
            Some(PartitionDetailView {
                title: "Unallocated".to_owned(),
                offset_range: format!(
                    "{} – {} (LBA {} – {})",
                    format_size(*start, unit_mode),
                    format_size(end, unit_mode),
                    start / sector,
                    end / sector
                ),
                partition_guid: "—".to_owned(),
                cluster_sector_bitlocker: format!(
                    "{} · —",
                    sector_label(layout.disk.sector_size_kind())
                ),
                ntfs_dirty_flags: "—".to_owned(),
                bounds_compare: String::new(),
            })
        }
        LayoutItem::Partition(p) => {
            let end = p.end_bytes().unwrap_or(p.start_bytes);
            let title = p
                .drive_letter()
                .map(|c| format!("{c}: {}", p.label.as_deref().unwrap_or("Partition")))
                .or_else(|| p.label.clone())
                .or_else(|| p.gpt_name.clone())
                .unwrap_or_else(|| "Partition".to_owned());
            let guid = p
                .gpt_unique_guid
                .map(|g| format!("{{{g}}}"))
                .unwrap_or_else(|| "—".to_owned());
            let bitlocker = if p.safety.bitlocker_encrypted {
                "BitLocker / Encrypted (Blocked)"
            } else {
                "Unencrypted"
            };
            let dirty = if p.safety.dirty { "Dirty" } else { "Clean" };
            let flags = format_flags(p);
            Some(PartitionDetailView {
                title,
                offset_range: format!(
                    "{} – {} (LBA {} – {})",
                    format_size(p.start_bytes, unit_mode),
                    format_size(end, unit_mode),
                    p.start_bytes / sector,
                    end / sector
                ),
                partition_guid: guid,
                cluster_sector_bitlocker: format!(
                    "{} · {} · {bitlocker}",
                    fs_label(&p.filesystem),
                    sector_label(layout.disk.sector_size_kind())
                ),
                ntfs_dirty_flags: format!("{dirty} · {flags}"),
                bounds_compare: String::new(),
            })
        }
    }
}

fn format_flags(p: &PartitionInfo) -> String {
    let mut parts = Vec::new();
    if p.flags.system {
        parts.push("System");
    }
    if p.flags.boot {
        parts.push("Boot");
    }
    if p.flags.active {
        parts.push("Active");
    }
    if p.flags.esp {
        parts.push("ESP");
    }
    if p.flags.msr {
        parts.push("MSR");
    }
    if p.flags.recovery {
        parts.push("Recovery");
    }
    if p.flags.hidden {
        parts.push("Hidden");
    }
    if parts.is_empty() {
        "—".to_owned()
    } else {
        parts.join(" · ")
    }
}

const fn bus_label(bus: BusType) -> &'static str {
    match bus {
        BusType::Nvme => "NVMe",
        BusType::Sata => "SATA",
        BusType::Usb => "USB",
        BusType::Sas => "SAS",
        BusType::Scsi => "SCSI",
        BusType::Virtual => "Virtual",
        BusType::Sd => "SD",
        BusType::Mmc => "MMC",
        BusType::Other => "Other",
        BusType::Unknown => "Unknown",
    }
}

fn sector_label(kind: SectorSizeKind) -> String {
    match kind {
        SectorSizeKind::S512 => "512".to_owned(),
        SectorSizeKind::S512e => "512e".to_owned(),
        SectorSizeKind::S4Kn => "4Kn".to_owned(),
        SectorSizeKind::Other { logical, physical } => format!("{logical}/{physical}"),
    }
}

const fn style_label(style: PartitionStyle) -> &'static str {
    match style {
        PartitionStyle::Gpt => "GPT",
        PartitionStyle::Mbr => "MBR",
        PartitionStyle::Raw => "RAW",
    }
}

const fn scheme_label(scheme: PartitionScheme) -> &'static str {
    match scheme {
        PartitionScheme::Primary => "Primary",
        PartitionScheme::Extended => "Extended",
        PartitionScheme::Logical => "Logical",
    }
}

fn fs_label(fs: &FileSystemKind) -> String {
    match fs {
        FileSystemKind::Ntfs => "NTFS".to_owned(),
        FileSystemKind::Fat32 => "FAT32".to_owned(),
        FileSystemKind::Fat16 => "FAT16".to_owned(),
        FileSystemKind::ExFat => "exFAT".to_owned(),
        FileSystemKind::ReFs => "ReFS".to_owned(),
        FileSystemKind::Ext4 => "ext4".to_owned(),
        FileSystemKind::Raw => "RAW".to_owned(),
        FileSystemKind::Unknown => "Unknown".to_owned(),
        FileSystemKind::Other(name) => name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::{DiskId, DiskInfo, DiskStatus, Guid, PartitionFlags, PartitionSafety};

    const MIB_U64: u64 = 1024 * 1024;
    const GIB_U64: u64 = 1024 * MIB_U64;

    fn sample_layout(bitlocker: bool, read_only: bool) -> DiskLayout {
        let disk = DiskInfo {
            number: 0,
            model: "Test NVMe".to_owned(),
            bus: BusType::Nvme,
            capacity_bytes: 500 * GIB_U64,
            logical_sector_size: 512,
            physical_sector_size: 4096,
            partition_style: PartitionStyle::Gpt,
            id: DiskId::GptGuid(Guid::from_bytes([1; 16])),
            status: DiskStatus {
                online: true,
                read_only,
                ..DiskStatus::default()
            },
        };
        let esp = PartitionInfo {
            start_bytes: MIB_U64,
            size_bytes: 100 * MIB_U64,
            gpt_type_guid: None,
            gpt_unique_guid: Some(Guid::from_bytes([2; 16])),
            mbr_type_id: None,
            gpt_name: Some("EFI".to_owned()),
            mount_paths: Vec::new(),
            label: Some("ESP".to_owned()),
            filesystem: FileSystemKind::Fat32,
            used_bytes: Some(30 * MIB_U64),
            free_bytes: Some(70 * MIB_U64),
            flags: PartitionFlags {
                esp: true,
                system: true,
                ..PartitionFlags::default()
            },
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        };
        let c = PartitionInfo {
            start_bytes: 101 * MIB_U64,
            size_bytes: 400 * GIB_U64,
            gpt_type_guid: None,
            gpt_unique_guid: Some(Guid::from_bytes([3; 16])),
            mbr_type_id: None,
            gpt_name: Some("Basic data".to_owned()),
            mount_paths: vec!["C:\\".to_owned()],
            label: Some("Windows".to_owned()),
            filesystem: FileSystemKind::Ntfs,
            used_bytes: Some(200 * GIB_U64),
            free_bytes: Some(200 * GIB_U64),
            flags: PartitionFlags {
                boot: true,
                ..PartitionFlags::default()
            },
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety {
                bitlocker_encrypted: bitlocker,
                ..PartitionSafety::default()
            },
        };
        let gap = LayoutItem::Unallocated {
            start: 101 * MIB_U64 + 400 * GIB_U64,
            length: 50 * GIB_U64,
        };
        DiskLayout::new(
            disk,
            vec![LayoutItem::Partition(esp), LayoutItem::Partition(c), gap],
        )
    }

    #[test]
    fn block_weights_enforce_minimum_click_width_and_normalize() {
        let weights = compute_block_weights(&[100 * MIB_U64, 500 * GIB_U64, 16 * MIB_U64], 0.06);
        assert_eq!(weights.len(), 3);
        let sum: f32 = weights.iter().sum();
        assert!((sum - 1.0).abs() < 0.001);
        assert!(weights[0] >= 0.05);
        assert!(weights[2] >= 0.05);
        assert!(weights[1] > weights[0]);
    }

    #[test]
    fn detects_bitlocker_and_other_disk_blockers() {
        assert_eq!(
            detect_disk_blocker(&sample_layout(true, false)),
            DiskBlockerKind::BitLocker
        );
        assert_eq!(
            detect_disk_blocker(&sample_layout(false, true)),
            DiskBlockerKind::ReadOnly
        );
        assert_eq!(
            detect_disk_blocker(&sample_layout(false, false)),
            DiskBlockerKind::None
        );
    }

    #[test]
    fn builds_synchronized_views_and_detail_with_unit_formatting() {
        let layout = sample_layout(false, false);
        let bin_views = build_layout_views(&layout, UnitMode::Binary);
        let dec_views = build_layout_views(&layout, UnitMode::Decimal);
        assert_eq!(bin_views.len(), 3);
        assert_eq!(bin_views[1].mount_path, "C:");
        assert!(bin_views[1].capacity_label.ends_with("GiB"));
        assert!(dec_views[1].capacity_label.ends_with("GB"));
        assert!(bin_views[1].can_shrink);
        assert!(!bin_views[0].can_shrink); // FAT32 ESP

        let detail = build_partition_detail(&layout, 1, UnitMode::Binary).expect("detail");
        assert_eq!(detail.title, "C: Windows");
        assert!(detail.offset_range.contains("LBA"));
        assert!(detail.cluster_sector_bitlocker.contains("NTFS"));
    }

    #[test]
    fn hides_raw_volume_guid_paths_from_mount_path() {
        let mut layout = sample_layout(false, false);
        if let LayoutItem::Partition(esp) = &mut layout.items[0] {
            esp.mount_paths = vec![r"\\?\Volume{12f266b2-8990-4cba-995a-8f3112cb38b8}\".to_owned()];
        }
        let views = build_layout_views(&layout, UnitMode::Binary);
        assert_eq!(views[0].mount_path, "—");
        assert_eq!(views[0].label, "ESP");

        if let LayoutItem::Partition(esp) = &mut layout.items[0] {
            esp.mount_paths = vec![
                r"\\?\Volume{12f266b2-8990-4cba-995a-8f3112cb38b8}\".to_owned(),
                r"mnt\efi\".to_owned(),
            ];
        }
        let views_with_folder = build_layout_views(&layout, UnitMode::Binary);
        assert_eq!(views_with_folder[0].mount_path, r"mnt\efi\");
    }
}
