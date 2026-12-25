use pm_model::{LayoutFingerprint, WarningReason};
use serde::{Deserialize, Serialize};

use crate::compiler::{CompiledPlan, ExecutionMode, HighRiskWarning, PlanEstimate, Primitive};
use crate::types::PlanError;

/// Version of the serialized `PlanFile` JSON schema (`017`).
pub const PLAN_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Serialize)]
struct PlanPayload<'a> {
    schema_version: u32,
    base_fingerprint: LayoutFingerprint,
    primitives: &'a [Primitive],
    mode: ExecutionMode,
    online_prefix_len: usize,
    warnings: &'a [WarningReason],
    high_risk_warnings: &'a [HighRiskWarning],
    estimate: PlanEstimate,
}

/// Versioned, HMAC-SHA256 signed plan file handed from GUI to executor/runner (`NFR-5`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanFile {
    pub schema_version: u32,
    pub base_fingerprint: LayoutFingerprint,
    pub primitives: Vec<Primitive>,
    pub mode: ExecutionMode,
    pub online_prefix_len: usize,
    pub warnings: Vec<WarningReason>,
    pub high_risk_warnings: Vec<HighRiskWarning>,
    pub estimate: PlanEstimate,
    pub hmac_sha256: String,
}

impl PlanFile {
    /// Builds and signs a `PlanFile` from a `CompiledPlan` using `key`.
    pub fn sign(plan: &CompiledPlan, key: &[u8]) -> Result<Self, PlanError> {
        let payload = PlanPayload {
            schema_version: PLAN_SCHEMA_VERSION,
            base_fingerprint: plan.base_fingerprint,
            primitives: &plan.primitives,
            mode: plan.mode,
            online_prefix_len: plan.online_prefix_len,
            warnings: &plan.warnings,
            high_risk_warnings: &plan.high_risk_warnings,
            estimate: plan.estimate,
        };
        let bytes = serde_json::to_vec(&payload)
            .map_err(|e| PlanError::SerializationError(e.to_string()))?;
        let tag = hmac_sha256(key, &bytes);
        Ok(Self {
            schema_version: PLAN_SCHEMA_VERSION,
            base_fingerprint: plan.base_fingerprint,
            primitives: plan.primitives.clone(),
            mode: plan.mode,
            online_prefix_len: plan.online_prefix_len,
            warnings: plan.warnings.clone(),
            high_risk_warnings: plan.high_risk_warnings.clone(),
            estimate: plan.estimate,
            hmac_sha256: to_hex(&tag),
        })
    }

    /// Verifies `schema_version` and constant-time HMAC-SHA256 integrity.
    pub fn verify(&self, key: &[u8]) -> Result<(), PlanError> {
        if self.schema_version != PLAN_SCHEMA_VERSION {
            return Err(PlanError::UnsupportedPlanSchema(self.schema_version));
        }
        let expected_tag = decode_hex_32(&self.hmac_sha256).ok_or(PlanError::InvalidPlanHmac)?;
        let payload = PlanPayload {
            schema_version: self.schema_version,
            base_fingerprint: self.base_fingerprint,
            primitives: &self.primitives,
            mode: self.mode,
            online_prefix_len: self.online_prefix_len,
            warnings: &self.warnings,
            high_risk_warnings: &self.high_risk_warnings,
            estimate: self.estimate,
        };
        let bytes = serde_json::to_vec(&payload)
            .map_err(|e| PlanError::SerializationError(e.to_string()))?;
        let actual_tag = hmac_sha256(key, &bytes);
        if ct_eq_32(&actual_tag, &expected_tag) {
            Ok(())
        } else {
            Err(PlanError::InvalidPlanHmac)
        }
    }

    /// Serializes this signed `PlanFile` as JSON.
    pub fn to_json(&self) -> Result<String, PlanError> {
        serde_json::to_string_pretty(self).map_err(|e| PlanError::SerializationError(e.to_string()))
    }

