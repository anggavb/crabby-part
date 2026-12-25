# 034 — Engine Merge Unallocated Multi-Source

| Item | Nilai |
|---|---|
| ID | `034` |
| Milestone | M5 — Merge |
| Prioritas | P0 |
| Dependensi | `027`, `033` |
| Acuan PRD | D3, G3, US4, FR-MRG-1..2, FR-EXT-2 |
| Acuan Features | F-04 |

## Tujuan
Menyelesaikan jalur eksekusi **Merge dengan satu atau lebih area unallocated** (termasuk yang tidak bersebelahan) memakai kompilasi `MoveRaw` partisi penghalang + `GrowNtfsEnd` + `Verify`.

## Ruang Lingkup
- [ ] Verifikasi end-to-end kompilasi & eksekusi untuk kasus:
  - 2+ unallocated terpisah di kiri & kanan target.
  - Unallocated di ujung disk digabung ke partisi awal (`US4`) melewati partisi NTFS dan non-NTFS penghalang.
  - Pastikan semua fixup `HiddenSectors` & `Verify` dijalankan pada tiap partisi yang tergeser.
- [ ] Tambah tes integrasi VHDX (GPT & MBR, 512 & 4Kn) untuk semua pola unallocated multi-sumber.
- [ ] Verifikasi hash `blake3` pada **semua** partisi (target maupun partisi penghalang yang ikut tergeser).

## Di Luar Lingkup
- Merge antar-partisi NTFS dengan penyalinan file (`035`, `036`).

## Kriteria Selesai
- `US4` dan seluruh kasus unallocated tidak bersebelahan lulus 100% di VHDX tanpa data hilang.

## Catatan Teknis
- Gunakan hasil optimasi urutan move dari `pm-planner` (`017`) agar total byte yang digeser seminimal mungkin.
