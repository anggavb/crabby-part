# 011 — Platform Volume, NTFS & Safety Probes

| Item | Nilai |
|---|---|
| ID | `011` |
| Milestone | M1 — Enumerasi |
| Prioritas | P0 |
| Dependensi | `010` |
| Acuan PRD | D8, §7.1 (FR-ENUM-2, FR-ENUM-4, FR-ENUM-5) |
| Acuan Features | F-01 |

## Tujuan
Menggabungkan informasi volume, filesystem NTFS, status enkripsi **BitLocker / Device Encryption**, dan probe peringatan keamanan ke tiap `PartitionInfo`.

## Ruang Lingkup
- [ ] Petakan volume ke disk extent lewat `FindFirstVolumeW` / `FindNextVolumeW` + `GetVolumePathNamesForVolumeNameW` + `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`.
- [ ] Ambil metadata volume: `GetVolumeInformationW` (label, filesystem), `GetDiskFreeSpaceExW` (kapasitas/kosong/terpakai), `FSCTL_GET_NTFS_VOLUME_DATA` (ukuran cluster, MFT, dll.), dan `FSCTL_IS_VOLUME_DIRTY` (dirty bit).
- [ ] Cek **BitLocker / Device Encryption** lewat WMI `ROOT\CIMV2\Security\MicrosoftVolumeEncryption` (`Win32_EncryptableVolume`): wajib periksa `ConversionStatus` & `EncryptionPercentage`, **bukan** hanya `ProtectionStatus` (`D8`).
- [ ] Cek probe peringatan (`FR-ENUM-5`):
  - Fast Startup / hibernasi aktif (registry `HiberbootEnabled` / keberadaan `hiberfil.sys`)
  - Shadow Copy (VSS) ada pada volume
  - `pagefile.sys` berada pada volume
  - Partisi Recovery terdaftar di WinRE (`reagentc /info` atau `ReAgent.xml`)
  - Flag disk USB / removable
- [ ] Tandai flag partisi sistem/boot (`System`, `Boot`, `ESP`, `MSR`, `Recovery`, `Active`, `Hidden`) berdasarkan GUID GPT / atribut Windows.

## Di Luar Lingkup
- Operasi modifikasi/dekripsi BitLocker (di luar cakupan v1).

## Kriteria Selesai
- Volume tanpa huruf drive (ESP, Recovery) tetap terdeteksi dengan benar.
- Volume BitLocker tersuspend (`ProtectionStatus = 0`, `ConversionStatus != 0`) tetap terdeteksi sebagai terenkripsi dan diblokir.

## Catatan Teknis
- Bila namespace WMI `MicrosoftVolumeEncryption` tidak tersedia (mis. Windows edisi tertentu/tanpa hak akses), tangani error secara eksplisit & log warning (jangan diam-diam menganggap aman tanpa catatan).