    /// Parses JSON into a `PlanFile` and verifies its schema version and HMAC-SHA256 tag.
    pub fn from_json_verified(json: &str, key: &[u8]) -> Result<Self, PlanError> {
        let plan: Self =
            serde_json::from_str(json).map_err(|e| PlanError::SerializationError(e.to_string()))?;
        plan.verify(key)?;
        Ok(plan)
    }
}

fn to_hex(bytes: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

// Pure-Rust RFC 2104 HMAC-SHA256 (zero external deps, zero unsafe).
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = sha256(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut inner = Vec::with_capacity(BLOCK_SIZE + message.len());
    for byte in key_block {
        inner.push(byte ^ 0x36);
    }
    inner.extend_from_slice(message);
    let inner_hash = sha256(&inner);

    let mut outer = [0u8; BLOCK_SIZE + 32];
    for (i, byte) in key_block.into_iter().enumerate() {
        outer[i] = byte ^ 0x5c;
    }
    outer[BLOCK_SIZE..].copy_from_slice(&inner_hash);
    sha256(&outer)
}

// Pure-Rust FIPS 180-4 SHA-256.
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
    use crate::compiler::{
        CompileOptions, ExecutionMode, FixupKind, HighRiskWarning, Primitive, VerifyKind,
        compile_plan,
    };
    use crate::queue::OperationQueue;
    use crate::types::{Operation, PartitionRef, PlannerConfig, UnallocatedRange};
    use pm_model::{
        BusType, DiskId, DiskInfo, DiskLayout, DiskStatus, FileSystemKind, Guid, LayoutItem,
        PartitionFlags, PartitionInfo, PartitionSafety, PartitionScheme, PartitionStyle,
    };

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

    fn gpt_disk() -> DiskInfo {
        DiskInfo {
            number: 0,
            model: "NVMe SSD".to_owned(),
            bus: BusType::Nvme,
            capacity_bytes: 512 * GIB,
            logical_sector_size: 512,
            physical_sector_size: 4096,
            partition_style: PartitionStyle::Gpt,
            id: DiskId::GptGuid(Guid::from_bytes([0x42; 16])),
            status: DiskStatus {
                online: true,
                read_only: false,
                dynamic: false,
                storage_spaces: false,
                removable: false,
            },
        }
    }

    fn mk_part(
        guid_byte: u8,
        start: u64,
        size: u64,
        fs: FileSystemKind,
        label: &str,
        used: u64,
        flags: PartitionFlags,
    ) -> PartitionInfo {
        PartitionInfo {
            start_bytes: start,
            size_bytes: size,
            gpt_type_guid: None,
            gpt_unique_guid: Some(Guid::from_bytes([guid_byte; 16])),
            mbr_type_id: None,
            gpt_name: Some(label.to_owned()),
            mount_paths: vec![],
            label: Some(label.to_owned()),
            filesystem: fs,
            used_bytes: Some(used),
            free_bytes: Some(size - used),
            flags,
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        }
    }

    fn oem_layout() -> DiskLayout {
        // [ESP 100 MiB][C: 100 GiB][Recovery 850 MiB][D: 50 GiB][Unalloc 30 GiB]
        let esp = mk_part(
            1,
            MIB,
            100 * MIB,
            FileSystemKind::Fat32,
            "ESP",
            30 * MIB,
            PartitionFlags {
                esp: true,
                ..PartitionFlags::default()
            },
        );
        let c_start = 101 * MIB;
        let c = mk_part(
            2,
            c_start,
            100 * GIB,
            FileSystemKind::Ntfs,
            "Windows",
            50 * GIB,
            PartitionFlags {
                system: true,
                boot: true,
                ..PartitionFlags::default()
            },
        );
        let rec_start = c_start + 100 * GIB;
        let mut rec = mk_part(
            3,
            rec_start,
            850 * MIB,
            FileSystemKind::Ntfs,
            "Recovery",
            600 * MIB,
            PartitionFlags {
                recovery: true,
                hidden: true,
                ..PartitionFlags::default()
            },
        );
        rec.safety.winre_registered = true;
        let d_start = rec_start + 850 * MIB;
        let d = mk_part(
            4,
            d_start,
            50 * GIB,
            FileSystemKind::Ntfs,
            "Data",
            10 * GIB,
            PartitionFlags::default(),
        );
        DiskLayout::new(
            gpt_disk(),
            vec![
                LayoutItem::Partition(esp),
                LayoutItem::Partition(c),
                LayoutItem::Partition(rec),
                LayoutItem::Partition(d),
                LayoutItem::Unallocated {
                    start: d_start + 50 * GIB,
                    length: 30 * GIB,
                },
            ],
        )
    }

    #[test]
    fn rfc4231_hmac_sha256_case_2_matches_vector() {
        let tag = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            to_hex(&tag),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn shrink_left_system_partition_compiles_with_fixups_and_preos_mode() {
        let base = oem_layout();
        let c = base.partitions().nth(1).unwrap().clone();
        let c_ref = PartitionRef::from_partition(0, &c);

        let mut q = OperationQueue::new(base.clone(), PlannerConfig::default());
        q.push(Operation::Shrink {
            disk: 0,
            part: c_ref,
            new_size: 80 * GIB,
            space_before: 10 * GIB,
            space_after: 10 * GIB,
        })
        .unwrap();

        let plan = compile_plan(&q, CompileOptions::default()).unwrap();
        assert_eq!(plan.mode, ExecutionMode::PreOs);
        assert_eq!(plan.online_prefix_len, 0);
        assert!(matches!(
            plan.primitives[0],
            Primitive::ShrinkNtfsEnd { .. }
        ));
        assert!(matches!(plan.primitives[1], Primitive::MoveRaw { .. }));
        assert!(plan.primitives.iter().any(|p| matches!(
            p,
            Primitive::Fixup {
                kind: FixupKind::HiddenSectors,
                ..
            }
        )));
        assert!(plan.primitives.iter().any(|p| matches!(
            p,
            Primitive::Fixup {
                kind: FixupKind::VerifyGptGuid,
                ..
            }
        )));
        assert!(
            plan.high_risk_warnings
                .iter()
                .any(|w| matches!(w, HighRiskWarning::MoveSystemOrBootPartition { .. }))
        );
        assert_eq!(plan.estimate.bytes_moved, 80 * GIB);
        assert_eq!(plan.final_layout, q.virtual_layout().layout);

        // With run_online_first enabled, the leading ShrinkNtfsEnd runs online.
        let split = compile_plan(
            &q,
            CompileOptions {
                run_online_first: true,
                ..CompileOptions::default()
            },
        )
        .unwrap();
        assert_eq!(split.mode, ExecutionMode::PreOs);
        assert_eq!(split.online_prefix_len, 1);
    }

    #[test]
    fn extend_c_past_recovery_and_d_moves_rightmost_first_and_flags_winre() {
        let base = oem_layout();
        let c = base.partitions().nth(1).unwrap().clone();
        let rec = base.partitions().nth(2).unwrap().clone();
        let d = base.partitions().nth(3).unwrap().clone();
        let gap = match base.items[4] {
            LayoutItem::Unallocated { start, length } => UnallocatedRange { start, length },
            _ => unreachable!(),
        };

        let mut q = OperationQueue::new(base.clone(), PlannerConfig::default());
        q.push(Operation::Extend {
            disk: 0,
            part: PartitionRef::from_partition(0, &c),
            new_size: 120 * GIB,
            unallocated_sources: vec![gap],
        })
        .unwrap();

        let plan = compile_plan(&q, CompileOptions::default()).unwrap();
        let move_targets: Vec<Option<Guid>> = plan
            .primitives
            .iter()
            .filter_map(|p| match p {
                Primitive::MoveRaw { target, .. } => Some(target.unique_guid),
                _ => None,
            })
            .collect();
        // D: (guid 4) MUST move right before Recovery (guid 3).
        assert_eq!(move_targets, vec![d.gpt_unique_guid, rec.gpt_unique_guid]);
        assert_eq!(plan.mode, ExecutionMode::PreOs);
        assert!(plan.primitives.iter().any(|p| matches!(
            p,
            Primitive::Fixup {
                kind: FixupKind::WinRe,
                ..
            }
        )));
        assert!(
            plan.high_risk_warnings
                .iter()
                .any(|w| matches!(w, HighRiskWarning::MoveWinReRecoveryPartition { .. }))
        );
        assert_eq!(plan.final_layout, q.virtual_layout().layout);
    }

    #[test]
    fn optimizer_prefers_data_barrier_over_esp_when_choosing_gap() {
        // [Unalloc L 10 GiB][ESP 100 MiB][Target 10 GiB][Data 2 GiB][Unalloc R 10 GiB]
        let esp = mk_part(
            1,
            10 * GIB,
            100 * MIB,
            FileSystemKind::Fat32,
            "ESP",
            30 * MIB,
            PartitionFlags {
                esp: true,
                ..PartitionFlags::default()
            },
        );
        let t_start = 10 * GIB + 100 * MIB;
        let target = mk_part(
            2,
            t_start,
            10 * GIB,
            FileSystemKind::Ntfs,
            "Work",
            2 * GIB,
            PartitionFlags::default(),
        );
        let data_start = t_start + 10 * GIB;
        let data = mk_part(
            3,
            data_start,
            2 * GIB,
            FileSystemKind::Ntfs,
            "Data",
            GIB,
            PartitionFlags::default(),
        );
        let base = DiskLayout::new(
            gpt_disk(),
            vec![
                LayoutItem::Unallocated {
                    start: 0,
                    length: 10 * GIB,
                },
                LayoutItem::Partition(esp),
                LayoutItem::Partition(target.clone()),
                LayoutItem::Partition(data.clone()),
                LayoutItem::Unallocated {
                    start: data_start + 2 * GIB,
                    length: 10 * GIB,
                },
            ],
        );

        let mut q = OperationQueue::new(base, PlannerConfig::default());
        q.push(Operation::Extend {
            disk: 0,
            part: PartitionRef::from_partition(0, &target),
            new_size: 15 * GIB,
            unallocated_sources: vec![
                UnallocatedRange {
                    start: 0,
                    length: 10 * GIB,
                },
                UnallocatedRange {
                    start: data_start + 2 * GIB,
                    length: 10 * GIB,
                },
            ],
        })
        .unwrap();

        let plan = compile_plan(&q, CompileOptions::default()).unwrap();
        // Should stay Online because ESP is NOT moved (Data is moved instead!).
        assert_eq!(plan.mode, ExecutionMode::Online);
        assert_eq!(plan.estimate.bytes_moved, data.size_bytes);
        assert!(plan.high_risk_warnings.is_empty());
        assert_eq!(plan.final_layout, q.virtual_layout().layout);
    }

    #[test]
    fn merge_emits_transfer_verify_before_delete_and_preserves_direction() {
        let base = oem_layout();
        let c = base.partitions().nth(1).unwrap().clone();
        let d = base.partitions().nth(3).unwrap().clone();
        let c_ref = PartitionRef::from_partition(0, &c);
        let d_ref = PartitionRef::from_partition(0, &d);

        let mut q = OperationQueue::new(base.clone(), PlannerConfig::default());
        q.push(Operation::Merge {
            disk: 0,
            target: c_ref,
            unallocated_sources: vec![],
            source_part: Some(d_ref),
            folder_name: None,
        })
        .unwrap();

        let plan = compile_plan(&q, CompileOptions::default()).unwrap();
        let tx = plan
            .primitives
            .iter()
            .position(|p| matches!(p, Primitive::TransferFiles { .. }))
            .unwrap();
        let ver = plan
            .primitives
            .iter()
            .position(|p| {
                matches!(
                    p,
                    Primitive::Verify {
                        kind: VerifyKind::MergedData,
                        ..
                    }
                )
            })
            .unwrap();
        let del = plan
            .primitives
            .iter()
            .position(|p| matches!(p, Primitive::DeletePartition { .. }))
            .unwrap();
        assert!(tx < ver && ver < del);
        assert_eq!(plan.estimate.bytes_copied, d.used_bytes.unwrap());
        assert_eq!(plan.final_layout, q.virtual_layout().layout);
    }

    #[test]
    fn mbr_boot_move_emits_bcd_mounted_devices_and_active_vbr_fixups() {
        let mut disk = gpt_disk();
        disk.partition_style = PartitionStyle::Mbr;
        disk.id = DiskId::MbrSignature(0x1122_3344);
        let mut win = PartitionInfo {
            start_bytes: 100 * MIB,
            size_bytes: 20 * GIB,
            gpt_type_guid: None,
            gpt_unique_guid: None,
            mbr_type_id: Some(0x07),
            gpt_name: None,
            mount_paths: vec!["C:\\".to_owned()],
            label: Some("Win".to_owned()),
            filesystem: FileSystemKind::Ntfs,
            used_bytes: Some(10 * GIB),
            free_bytes: Some(10 * GIB),
            flags: PartitionFlags {
                system: true,
                boot: true,
                active: true,
                ..PartitionFlags::default()
            },
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety::default(),
        };
        win.mount_paths.push("C:\\".to_owned());
        let base = DiskLayout::new(
            disk,
            vec![
                LayoutItem::Unallocated {
                    start: MIB,
                    length: 99 * MIB,
                },
                LayoutItem::Partition(win.clone()),
            ],
        );

        let mut q = OperationQueue::new(base, PlannerConfig::default());
        q.push(Operation::Move {
            disk: 0,
            part: PartitionRef::from_partition(0, &win),
            new_start: 50 * MIB,
        })
        .unwrap();

        let plan = compile_plan(&q, CompileOptions::default()).unwrap();
        assert_eq!(plan.mode, ExecutionMode::PreOs);
        for kind in [
            FixupKind::HiddenSectors,
            FixupKind::MbrBcd,
            FixupKind::MbrMountedDevices,
            FixupKind::MbrActiveVbr,
        ] {
            assert!(
                plan.primitives
                    .iter()
                    .any(|p| matches!(p, Primitive::Fixup { kind: k, .. } if *k == kind)),
                "missing fixup {kind:?}"
            );
        }
        assert!(
            plan.high_risk_warnings
                .iter()
                .any(|w| matches!(w, HighRiskWarning::MoveMbrBootOrActivePartition { .. }))
        );
    }

    #[test]
    fn plan_file_hmac_round_trip_and_1_byte_tamper_detection() {
        let base = oem_layout();
        let d = base.partitions().nth(3).unwrap().clone();
        let mut q = OperationQueue::new(base, PlannerConfig::default());
        q.push(Operation::Shrink {
            disk: 0,
            part: PartitionRef::from_partition(0, &d),
            new_size: 40 * GIB,
            space_before: 0,
            space_after: 10 * GIB,
        })
        .unwrap();

        let compiled = compile_plan(&q, CompileOptions::default()).unwrap();
        let key = b"local-ephemeral-signing-key-32b!";
        let signed = PlanFile::sign(&compiled, key).unwrap();
        let json = signed.to_json().unwrap();

        let verified = PlanFile::from_json_verified(&json, key).unwrap();
        assert_eq!(verified, signed);

        // Wrong key fails.
        assert_eq!(
            PlanFile::from_json_verified(&json, b"different-key").unwrap_err(),
            PlanError::InvalidPlanHmac
        );

        // Changing 1 byte in new_size fails verification.
        let mut tampered_plan = json.clone();
        let needle = "\"new_size\": 42949672960";
        let pos = tampered_plan.find(needle).unwrap();
        tampered_plan.replace_range(pos + needle.len() - 1..pos + needle.len(), "1");
        assert_eq!(
            PlanFile::from_json_verified(&tampered_plan, key).unwrap_err(),
            PlanError::InvalidPlanHmac
        );

        // Changing 1 byte in hmac_sha256 fails verification.
        let mut tampered_hmac = signed;
        let last = tampered_hmac.hmac_sha256.pop().unwrap();
        tampered_hmac
            .hmac_sha256
            .push(if last == '0' { '1' } else { '0' });
        assert_eq!(
            tampered_hmac.verify(key).unwrap_err(),
            PlanError::InvalidPlanHmac
        );
    }
}
