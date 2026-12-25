# 031 — Engine NTFS Boot Sector HiddenSectors Fixup

| Item | Nilai |
|---|---|
| ID | `031` |
| Milestone | M4 — Move Engine |
| Prioritas | P0 |
| Dependensi | `030` |
| Acuan PRD | FR-MOV-5, §9.4 (HiddenSectors & GPT GUID) |
| Acuan Features | F-09 |

## Tujuan
Mengimplementasikan fixup wajib pasca-move untuk partisi NTFS (`HiddenSectors` pada boot sector primer & cadangan) serta verifikasi GUID partisi pada disk GPT.

## Ruang Lingkup
- [ ] Implementasikan `fixup_ntfs_hidden_sectors(disk, part_new_start, part_length, logical_sector_size)`:
  - Baca boot sector primer (offset `0`) dan cadangan (sektor terakhir partisi).
  - Validasi signature NTFS (`"NTFS    "` pada offset `0x03`, boot marker `0x55AA` pada akhir sektor).
  - Perbarui field **`HiddenSectors`** (u32 little-endian, offset `0x1C`) dengan `part_new_start / logical_sector_size` (periksa overflow `u32` untuk MBR/sektor 512 B).
  - Tulis kembali secara *unbuffered + write-through* dan verifikasi baca-ulang.
- [ ] Implementasikan `verify_gpt_partition_guid(disk, expected_guid, new_start)` agar GUID partisi tetap cocok pasca-`MoveRaw`.
- [ ] Sambungkan ke dispatcher primitif `Fixup` di `pm-engine`.
- [ ] Unit test & tes VHDX: geser partisi NTFS ke kiri & kanan, konfirmasi `HiddenSectors` primer & cadangan cocok dan volume ter-mount bersih + `chkdsk /scan` lulus.

## Di Luar Lingkup
- Fixup MBR BCD, `MountedDevices`, `ReAgent.xml`, dan `bcdboot` ESP (dikerjakan di M6 task `040`).

## Kriteria Selesai
- Partisi NTFS hasil move ke kiri maupun kanan langsung bisa di-mount di Windows dan lulus `chkdsk /scan` tanpa perbaikan manual.

## Catatan Teknis
- Pada partisi FAT32/exFAT yang digeser, catat kebutuhan update `HiddenSectors` BPB sebagai evaluasi ringan bila ditemukan masalah mount di tes `033` (tetap fokus NTFS v1).
