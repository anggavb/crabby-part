# 026 — Engine NTFS Cluster Analysis & Shrink

| Item | Nilai |
|---|---|
| ID | `026` |
| Milestone | M3 — Shrink/Extend Online |
| Prioritas | P0 |
| Dependensi | `024`, `025` |
| Acuan PRD | FR-SHR-3..4, §2, §8 (`ShrinkNtfsEnd`, `GrowNtfsEnd`) |
| Acuan Features | F-02, F-03, §3.5 |

## Tujuan
Mengimplementasikan analisis cluster NTFS (penghitung batas minimum shrink & daftar file penghambat), relokator file aman via `FSCTL_MOVE_FILE`, serta primitif `ShrinkNtfsEnd` dan `GrowNtfsEnd`.

## Ruang Lingkup
- [ ] Implementasikan `analyze_ntfs_shrink_bounds(volume)`:
  - Baca `FSCTL_GET_VOLUME_BITMAP` & `FSCTL_GET_RETRIEVAL_POINTERS` untuk menemukan file/metadata penghambat di dekat ujung volume (`$MFT`, `pagefile.sys`, `$Extend\$UsnJrnl:$J:$DATA`, `System Volume Information`, dll.).
  - Ambil referensi `MSFT_Partition.GetSupportedSize` via WMI.
  - Kembalikan `min_online_bytes`, `min_preos_bytes`, dan daftar `ShrinkBlockerFile { path, lcn, status }`.
- [ ] Implementasikan relokator `FSCTL_MOVE_FILE` (hanya memindahkan extent yang aman secara transaksional).
- [ ] Implementasikan **`ShrinkNtfsEnd(vol, new_size)`**:
  - `FSCTL_SHRINK_VOLUME(ShrinkPrepare)` → relokasi jika perlu → `FSCTL_SHRINK_VOLUME(ShrinkCommit)` (atau `ShrinkAbort` bila dibatalkan/gagal) → `IOCTL_DISK_GROW_PARTITION` negatif + `IOCTL_DISK_UPDATE_PROPERTIES`.
- [ ] Implementasikan **`GrowNtfsEnd(vol, new_size)`**:
  - `IOCTL_DISK_GROW_PARTITION` positif / `set_drive_layout_ex` → `FSCTL_EXTEND_VOLUME`.
- [ ] Hubungkan hasil `analyze_ntfs_shrink_bounds` nyata ke **Dialog Detail & File Penghambat** (`#967`) dan **Dialog Shrink** (`#372`).

## Di Luar Lingkup
- Shrink/extend sisi kiri (butuh `MoveRaw` di M4) dan penulis NTFS buatan sendiri (v2).

## Kriteria Selesai
- Pada VHDX data NTFS, `ShrinkNtfsEnd` dan `GrowNtfsEnd` lulus verifikasi manifest hash `blake3` 100%.
- Bila `ShrinkPrepare` gagal, `ShrinkAbort` dipanggil dan volume tetap utuh.

## Catatan Teknis
- Selalu selaraskan ukuran baru ke `alignment_bytes` (1 MiB) dan kelipatan ukuran cluster NTFS (`BytesPerCluster`).
- Referensi algoritma relokasi: `tuxera/ntfs-3g` (`ntfsresize.c`) dan docs Microsoft *Defragmenting Files* (§17 PRD).
