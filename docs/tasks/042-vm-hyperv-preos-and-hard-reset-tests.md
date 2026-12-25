# 042 — VM Hyper-V Pre-OS & Hard Reset Tests

| Item | Nilai |
|---|---|
| ID | `042` |
| Milestone | M6 — Pre-OS (WinPE/WinRE) |
| Prioritas | P0 |
| Dependensi | `040`, `041` |
| Acuan PRD | G4, G5, US2, US3, §12 (Sistem VM Hyper-V & Matriks), §13 (M6) |
| Acuan Features | F-08, F-09, F-15 |

## Tujuan
Menjalankan matriks uji sistem penuh di **VM Hyper-V** (Win10 & Win11, BIOS/MBR & UEFI/GPT) untuk memvalidasi operasi pada partisi sistem `C:`, termasuk simulasi **hard reset di tengah Pre-OS**.

## Ruang Lingkup
- [ ] Uji skenario wajib dengan snapshot VM (verifikasi boot Windows + `chkdsk /scan` + manifest hash `blake3` + `reagentc /info` + huruf drive):
  - **US2 UEFI/GPT (Win10 & Win11)**: Extend `C:` melewati partisi Recovery 850 MiB.
  - **US3 UEFI/GPT**: Merge `D:` ke `C:` (`C:\Merged_Data`).
  - **Shrink `C:` Pre-OS** (kiri & kanan dengan file terkunci seperti `pagefile.sys`).
  - **Move ESP** pada UEFI/GPT (`bcdboot` + boot NVRAM normal).
  - **BIOS/MBR**: extend/move partisi sistem + *logical/extended* + cek BCD & `MountedDevices`.
  - **Hard reset / power off** di tengah `MoveRaw` Pre-OS → VM otomatis boot kembali ke `pm-runner.exe` (BCD default sementara) → *resume* otomatis → selesai → boot Windows normal!
- [ ] Uji skenario fallback bila WinRE nonaktif (pesan jelas / ADK WinPE / USB).
- [ ] Catat seluruh hasil & temuan di laporan uji M6.

## Di Luar Lingkup
- Uji perangkat fisik cadangan (`044`).

## Kriteria Selesai
- Semua skenario wajib M6 lulus tanpa kehilangan data dan seluruh VM kembali boot normal ke Windows.
- Menutup penuh M6.

## Catatan Teknis
- Jangan pernah menjalankan uji eksperimental Pre-OS ini pada OS host utama; selalu gunakan VM Hyper-V dengan checkpoint sebelum setiap skenario.
