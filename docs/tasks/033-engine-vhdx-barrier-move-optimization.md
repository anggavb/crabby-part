# 033 — VHDX Barrier Move & Throughput Verification

| Item | Nilai |
|---|---|
| ID | `033` |
| Milestone | M4 — Move Engine |
| Prioritas | P1 |
| Dependensi | `032` |
| Acuan PRD | D10, D11, FR-MOV-2, NFR-2, §12 (Matriks), §13 (M4) |
| Acuan Features | F-05, F-09 |

## Tujuan
Menjalankan uji matriks `MoveRaw` berantai untuk partisi penghalang (GPT & MBR termasuk *extended/logical*, sektor 512 & 4Kn) serta memverifikasi target throughput `>= 80%` kecepatan sekuensial disk.

## Ruang Lingkup
- [ ] Jalankan tes matriks VHDX:
  - GPT & MBR (termasuk partisi *logical* di dalam *extended partition*).
  - Sektor `512` dan `4Kn`.
  - Partisi penghalang non-NTFS (FAT32/exFAT/Recovery simulasi) + NTFS kosong & terisi 90%.
- [ ] Ukur throughput `MoveRaw` vs baseline baca/tulis sekuensial VHDX yang sama (`NFR-2`: target >= 80%). Jika di bawah target, profil ukuran buffer/overlap/flush & optimalkan.
- [ ] Verifikasi integritas rantai EBR MBR dan header/backup GPT pasca-pergeseran.

## Di Luar Lingkup
- Fixup boot/BCD Windows asli pada VM (`040`, `042`).

## Kriteria Selesai
- Semua kombinasi matriks M4 lulus dengan hash cocok 100% dan throughput terdokumentasi memenuhi `NFR-2`.
- Menutup penuh M4.

## Catatan Teknis
- Pertahankan default chunk `16 MiB`; pertimbangkan double-buffering baca/tulis (ping-pong) bila hash `blake3` + I/O sinkron menahan throughput di bawah 80%.
