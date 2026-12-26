# 013 — pm-cli Inspect & Hot-Plug Watcher

| Item | Nilai |
|---|---|
| ID | `013` |
| Milestone | M1 — Enumerasi |
| Prioritas | P1 |
| Dependensi | `012` |
| Acuan PRD | FR-ENUM-6, §9.1, §13 (M1) |
| Acuan Features | F-01, F-16 |

## Tujuan
Menyediakan perintah read-only `pm-cli inspect` untuk memverifikasi enumerasi di ≥ 5 konfigurasi disk serta menambahkan deteksi perubahan disk otomatis (*hot-plug*) di `pm-platform`.

## Ruang Lingkup
- [x] Implementasikan `pm-cli inspect` (pakai `clap`):
  - Output tabel ringkas ke stdout (disk, bus, sektor, GPT/MBR, partisi, offset, FS, flag, blocker/warning).
  - Flag `--json` dan `--sanitized` (memakai `Sanitizer` dari `004`).
- [x] Di `pm-platform`, implementasikan watcher hot-plug perangkat penyimpanan (mis. `RegisterDeviceNotificationW` / `WM_DEVICECHANGE` atau `CM_Register_Notification` untuk interface disk/volume) dengan callback debounce -> kirim event `DiskListChanged` lewat channel ke GUI.
- [x] Verifikasi enumerasi pada minimal 5 skenario/konfigurasi:
  1. NVMe GPT (`Disk 0`, WD PC SN5000S, `512/65536B`) — cocok byte-per-byte dengan `Get-Partition`.
  2. BitLocker suspend (`C:\` & `D:\`) — `bitlocker_probe_available: true`, terdeteksi & seluruh operasi terblokir.
  3. WinRE Recovery (`WINRE_DRV`, unmounted NTFS) — `winre_registered: true`, `can_merge_as_source: false`.
  4. VHDX MBR Extended + Logical (`Disk 1`, Msft Virtual Disk 200 MiB, `512e`) — 3 `Primary` + `Extended` + `Logical`.
  5. Filesystem non-NTFS di VHDX (`H:\` `exFAT` `TEST_EXFAT`, `I:\` `FAT32` `TEST_FAT32`) — keduanya terdeteksi dengan `blocker.non_ntfs_filesystem`.
  - *Catatan:* skenario USB Flash Drive fisik terhalang kebijakan **Palo Alto Networks Cortex XDR** pada host uji; pengganti non-NTFS dan uji *hot-plug* (*attach/detach*) telah diverifikasi langsung melalui VHDX terisolasi sesuai persetujuan opsi (a).
  - *Catatan teknis M2/M3:* ruang kosong di dalam `Extended` MBR `Disk 1` (~67.94 MiB setelah `I:\`) belum dipecah sebagai baris *unallocated* terpisah; `Disk 0` masih mencetak format Debug `Other { logical: 512, physical: 65536 }`.

## Di Luar Lingkup
- Perintah `pm-cli restore` (`025`) dan `pm-cli journal` (`029`).

## Kriteria Selesai
- `pm-cli inspect` menampilkan hasil yang konsisten dengan Disk Management tanpa error.
- Memasang/mencabut USB memicu event refresh otomatis di thread listener tanpa blocking UI.

## Catatan Teknis
- Beri debounce 300–500 ms pada event hot-plug agar tidak membanjiri enumerasi saat Windows me-mount volume beruntun.
