# 044 — Hardware Backup Test & User Docs

| Item | Nilai |
|---|---|
| ID | `044` |
| Milestone | M7 — Rilis v1 |
| Prioritas | P0 |
| Dependensi | `043` |
| Acuan PRD | §12 (Manual fisik), §13 (M7), §14 (Risiko), NFR-8 |
| Acuan Features | F-13, F-14 |

## Tujuan
Melaksanakan uji manual pada perangkat fisik cadangan, memperkuat pesan error untuk skenario risiko nyata (AV/EDR, Fast Startup, WinRE mati), menulis dokumentasi pengguna, dan menyelesaikan audit kepatuhan lisensi final.

## Ruang Lingkup
- [ ] Uji manual pada minimal 1 perangkat fisik cadangan (backup penuh tersedia): enumerasi, shrink/extend data, move, merge, dan (bila memungkinkan) Pre-OS extend `C:`.
- [ ] Hardening pesan error ramah & tindakan jelas untuk risiko §14:
  - Antivirus/EDR memblokir akses disk mentah
  - Fast Startup / hibernasi aktif
  - BitLocker / Device Encryption terdeteksi
  - WinRE nonaktif / ruang staging tidak cukup
- [ ] Tulis dokumentasi pengguna ringkas (panduan portable, peringatan backup, cara pakai Shrink/Extend/Merge, panduan pemulihan darurat `bcdboot` / `pm-cli restore`, catatan pengecualian SmartScreen/AV).
- [ ] Audit final `cargo-deny check` dan verifikasi atribusi **"Made with Slint"** + daftar lisensi pihak ketiga di Dialog About (`NFR-8`).

## Di Luar Lingkup
- Fitur pasca-v1 (non-NTFS resize, MSI/MSIX, auto-submit relay).

## Kriteria Selesai
- 0 laporan kehilangan data pada uji perangkat fisik; seluruh dokumentasi & audit `cargo-deny` lulus.

## Catatan Teknis
- Dokumentasi repo GitHub dapat disiapkan menggunakan skill `documentation-generator` saat bersiap memublikasikan repositori.
