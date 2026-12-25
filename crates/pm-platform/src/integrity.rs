//! Read-only GPT and MBR/EBR integrity verification powered by `gptman` and `mbrman`.
//!
//! Neither crate is ever allowed to write to an active disk.

use std::io::{Read, Seek, SeekFrom};

use gptman::{GPT, GPTHeader};
use mbrman::MBR;
use pm_model::PartitionStyle;

/// Read-only structural verification summary for a disk's partition table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableIntegrityReport {
    pub style: PartitionStyle,
    pub primary_ok: bool,
    pub backup_ok: Option<bool>,
    pub ebr_chain_ok: Option<bool>,
    pub first_usable_lba: Option<u64>,
    pub last_usable_lba: Option<u64>,
    pub disk_signature: Option<u32>,
    pub issues: Vec<String>,
}

/// Verifies primary GPT header/entries and backup GPT header using read-only `gptman` parsing.
pub fn verify_gpt_integrity<R: Read + Seek>(
    reader: &mut R,
    sector_size: u64,
) -> TableIntegrityReport {
    let mut report = TableIntegrityReport {
        style: PartitionStyle::Gpt,
        primary_ok: false,
        backup_ok: Some(false),
        ebr_chain_ok: None,
        first_usable_lba: None,
        last_usable_lba: None,
        disk_signature: None,
        issues: Vec::new(),
    };

    if reader.seek(SeekFrom::Start(0)).is_err() {
        report.issues.push("failed to seek to LBA 0".to_owned());
        return report;
    }

    let gpt = match GPT::read_from(reader, sector_size) {
        Ok(gpt) => gpt,
        Err(err) => {
            report.issues.push(format!("primary GPT error: {err}"));
            return report;
        }
    };

    report.primary_ok = true;
    report.first_usable_lba = Some(gpt.header.first_usable_lba);
    report.last_usable_lba = Some(gpt.header.last_usable_lba);

    let Some(backup_offset) = gpt.header.backup_lba.checked_mul(sector_size) else {
        report
            .issues
            .push("GPT backup_lba byte offset overflow".to_owned());
        return report;
    };

    if let Err(err) = reader.seek(SeekFrom::Start(backup_offset)) {
        report
            .issues
            .push(format!("failed to seek to backup GPT header: {err}"));
        return report;
    }

    match GPTHeader::read_from(reader) {
        Ok(backup) => {
            let mut ok = true;
            if backup.disk_guid != gpt.header.disk_guid {
                ok = false;
                report
                    .issues
                    .push("backup GPT disk_guid mismatches primary header".to_owned());
            }
            if backup.first_usable_lba != gpt.header.first_usable_lba
                || backup.last_usable_lba != gpt.header.last_usable_lba
            {
                ok = false;
                report
                    .issues
                    .push("backup GPT usable LBA bounds mismatch primary header".to_owned());
            }
            report.backup_ok = Some(ok);
        }
        Err(err) => {
            report.issues.push(format!("backup GPT error: {err}"));
        }
    }

    report
}

