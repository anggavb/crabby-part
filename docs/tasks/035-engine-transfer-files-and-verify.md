# 035 — Engine TransferFiles & Verification

| Item | Nilai |
|---|---|
| ID | `035` |
| Milestone | M5 — Merge |
| Prioritas | P0 |
| Dependensi | `006`, `027` |
| Acuan PRD | D9, FR-MRG-3, FR-MRG-6, §8 (`TransferFiles`), §9.5 |
| Acuan Features | F-04 |

## Tujuan
Mengimplementasikan primitif **`TransferFiles`** menggunakan Win32 `BackupRead`/`BackupWrite` (dengan `SeBackupPrivilege`/`SeRestorePrivilege`) untuk menjaga seluruh metadata NTFS, serta verifikasi jumlah file, ukuran, dan hash (`Full` / `Sample`).

## Ruang Lingkup
- [ ] Implementasikan `BackupRead` / `BackupWrite` walker di `pm-platform` + `pm-engine`:
  - Salin isi partisi sumber ke `<target>\Merged_<Label>` (atau nama pilihan user, dibuat unik otomatis bila sudah ada).
  - Pertahankan ACL, owner, security descriptor, Alternate Data Streams (ADS), atribut, timestamp, hardlink, dan reparse point.
  - Dukung long path (`\\?\...` + manifest `longPathAware`).
- [ ] Implementasikan verifikasi pasca-salin (`FR-MRG-3`):
  - Cocokkan jumlah file, total ukuran byte, dan hash `blake3` (mode `Full` default; opsi `Sample` mengikuti `AppSettings`).
- [ ] Implementasikan penghentian aman (`FR-MRG-6`):
  - Bila ada **1 file saja** yang gagal disalin atau gagal diverifikasi (CRC/IO error, path error, permission), **henti sebelum `DeletePartition`** dan kembalikan daftar rinci `FailedFileEntry { path, win32_error, reason }`.
- [ ] Kirim progres (file count, byte, MB/s, ETA) ke `ProgressEvent`.
- [ ] Tes integrasi VHDX dengan ACL khusus, ADS, hardlink, long path, dan simulasi file tak terbaca.

## Di Luar Lingkup
- Penghapusan partisi sumber & penggabungan ruang (`036`).

## Kriteria Selesai
- Semua file, ACL, owner, ADS, hardlink, timestamp, dan hash cocok 100% di VHDX.
- Simulasi 1 file error menghentikan merge dan menjaga partisi sumber utuh 100%.

## Catatan Teknis
- Jangan pernah mengikuti symlink/junction ke luar volume sumber saat melakukan rekursi (salin reparse point sebagai objek reparse itu sendiri).
