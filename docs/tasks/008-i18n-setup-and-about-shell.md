# 008 — i18n Setup & About Shell

| Item | Nilai |
|---|---|
| ID | `008` |
| Milestone | M0 — Fondasi |
| Prioritas | P1 |
| Dependensi | `003`, `005`, `007` |
| Acuan PRD | D6, D12, FR-SET-1, FR-SET-4, §10.3, §13 (M0), NFR-7, NFR-8 |
| Acuan Features | F-13, §3.1 |
| Acuan FigCraft | Frame `#891` (`Dialog — About CrabbyPart`), `#1056` (`Dialog — Lisensi Pihak Ketiga`) |

## Tujuan
Menyiapkan infrastruktur lokalisasi dwibahasa (`ID` & `EN`) dengan Slint `@tr()` + *bundled translations*, shell jendela utama, Dialog About (dengan atribusi wajib `"Made with Slint"`), dan Dialog Lisensi Pihak Ketiga.

## Ruang Lingkup
- [ ] Konfigurasi `slint-build` dengan `with_bundled_translations("lang")` dan berkas `.po` awal untuk `id` dan `en` (deteksi bahasa OS otomatis + override dari `AppSettings`).
- [ ] Pastikan **semua** teks UI awal melalui `@tr("...")`.
- [ ] Buat shell `MainWindow` dengan identitas CrabbyPart (title bar, ikon, switcher bahasa demo/pengaturan sementara).
- [ ] Buat `AboutDialog` (`#891`): maskot, nama **CrabbyPart**, versi, tanggal build, tautan repo & Issues (`https://github.com/anggavb/crabby-part/issues`), komponen `AboutSlint` (`"Made with Slint"`), tombol `Lisensi Pihak Ketiga` & `Laporkan Bug`.
- [ ] Buat `LicensesDialog` (`#1056`): daftar lisensi dependensi utama (`slint`, `windows`, `wmi`, `gptman`/`mbrman`, `blake3`, `serde`/`thiserror`/`tracing`) dan tombol `Salin Daftar Lisensi`.

## Di Luar Lingkup
- Panel disk list, peta disk, dan tabel partisi (M1 task `014`).

## Kriteria Selesai
- Aplikasi dapat dijalankan, menampilkan shell CrabbyPart dengan navigasi ke About & Lisensi, serta beralih antara Bahasa Indonesia dan English tanpa teks *hard-coded*.
- Atribusi `"Made with Slint"` tampil jelas di About sesuai Slint Royalty-Free License.

## Catatan Teknis
- Nada teks ID/EN: santai dan ramah untuk panduan normal; lugas, tenang, tegas untuk peringatan berisiko tinggi.
