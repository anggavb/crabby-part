# 020 — GUI Shrink & Extend Dialogs

| Item | Nilai |
|---|---|
| ID | `020` |
| Milestone | M2 — Planner |
| Prioritas | P0 |
| Dependensi | `019` |
| Acuan PRD | FR-SHR-1..5, FR-EXT-1..4, §10.2 |
| Acuan Features | F-02, F-03 |
| Acuan FigCraft | Frame `#372` (`Dialog — Shrink`), `#431` (`Dialog — Extend`) |

## Tujuan
Mengimplementasikan Dialog **Shrink** (`F-02`) dan Dialog **Extend** (`F-03`) yang terhubung ke `OperationQueue` & `pm-planner` (pratinjau sebelum eksekusi).

## Ruang Lingkup
- [x] **Dialog Shrink** (`#372`, `F-02`):
  - Slider & input angka sinkron (MB/GB sesuai satuan `AppSettings`).
  - Pilihan posisi ruang kosong: `Kanan` (default), `Kiri`, atau `Dibagi` (input sebelum/sesudah).
  - Tampilkan 2 angka batas minimum: **Minimum Online** dan **Minimum Pre-OS** (plus referensi `MSFT_Partition.GetSupportedSize` bila tersedia dari `026`).
  - Ringkasan daftar file penghambat & info alignment `1 MiB`.
  - Tombol `Tambahkan ke Antrian`.
- [x] **Dialog Extend** (`#431`, `F-03`):
  - Slider & input angka ukuran baru hingga maksimum terjangkau.
  - Peta pratinjau menandai area unallocated sumber (kiri/kanan/tidak bersebelahan).
  - Daftar partisi penghalang yang akan digeser otomatis (termasuk non-NTFS).
  - Peringatan khusus bila menggeser Recovery aktif / ESP / MBR (`Note MBR` 2 TiB).
  - Tombol `Tambahkan ke Antrian`.
- [x] Validasi input real-time (nonaktifkan tombol submit bila di luar batas).
- [x] Sambungkan tombol `Tambahkan ke Antrian` ke antrian live `MainWindow` *(terhubung via `QueueController` dan teruji; live click-through belum dijalankan karena prompt UAC `requireAdministrator`).*

## Di Luar Lingkup
- Penulisan ke disk (eksekusi ditangani M3–M6).

## Kriteria Selesai
- Skenario US1 dan US2 bisa direncanakan lewat GUI dan langsung tampil di Peta Disk virtual & panel Pending Operations.
- Semua string melalui `@tr()` (ID & EN).

## Catatan Teknis
- Sebelum task `026` selesai, sediakan estimasi fallback batas minimum sementara (`used_bytes + margin`) dengan label jelas agar perencanaan M2 tetap berjalan penuh; ganti dengan analisis cluster real di `026`.
