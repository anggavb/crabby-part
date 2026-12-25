//! Pure layout math, GUID conversion, flag detection, and unallocated gap calculation.

use pm_model::{
    BusType, Guid, LayoutItem, PartitionFlags, PartitionInfo, PartitionScheme, PartitionStyle,
};
use windows::Win32::Storage::FileSystem::{
    BusTypeAta, BusTypeAtapi, BusTypeFileBackedVirtual, BusTypeMmc, BusTypeNvme, BusTypeRAID,
    BusTypeSas, BusTypeSata, BusTypeScsi, BusTypeSd, BusTypeSpaces, BusTypeSsa, BusTypeUnknown,
    BusTypeUsb, BusTypeVirtual, STORAGE_BUS_TYPE,
};
use windows::core::GUID;

/// EFI System Partition GPT type GUID (`C12A7328-F81F-11D2-BA4B-00A0C93EC93B`).
pub const GPT_TYPE_ESP: Guid = Guid::from_bytes([
    0xC1, 0x2A, 0x73, 0x28, 0xF8, 0x1F, 0x11, 0xD2, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
]);
/// Microsoft Reserved Partition GPT type GUID (`E3C9E316-0B5C-4DB8-817D-F92DF00215AE`).
pub const GPT_TYPE_MSR: Guid = Guid::from_bytes([
    0xE3, 0xC9, 0xE3, 0x16, 0x0B, 0x5C, 0x4D, 0xB8, 0x81, 0x7D, 0xF9, 0x2D, 0xF0, 0x02, 0x15, 0xAE,
]);
/// Windows Recovery Environment GPT type GUID (`DE94BBA4-06D1-4D40-A16A-BFD50179D6AC`).
pub const GPT_TYPE_RECOVERY: Guid = Guid::from_bytes([
    0xDE, 0x94, 0xBB, 0xA4, 0x06, 0xD1, 0x4D, 0x40, 0xA1, 0x6A, 0xBF, 0xD5, 0x01, 0x79, 0xD6, 0xAC,
]);
/// Windows LDM Metadata GPT type GUID (`5808C8AA-7E8F-42E0-85D2-E1E90434CFB3`).
pub const GPT_TYPE_LDM_METADATA: Guid = Guid::from_bytes([
    0x58, 0x08, 0xC8, 0xAA, 0x7E, 0x8F, 0x42, 0xE0, 0x85, 0xD2, 0xE1, 0xE9, 0x04, 0x34, 0xCF, 0xB3,
]);
/// Windows LDM Data GPT type GUID (`AF9B60A0-1431-4F62-BC68-3311714A69AD`).
pub const GPT_TYPE_LDM_DATA: Guid = Guid::from_bytes([
    0xAF, 0x9B, 0x60, 0xA0, 0x14, 0x31, 0x4F, 0x62, 0xBC, 0x68, 0x33, 0x11, 0x71, 0x4A, 0x69, 0xAD,
]);

const GPT_ATTR_HIDDEN: u64 = 0x4000_0000_0000_0000;
const GPT_ATTR_PLATFORM_REQUIRED: u64 = 0x0000_0000_0000_0001;
const MBR_TYPE_LDM: u8 = 0x42;
const MBR_TYPE_RECOVERY: u8 = 0x27;
const MBR_TYPE_ESP: u8 = 0xEF;

/// Converts a Windows little-endian `GUID` struct into canonical RFC 4122 big-endian bytes.
pub(crate) fn win_guid_to_model(g: GUID) -> Guid {
    let d1 = g.data1.to_be_bytes();
    let d2 = g.data2.to_be_bytes();
    let d3 = g.data3.to_be_bytes();
    let d4 = g.data4;
    Guid::from_bytes([
        d1[0], d1[1], d1[2], d1[3], d2[0], d2[1], d3[0], d3[1], d4[0], d4[1], d4[2], d4[3], d4[4],
        d4[5], d4[6], d4[7],
    ])
}

