# 043 — i18n Audit, DPI & UX Polish

| Item | Nilai |
|---|---|
| ID | `043` |
| Milestone | M7 — Rilis v1 |
| Prioritas | P1 |
| Dependensi | `042` |
| Acuan PRD | NFR-2, NFR-4, NFR-7, §10.3, §15 |
| Acuan Features | F-10, F-14, §3.1 |
| Acuan FigCraft | Frame `#1435` (`Sample Apply EN`), `#1461` (`Ekspresi Maskot`) |

## Tujuan
Menutup seluruh celah kualitas UI/UX sebelum rilis v1: audit 100% terjemahan `ID`/`EN`, uji high-DPI & navigasi keyboard, optimasi ukuran binary portable, dan uji waktu alur pengguna baru.

## Ruang Lingkup
- [ ] Audit 100% cakupan `@tr()` pada file `.slint` dan kode Rust untuk `id` dan `en` (`NFR-7`: nol string *hard-coded*).
- [ ] Tinjau semua dialog & tombol pada mode `EN` dan `ID` pada DPI `100%`, `125%`, `150%`, `200%` — pastikan tidak ada teks terpotong, overlap, atau kontras rendah.
- [ ] Audit navigasi keyboard (Tab order, Enter/Esc pada semua dialog) dan indikator non-warna pada Peta Disk (aksesibilitas buta warna).
- [ ] Optimasi profil release (`lto = true`, `strip = true`, `opt-level = "s"`/`"z"` seimbang): verifikasi **`CrabbyPart.exe <= 30 MB`** (atau `<= 40 MB` bila membundel `pm-runner.exe`) dan **`pm-runner.exe <= 10 MB`** (`NFR-4`).
- [ ] Uji kegunaan skenario `US2` ("extend C: melewati Recovery"): pastikan waktu dari buka aplikasi hingga klik Apply `<= 2 menit` bagi pengguna baru (`§15`).
- [ ] Verifikasi UI tetap `>= 30 fps` selama operasi berat (`NFR-2`).

## Di Luar Lingkup
- Packaging rilis & checksum (`045`).

## Kriteria Selesai
- Semua metrik `NFR-2`, `NFR-4`, `NFR-7` terpenuhi dan terdokumentasi.

## Catatan Teknis
- Cek apakah masih ada warning `slint-build` atau `clippy` sebelum masuk `044`.
