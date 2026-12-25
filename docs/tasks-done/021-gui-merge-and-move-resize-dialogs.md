# 021 — GUI Merge & Move/Resize Dialogs

| Item | Nilai |
|---|---|
| ID | `021` |
| Milestone | M2 — Planner |
| Prioritas | P0 |
| Dependensi | `019` |
| Acuan PRD | FR-MRG-1..7, FR-MOV-1, D9, D10, §10.2 |
| Acuan Features | F-04, F-05 |
| Acuan FigCraft | Frame `#484` (`Dialog — Merge`), `#1132` (`Merge Ruang Kurang & File Gagal`), `#531` (`Dialog — Move / Resize`), `#1231` (`Move / Resize Non-NTFS`) |

## Tujuan
Mengimplementasikan Dialog **Merge** (`F-04`) dan Dialog **Move / Resize** interaktif (`F-05`, termasuk state non-NTFS terkunci) yang terhubung ke `pm-planner`.

## Ruang Lingkup
- [x] **Dialog Merge** (`#484`, `F-04`):
  - Pilih partisi target (NTFS, boleh `C:`).
  - Checklist item pada disk yang sama: 1+ unallocated dan/atau 1 partisi NTFS sumber (non-sistem/ESP/MSR/WinRE).
  - Input nama folder tujuan (default `Target:\Merged_<Label>`, otomatis unik).
  - Validasi ruang kosong target (`>= used_source + margin`); tampilkan banner state `#1132` dengan tawaran tambah langkah extend target bila kurang, dan penolakan jelas bila tetap kurang.
  - Info bahwa huruf drive sumber dilepas & shortcut lama tidak diubah otomatis.
  - Pratinjau layout akhir, partisi yang digeser, estimasi data disalin & digeser.
- [x] **Dialog Move / Resize** (`#531` & `#1231`, `F-05`):
  - Bar interaktif: drag pegangan kiri/kanan (resize NTFS) & drag seluruh blok (move).
  - Tiga input angka sinkron: *Unallocated sebelum*, *Ukuran partisi*, *Unallocated sesudah*.
  - State **non-NTFS** (`#1231`): pegangan resize & input ukuran dikunci dengan ikon gembok, penjelasan alasan `D10`, peringatan `ReAgent.xml` bila partisi Recovery.
- [x] Sambungkan tombol `Tambahkan ke Antrian` ke antrian live `MainWindow` *(terhubung via `QueueController` dan teruji; live click-through belum dijalankan karena prompt UAC `requireAdministrator`).*

## Di Luar Lingkup
- Eksekusi `TransferFiles` / `MoveRaw` nyata (`030`, `035`, `036`).

## Kriteria Selesai
- Skenario US3 & US4 bisa direncanakan lewat GUI; state error ruang kurang (`#1132`) dan non-NTFS terkunci (`#1231`) tampil sesuai FigCraft.

## Catatan Teknis
- Pastikan drag bar memakai *snap-to-alignment* (`1 MiB` / `AppSettings.alignment_bytes`) dan tidak melewati batas min/max.
