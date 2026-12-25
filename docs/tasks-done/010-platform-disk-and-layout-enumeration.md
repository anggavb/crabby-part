# 010 — Platform Disk & Layout Enumeration

| Item | Nilai |
|---|---|
| ID | `010` |
| Milestone | M1 — Enumerasi |
| Prioritas | P0 |
| Dependensi | `006`, `009` |
| Acuan PRD | §7.1 (FR-ENUM-1..2), §9.1, §9.2 |
| Acuan Features | F-01 |

## Tujuan
Mengimplementasikan enumerasi disk fisik dan tabel partisi (GPT & MBR termasuk *extended/logical*) secara **read-only** di `pm-platform`.

## Ruang Lingkup
- [x] Buat RAII wrapper aman untuk `HANDLE` Win32 (otomatis `CloseHandle`).
- [x] Enumerasi disk fisik `\\.\PhysicalDriveN`:
  - `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX` (kapasitas & sektor logis).
  - `IOCTL_STORAGE_QUERY_PROPERTY` (`StorageDeviceProperty` untuk model/bus/removable, `StorageAccessAlignmentProperty` untuk sektor fisik `512`/`512e`/`4Kn`).
  - `IOCTL_DISK_GET_DRIVE_LAYOUT_EX` (GPT/MBR, offset, panjang, GUID/ID, flag `Active`/`Boot`/`Hidden`, *extended/logical*).
- [x] Lengkapi status disk (`Online`, `Offline`, `Read-only`, `Dynamic/LDM`, `Storage Spaces`) via WMI `ROOT\Microsoft\Windows\Storage` (`MSFT_Disk`, `MSFT_Partition`).
- [x] Tambah parser analisis `gptman` / `mbrman` khusus **read-only** untuk memverifikasi integritas header/backup GPT & rantai EBR MBR (tanpa menulis ke disk!).
- [x] Hitung otomatis area `Unallocated` di antara partisi dan setelah partisi terakhir hingga akhir area usable disk.
- [x] Pastikan enumerasi < 2 detik untuk <= 8 disk (`NFR-2`). *(Diverifikasi arsitektural: probe `0..32` + satu query WMI tunggal; benchmark live `\\.\PhysicalDriveN` menunggu eksekusi elevated.)*

## Di Luar Lingkup
- Pembukaan handle tulis atau perubahan layout disk.

## Kriteria Selesai
- Output daftar disk/partisi/unallocated cocok dengan Disk Management & `Get-Disk`/`Get-Partition` pada mesin dev.
- Tidak ada kode `unsafe` bocor ke luar `pm-platform`.

## Catatan Teknis
- Jangan memakai API VDS (`IVdsVolume*` — deprecated sejak Windows 8).
- Pada disk GPT, abaikan metadata header/backup usable LBA (`FirstUsableLba`..`LastUsableLba`) saat menghitung area unallocated valid.