/// Verifies MBR boot signature and EBR logical partition chain using read-only `mbrman` parsing.
pub fn verify_mbr_integrity<R: Read + Seek>(
    reader: &mut R,
    sector_size: u32,
) -> TableIntegrityReport {
    let mut report = TableIntegrityReport {
        style: PartitionStyle::Mbr,
        primary_ok: false,
        backup_ok: None,
        ebr_chain_ok: Some(false),
        first_usable_lba: None,
        last_usable_lba: None,
        disk_signature: None,
        issues: Vec::new(),
    };

    if reader.seek(SeekFrom::Start(0)).is_err() {
        report
            .issues
            .push("failed to seek to MBR sector 0".to_owned());
        return report;
    }

    let mbr = match MBR::read_from(reader, sector_size) {
        Ok(mbr) => mbr,
        Err(err) => {
            report.issues.push(format!("MBR/EBR parse error: {err}"));
            return report;
        }
    };

    report.primary_ok = true;
    report.disk_signature = Some(u32::from_le_bytes(mbr.header.disk_signature));

    let mut chain_ok = true;
    if !mbr.header.boot_signature.eq(&[0x55, 0xAA]) {
        chain_ok = false;
        report
            .issues
            .push("invalid MBR boot signature (expected 0x55AA)".to_owned());
    }

    let mut seen_ebrs = Vec::new();
    for logical in &mbr.logical_partitions {
        if seen_ebrs.contains(&logical.absolute_ebr_lba) {
            chain_ok = false;
            report.issues.push(format!(
                "cycle detected in EBR chain at LBA {}",
                logical.absolute_ebr_lba
            ));
            break;
        }
        seen_ebrs.push(logical.absolute_ebr_lba);
    }

    if let Some((_, ext)) = mbr.iter().find(|(_, entry)| entry.is_extended()) {
        let ext_start = ext.starting_lba as u64;
        let ext_end = ext_start.saturating_add(ext.sectors as u64);
        for logical in &mbr.logical_partitions {
            let ebr_lba = logical.absolute_ebr_lba as u64;
            let l_start = logical.partition.starting_lba as u64;
            let l_end = l_start.saturating_add(logical.partition.sectors as u64);
            if ebr_lba < ext_start || l_start < ext_start || l_end > ext_end {
                chain_ok = false;
                report.issues.push(format!(
                    "logical partition at EBR LBA {} exceeds extended container bounds",
                    logical.absolute_ebr_lba
                ));
            }
        }
    }

    report.ebr_chain_ok = Some(chain_ok);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use gptman::GPTPartitionEntry;
    use mbrman::{CHS, MBRPartitionEntry};
    use std::io::Cursor;

    #[test]
    fn verifies_valid_gpt_and_detects_corrupted_backup_header() {
        let sector_size = 512u64;
        let total_sectors = 4096u64;
        let mut image = vec![0u8; (total_sectors * sector_size) as usize];
        let mut cursor = Cursor::new(&mut image);

        let mut gpt = GPT::new_from(&mut cursor, sector_size, [0x42; 16]).expect("new gpt");
        gpt[1] = GPTPartitionEntry {
            partition_type_guid: [0xA2; 16],
            unique_partition_guid: [0xB3; 16],
            starting_lba: 2048,
            ending_lba: 3000,
            attribute_bits: 0,
            partition_name: "Data".into(),
        };
        gpt.write_into(&mut cursor).expect("write gpt image");

        cursor.set_position(0);
        let ok_report = verify_gpt_integrity(&mut cursor, sector_size);
        assert!(ok_report.primary_ok);
        assert_eq!(ok_report.backup_ok, Some(true));
        assert!(ok_report.issues.is_empty());
        assert_eq!(
            ok_report.first_usable_lba,
            Some(gpt.header.first_usable_lba)
        );
        assert_eq!(ok_report.last_usable_lba, Some(gpt.header.last_usable_lba));

        // Corrupt backup header signature byte.
        let backup_byte = (gpt.header.backup_lba * sector_size) as usize;
        image[backup_byte] ^= 0xFF;
        let mut bad_cursor = Cursor::new(&image);
        let bad_report = verify_gpt_integrity(&mut bad_cursor, sector_size);
        assert!(bad_report.primary_ok);
        assert_eq!(bad_report.backup_ok, Some(false));
        assert!(!bad_report.issues.is_empty());
    }

    #[test]
    fn verifies_valid_mbr_with_extended_and_logical_ebr_chain() {
        let sector_size = 512u32;
        let total_sectors = 8192u32;
        let mut image = vec![0u8; (total_sectors as usize) * (sector_size as usize)];
        let mut cursor = Cursor::new(&mut image);

        let mut mbr =
            MBR::new_from(&mut cursor, sector_size, [0x11, 0x22, 0x33, 0x44]).expect("new mbr");
        mbr[1] = MBRPartitionEntry {
            boot: 0x80,
            first_chs: CHS::empty(),
            sys: 0x07,
            last_chs: CHS::empty(),
            starting_lba: 2048,
            sectors: 2048,
        };
        mbr[2] = MBRPartitionEntry {
            boot: 0x00,
            first_chs: CHS::empty(),
            sys: 0x0F,
            last_chs: CHS::empty(),
            starting_lba: 4096,
            sectors: 4000,
        };
        mbr.logical_partitions.push(mbrman::LogicalPartition {
            partition: MBRPartitionEntry {
                boot: 0x00,
                first_chs: CHS::empty(),
                sys: 0x07,
                last_chs: CHS::empty(),
                starting_lba: 4096 + 63,
                sectors: 1000,
            },
            absolute_ebr_lba: 4096,
            ebr_sectors: None,
            ebr_first_chs: CHS::empty(),
            ebr_last_chs: None,
            bootstrap_code: [0; 446],
        });
        mbr.write_into(&mut cursor).expect("write mbr image");

        cursor.set_position(0);
        let ok_report = verify_mbr_integrity(&mut cursor, sector_size);
        assert!(ok_report.primary_ok, "issues: {:?}", ok_report.issues);
        assert_eq!(
            ok_report.ebr_chain_ok,
            Some(true),
            "issues: {:?}",
            ok_report.issues
        );
        assert_eq!(ok_report.disk_signature, Some(0x4433_2211));
        assert!(ok_report.issues.is_empty());

        // Corrupt boot signature.
        image[510] = 0x00;
        let mut bad_cursor = Cursor::new(&image);
        let bad_report = verify_mbr_integrity(&mut bad_cursor, sector_size);
        assert!(!bad_report.primary_ok);
        assert_eq!(bad_report.ebr_chain_ok, Some(false));
    }
}
