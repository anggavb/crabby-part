# 003 — Portable Data Dir & Settings Store

| Item | Nilai |
|---|---|
| ID | `003` |
| Milestone | M0 — Fondasi |
| Prioritas | P1 |
| Dependensi | `001` |
| Acuan PRD | D14, FR-SET-2, FR-SET-6, NFR-5 |
| Acuan Features | F-10, F-14 |

## Tujuan
Menerapkan resolusi direktori data **mode portable** dan penyimpanan pengaturan lokal (JSON) yang dapat dipakai ulang oleh `pm-gui`, `pm-cli`, dan `pm-engine`.

## Ruang Lingkup
- [x] Buat modul resolusi `AppPaths`:
  - Utama: `<dir CrabbyPart.exe>/data/` bila folder *writable* (uji tulis + hapus berkas probe kecil).
  - Fallback: `%LOCALAPPDATA%\CrabbyPart\` bila dijalankan dari lokasi *read-only*.
- [x] Siapkan subdirektori standar: `logs/`, `backups/`, `crash-reports/`, `config/`.
- [x] Definisikan struct `AppSettings` (`serde`):
  - `language` (`System` | `Id` | `En`)
  - `unit_mode` (`Binary` | `Decimal`)
  - `alignment_bytes` (default `1 MiB`)
  - `move_chunk_bytes` (default `16 MiB`)
  - `verify_move_readback` (default `true`)
  - `merge_hash_mode` (`Full` | `Sample`)
  - `merge_margin_percent` (default `5`) & `merge_margin_min_bytes` (default `1 GiB`)
  - `staging_dir_override` (`Option<PathBuf>`, default `None` / otomatis)
  - `run_online_first` (default `false`)
- [x] Load/save atomik (tulis file sementara + rename) dengan fallback aman ke nilai default bila berkas corrupt.
- [x] Unit test untuk *writable probe*, fallback path, round-trip JSON, dan pemulihan config corrupt.

## Di Luar Lingkup
- Tampilan GUI dialog Pengaturan (dikerjakan di task `015`).

## Kriteria Selesai
- Tidak menulis registry atau memasang service/uninstall entry.
- Seluruh unit test resolusi path dan serialisasi `AppSettings` lulus.

## Catatan Teknis
- Berikan flag informasi `is_portable_dir_writable: bool` pada `AppPaths` agar UI Pengaturan/About bisa menampilkan lokasi data aktif.
