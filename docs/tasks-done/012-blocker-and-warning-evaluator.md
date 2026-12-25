# 012 — Blocker & Warning Evaluator

| Item | Nilai |
|---|---|
| ID | `012` |
| Milestone | M1 — Enumerasi |
| Prioritas | P0 |
| Dependensi | `011` |
| Acuan PRD | FR-ENUM-4, FR-ENUM-5, FR-MRG-5, D8, D10 |
| Acuan Features | F-01, §3.2 |

## Tujuan
Membangun evaluator aturan kelayakan operasi (*blocker* dan *warning*) di `pm-model`/`pm-planner` agar tombol Toolbar, Menu Konteks, dan Planner memakai satu sumber kebenaran yang konsisten.

## Ruang Lingkup
- [x] Implementasikan `evaluate_partition_capabilities(disk, part, layout) -> PartitionCapabilities`:
  - `can_shrink`, `can_extend`, `can_move`, `can_merge_as_target`, `can_merge_as_source`
  - `blockers: Vec<BlockerReason>` (BitLocker, LDM, Storage Spaces, dirty bit, non-NTFS resize/merge, read-only, offline, partisi sistem/ESP/MSR/WinRE untuk sumber merge)
  - `warnings: Vec<WarningReason>` (Fast Startup, VSS, pagefile/hiberfil, Recovery WinRE, USB/removable, MBR)
- [x] Pastikan partisi non-NTFS tetap mendapat `can_move = true` bila tidak diblokir disk/enkripsi/dirty (`D10`).
- [x] Pastikan partisi sistem (`C:`) boleh menjadi target merge, namun **tidak boleh** menjadi sumber merge (`FR-MRG-5`).
- [x] Unit test tabel kebenaran untuk semua kombinasi pemblokir & peringatan.

## Di Luar Lingkup
- Integrasi langsung ke widget Slint (`014`).

## Kriteria Selesai
- Semua kasus `FR-ENUM-4`, `FR-ENUM-5`, `FR-MRG-5` tercakup oleh unit test deterministik.

## Catatan Teknis
- Beri kode pesan lokalizable (enum/key, bukan kalimat *hard-coded*) agar GUI dapat menerjemahkannya via `@tr()` dalam ID & EN.
