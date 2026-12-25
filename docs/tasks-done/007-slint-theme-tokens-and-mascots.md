# 007 — Slint Theme Tokens & Mascots

| Item | Nilai |
|---|---|
| ID | `007` |
| Milestone | M0 — Fondasi |
| Prioritas | P0 |
| Dependensi | `001`, `006` |
| Acuan PRD | D1, D13, §10.0, §13 (M0) |
| Acuan Features | §3.1 |
| Acuan FigCraft | Page `Components` (10 komponen), Collection `CrabbyPart Tokens` (41 variabel, 7 text styles), Frame `#1461` |

## Tujuan
Membangun `global Theme` di Slint dari token desain FigCraft **CrabbyPart**, mengimpor aset maskot dari `public/`, serta membuat komponen UI dasar reusable.

## Ruang Lingkup
- [x] Buat `crates/pm-gui/ui/theme.slint` (`global Theme`) berisi warna, radius, spacing, dan tipografi sesuai koleksi `CrabbyPart Tokens` di `docs/partition-manager.figcraft`:
  - Brand: coral `#F15A3A` / action `#C83E22` / soft `#FFF1EC` / border `#FFD2C4`, mint `#47D1B7` / action `#0F766E` / soft `#ECFDF5`, lavender `#7A7AF5` / action `#4F46E5` / text `#4338CA` / soft `#F3F1FF`
  - Status: success `#047857`, warning `#92400E` (`#FCD34D` / `#FFFBEB`), danger `#991B1B` / `#B91C1C` (`#FCA5A5` / `#FEF2F2`)
  - Neutral: canvas `#DCE3EC`, card `#FFFFFF`, subtle `#F8FAFC`, muted `#F1F5F9`, border `#E2E8F0` / `#CBD5E1`, text `#0F172A` / `#475569` / `#526074`
  - Font: `Nunito Sans` (UI) + `Consolas` (monospace)
- [x] Daftarkan aset maskot di Slint via `@image-url`:
  - `public/CrabbyPart.ico` (siap/senang — atau konversi PNG jika dibutuhkan oleh renderer Slint)
  - `public/crabby-working.png` (bekerja)
  - `public/crabby-warning.png` (hati-hati/peringatan)
  - `public/crabby-error.png` (gagal/error)
- [x] Buat komponen reusable dasar di `crates/pm-gui/ui/components/`:
  - `ButtonDefault`, `ButtonPrimary`, `BadgePill`
  - `AlertBanner` (variant: `Warning` | `Danger` | `Success`)
  - `DiskBlock` (label, meta, usage track, ikon status — aman buta warna)
  - `NumberBox`, `DialogHeader`, `DialogFooter`

## Di Luar Lingkup
- Wiring logika disk, enumerasi, atau dialog operasi spesifik.

## Kriteria Selesai
- `slint-build` mengompilasi semua file `.slint` tanpa error/warning.
- Seluruh 4 ekspresi maskot tampil proporsional di preview window tanpa distorsi.

## Catatan Teknis
- Pastikan rasio kontras teks tombol & banner mengikuti versi WCAG AA dari FigCraft (`#C83E22`, `#0F766E`, `#4F46E5`, `#047857`).
- Bila Slint `@image-url` pada backend aktif kurang tajam untuk `.ico`, siapkan salinan PNG `crabby-ready.png` dari frame ikon yang sudah ada (jangan hapus `CrabbyPart.ico`).
