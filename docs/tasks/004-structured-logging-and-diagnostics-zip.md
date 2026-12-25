# 004 — Structured Logging & Diagnostics Zip

| Item | Nilai |
|---|---|
| ID | `004` |
| Milestone | M0 — Fondasi |
| Prioritas | P1 |
| Dependensi | `003` |
| Acuan PRD | FR-SET-3, NFR-6 |
| Acuan Features | F-11 |

## Tujuan
Menyiapkan logging terstruktur per sesi dengan rotasi berkas otomatis, fungsi sanitasi, serta pembuat arsip `.zip` laporan diagnosis tanpa menyertakan data pribadi pengguna.

## Ruang Lingkup
- [ ] Inisialisasi `tracing` + `tracing-appender` (rotasi harian/ukuran) ke `<data_dir>/logs/session_YYYY-MM-DD.log`.
- [ ] Tambahkan *ring buffer* in-memory (mis. 1.000 baris terakhir) agar GUI Penampil Log & Dialog Progres dapat menampilkan log langsung tanpa membaca ulang file.
- [ ] Buat modul `Sanitizer`: samarkan username Windows pada path pribadi (`C:\Users\<name>\...` → `C:\Users\<REDACTED>\...`), jangan pernah mencatat isi file pengguna atau label volume sensitif bila diminta mode tersanitasi.
- [ ] Implementasikan `export_diagnostics_zip(paths, layout_snapshot, output_path)` berisi: log sesi tersanitasi, snapshot metadata layout anonim, versi CrabbyPart, dan versi/build Windows.
- [ ] Unit test untuk rotasi/format log, sanitasi path, dan isi `.zip`.

## Di Luar Lingkup
- GUI penampil log (`015`).

## Kriteria Selesai
- Event log terstruktur (`timestamp`, `level`, `target`, `message`, field primitif) tertulis ke file dan ring buffer.
- File `.zip` diagnostik valid, dapat dibuka, dan bebas username/path pribadi yang tidak tersanitasi.

## Catatan Teknis
- Sediakan struktur record log yang mudah difilter berdasarkan level (`INFO`, `WARN`, `ERROR`, `DEBUG`).
