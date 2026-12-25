use pm_model::{
    BusType, DEFAULT_ALIGNMENT_BYTES, DiskId, DiskInfo, DiskLayout, DiskStatus, FileSystemKind,
    Guid, LayoutFingerprint, LayoutItem, MBR_MAX_PARTITION_BYTES, PartitionFlags, PartitionInfo,
    PartitionSafety, PartitionScheme, PartitionStyle, align_down, align_up,
    evaluate_partition_capabilities,
};
use pm_planner::{
    CompileOptions, ExecutionMode, FixupKind, Operation, OperationQueue, OperationStatus,
    PartitionConstraints, PartitionRef, PlanError, PlanFile, PlannerConfig, Primitive,
    UnallocatedRange, VerifyKind, compile_plan,
};
use proptest::prelude::*;

const MIB: u64 = DEFAULT_ALIGNMENT_BYTES;
const GIB: u64 = 1024 * MIB;

#[derive(Debug, Clone)]
struct GeneratedSegment {
    is_partition: bool,
    size_mib: u64,
    kind: u8, // 0=NTFS data, 1=FAT32 data, 2=ESP, 3=MSR, 4=Recovery(WinRE), 5=System/Boot C:
    used_pct: u8,
}

fn segment_strategy() -> impl Strategy<Value = GeneratedSegment> {
    (any::<bool>(), 1u64..=6400u64, 0u8..=5u8, 0u8..=90u8).prop_map(
        |(is_partition, size_mib, kind, used_pct)| GeneratedSegment {
            is_partition,
            size_mib,
            kind,
            used_pct,
        },
    )
}

fn build_random_layout(is_gpt: bool, segments: &[GeneratedSegment]) -> (DiskLayout, u64, u64) {
    let usable_start = MIB;
    let mut cursor = usable_start;
    let mut items = Vec::with_capacity(segments.len());
    let mut seen_system = false;
    let mut next_guid = 1u8;

    for seg in segments {
        let len = seg.size_mib * MIB;
        if seg.is_partition {
            let mut flags = PartitionFlags::default();
            let mut winre = false;
            let mut fs = FileSystemKind::Ntfs;
            let label = match seg.kind {
                1 => {
                    fs = FileSystemKind::Fat32;
                    "FAT32"
                }
                2 if is_gpt => {
                    fs = FileSystemKind::Fat32;
                    flags.esp = true;
                    "ESP"
                }
                3 if is_gpt => {
                    fs = FileSystemKind::Raw;
                    flags.msr = true;
                    "MSR"
                }
                4 => {
                    flags.recovery = true;
                    flags.hidden = true;
                    winre = true;
                    "Recovery"
                }
                5 if !seen_system => {
                    seen_system = true;
                    flags.system = true;
                    flags.boot = true;
                    flags.active = !is_gpt;
                    "Windows"
                }
                _ => "Data",
            };
            let used = if fs.is_ntfs() {
                align_down((len * u64::from(seg.used_pct)) / 100, MIB).unwrap_or(0)
            } else {
                0
            };
            let guid = if is_gpt {
                let g = Guid::from_bytes([
                    next_guid,
                    next_guid.wrapping_mul(3),
                    0x44,
                    0x55,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    next_guid,
                ]);
                next_guid = next_guid.wrapping_add(1).max(1);
                Some(g)
            } else {
                None
            };
            items.push(LayoutItem::Partition(PartitionInfo {
                start_bytes: cursor,
                size_bytes: len,
                gpt_type_guid: None,
                gpt_unique_guid: guid,
                mbr_type_id: if is_gpt { None } else { Some(0x07) },
                gpt_name: is_gpt.then(|| label.to_owned()),
                mount_paths: if seg.kind == 5 {
                    vec!["C:\\".to_owned()]
                } else {
                    Vec::new()
                },
                label: Some(format!("{label}_{next_guid}")),
                filesystem: fs,
                used_bytes: Some(used),
                free_bytes: Some(len - used),
                flags,
                scheme: PartitionScheme::Primary,
                safety: PartitionSafety {
                    winre_registered: winre,
                    ..PartitionSafety::default()
                },
            }));
        } else {
            items.push(LayoutItem::Unallocated {
                start: cursor,
                length: len,
            });
        }
        cursor += len;
    }

    let usable_end = cursor;
    let capacity_bytes = usable_end + MIB; // Reserve 1 MiB backup GPT / tail.
    let disk = DiskInfo {
        number: 0,
        model: if is_gpt {
            "Prop GPT Disk".to_owned()
        } else {
            "Prop MBR Disk".to_owned()
        },
        bus: BusType::Nvme,
        capacity_bytes,
        logical_sector_size: 512,
        physical_sector_size: 4096,
        partition_style: if is_gpt {
            PartitionStyle::Gpt
        } else {
            PartitionStyle::Mbr
        },
        id: if is_gpt {
            DiskId::GptGuid(Guid::from_bytes([0xab; 16]))
        } else {
            DiskId::MbrSignature(0xCAFE_BABE)
        },
        status: DiskStatus {
            online: true,
            read_only: false,
            dynamic: false,
            storage_spaces: false,
            removable: false,
        },
    };
    (DiskLayout::new(disk, items), usable_start, usable_end)
}

