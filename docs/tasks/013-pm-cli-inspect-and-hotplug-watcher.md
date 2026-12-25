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
- [ ] Verifikasi enumerasi pada minimal 5 skenario/konfigurasi (mis. NVMe GPT, USB MBR/exFAT, disk dengan BitLocker, disk dengan Recovery WinRE, VHDX dengan extended/logical MBR). *(Menunggu perangkat/VHDX & sesi elevated.)*

## Di Luar Lingkup
- Perintah `pm-cli restore` (`025`) dan `pm-cli journal` (`029`).

## Kriteria Selesai
- `pm-cli inspect` menampilkan hasil yang konsisten dengan Disk Management tanpa error.
- Memasang/mencabut USB memicu event refresh otomatis di thread listener tanpa blocking UI.

## Catatan Teknis
- Beri debounce 300–500 ms pada event hot-plug agar tidak membanjiri enumerasi saat Windows me-mount volume beruntun.
