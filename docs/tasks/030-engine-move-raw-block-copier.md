# 030 — Engine MoveRaw Block Copier

| Item | Nilai |
|---|---|
| ID | `030` |
| Milestone | M4 — Move Engine |
| Prioritas | P0 |
| Dependensi | `024`, `029` |
| Acuan PRD | FR-MOV-1..4, §8 (`MoveRaw`), §9.4 |
| Acuan Features | F-05, F-09 |

## Tujuan
Mengimplementasikan primitif **`MoveRaw`** yang menyalin partisi (NTFS maupun non-NTFS) secara unbuffered & *write-through*, aman terhadap area tumpang tindih (*overlap*), terverifikasi hash `blake3`, dan mendukung *resume* dari journal.

## Ruang Lingkup
- [ ] Implementasikan arah salin aman (`FR-MOV-2`):
  - Geser ke **kiri** (`new_start < old_start`): salin maju dari awal ke akhir.
  - Geser ke **kanan** (`new_start > old_start`): salin mundur dari akhir ke awal.
  - Bila jarak geser `< chunk_size`, cadangkan potongan yang akan ditimpa ke journal terlebih dahulu (`FR-MOV-3`).
- [ ] Baca & tulis per chunk (default `16 MiB`, dari `AppSettings.move_chunk_bytes`) memakai `FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH` & buffer ter-align sektor.
- [ ] Verifikasi baca-ulang (hash `blake3` per chunk) aktif default (`FR-MOV-4`).
- [ ] Perbarui journal + `FlushFileBuffers` setelah tiap chunk terverifikasi; bila resume, lanjutkan dari `last_verified_chunk + 1`.
- [ ] Dukung `cancel_token` di batas antar chunk (kondisi aman untuk rollback/resume).
- [ ] Kirim metrik kecepatan (MB/s) & ETA ke `ProgressEvent`.
- [ ] Perbarui entri tabel partisi lewat `IOCTL_DISK_SET_DRIVE_LAYOUT_EX` + `IOCTL_DISK_UPDATE_PROPERTIES` setelah seluruh chunk selesai disalin.

## Di Luar Lingkup
- Fixup boot sector NTFS (`031`) dan fixup sistem MBR/WinRE/ESP (`040`).

## Kriteria Selesai
- `MoveRaw` bekerja pada partisi NTFS maupun non-NTFS (mis. FAT32/exFAT/Recovery) dengan jarak geser kecil (`< chunk_size`) maupun besar di VHDX.
- Verifikasi baca-ulang mendeteksi simulasi mismatch hash dan menghentikan proses tanpa menimpa layout.

## Catatan Teknis
- Tangani sisa chunk terakhir yang tidak habis dibagi `chunk_size` (tetap *sector-aligned* sesuai sektor fisik disk).