fn check_layout_invariants(
    layout: &DiskLayout,
    usable_start: u64,
    usable_end: u64,
    alignment: u64,
    cluster_map: &std::collections::BTreeMap<PartitionRef, PartitionConstraints>,
    disk_number: u32,
) {
    let mut prev_end = usable_start;
    for item in &layout.items {
        let start = item.start();
        let len = item.length();
        let end = item.end().expect("item end must not overflow");
        assert!(start >= usable_start, "item starts before usable_start");
        assert!(end <= usable_end, "item ends after usable_end");
        assert!(
            start >= prev_end,
            "items overlap: prev_end={prev_end}, start={start}"
        );
        prev_end = end;

        if let LayoutItem::Partition(p) = item {
            assert_eq!(start % alignment, 0, "partition start unaligned: {start}");
            assert_eq!(len % alignment, 0, "partition size unaligned: {len}");
            if let Some(c) = cluster_map.get(&PartitionRef::from_partition(disk_number, p))
                && let Some(cs) = c.cluster_size_bytes
            {
                assert_eq!(
                    len % cs,
                    0,
                    "partition size not aligned to cluster {cs}: {len}"
                );
            }
            if layout.disk.partition_style == PartitionStyle::Mbr {
                assert!(
                    len <= MBR_MAX_PARTITION_BYTES,
                    "MBR partition exceeds 2 TiB limit: {len}"
                );
            }
        }
    }
}

#[derive(Debug, Clone)]
struct ShadowPart {
    guid: Option<Guid>,
    start: u64,
    size: u64,
}

impl ShadowPart {
    fn matches(&self, target: &PartitionRef) -> bool {
        match target.unique_guid {
            Some(g) => self.guid == Some(g),
            None => self.start == target.start_bytes,
        }
    }

    fn end(&self) -> u64 {
        self.start + self.size
    }
}

