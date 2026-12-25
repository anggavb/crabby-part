# 037 — Pre-OS Image Detection & Staging Selector

| Item | Nilai |
|---|---|
| ID | `037` |
| Milestone | M6 — Pre-OS (WinPE/WinRE) |
| Prioritas | P0 (Blocker) |
| Dependensi | `011`, `017` |
| Acuan PRD | D5, FR-PRE-1, FR-PRE-3, FR-SET-6 |
| Acuan Features | F-08, F-14 |

## Tujuan
Mengimplementasikan deteksi sumber image **WinPE/WinRE** dan pemilihan otomatis **volume staging** (yang tidak terlibat rencana) di `pm-preos`.

## Ruang Lingkup
- [ ] Deteksi sumber image Pre-OS sesuai prioritas (`FR-PRE-1`):
  1. `winre.wim` lokal (di partisi Recovery aktif via `reagentc /info` / `ReAgent.xml` atau `C:\Windows\System32\Recovery\winre.wim`).
  2. Fallback: **Windows ADK + WinPE add-on** bila terpasang.
  3. Fallback: pembuatan **USB bootable WinPE**.
- [ ] Implementasikan `select_staging_volume(plan, disks, override)` (`FR-PRE-3`):
  - Urutan prioritas volume yang **tidak terlibat** dalam rencana: partisi data lain (NTFS) → Recovery yang tidak terlibat → ESP (bila ruang cukup) → USB.
  - Hormati `AppSettings.staging_dir_override` bila valid dan tidak terlibat rencana.
  - Jika `CrabbyPart.exe` dijalankan dari USB/volume yang terlibat, tetap pilih volume staging terpisah (`FR-SET-6`).
  - Bila tidak ada volume terpisah, kembalikan flag `resume_not_guaranteed = true` (memerlukan persetujuan eksplisit user di UI).
- [ ] Unit test untuk aturan prioritas deteksi dan skenario *no separate volume*.

## Di Luar Lingkup
- Modifikasi WIM & pembuatan entri BCD (`038`).

## Kriteria Selesai
- Deteksi `winre.wim`, ADK, dan pemilihan volume staging akurat pada skenario multi-disk dan single-disk.

## Catatan Teknis
- Verifikasi ketersediaan ruang bebas minimum pada volume staging (ukuran `winre.wim` + `boot.sdi` + journal + cadangan overlap + backup tabel partisi).