#[allow(non_upper_case_globals)]
pub(crate) fn map_bus_type(bus: STORAGE_BUS_TYPE) -> BusType {
    match bus {
        BusTypeUnknown => BusType::Unknown,
        BusTypeScsi | BusTypeSsa | BusTypeRAID => BusType::Scsi,
        BusTypeAtapi | BusTypeAta | BusTypeSata => BusType::Sata,
        BusTypeUsb => BusType::Usb,
        BusTypeSas => BusType::Sas,
        BusTypeSd => BusType::Sd,
        BusTypeMmc => BusType::Mmc,
        BusTypeVirtual | BusTypeFileBackedVirtual => BusType::Virtual,
        BusTypeNvme => BusType::Nvme,
        BusTypeSpaces => BusType::Other,
        _ => BusType::Other,
    }
}

pub(crate) fn map_wmi_bus_type(code: u16) -> BusType {
    map_bus_type(STORAGE_BUS_TYPE(code as i32))
}

pub(crate) fn is_spaces_bus(bus: STORAGE_BUS_TYPE) -> bool {
    bus == BusTypeSpaces
}

pub(crate) fn is_mbr_extended_type(mbr_type: u8) -> bool {
    matches!(mbr_type, 0x05 | 0x0F | 0x85)
}

pub(crate) fn is_ldm_partition(part: &PartitionInfo) -> bool {
    part.mbr_type_id == Some(MBR_TYPE_LDM)
        || matches!(
            part.gpt_type_guid,
            Some(GPT_TYPE_LDM_METADATA) | Some(GPT_TYPE_LDM_DATA)
        )
}

pub(crate) fn detect_gpt_flags(type_guid: Guid, attributes: u64) -> PartitionFlags {
    let esp = type_guid == GPT_TYPE_ESP;
    let msr = type_guid == GPT_TYPE_MSR;
    let recovery = type_guid == GPT_TYPE_RECOVERY;
    let hidden = (attributes & GPT_ATTR_HIDDEN) != 0 || recovery;
    let system = esp || (attributes & GPT_ATTR_PLATFORM_REQUIRED) != 0;
    PartitionFlags {
        system,
        boot: false,
        active: false,
        esp,
        msr,
        recovery,
        hidden,
    }
}

pub(crate) fn detect_mbr_flags(mbr_type: u8, boot_indicator: bool) -> PartitionFlags {
    let hidden = matches!(
        mbr_type,
        0x11 | 0x14 | 0x16 | 0x17 | 0x1B | 0x1C | 0x1E | MBR_TYPE_RECOVERY
    );
    PartitionFlags {
        system: false,
        boot: false,
        active: boot_indicator,
        esp: mbr_type == MBR_TYPE_ESP,
        msr: false,
        recovery: mbr_type == MBR_TYPE_RECOVERY,
        hidden,
    }
}

/// Assigns `Primary`, `Extended`, or `Logical` schemes to MBR entries reported by Windows.
///
/// Nested EBR link records inside an outer extended container are filtered out so only real
/// top-level extended containers and logical partitions remain.
pub(crate) fn classify_mbr_partitions(mut partitions: Vec<PartitionInfo>) -> Vec<PartitionInfo> {
    // Identify top-level extended containers (not enclosed inside another extended entry).
    let ext_ranges: Vec<(u64, u64)> = partitions
        .iter()
        .filter(|p| p.mbr_type_id.is_some_and(is_mbr_extended_type))
        .filter_map(|p| Some((p.start_bytes, p.end_bytes()?)))
        .collect();

    let top_level_extended: Vec<(u64, u64)> = ext_ranges
        .iter()
        .copied()
        .filter(|&(start, end)| {
            !ext_ranges
                .iter()
                .any(|&(outer_s, outer_e)| outer_s < start && end <= outer_e)
        })
        .collect();

    partitions.retain(|p| {
        let Some(mbr_type) = p.mbr_type_id else {
            return true;
        };
        if !is_mbr_extended_type(mbr_type) {
            return true;
        }
        let Some(end) = p.end_bytes() else {
            return false;
        };
        top_level_extended.contains(&(p.start_bytes, end))
    });

    for part in &mut partitions {
        let is_ext = part.mbr_type_id.is_some_and(is_mbr_extended_type);
        if is_ext {
            part.scheme = PartitionScheme::Extended;
            continue;
        }
        let inside_extended = part.end_bytes().is_some_and(|end| {
            top_level_extended
                .iter()
                .any(|&(ext_s, ext_e)| part.start_bytes >= ext_s && end <= ext_e)
        });
        part.scheme = if inside_extended {
            PartitionScheme::Logical
        } else {
            PartitionScheme::Primary
        };
    }

    partitions.sort_by_key(|p| (p.start_bytes, p.size_bytes));
    partitions
}