/// Independently replays compiled primitives against a naive shadow partition
/// table to prove MoveRaw/GrowNtfsEnd never overwrite unmoved partitions and
/// TransferFiles + Verify always precede DeletePartition.
fn replay_and_verify_primitives(
    base: &DiskLayout,
    primitives: &[Primitive],
    final_layout: &DiskLayout,
) {
    let mut shadow: Vec<ShadowPart> = base
        .partitions()
        .map(|p| ShadowPart {
            guid: p.gpt_unique_guid,
            start: p.start_bytes,
            size: p.size_bytes,
        })
        .collect();

    let mut pending_transfers: Vec<PartitionRef> = Vec::new();
    let mut verified_merges: Vec<PartitionRef> = Vec::new();

    for prim in primitives {
        match prim {
            Primitive::MoveRaw {
                target,
                old_start,
                new_start,
                length,
                ..
            } => {
                let idx = shadow
                    .iter()
                    .position(|s| s.matches(target))
                    .expect("MoveRaw target must exist on shadow disk");
                assert_eq!(shadow[idx].start, *old_start, "MoveRaw old_start mismatch");
                assert_eq!(shadow[idx].size, *length, "MoveRaw length mismatch");
                let new_end = new_start.checked_add(*length).unwrap();
                for (other_idx, other) in shadow.iter().enumerate() {
                    if other_idx == idx {
                        continue;
                    }
                    assert!(
                        !(new_start < &other.end() && other.start < new_end),
                        "MoveRaw [{new_start}..{new_end}) overwrites unmoved partition [{}..{})",
                        other.start,
                        other.end()
                    );
                }
                shadow[idx].start = *new_start;
            }
            Primitive::ShrinkNtfsEnd { target, new_size } => {
                let idx = shadow
                    .iter()
                    .position(|s| s.matches(target))
                    .expect("ShrinkNtfsEnd target must exist");
                assert!(*new_size < shadow[idx].size, "shrink must reduce size");
                shadow[idx].size = *new_size;
            }
            Primitive::GrowNtfsEnd { target, new_size } => {
                let idx = shadow
                    .iter()
                    .position(|s| s.matches(target))
                    .expect("GrowNtfsEnd target must exist");
                assert!(*new_size > shadow[idx].size, "grow must increase size");
                let start = shadow[idx].start;
                let end = start + *new_size;
                for (other_idx, other) in shadow.iter().enumerate() {
                    if other_idx == idx {
                        continue;
                    }
                    assert!(
                        !(start < other.end() && other.start < end),
                        "GrowNtfsEnd [{start}..{end}) overlaps partition [{}..{})",
                        other.start,
                        other.end()
                    );
                }
                shadow[idx].size = *new_size;
            }
            Primitive::TransferFiles { source, target, .. } => {
                assert!(shadow.iter().any(|s| s.matches(source)));
                assert!(shadow.iter().any(|s| s.matches(target)));
                pending_transfers.push(*target);
                // Track that this source belongs to the pending transfer target.
                verified_merges.retain(|m| m != source);
                pending_transfers.push(*source);
            }
            Primitive::Verify {
                target,
                kind: VerifyKind::MergedData,
            } => {
                if pending_transfers.contains(target) {
                    verified_merges.push(*target);
                }
            }
            Primitive::DeletePartition { target } => {
                assert!(
                    pending_transfers.contains(target),
                    "DeletePartition emitted without preceding TransferFiles"
                );
                assert!(
                    !verified_merges.is_empty(),
                    "DeletePartition emitted without preceding Verify(MergedData)"
                );
                let idx = shadow
                    .iter()
                    .position(|s| s.matches(target))
                    .expect("DeletePartition target must exist");
                shadow.remove(idx);
            }
            Primitive::Fixup { .. } | Primitive::Verify { .. } => {}
        }
    }

    shadow.sort_by_key(|s| (s.start, s.size));
    let expected: Vec<(u64, u64)> = final_layout
        .partitions()
        .map(|p| (p.start_bytes, p.size_bytes))
        .collect();
    let actual: Vec<(u64, u64)> = shadow.into_iter().map(|s| (s.start, s.size)).collect();
    assert_eq!(actual, expected, "shadow replay diverged from final_layout");
}

