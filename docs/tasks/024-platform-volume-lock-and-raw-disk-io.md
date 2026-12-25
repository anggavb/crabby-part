# 024 — Platform Volume Lock & Raw Disk I/O

| Item | Nilai |
|---|---|
| ID | `024` |
| Milestone | M3 — Shrink/Extend Online |
| Prioritas | P0 |
| Dependensi | `010`, `023` |
| Acuan PRD | FR-ON-1, FR-SAFE-5, FR-MOV-2, §9.1, §9.2 |
| Acuan Features | F-07, F-09 |

## Tujuan
Menyediakan wrapper aman di `pm-platform` untuk membuka handle disk mentah, mengunci & men-dismount volume (`FSCTL_LOCK_VOLUME` / `FSCTL_DISMOUNT_VOLUME`), serta memperbarui tabel partisi resmi melalui IOCTL Windows.

## Ruang Lingkup
- [ ] Implementasikan `VolumeLockGuard` (RAII):
  - `FSCTL_LOCK_VOLUME` (dengan retry terukur)
  - `FSCTL_DISMOUNT_VOLUME`
  - otomatis `FSCTL_UNLOCK_VOLUME` & `CloseHandle` saat drop
- [ ] Implementasikan `PhysicalDiskWriter`:
  - `open_raw_rw(disk_number)` dengan `FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH` untuk operasi blok unbuffered.
  - Buffer ter-align sektor untuk `ReadFile` / `WriteFile` (wajib untuk `NO_BUFFERING` di sektor `512` & `4Kn`).
  - `FlushFileBuffers`.
- [ ] Implementasikan wrapper resmi perubahan layout (`FR-SAFE-5`):
  - `set_drive_layout_ex(disk_number, layout)` (`IOCTL_DISK_SET_DRIVE_LAYOUT_EX`)
  - `grow_partition(disk_number, partition_number, delta_bytes)` (`IOCTL_DISK_GROW_PARTITION`, nilai positif/negatif)
  - `update_disk_properties(disk_number)` (`IOCTL_DISK_UPDATE_PROPERTIES`)
- [ ] Uji integrasi di VHDX (`023`): lock/dismount, baca/tulis unbuffered aligned, set layout & update properties.

## Di Luar Lingkup
- Penulisan tabel partisi mentah (`gptman`/`mbrman`) — **dilarang** oleh `FR-SAFE-5`.

## Kriteria Selesai
- Semua operasi lulus tes VHDX pada sektor 512 B dan 4Kn tanpa error alignment.
- Lock failure mengembalikan error terstruktur yang ramah (bukan panic).

## Catatan Teknis
- Ikuti pola lock → dismount → write → set layout → update properties (referensi Rufus `src/drive.c` pada §17 PRD).