/// Computes top-level `Unallocated` gaps within `[usable_start, usable_end)`.
///
/// On GPT, callers must supply `usable_start = StartingUsableOffset` (`FirstUsableLba * sector`)
/// and `usable_end = StartingUsableOffset + UsableLength` (`(LastUsableLba + 1) * sector`) so
/// header and backup table metadata sectors are excluded. On MBR, `Logical` entries are excluded
/// from top-level subtraction because their enclosing `Extended` container already spans them.
pub fn compute_unallocated_gaps(
    style: PartitionStyle,
    usable_start: u64,
    usable_end: u64,
    partitions: &[PartitionInfo],
) -> Vec<LayoutItem> {
    if usable_end <= usable_start {
        return Vec::new();
    }

    let mut busy: Vec<(u64, u64)> = partitions
        .iter()
        .filter(|part| !(style == PartitionStyle::Mbr && part.scheme == PartitionScheme::Logical))
        .filter_map(|part| {
            let end = part.end_bytes()?;
            let clamped_start = part.start_bytes.max(usable_start);
            let clamped_end = end.min(usable_end);
            (clamped_end > clamped_start).then_some((clamped_start, clamped_end))
        })
        .collect();
    busy.sort_by_key(|&(start, end)| (start, end));

    let mut gaps = Vec::new();
    let mut cursor = usable_start;
    for (start, end) in busy {
        if start > cursor {
            gaps.push(LayoutItem::Unallocated {
                start: cursor,
                length: start - cursor,
            });
        }
        if end > cursor {
            cursor = end;
        }
    }
    if usable_end > cursor {
        gaps.push(LayoutItem::Unallocated {
            start: cursor,
            length: usable_end - cursor,
        });
    }
    gaps
}

/// Combines partitions and computed top-level unallocated gaps sorted by byte offset.
pub fn build_layout_items(
    style: PartitionStyle,
    usable_start: u64,
    usable_end: u64,
    partitions: Vec<PartitionInfo>,
) -> Vec<LayoutItem> {
    let mut items = compute_unallocated_gaps(style, usable_start, usable_end, &partitions);
    items.extend(partitions.into_iter().map(LayoutItem::Partition));
    items.sort_by_key(LayoutItem::start);
    items
}

