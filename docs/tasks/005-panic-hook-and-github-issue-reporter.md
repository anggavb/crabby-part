# 005 — Panic Hook & GitHub Issue Reporter

| Item | Nilai |
|---|---|
| ID | `005` |
| Milestone | M0 — Fondasi |
| Prioritas | P1 |
| Dependensi | `004` |
| Acuan PRD | D15, FR-SET-5, NFR-5, NFR-6 |
| Acuan Features | F-12 |

## Tujuan
Memasang `std::panic::set_hook` dan helper pembuatan laporan crash/bug **opt-in** yang diarahkan ke GitHub Issues `https://github.com/anggavb/crabby-part/issues/new` tanpa telemetri latar dan tanpa embedded token.

## Ruang Lingkup
- [ ] Pasang `std::panic::set_hook` di startup `pm-gui` *(menunggu task `007` selesai — helper `install_panic_hook` sudah terpasang di `pm-runner` dan `pm-cli` dan menyimpan laporan crash tersanitasi ke `<data_dir>/crash-reports/`).*
- [x] Definisikan `IssueReport` berisi: versi CrabbyPart, versi/build Windows & arsitektur, jenis operasi & primitif aktif (bila ada), kode error, pesan panic/backtrace, dan ringkasan layout anonim.
- [x] Buat formatter Markdown + builder URL `https://github.com/anggavb/crabby-part/issues/new?title=...&labels=...&body=...` dengan pemotongan aman di bawah batas panjang URL (mis. <= 6.000 karakter ter-encode) dan instruksi melampirkan `.zip` bila terpotong.
- [x] Bungkus pembuka browser default (`ShellExecuteW` atau crate `open`).
- [x] Unit test: sanitasi backtrace/path, encoding URL, batas panjang URL, label (`crash` / `bug`).

## Di Luar Lingkup
- Pengiriman issue otomatis via API / backend relay (di luar cakupan v1).
- Dialog GUI Crash/Bug Report (dikerjakan di `015`).

## Kriteria Selesai
- Tidak ada request jaringan otomatis atau token/secret GitHub di dalam kode/binary.
- Panic terkendali menulis berkas JSON/Markdown tersanitasi lokal sebelum keluar.

## Catatan Teknis
- Gunakan `std::backtrace::Backtrace::force_capture()` bila tersedia, lalu lewatkan ke `Sanitizer` dari task `004`.
