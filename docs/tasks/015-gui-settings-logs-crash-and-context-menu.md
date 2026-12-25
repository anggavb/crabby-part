# 015 — GUI Settings, Logs, Crash & Context Menu

| Item | Nilai |
|---|---|
| ID | `015` |
| Milestone | M1 — Enumerasi |
| Prioritas | P1 |
| Dependensi | `003`, `004`, `005`, `014` |
| Acuan PRD | FR-SET-1..5, §10.1, §10.2 |
| Acuan Features | F-10, F-11, F-12, §3.5 |
| Acuan FigCraft | Frame `#767` (`Pengaturan`), `#824` (`Log & Diagnosis`), `#858` (`Crash/Bug Report`), `#967` (`Detail & File Penghambat`), `#1029` / `#1046` (`Menu Konteks`) |

## Tujuan
Menghubungkan seluruh menu pendukung dan menu konteks klik-kanan ke backend `AppSettings`, `tracing`/ring buffer, `Sanitizer`, dan `IssueReport`.

## Ruang Lingkup
- [x] **Dialog Pengaturan** (`#767`, `F-10`): bahasa (ID/EN/OS — langsung reload jika memungkinkan), satuan biner/desimal, alignment, chunk move, verifikasi baca-ulang, mode hash merge, margin ruang merge, lokasi staging override, toggle *jalankan bagian online dulu*. Simpan ke `AppSettings`.
- [x] **Dialog Log & Diagnosis** (`#824`, `F-11`): filter level (`ALL`/`INFO`/`WARN`/`ERROR`), salin log, buka folder log, dan tombol `Ekspor Diagnosis (.zip)`.
- [x] **Dialog Crash / Bug Report** (`#858`, `F-12`): pratinjau laporan tersanitasi, tombol `Ekspor .zip Diagnostik`, `Salin Markdown`, dan `Laporkan di GitHub Issues` (buka URL pre-filled). Tawarkan otomatis bila ada crash report baru dari sesi sebelumnya.
- [ ] **Menu Konteks Klik-Kanan** pada Peta Disk & Tabel Partisi (`#1029` NTFS aktif, `#1046` terblokir) *(komponen standalone `PartitionContextMenu` sudah dibuat; tinggal dipasang ke Peta Disk & Tabel Partisi setelah task `014` selesai).*
- [x] **Dialog Detail & File Penghambat** (`#967`, `§3.5`): offset/LBA, Partition GUID, cluster/sektor/`ConversionStatus`, dirty bit/flag; slot tabel file penghambat siap diisi data analisis cluster di task `026`.

## Di Luar Lingkup
- Perhitungan real `FSCTL_GET_VOLUME_BITMAP` (diisi di task `026`).

## Kriteria Selesai
- Mengubah bahasa/satuan di Pengaturan langsung memperbarui tampilan Layar Utama tanpa kehilangan data.
- Tombol `Laporkan di GitHub Issues` membuka form browser pre-filled dengan URL aman dan tersanitasi.

## Catatan Teknis
- Tampilkan indikator lokasi data portable (`./data/` vs `%LOCALAPPDATA%\CrabbyPart`) di Pengaturan atau About.
