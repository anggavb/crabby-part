# 025 — Engine Preflight & Partition Backup

| Item | Nilai |
|---|---|
| ID | `025` |
| Milestone | M3 — Shrink/Extend Online |
| Prioritas | P0 |
| Dependensi | `003`, `024` |
| Acuan PRD | FR-SAFE-1, FR-SAFE-2, FR-SAFE-6, §9.1 |
| Acuan Features | F-09, F-16 |
| Acuan FigCraft | Frame `#727` (`Dialog — Restore Tabel Partisi`) |

## Tujuan
Membangun pemeriksaan awal kesehatan NTFS (*dirty bit* + `chkdsk /scan`), pencadangan tabel partisi otomatis sebelum setiap perubahan, serta fitur **Restore Tabel Partisi** (engine + CLI + GUI).

## Ruang Lingkup
- [ ] **Preflight check** (`FR-SAFE-6`):
  - Periksa `FSCTL_IS_VOLUME_DIRTY` dan jalankan `chkdsk <vol> /scan` read-only online pada seluruh volume NTFS yang terlibat.
  - Kembalikan error terstruktur (`DirtyOrCorrupt`) bila bermasalah — memblokir eksekusi.
- [ ] **Backup tabel partisi** (`FR-SAFE-1`):
  - Simpan sektor MBR, header + array entri GPT primer dan cadangan, serta seluruh rantai EBR (MBR extended/logical) + metadata JSON (`disk_number`, signature/GUID, ukuran sektor, timestamp, hash `blake3`).
  - Simpan salinan di `<data_dir>/backups/` (dan di volume staging bila mode Pre-OS).
- [ ] **Restore tabel partisi** (`FR-SAFE-2`):
  - Validasi hash & kecocokan ukuran disk/signature.
  - Tampilkan diff layout (sebelum vs cadangan) lalu pulihkan lewat `IOCTL_DISK_SET_DRIVE_LAYOUT_EX` + `IOCTL_DISK_UPDATE_PROPERTIES` (`FR-SAFE-5`).
  - Tambahkan perintah `pm-cli restore --backup <path>` dan hubungkan **Dialog Restore Tabel Partisi** (`#727`) di GUI.
- [ ] Uji integrasi VHDX: ubah tabel partisi uji lalu restore dari `.bak`, verifikasi identik.

## Di Luar Lingkup
- Penulisan tabel mentah (`gptman`/`mbrman` tetap khusus *read-only*).

## Kriteria Selesai
- Backup & restore lulus di VHDX GPT dan MBR (termasuk EBR logical).
- Volume dirty di VHDX otomatis ditolak sebelum modifikasi dimulai.

## Catatan Teknis
- Bila `chkdsk /scan` membutuhkan parsing output multi-locale Windows, gunakan exit code resmi `chkdsk` (0 = bersih) + simpan log output mentah untuk diagnosis.
