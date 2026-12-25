# 016 — pm-planner Virtual Layout & Queue

| Item | Nilai |
|---|---|
| ID | `016` |
| Milestone | M2 — Planner |
| Prioritas | P0 (Blocker) |
| Dependensi | `012` |
| Acuan PRD | FR-Q-1, FR-Q-2, FR-SHR-1..2, FR-SHR-5, FR-EXT-1..4, FR-MRG-1..5, FR-MOV-1 |
| Acuan Features | F-02, F-03, F-04, F-05, F-06 |

## Tujuan
Mengimplementasikan antrian operasi `pending` (`Shrink`, `Extend`, `Merge`, `Move`), simulator **layout virtual**, validasi berantai, serta stack Undo/Redo di `pm-planner` tanpa I/O.

## Ruang Lingkup
- [ ] Definisikan enum `Operation`:
  - `Shrink { disk, part, new_size, space_before, space_after }`
  - `Extend { disk, part, new_size, unallocated_sources }`
  - `Merge { disk, target, unallocated_sources, source_part, folder_name }`
  - `Move { disk, part, new_start }`
- [ ] Implementasikan `OperationQueue`:
  - `push(op)` → validasi terhadap layout virtual saat ini
  - `undo()` / `redo()`
  - `remove_at(index)` → replay ulang operasi tersisa & tandai invalid bila bergantung pada operasi yang dihapus
  - `clear()`
- [ ] Hitung batas valid:
  - Shrink: min online vs min pre-OS, alignment `1 MiB` & kelipatan cluster, pembagian ruang kiri/kanan/dibagi
  - Extend: total unallocated terjangkau di disk yang sama, batas MBR 2 TiB (sektor 512 B)
  - Merge: ruang kosong target >= terpakai sumber + margin (5% atau 1 GiB) dengan opsi auto-tambah extend target dulu (`FR-MRG-3`), penamaan folder `Merged_<Label>` unik, sumber bukan sistem/ESP/MSR/WinRE (`FR-MRG-5`)
  - Move: hanya ke ruang unallocated bersebelahan (non-NTFS ukuran tetap)
- [ ] Hasilkan `VirtualDiskLayout` yang menandai partisi baru/berubah/dihapus/digeser untuk pratinjau UI.

## Di Luar Lingkup
- Kompilasi ke primitif & HMAC plan (`017`).

## Kriteria Selesai
- Skenario US1–US5 dapat disimulasikan berturut-turut (mis. Shrink D: → Extend C: melewati Recovery → Merge) tanpa menyentuh disk.
- Menghapus operasi tengah selalu menjaga konsistensi validasi item berikutnya.

## Catatan Teknis
- Simpan `base_snapshot: DiskLayout` & `base_fingerprint: LayoutFingerprint` pada `OperationQueue`.
