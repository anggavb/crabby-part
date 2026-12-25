# 032 — VHDX Move Crash/Resume Tests & Resume Dialog

| Item | Nilai |
|---|---|
| ID | `032` |
| Milestone | M4 — Move Engine |
| Prioritas | P0 |
| Dependensi | `028`, `029`, `030`, `031` |
| Acuan PRD | G5, FR-SAFE-3..4, §12 (Simulasi gangguan), §13 (M4) |
| Acuan Features | F-09 |
| Acuan FigCraft | Frame `#1314` (`Dialog — Auto-Resume Journal`) |

## Tujuan
Memvalidasi ketahanan `MoveRaw` terhadap penghentian paksa (*kill* di chunk acak) lalu *resume* pada VHDX, serta menghubungkan **Dialog Auto-Resume Journal** di GUI.

## Ruang Lingkup
- [ ] Tulis tes integrasi VHDX (shrink kiri & extend kiri NTFS, move non-NTFS):
  - Jalankan `MoveRaw` via `pm-cli` dengan hook uji `--crash-after-chunk <N>` (atau `TerminateProcess` di chunk acak).
  - Uji kasus jarak geser `< chunk_size` (overlap) dan `> chunk_size`.
  - Jalankan ulang (resume) dari journal → verifikasi seluruh manifest hash `blake3` cocok 100% dan `chkdsk /scan` lulus.
- [ ] Hubungkan deteksi startup `Journal::detect_unfinished` di `pm-gui` ke **Dialog Auto-Resume Journal** (`#1314`):
  - Tampilkan primitif terakhir, chunk terverifikasi, status HMAC/staging.
  - Tombol `Lihat Journal / Log` dan `Lanjutkan Rencana (Resume)`.
  - Gunakan maskot `public/crabby-warning.png`.

## Di Luar Lingkup
- Hard reset di VM Pre-OS (dikerjakan di M6 task `042`).

## Kriteria Selesai
- 100% simulasi kill + resume pada VHDX (termasuk kasus overlap) menghasilkan 0 byte data hilang (`NFR-1`).
- GUI menawarkan dialog `#1314` otomatis ketika ada `plan.jnl` belum selesai.

## Catatan Teknis
- Jangan pernah menghapus `plan.jnl` atau backup `.bak` sebelum primitif `Verify` terakhir lulus.