fn push_random_op(
    queue: &mut OperationQueue,
    op_kind: u8,
    idx_seed: usize,
    fraction: u64,
    allow_preos_min: bool,
) {
    let layout = queue.virtual_layout().layout.clone();
    let parts: Vec<PartitionInfo> = layout.partitions().cloned().collect();
    let gaps: Vec<UnallocatedRange> = layout
        .items
        .iter()
        .filter_map(|i| match *i {
            LayoutItem::Unallocated { start, length } if length >= MIB => {
                Some(UnallocatedRange { start, length })
            }
            _ => None,
        })
        .collect();

    if parts.is_empty() {
        return;
    }
    let p = &parts[idx_seed % parts.len()];
    let p_ref = PartitionRef::from_partition(0, p);
    let caps = evaluate_partition_capabilities(&layout.disk, p, &layout);

    match op_kind % 4 {
        0 if caps.can_shrink => {
            let eff = 2 * MIB;
            let min = align_up(p.used_bytes.unwrap_or(0).max(MIB), eff).unwrap_or(p.size_bytes);
            if p.size_bytes > min && (p.size_bytes - min) >= eff {
                let steps = (p.size_bytes - min) / eff;
                let shrink_by = ((fraction % steps) + 1) * eff;
                let new_size = p.size_bytes - shrink_by;
                if new_size.is_multiple_of(eff) && new_size >= min {
                    let before_steps = shrink_by / eff;
                    let space_before = if allow_preos_min {
                        (fraction % (before_steps + 1)) * eff
                    } else {
                        0
                    };
                    let space_after = shrink_by - space_before;
                    let _ = queue.push(Operation::Shrink {
                        disk: 0,
                        part: p_ref,
                        new_size,
                        space_before,
                        space_after,
                    });
                }
            }
        }
        1 if caps.can_extend && !gaps.is_empty() => {
            let gap_count = ((idx_seed % gaps.len()) + 1).min(gaps.len());
            let selected: Vec<UnallocatedRange> = gaps.iter().take(gap_count).copied().collect();
            let avail: u64 = selected
                .iter()
                .map(|g| align_down(g.length, 2 * MIB).unwrap_or(0))
                .sum();
            if avail >= 2 * MIB {
                let delta = ((fraction % (avail / (2 * MIB))) + 1) * (2 * MIB);
                let _ = queue.push(Operation::Extend {
                    disk: 0,
                    part: p_ref,
                    new_size: p.size_bytes + delta,
                    unallocated_sources: selected,
                });
            }
        }
        2 if caps.can_merge_as_target => {
            let source_candidate = parts
                .iter()
                .enumerate()
                .find(|(i, sp)| {
                    *i != (idx_seed % parts.len())
                        && evaluate_partition_capabilities(&layout.disk, sp, &layout)
                            .can_merge_as_source
                })
                .map(|(_, sp)| PartitionRef::from_partition(0, sp));
            if let Some(src_ref) = source_candidate {
                let _ = queue.push(Operation::Merge {
                    disk: 0,
                    target: p_ref,
                    unallocated_sources: Vec::new(),
                    source_part: Some(src_ref),
                    folder_name: None,
                });
            } else if !gaps.is_empty() {
                let _ = queue.push(Operation::Merge {
                    disk: 0,
                    target: p_ref,
                    unallocated_sources: vec![gaps[idx_seed % gaps.len()]],
                    source_part: None,
                    folder_name: None,
                });
            }
        }
        3 if caps.can_move && !gaps.is_empty() => {
            let pos = layout
                .items
                .iter()
                .position(
                    |it| matches!(it, LayoutItem::Partition(x) if x.start_bytes == p.start_bytes),
                )
                .unwrap();
            let min_start = if pos > 0 {
                if let LayoutItem::Unallocated { start, .. } = layout.items[pos - 1] {
                    start
                } else {
                    p.start_bytes
                }
            } else {
                p.start_bytes
            };
            let max_end = if pos + 1 < layout.items.len() {
                if let LayoutItem::Unallocated { start, length } = layout.items[pos + 1] {
                    start + length
                } else {
                    p.end_bytes().unwrap()
                }
            } else {
                p.end_bytes().unwrap()
            };
            let max_start = max_end.saturating_sub(p.size_bytes);
            if max_start > min_start {
                let steps = (max_start - min_start) / MIB;
                let dest = min_start + (fraction % (steps + 1)) * MIB;
                let _ = queue.push(Operation::Move {
                    disk: 0,
                    part: p_ref,
                    new_start: dest,
                });
            }
        }
        _ => {}
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn random_gpt_and_mbr_plans_preserve_all_invariants(
        is_gpt in any::<bool>(),
        segments in prop::collection::vec(segment_strategy(), 2..=8),
        ops in prop::collection::vec((0u8..4u8, 0usize..16usize, 0u64..16u64, any::<bool>()), 1..=5),
        auto_extend in any::<bool>(),
    ) {
        let (base, usable_start, usable_end) = build_random_layout(is_gpt, &segments);
        let config = PlannerConfig {
            allow_auto_extend_for_merge: auto_extend,
            ..PlannerConfig::default()
        };
        let mut queue = OperationQueue::new(base.clone(), config.clone());

        for (kind, idx_seed, fraction, split_flag) in ops {
            push_random_op(&mut queue, kind, idx_seed, fraction, split_flag);
            check_layout_invariants(
                &queue.virtual_layout().layout,
                usable_start,
                usable_end,
                MIB,
                &config.constraints,
                0,
            );
        }

        let compiled = compile_plan(&queue, CompileOptions::default()).unwrap();
        assert_eq!(compiled.final_layout, queue.virtual_layout().layout);
        check_layout_invariants(
            &compiled.final_layout,
            usable_start,
            usable_end,
            MIB,
            &config.constraints,
            0,
        );
        replay_and_verify_primitives(&base, &compiled.primitives, &compiled.final_layout);

        // Invariant 5: PlanFile JSON round-trip, HMAC tamper detection, and LayoutFingerprint sensitivity.
        let key = b"proptest-hmac-key-0123456789abcd";
        let signed = PlanFile::sign(&compiled, key).unwrap();
        let json = signed.to_json().unwrap();
        let verified = PlanFile::from_json_verified(&json, key).unwrap();
        assert_eq!(verified, signed);

        let mut bad_hmac = signed.clone();
        let last = bad_hmac.hmac_sha256.pop().unwrap();
        bad_hmac.hmac_sha256.push(if last == 'a' { 'b' } else { 'a' });
        assert_eq!(bad_hmac.verify(key), Err(PlanError::InvalidPlanHmac));

        // Flip 1 bit of base_fingerprint in PlanFile -> HMAC fails.
        let mut bad_fp = base.clone();
        bad_fp.disk.id = match base.disk.id {
            DiskId::GptGuid(g) => {
                let mut b = *g.as_bytes();
                b[0] ^= 1;
                DiskId::GptGuid(Guid::from_bytes(b))
            }
            DiskId::MbrSignature(s) => DiskId::MbrSignature(s ^ 1),
            DiskId::None => DiskId::MbrSignature(1),
        };
        let fp_mut = LayoutFingerprint::from_layout(&bad_fp);
        assert_ne!(fp_mut, queue.base_fingerprint());
        let mut tampered_plan = signed;
        tampered_plan.base_fingerprint = fp_mut;
        assert_eq!(tampered_plan.verify(key), Err(PlanError::InvalidPlanHmac));
    }
}

fn oem_gpt_layout() -> DiskLayout {
    // [ESP 100 MiB][C: 100 GiB][Recovery 850 MiB][D: 80 GiB][Unalloc 40 GiB]
    let disk = DiskInfo {
        number: 0,
        model: "OEM NVMe".to_owned(),
        bus: BusType::Nvme,
        capacity_bytes: 250 * GIB,
        logical_sector_size: 512,
        physical_sector_size: 4096,
        partition_style: PartitionStyle::Gpt,
        id: DiskId::GptGuid(Guid::from_bytes([0x21; 16])),
        status: DiskStatus {
            online: true,
            read_only: false,
            dynamic: false,
            storage_spaces: false,
            removable: false,
        },
    };
    let mk = |g: u8,
              start: u64,
              size: u64,
              fs: FileSystemKind,
              label: &str,
              used: u64,
              flags: PartitionFlags,
              winre: bool| {
        PartitionInfo {
            start_bytes: start,
            size_bytes: size,
            gpt_type_guid: None,
            gpt_unique_guid: Some(Guid::from_bytes([g; 16])),
            mbr_type_id: None,
            gpt_name: Some(label.to_owned()),
            mount_paths: Vec::new(),
            label: Some(label.to_owned()),
            filesystem: fs,
            used_bytes: Some(used),
            free_bytes: Some(size - used),
            flags,
            scheme: PartitionScheme::Primary,
            safety: PartitionSafety {
                winre_registered: winre,
                ..PartitionSafety::default()
            },
        }
    };
    let esp = mk(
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
        false,
    );
    let c_start = 101 * MIB;
    let c = mk(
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
        false,
    );
    let rec_start = c_start + 100 * GIB;
    let rec = mk(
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
        true,
    );
    let d_start = rec_start + 850 * MIB;
    let d = mk(
        4,
        d_start,
        80 * GIB,
        FileSystemKind::Ntfs,
        "Data",
        20 * GIB,
        PartitionFlags::default(),
        false,
    );
    DiskLayout::new(
        disk,
        vec![
            LayoutItem::Partition(esp),
            LayoutItem::Partition(c),
            LayoutItem::Partition(rec),
            LayoutItem::Partition(d),
            LayoutItem::Unallocated {
                start: d_start + 80 * GIB,
                length: 40 * GIB,
            },
        ],
    )
}

#[test]
fn us1_shrink_d_right_and_left() {
    let base = oem_gpt_layout();
    let d = base.partitions().nth(3).unwrap().clone();
    let d_ref = PartitionRef::from_partition(0, &d);

    let mut qr = OperationQueue::new(base.clone(), PlannerConfig::default());
    qr.push(Operation::Shrink {
        disk: 0,
        part: d_ref,
        new_size: 50 * GIB,
        space_before: 0,
        space_after: 30 * GIB,
    })
    .unwrap();
    let pr = compile_plan(&qr, CompileOptions::default()).unwrap();
    assert_eq!(pr.mode, ExecutionMode::Online);
    assert!(matches!(pr.primitives[0], Primitive::ShrinkNtfsEnd { .. }));
    replay_and_verify_primitives(&base, &pr.primitives, &pr.final_layout);

    let mut ql = OperationQueue::new(base.clone(), PlannerConfig::default());
    ql.push(Operation::Shrink {
        disk: 0,
        part: d_ref,
        new_size: 50 * GIB,
        space_before: 30 * GIB,
        space_after: 0,
    })
    .unwrap();
    let pl = compile_plan(&ql, CompileOptions::default()).unwrap();
    assert!(matches!(pl.primitives[0], Primitive::ShrinkNtfsEnd { .. }));
    assert!(matches!(pl.primitives[1], Primitive::MoveRaw { .. }));
    replay_and_verify_primitives(&base, &pl.primitives, &pl.final_layout);
}

#[test]
fn us2_extend_c_past_recovery_850_mib() {
    let base = oem_gpt_layout();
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
        new_size: 130 * GIB,
        unallocated_sources: vec![gap],
    })
    .unwrap();
    let plan = compile_plan(&q, CompileOptions::default()).unwrap();
    assert_eq!(plan.mode, ExecutionMode::PreOs);
    assert!(plan.primitives.iter().any(|p| matches!(
        p,
        Primitive::Fixup {
            kind: FixupKind::WinRe,
            ..
        }
    )));
    let moved: Vec<Option<Guid>> = plan
        .primitives
        .iter()
        .filter_map(|p| match p {
            Primitive::MoveRaw { target, .. } => Some(target.unique_guid),
            _ => None,
        })
        .collect();
    assert_eq!(moved, vec![d.gpt_unique_guid, rec.gpt_unique_guid]);
    replay_and_verify_primitives(&base, &plan.primitives, &plan.final_layout);
}

