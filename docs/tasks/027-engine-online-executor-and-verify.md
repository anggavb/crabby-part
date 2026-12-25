# 027 — Engine Online Executor & Verify

| Item | Nilai |
|---|---|
| ID | `027` |
| Milestone | M3 — Shrink/Extend Online |
| Prioritas | P0 |
| Dependensi | `017`, `025`, `026` |
| Acuan PRD | FR-ON-1..3, FR-Q-4, FR-SAFE-7, §12, §13 (M3) |
| Acuan Features | F-07, F-09 |

## Tujuan
Menyatukan eksekutor rencana mode **Online** di `pm-engine` (worker thread, channel progres/ETA/kecepatan, titik aman batal), primitif `Verify`, dan pengujian matriks VHDX untuk Shrink/Extend ujung kanan.

## Ruang Lingkup
- [ ] Implementasikan `Executor::run_online(plan, cancel_token, progress_tx)`:
  - Cocokkan ulang `LayoutFingerprint` sebelum langkah pertama (`FR-Q-4`).
  - Jalankan `preflight` (`025`) dan buat backup tabel partisi (`025`).
  - Eksekusi primitif berurutan (`ShrinkNtfsEnd`, `GrowNtfsEnd`, `Verify`) dengan pencatatan log terstruktur (mulai, parameter, hasil, durasi).
  - Kirim `ProgressEvent { step_index, step_total, step_name, step_pct, total_pct, bytes_per_sec, eta_secs, cancel_safe, log_line }`.
  - Pastikan `cancel_token` hanya menghentikan di titik aman (sebelum commit tabel partisi).
- [ ] Implementasikan primitif **`Verify`** (`FR-SAFE-7`): pastikan volume bisa di-mount, ukuran filesystem cocok dengan ukuran partisi, dan `chkdsk /scan` lulus.
- [ ] Jalankan matriks uji VHDX (`023`) untuk partisi data: GPT & MBR × sektor 512 & 4Kn × data kosong & terisi 90% → Shrink kanan lalu Extend kanan → verifikasi hash `blake3`.
- [ ] Tambahkan perintah `pm-cli run --plan <file>` untuk menjalankan rencana di VHDX.

## Di Luar Lingkup
- `MoveRaw` (`030`), `TransferFiles` (`035`), dan Pre-OS (`037`–`042`).

## Kriteria Selesai
- Seluruh matriks VHDX Shrink/Extend kanan lulus dengan 0 byte hilang (`NFR-1`).
- Menutup backend M3.

## Catatan Teknis
- Jangan pernah memblokir thread UI; semua I/O berjalan di worker thread.
