# 009 — pm-model Core Types & Alignment

| Item | Nilai |
|---|---|
| ID | `009` |
| Milestone | M1 — Enumerasi |
| Prioritas | P0 (Blocker) |
| Dependensi | `001` |
| Acuan PRD | §6, §9.1, FR-ENUM-1..2, FR-SHR-5, FR-EXT-4, FR-Q-4 |
| Acuan Features | F-01 |

## Tujuan
Mendefinisikan seluruh tipe domain murni (tanpa I/O dan tanpa `unsafe`) di `pm-model`, termasuk helper alignment, satuan biner/desimal, batas MBR, dan sidik jari layout.

## Ruang Lingkup
- [x] Definisikan enum & struct `serde`:
  - `DiskInfo` (nomor disk, model, bus, kapasitas, logical/physical sector `512`/`512e`/`4Kn`, `PartitionStyle::Gpt`/`Mbr`, signature/GUID disk, status online/offline/read-only/dynamic/storage-spaces).
  - `LayoutItem` (`Partition(PartitionInfo)` | `Unallocated { start, length }`).
  - `PartitionInfo` (offset awal/akhir, ukuran, GPT type GUID & unique GUID / MBR type ID, nama GPT, huruf drive / mount paths, label, `FileSystemKind`, used/free bytes, `PartitionFlags`, `PartitionScheme::Primary`/`Logical`/`Extended`).
  - `BlockerReason` & `WarningReason` (enum lengkap sesuai FR-ENUM-4..5).
  - `DiskLayout` (disk + daftar item terurut offset).
- [x] Implementasikan `LayoutFingerprint::from_layout(&DiskLayout)` (hash signature/GUID disk + seluruh pasangan offset & ukuran partisi, `FR-Q-4`).
- [x] Implementasikan helper:
  - `align_up(offset, alignment)` / `align_down(offset, alignment)` (alignment 1 MiB dan kelipatan cluster).
  - `MBR_MAX_PARTITION_BYTES` (2 TiB untuk sektor 512 B).
  - Formatter satuan biner (`MiB`/`GiB`/`TiB`) dan desimal (`MB`/`GB`/`TB`).
- [x] Unit test lengkap untuk semua helper, serialisasi JSON, dan sensitivitas `LayoutFingerprint`.

## Di Luar Lingkup
- Pemanggilan Win32/WMI atau I/O disk.

## Kriteria Selesai
- `cargo test -p pm-model` lulus 100%, nol ketergantungan Win32/I/O.
- `LayoutFingerprint` berubah jika signature/GUID, offset, atau ukuran satu partisi berubah 1 sektor pun.

## Catatan Teknis
- Semua offset & ukuran gunakan `u64` byte (dengan konversi LBA eksplisit & checked arithmetic agar bebas overflow).