#[test]
fn us3_merge_d_into_c_both_directions_and_auto_extend() {
    // Direction 1: D: on right of C: (enough free space).
    let base = oem_gpt_layout();
    let c = base.partitions().nth(1).unwrap().clone();
    let d = base.partitions().nth(3).unwrap().clone();
    let mut qr = OperationQueue::new(base.clone(), PlannerConfig::default());
    qr.push(Operation::Merge {
        disk: 0,
        target: PartitionRef::from_partition(0, &c),
        unallocated_sources: Vec::new(),
        source_part: Some(PartitionRef::from_partition(0, &d)),
        folder_name: None,
    })
    .unwrap();
    let pr = compile_plan(&qr, CompileOptions::default()).unwrap();
    replay_and_verify_primitives(&base, &pr.primitives, &pr.final_layout);

    // Direction 2: source D: on LEFT of target C: (short free space -> reject vs auto-extend).
    let mut left_base = oem_gpt_layout();
    let mut d_left = d.clone();
    d_left.start_bytes = 101 * MIB;
    d_left.size_bytes = 40 * GIB;
    d_left.used_bytes = Some(20 * GIB);
    d_left.free_bytes = Some(20 * GIB);
    let mut c_right = c.clone();
    c_right.start_bytes = 101 * MIB + 40 * GIB;
    c_right.size_bytes = 60 * GIB;
    c_right.used_bytes = Some(50 * GIB);
    c_right.free_bytes = Some(10 * GIB); // Needs 21 GiB (20 + 5%) -> short by 11 GiB.
    left_base.items[1] = LayoutItem::Partition(d_left.clone());
    left_base.items[2] = LayoutItem::Partition(c_right.clone());
    let rec_shift = left_base.items[3].clone();
    let _ = rec_shift;
    left_base.items = vec![
        left_base.items[0].clone(),
        LayoutItem::Partition(d_left.clone()),
        LayoutItem::Partition(c_right.clone()),
        LayoutItem::Unallocated {
            start: c_right.start_bytes + c_right.size_bytes,
            length: 40 * GIB,
        },
    ];
    let left_base = DiskLayout::new(left_base.disk, left_base.items);

    let mut q_short = OperationQueue::new(left_base.clone(), PlannerConfig::default());
    assert!(matches!(
        q_short
            .push(Operation::Merge {
                disk: 0,
                target: PartitionRef::from_partition(0, &c_right),
                unallocated_sources: Vec::new(),
                source_part: Some(PartitionRef::from_partition(0, &d_left)),
                folder_name: None,
            })
            .unwrap_err(),
        PlanError::InsufficientTargetSpace { .. }
    ));

    let auto_cfg = PlannerConfig {
        allow_auto_extend_for_merge: true,
        ..PlannerConfig::default()
    };
    let mut q_auto = OperationQueue::new(left_base.clone(), auto_cfg);
    q_auto
        .push(Operation::Merge {
            disk: 0,
            target: PartitionRef::from_partition(0, &c_right),
            unallocated_sources: Vec::new(),
            source_part: Some(PartitionRef::from_partition(0, &d_left)),
            folder_name: Some("MergedLeft".to_owned()),
        })
        .unwrap();
    let p_auto = compile_plan(&q_auto, CompileOptions::default()).unwrap();
    replay_and_verify_primitives(&left_base, &p_auto.primitives, &p_auto.final_layout);
    let final_c = p_auto
        .final_layout
        .partitions()
        .find(|p| p.gpt_unique_guid == c_right.gpt_unique_guid)
        .unwrap();
    assert_eq!(final_c.size_bytes, 111 * GIB);
}

