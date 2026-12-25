# 018 — pm-planner Property Tests

| Item | Nilai |
|---|---|
| ID | `018` |
| Milestone | M2 — Planner |
| Prioritas | P0 |
| Dependensi | `017` |
| Acuan PRD | §12 (Unit / proptest), §13 (M2) |
| Acuan Features | F-02, F-03, F-04, F-05, F-06 |

## Tujuan
Membangun unit test komprehensif dan *property-based test* (`proptest`) untuk `pm-model` dan `pm-planner` guna menjamin invariants layout & keamanan data sebelum ada kode tulis disk.

## Ruang Lingkup
- [ ] Tambahkan `proptest` pada `[dev-dependencies]` `pm-planner`.
- [ ] Tulis property test acak untuk generator layout GPT & MBR (termasuk partisi kecil ESP/MSR/Recovery dan banyak gap unallocated):
  - Tidak ada dua partisi yang tumpang tindih pada hasil layout virtual.
  - Seluruh offset & ukuran tetap ter-align (1 MiB / kelipatan cluster) dan berada dalam `FirstUsableLba`..`LastUsableLba` (GPT) atau batas 2 TiB (MBR 512 B).
  - Pada urutan primitif `MoveRaw`, target tujuan tidak pernah menimpa partisi lain yang belum digeser.
  - Pada `Merge` partisi, `TransferFiles` + `Verify` selalu mendahului `DeletePartition`.
  - Round-trip `PlanFile` JSON + deteksi tamper HMAC + deteksi mismatch `LayoutFingerprint`.
- [ ] Tulis regression test untuk skenario nyata:
  - US1: Shrink D: kanan & kiri.
  - US2: Extend C: melewati Recovery 850 MiB.
  - US3: Merge D: ke C: (arah kiri & kanan, ruang cukup vs kurang + auto-extend).
  - US4: Merge unallocated di ujung disk ke partisi awal.
  - US5: Undo/redo/hapus item tengah.

## Di Luar Lingkup
- Tes I/O VHDX (`023`+).

## Kriteria Selesai
- `cargo test -p pm-model -p pm-planner` hijau dengan ratusan kasus acak `proptest` (dijalankan juga di CI).

## Catatan Teknis
- Bila ada invariant gagal selama `proptest`, perbaiki bug di `016`/`017` dan simpan seed/input sebagai regression test permanen.
