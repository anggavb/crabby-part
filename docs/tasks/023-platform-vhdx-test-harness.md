# 023 — Platform VHDX Test Harness

| Item | Nilai |
|---|---|
| ID | `023` |
| Milestone | M3 — Shrink/Extend Online |
| Prioritas | P0 (Blocker) |
| Dependensi | `010`, `011` |
| Acuan PRD | §9.2 (`Win32_Storage_Vhd`), §12 (Integrasi VHDX) |
| Acuan Features | F-16 |

## Tujuan
Membangun harness pengujian integrasi **VHDX** otomatis (`CreateVirtualDisk` / `AttachVirtualDisk`) dengan generator data uji + manifest hash `blake3`, terjamin tidak pernah menyentuh disk fisik.

## Ruang Lingkup
- [ ] Tambah modul/helper uji di `pm-platform` (fitur `test-harness` atau `#[cfg(test)]` / `pm-cli`):
  - `create_vhdx(path, size_bytes, block_size, sector_size)` (`512` dan `4Kn`).
  - `attach_vhdx(path) -> AttachedVhdx` (RAII: otomatis `DetachVirtualDisk` saat `Drop`).
  - Inisialisasi GPT/MBR, buat partisi uji (NTFS, FAT32/exFAT, extended/logical MBR) di dalam VHDX.
- [ ] Generator dataset uji: file kecil, besar, nested directory, Unicode path, sparse/ADS, hardlink → hitung & simpan manifest hash `blake3`.
- [ ] Verifikator manifest: bandingkan isi volume pasca-operasi dengan manifest awal (0 perbedaan byte).
- [ ] Guard keamanan ganda: pastikan disk target memiliki bus `VIRTUAL` & path berada di direktori temp VHDX + env `CRABBYPART_ALLOW_DISK_TESTS=1` sebelum menulis apa pun.

## Di Luar Lingkup
- Uji VM Hyper-V Pre-OS (`042`).

## Kriteria Selesai
- Harness dapat membuat, me-mount, mengisi data, memverifikasi hash, dan membersihkan VHDX 512 & 4Kn tanpa residu file/disk attached.
- Menolak keras jika diberi nomor disk non-virtual.

## Catatan Teknis
- Jangan pernah mengaktifkan `CRABBYPART_ALLOW_DISK_TESTS=1` di workflow CI default (`002`).
