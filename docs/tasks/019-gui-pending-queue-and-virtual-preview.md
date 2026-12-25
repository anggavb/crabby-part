# 019 — GUI Pending Queue & Virtual Preview

| Item | Nilai |
|---|---|
| ID | `019` |
| Milestone | M2 — Planner |
| Prioritas | P1 |
| Dependensi | `014`, `017` |
| Acuan PRD | FR-Q-1, FR-Q-2, §10.1 |
| Acuan Features | F-06, §3.2, §3.4, §3.6 |
| Acuan FigCraft | Frame `#9` (Panel Kanan), `#1161` (`Pending Operations Kosong`), `#1381` (`Konfirmasi Refresh`) |

## Tujuan
Menghubungkan `OperationQueue` ke panel kanan **Pending Operations**, menampilkan pratinjau layout virtual pada Peta Disk, serta dialog konfirmasi saat menekan **Refresh** ketika ada antrian aktif.

## Ruang Lingkup
- [ ] Implementasikan panel **Pending Operations** (`§3.6`):
  - Empty state `#1161` dengan maskot CrabbyPart siap/senang & tombol `Apply (0 Operasi)` nonaktif.
  - Daftar berurutan operasi pending (ringkasan ramah, byte digeser/disalin, badge mode *Online* / *Pre-OS*).
  - Tombol hapus satu operasi (langsung hitung ulang validasi item berikutnya).
  - Aksi global `Undo`, `Redo`, `Kosongkan Antrian`.
- [ ] Perbarui badge jumlah operasi & indikator mode pada tombol **Apply** di Toolbar (`§3.2`).
- [ ] Render **layout virtual** pada Peta Disk Grafis dengan penanda visual berbeda (ditambah, diperluas, dikecilkan, digeser, akan dihapus).
- [ ] Implementasikan **Dialog Konfirmasi Refresh** (`#1381`) bila user menekan `Refresh` saat antrian pending > 0.

## Di Luar Lingkup
- Dialog Shrink/Extend/Merge/Move (`020`–`021`) dan eksekusi nyata (`027`).

## Kriteria Selesai
- Perubahan antrian langsung memperbarui peta disk virtual, tombol Undo/Redo, dan badge Apply secara sinkron.
- Menekan Refresh saat ada antrian meminta konfirmasi terlebih dahulu (`#1381`).

## Catatan Teknis
- Pastikan label virtual layout jelas membedakan *pratinjau* dari kondisi disk saat ini (tidak ada data ditulis ke disk).
