# 041 — GUI Pre-OS Staging & Post-Reboot Report

| Item | Nilai |
|---|---|
| ID | `041` |
| Milestone | M6 — Pre-OS (WinPE/WinRE) |
| Prioritas | P0 |
| Dependensi | `028`, `038`, `039` |
| Acuan PRD | FR-PRE-1..3, FR-PRE-7, FR-SET-5, §10.2 |
| Acuan Features | F-08, F-12 |
| Acuan FigCraft | Frame `#918` (`Staging Pre-OS`), `#1395` (`Banner Notifikasi Pasca-Reboot`), `#671` / `#1094` (`Laporan Hasil`) |

## Tujuan
Menghubungkan alur **Staging Pre-OS** dari Dialog Apply ke GUI, serta menampilkan **notifikasi & Laporan Hasil pasca-reboot** otomatis setelah pengguna kembali ke Windows.

## Ruang Lingkup
- [ ] **Dialog Staging Pre-OS** (`#918`, `F-08`):
  - Radio pilihan sumber image (`winre.wim` lokal / Windows ADK + WinPE / USB bootable WinPE).
  - Ringkasan volume staging & journal (indikator aman atau peringatan *resume tidak terjamin* dengan checkbox persetujuan eksplisit).
  - Checklist progres 4 tahap persiapan (`Salin & verifikasi WIM`, `Suntik pm-runner.exe + HMAC`, `Atur winpeshl.ini`, `Tambah entri BCD ramdisk sementara`).
  - Tombol `Batal` & `Lanjut Restart ke Pre-OS`.
- [ ] **Deteksi startup pasca-reboot** (`FR-PRE-7`):
  - Saat CrabbyPart dibuka kembali (opsional notifikasi startup sekali jalan tanpa layanan permanen!), baca `preos_result.json` & jalankan verifikasi `reagentc /info` bila ada fixup WinRE.
  - Tampilkan **Banner Notifikasi Pasca-Reboot** (`#1395`) → klik `Lihat Laporan` membuka `#671` (sukses) atau `#1094` (gagal + tawaran `Laporkan di GitHub Issues ↗`).
  - Bersihkan artefak staging sementara setelah laporan ditinjau (opsi simpan backup `.bak`).

## Di Luar Lingkup
- Pengujian VM Hyper-V (`042`).

## Kriteria Selesai
- Alur GUI dari `Dialog Apply` (mode Pre-OS) → `Staging` → reboot → `Banner Pasca-Reboot` → `Laporan Hasil` bekerja utuh tanpa memblokir thread UI.

## Catatan Teknis
- Pastikan tidak membuat Windows Service latar permanen (`FR-SET-6`, `NFR-5`). Untuk notifikasi startup sekali jalan, gunakan entri `RunOnce` yang langsung terhapus setelah dijalankan (dengan opsi pengguna).
