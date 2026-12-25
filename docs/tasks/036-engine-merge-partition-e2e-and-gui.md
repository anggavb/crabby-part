# 036 — Engine Merge Partition E2E & GUI Integration

| Item | Nilai |
|---|---|
| ID | `036` |
| Milestone | M5 — Merge |
| Prioritas | P0 |
| Dependensi | `021`, `034`, `035` |
| Acuan PRD | D3, D9, US3, FR-MRG-3..7, §8 (`DeletePartition`), §13 (M5) |
| Acuan Features | F-04 |
| Acuan FigCraft | Frame `#484` (`Dialog — Merge`), `#1132` (`Merge Ruang Kurang & File Gagal`) |

## Tujuan
Menyelesaikan primitif `DeletePartition`, pelepasan huruf drive sumber, orkestrasi penuh **Merge partisi arah bebas**, pengujian VHDX (`US3`), serta integrasi error state `#1132` di GUI.

## Ruang Lingkup
- [ ] Implementasikan primitif **`DeletePartition(target)`** di `pm-engine`:
  - Lepas huruf drive / mount point sumber (`DeleteVolumeMountPointW`, `FR-MRG-7`).
  - Hapus entri partisi lewat `IOCTL_DISK_SET_DRIVE_LAYOUT_EX` + `IOCTL_DISK_UPDATE_PROPERTIES` (setelah backup tabel tersimpan).
- [ ] Orkestrasi penuh `Merge` partisi: `TransferFiles` → `Verify` (berhenti bila ada file gagal!) → `DeletePartition` → `MoveRaw`* penghalang → `MoveRaw`/`GrowNtfsEnd` target → `Fixup` → `Verify`.
- [ ] Uji matriks VHDX (`US3`):
  - Target di **kiri** sumber (bersebelahan & terhalang partisi lain).
  - Target di **kanan** sumber (bersebelahan & terhalang partisi lain).
  - Ruang target cukup vs kurang (auto-extend dengan unallocated dulu vs ditolak).
  - File gagal disalin → sumber tetap utuh.
- [ ] Hubungkan hasil `FailedFileEntry` nyata ke state `#1132` (daftar file gagal + tombol `Ekspor Daftar File Gagal`).

## Di Luar Lingkup
- Merge yang melibatkan `C:` aktif (dikerjakan lewat Pre-OS di M6 task `042`).

## Kriteria Selesai
- `US3` dan `US4` lulus 100% di VHDX (arah kiri & kanan, bersebelahan & tidak) tanpa kehilangan data.
- Menutup penuh M5.

## Catatan Teknis
- Beri log yang jelas mengenai folder tujuan akhir (`Merged_<Label>`) dan peringatan bahwa shortcut ke huruf drive lama tidak diubah otomatis (`FR-MRG-7`).
