use std::fmt;

use serde::{Deserialize, Serialize};

use crate::types::{DiskId, DiskLayout, PartitionStyle};

/// Deterministic SHA-256 fingerprint of a disk's partition table identity and
/// all partition `(start_bytes, size_bytes)` pairs (FR-Q-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LayoutFingerprint([u8; 32]);

impl LayoutFingerprint {
    /// Computes the fingerprint from `layout`.
    ///
    /// Includes partition style, disk signature/GUID, and all partition
    /// `(start_bytes, size_bytes)` pairs sorted canonically. Unallocated gaps
    /// are intentionally excluded so splitting/coalescing empty gaps does not
    /// invalidate the fingerprint.
    #[must_use]
    pub fn from_layout(layout: &DiskLayout) -> Self {
        let mut data = Vec::with_capacity(64 + layout.items.len() * 16);
        data.extend_from_slice(b"crabbypart-layout-v1\0");

        let style_tag = match layout.disk.partition_style {
            PartitionStyle::Gpt => 1u8,
            PartitionStyle::Mbr => 2u8,
            PartitionStyle::Raw => 3u8,
        };
        data.push(style_tag);

        match layout.disk.id {
            DiskId::None => data.push(0u8),
            DiskId::MbrSignature(sig) => {
                data.push(1u8);
                data.extend_from_slice(&sig.to_le_bytes());
            }
            DiskId::GptGuid(guid) => {
                data.push(2u8);
                data.extend_from_slice(guid.as_bytes());
            }
        }

        let mut partitions: Vec<(u64, u64)> = layout
            .partitions()
            .map(|p| (p.start_bytes, p.size_bytes))
            .collect();
        partitions.sort_unstable();

        data.extend_from_slice(&(partitions.len() as u64).to_le_bytes());
        for (start, size) in partitions {
            data.extend_from_slice(&start.to_le_bytes());
            data.extend_from_slice(&size.to_le_bytes());
        }

        Self(sha256(&data))
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    #[must_use]
    pub fn to_hex(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for LayoutFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

// Pure-Rust FIPS 180-4 SHA-256 so pm-model stays zero-unsafe and dependency-free.
fn sha256(input: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(input.len() + 72);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        BusType, DiskInfo, DiskStatus, FileSystemKind, Guid, LayoutItem, PartitionFlags,
        PartitionInfo, PartitionSafety, PartitionScheme,
    };

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn base_layout() -> DiskLayout {
        let disk = DiskInfo {
            number: 0,
            model: "Test".to_owned(),
            bus: BusType::Nvme,
            capacity_bytes: 100 * 1024 * 1024 * 1024,
            logical_sector_size: 512,
            physical_sector_size: 512,
            partition_style: PartitionStyle::Gpt,
            id: DiskId::GptGuid(Guid::from_bytes([1; 16])),
            status: DiskStatus::default(),
        };
        let p1 = PartitionInfo {
            start_bytes: 1024 * 1024,
            size_bytes: 10 * 1024 * 1024 * 1024,
            gpt_type_guid: None,
            gpt_unique_guid: None,
            mbr_type_id: None,
            gpt_name: None,
            mount_paths: Vec::new(),
            label: None,
            filesystem: FileSystemKind::Ntfs,
            used_bytes: None,
            free_bytes: None,
            flags: PartitionFlags::default(),
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        };
        DiskLayout::new(disk, vec![LayoutItem::Partition(p1)])
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn fingerprint_changes_on_guid_signature_offset_or_size_delta() {
        let base = base_layout();
        let fp_base = LayoutFingerprint::from_layout(&base);
        assert_eq!(fp_base.to_hex().len(), 64);

        // Identical layout (even with unallocated gap split) keeps the same fingerprint.
        let mut with_gaps = base.clone();
        with_gaps.items.push(LayoutItem::Unallocated {
            start: 1024 * 1024 + 10 * 1024 * 1024 * 1024,
            length: 512,
        });
        with_gaps.items.push(LayoutItem::Unallocated {
            start: 1024 * 1024 + 10 * 1024 * 1024 * 1024 + 512,
            length: 512,
        });
        assert_eq!(LayoutFingerprint::from_layout(&with_gaps), fp_base);

        // Unsorted layout produces the same canonical fingerprint.
        let mut p2 = match &base.items[0] {
            LayoutItem::Partition(p) => p.clone(),
            _ => unreachable!(),
        };
        p2.start_bytes = 20 * 1024 * 1024 * 1024;
        let ordered = DiskLayout {
            disk: base.disk.clone(),
            items: vec![base.items[0].clone(), LayoutItem::Partition(p2.clone())],
        };
        let reversed = DiskLayout {
            disk: base.disk.clone(),
            items: vec![LayoutItem::Partition(p2), base.items[0].clone()],
        };
        assert_eq!(
            LayoutFingerprint::from_layout(&ordered),
            LayoutFingerprint::from_layout(&reversed)
        );
        assert_ne!(LayoutFingerprint::from_layout(&ordered), fp_base);

        // 1-bit change in GPT GUID.
        let mut diff_guid = base.clone();
        let mut bytes = [1u8; 16];
        bytes[15] = 2;
        diff_guid.disk.id = DiskId::GptGuid(Guid::from_bytes(bytes));
        assert_ne!(LayoutFingerprint::from_layout(&diff_guid), fp_base);

        // 1-sector change in partition offset (512 B).
        let mut diff_offset = base.clone();
        if let LayoutItem::Partition(p) = &mut diff_offset.items[0] {
            p.start_bytes += 512;
        }
        assert_ne!(LayoutFingerprint::from_layout(&diff_offset), fp_base);

        // 1-sector change in partition size (512 B).
        let mut diff_size = base.clone();
        if let LayoutItem::Partition(p) = &mut diff_size.items[0] {
            p.size_bytes -= 512;
        }
        assert_ne!(LayoutFingerprint::from_layout(&diff_size), fp_base);

        // Partition style change and MBR signature sensitivity.
        let mut mbr = base;
        mbr.disk.partition_style = PartitionStyle::Mbr;
        mbr.disk.id = DiskId::MbrSignature(0x1234_5678);
        let fp_mbr = LayoutFingerprint::from_layout(&mbr);
        assert_ne!(fp_mbr, fp_base);

        mbr.disk.id = DiskId::MbrSignature(0x1234_5679);
        assert_ne!(LayoutFingerprint::from_layout(&mbr), fp_mbr);

        // DiskId::None differs from DiskId::MbrSignature(0).
        mbr.disk.id = DiskId::MbrSignature(0);
        let fp_sig_zero = LayoutFingerprint::from_layout(&mbr);
        mbr.disk.id = DiskId::None;
        assert_ne!(LayoutFingerprint::from_layout(&mbr), fp_sig_zero);
    }

    #[test]
    fn fingerprint_json_round_trip() {
        let fp = LayoutFingerprint::from_layout(&base_layout());
        let json = serde_json::to_string(&fp).unwrap();
        let decoded: LayoutFingerprint = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, fp);
        assert_eq!(decoded.as_bytes(), fp.as_bytes());
    }
}
