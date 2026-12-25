# 022 — GUI Apply & Fingerprint Mismatch Dialogs

| Item | Nilai |
|---|---|
| ID | `022` |
| Milestone | M2 — Planner |
| Prioritas | P0 |
| Dependensi | `017`, `020`, `021` |
| Acuan PRD | FR-Q-3, FR-Q-4, FR-Q-5, §10.2, §10.3, §13 (M2) |
| Acuan Features | F-06 |
| Acuan FigCraft | Frame `#585` (`Dialog — Apply`), `#1278` (`Sidik Jari Layout Berubah`), `#1435` (`Sample Apply EN`) |

## Tujuan
Mengimplementasikan Dialog **Apply** (tinjauan rencana primitif & konfirmasi backup wajib) serta dialog **Sidik Jari Layout Berubah** saat kondisi disk tidak lagi cocok dengan rencana.

## Ruang Lingkup
- [x] **Dialog Apply** (`#585`, `F-06`):
  - Daftar lengkap langkah primitif hasil kompilasi (`ShrinkNtfsEnd`, `MoveRaw`, `TransferFiles`, `DeletePartition`, `GrowNtfsEnd`, `Fixup`, `Verify`).
  - Estimasi waktu & total byte disalin/digeser.
  - Badge mode eksekusi: *Online* atau *Pre-OS (butuh restart)*.
  - Tampilkan seluruh peringatan aktif; **banner merah tegas** untuk operasi berisiko tinggi (move partisi sistem/ESP, MBR dengan BCD).
  - Checkbox wajib: *"Saya sudah mem-backup data penting"* sebelum tombol **Jalankan** aktif.
- [x] **State Sidik Jari Layout Berubah** (`#1278`, `FR-Q-4`):
  - Cocokkan ulang `LayoutFingerprint` tepat saat tombol **Jalankan** ditekan.
  - Jika berbeda, batalkan otomatis & tampilkan tabel perbandingan (*Saat Rencana* vs *Saat Ini*) dengan tombol `Muat Ulang Disk` / `Hapus Antrian`.
- [x] Verifikasi layout Bahasa Inggris (`EN`) berdasarkan `#1435` agar tombol/teks tidak terpotong.
- [x] Sambungkan `ApplyDialog` & `FingerprintMismatchDialog` ke eksekusi live `MainWindow` *(terhubung dengan guard `LayoutFingerprint` — berhenti aman tanpa menulis byte; eksekutor nyata M3–M6 di luar cakupan).*

## Di Luar Lingkup
- Eksekusi worker online/Pre-OS (dikerjakan di M3–M6).

## Kriteria Selesai
- Tombol **Jalankan** tidak aktif tanpa mencentang konfirmasi backup.
- Perubahan dummy pada disk/layout snapshot memicu dialog `#1278` tanpa mengeksekusi langkah apa pun.
- Menutup M2: seluruh US1–US5 dapat direncanakan & dipratinjau end-to-end.

## Catatan Teknis
- Nada teks peringatan merah tetap lugas, tenang, dan tegas meski nuansa umum aplikasi ramah.
