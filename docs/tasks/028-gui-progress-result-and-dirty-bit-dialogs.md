# 028 — GUI Progress, Result & Dirty Bit Dialogs

| Item | Nilai |
|---|---|
| ID | `028` |
| Milestone | M3 — Shrink/Extend Online |
| Prioritas | P0 |
| Dependensi | `015`, `022`, `027` |
| Acuan PRD | FR-ON-2..3, FR-SET-5, §10.2 |
| Acuan Features | F-07, F-09, F-12 |
| Acuan FigCraft | Frame `#638` (`Progres Online`), `#671` (`Laporan Hasil Sukses`), `#1094` (`Laporan Hasil Gagal`), `#1343` (`Gagal chkdsk / Dirty Bit`) |

## Tujuan
Menghubungkan `Executor` mode Online ke GUI Slint: Dialog Progres (dengan maskot *bekerja*), Laporan Hasil sukses & gagal (dengan tombol GitHub Issues), dan State Gagal `chkdsk` / Dirty Bit.

## Ruang Lingkup
- [ ] **Dialog Progres Online** (`#638`, `F-07`):
  - Maskot `public/crabby-working.png`.
  - Progres langkah aktif & total, kecepatan (MB/s), ETA, log langsung (scrollable).
  - Tombol `Batal (Titik Aman)` aktif/nonaktif mengikuti `cancel_safe`.
- [ ] **Dialog Laporan Hasil Sukses** (`#671`): ringkasan primitif, status verifikasi, path cadangan `.bak`, tombol `Buka Log`, `Laporkan Masalah`, `Selesai`.
- [ ] **State Laporan Hasil Gagal** (`#1094`): maskot `public/crabby-error.png`, kode error, langkah gagal, status keamanan backup tabel partisi, saran langkah, dan CTA `Laporkan di GitHub Issues ↗` (membuka Dialog Crash/Bug Report `#858`).
- [ ] **State Gagal chkdsk / Dirty Bit** (`#1343`): penjelasan `FR-SAFE-6`, kotak perintah `chkdsk <vol>: /f`, tombol `Salin Perintah` & `Cek Ulang Volume`.
- [ ] Muat ulang daftar disk otomatis setelah operasi selesai agar Layar Utama sinkron.

## Di Luar Lingkup
- Laporan pasca-reboot Pre-OS (`041`).

## Kriteria Selesai
- Menjalankan Shrink/Extend kanan pada VHDX lewat GUI berjalan mulus (>= 30 fps), menampilkan progres real-time, dan menampilkan laporan akhir akurat.
- Menutup penuh M3.

## Catatan Teknis
- Throttle pembaruan `ProgressEvent` ke UI (mis. tiap 50–100 ms) agar event loop Slint tidak kewalahan saat log beruntun cepat.