#[test]
fn us4_merge_end_unallocated_into_first_ntfs_partition() {
    let base = oem_gpt_layout();
    let c = base.partitions().nth(1).unwrap().clone();
    let end_gap = match base.items[4] {
        LayoutItem::Unallocated { start, length } => UnallocatedRange { start, length },
        _ => unreachable!(),
    };

    let mut q = OperationQueue::new(base.clone(), PlannerConfig::default());
    q.push(Operation::Merge {
        disk: 0,
        target: PartitionRef::from_partition(0, &c),
        unallocated_sources: vec![end_gap],
        source_part: None,
        folder_name: None,
    })
    .unwrap();
    let plan = compile_plan(&q, CompileOptions::default()).unwrap();
    replay_and_verify_primitives(&base, &plan.primitives, &plan.final_layout);
    let final_c = plan
        .final_layout
        .partitions()
        .find(|p| p.gpt_unique_guid == c.gpt_unique_guid)
        .unwrap();
    assert_eq!(final_c.size_bytes, 140 * GIB);
}

#[test]
fn us5_undo_redo_and_remove_middle_operation() {
    let base = oem_gpt_layout();
    let c = base.partitions().nth(1).unwrap().clone();
    let d = base.partitions().nth(3).unwrap().clone();
    let c_ref = PartitionRef::from_partition(0, &c);
    let d_ref = PartitionRef::from_partition(0, &d);

    let mut q = OperationQueue::new(base.clone(), PlannerConfig::default());
    // Op 0: shrink D: right by 20 GiB -> tail gap grows to 60 GiB.
    q.push(Operation::Shrink {
        disk: 0,
        part: d_ref,
        new_size: 60 * GIB,
        space_before: 0,
        space_after: 20 * GIB,
    })
    .unwrap();
    // Op 1: shrink D: right by another 10 GiB -> tail gap grows to 70 GiB.
    q.push(Operation::Shrink {
        disk: 0,
        part: d_ref,
        new_size: 50 * GIB,
        space_before: 0,
        space_after: 10 * GIB,
    })
    .unwrap();
    let full_gap = match q.virtual_layout().layout.items[4] {
        LayoutItem::Unallocated { start, length } => UnallocatedRange { start, length },
        _ => unreachable!(),
    };
    assert_eq!(full_gap.length, 70 * GIB);
    // Op 2: extend C: using the combined 70 GiB gap.
    q.push(Operation::Extend {
        disk: 0,
        part: c_ref,
        new_size: 170 * GIB,
        unallocated_sources: vec![full_gap],
    })
    .unwrap();

    // Remove middle op (Op 1): Op 2 now asks for 70 GiB which no longer exists -> marked Invalid.
    q.remove_at(1).unwrap();
    assert_eq!(q.entries().len(), 2);
    assert!(matches!(q.entries()[0].status, OperationStatus::Valid));
    assert!(matches!(q.entries()[1].status, OperationStatus::Invalid(_)));
    assert!(compile_plan(&q, CompileOptions::default()).is_err());

    // Undo restores all 3 valid ops; redo re-removes Op 1.
    assert!(q.undo());
    assert!(!q.has_invalid());
    assert!(compile_plan(&q, CompileOptions::default()).is_ok());
    assert!(q.redo());
    assert!(q.has_invalid());
}

#[test]
fn regression_adjacent_unallocated_coalesced_before_compile() {
    let (base, usable_start, usable_end) = build_random_layout(
        true,
        &[
            GeneratedSegment {
                is_partition: false,
                size_mib: 1,
                kind: 0,
                used_pct: 0,
            },
            GeneratedSegment {
                is_partition: false,
                size_mib: 1,
                kind: 0,
                used_pct: 0,
            },
        ],
    );
    let q = OperationQueue::new(base.clone(), PlannerConfig::default());
    let compiled = compile_plan(&q, CompileOptions::default()).unwrap();
    assert_eq!(compiled.final_layout, q.virtual_layout().layout);
    assert_eq!(compiled.final_layout.items.len(), 1);
    check_layout_invariants(
        &compiled.final_layout,
        usable_start,
        usable_end,
        MIB,
        &q.config().constraints,
        0,
    );
}