/// Computes GPT usable byte range from `FirstUsableLba` and `LastUsableLba` (inclusive).
pub fn gpt_usable_byte_range(
    first_usable_lba: u64,
    last_usable_lba: u64,
    sector_size: u32,
) -> Option<(u64, u64)> {
    if last_usable_lba < first_usable_lba || sector_size == 0 {
        return None;
    }
    let sec = sector_size as u64;
    let start = first_usable_lba.checked_mul(sec)?;
    let end = last_usable_lba.checked_add(1)?.checked_mul(sec)?;
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::{FileSystemKind, PartitionSafety, SectorSizeKind};

    fn dummy_part(start_bytes: u64, size_bytes: u64, mbr_type_id: Option<u8>) -> PartitionInfo {
        PartitionInfo {
            start_bytes,
            size_bytes,
            gpt_type_guid: None,
            gpt_unique_guid: None,
            mbr_type_id,
            gpt_name: None,
            mount_paths: Vec::new(),
            label: None,
            filesystem: FileSystemKind::Unknown,
            used_bytes: None,
            free_bytes: None,
            flags: PartitionFlags::default(),
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        }
    }

    #[test]
    fn converts_windows_guid_to_rfc4122_bytes() {
        let win_esp = GUID::from_values(
            0xC12A_7328,
            0xF81F,
            0x11D2,
            [0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B],
        );
        let model = win_guid_to_model(win_esp);
        assert_eq!(model, GPT_TYPE_ESP);
        assert_eq!(model.to_string(), "c12a7328-f81f-11d2-ba4b-00a0c93ec93b");
    }

    #[test]
    fn computes_gpt_gaps_strictly_inside_usable_lba_range() {
        let sector = 512u32;
        let (usable_start, usable_end) = gpt_usable_byte_range(34, 204_766, sector).expect("range");
        assert_eq!(usable_start, 34 * 512);
        assert_eq!(usable_end, 204_767 * 512);

        let mib = 1024 * 1024u64;
        let p1 = dummy_part(mib, 20 * mib, None);
        let p2 = dummy_part(40 * mib, 30 * mib, None);

        let gaps =
            compute_unallocated_gaps(PartitionStyle::Gpt, usable_start, usable_end, &[p2, p1]);
        assert_eq!(
            gaps,
            vec![
                LayoutItem::Unallocated {
                    start: usable_start,
                    length: mib - usable_start,
                },
                LayoutItem::Unallocated {
                    start: 21 * mib,
                    length: 19 * mib,
                },
                LayoutItem::Unallocated {
                    start: 70 * mib,
                    length: usable_end - 70 * mib,
                },
            ]
        );
    }

    #[test]
    fn classifies_mbr_extended_and_logical_and_avoids_gap_double_counting() {
        let mib = 1024 * 1024u64;
        let raw = vec![
            dummy_part(mib, 10 * mib, Some(0x07)),      // primary
            dummy_part(11 * mib, 50 * mib, Some(0x0F)), // top-level extended
            dummy_part(12 * mib, 20 * mib, Some(0x07)), // logical 1
            dummy_part(32 * mib, 29 * mib, Some(0x05)), // nested EBR link (must drop)
            dummy_part(33 * mib, 20 * mib, Some(0x07)), // logical 2
        ];

        let classified = classify_mbr_partitions(raw);
        assert_eq!(classified.len(), 4);
        assert_eq!(classified[0].scheme, PartitionScheme::Primary);
        assert_eq!(classified[1].scheme, PartitionScheme::Extended);
        assert_eq!(classified[2].scheme, PartitionScheme::Logical);
        assert_eq!(classified[3].scheme, PartitionScheme::Logical);

        let gaps = compute_unallocated_gaps(PartitionStyle::Mbr, 512, 100 * mib, &classified);
        assert_eq!(
            gaps,
            vec![
                LayoutItem::Unallocated {
                    start: 512,
                    length: mib - 512,
                },
                LayoutItem::Unallocated {
                    start: 61 * mib,
                    length: 39 * mib,
                },
            ]
        );
    }

    #[test]
    fn detects_flags_ldm_and_sector_kinds() {
        let esp_flags = detect_gpt_flags(GPT_TYPE_ESP, 0);
        assert!(esp_flags.esp && esp_flags.system && !esp_flags.hidden);

        let rec_flags = detect_gpt_flags(GPT_TYPE_RECOVERY, GPT_ATTR_HIDDEN);
        assert!(rec_flags.recovery && rec_flags.hidden);

        let mbr_active = detect_mbr_flags(0x07, true);
        assert!(mbr_active.active && !mbr_active.hidden);
        let mbr_rec = detect_mbr_flags(0x27, false);
        assert!(mbr_rec.recovery && mbr_rec.hidden);

        let ldm_mbr = dummy_part(0, 512, Some(0x42));
        assert!(is_ldm_partition(&ldm_mbr));
        let mut ldm_gpt = dummy_part(0, 512, None);
        ldm_gpt.gpt_type_guid = Some(GPT_TYPE_LDM_DATA);
        assert!(is_ldm_partition(&ldm_gpt));

        assert_eq!(SectorSizeKind::from_sizes(512, 512), SectorSizeKind::S512);
        assert_eq!(SectorSizeKind::from_sizes(512, 4096), SectorSizeKind::S512e);
        assert_eq!(SectorSizeKind::from_sizes(4096, 4096), SectorSizeKind::S4Kn);
    }
}
