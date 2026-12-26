# 014 — GUI Main Window, Disk Map & Table

| Item | Nilai |
|---|---|
| ID | `014` |
| Milestone | M1 — Enumerasi |
| Prioritas | P0 |
| Dependensi | `008`, `012`, `013` |
| Acuan PRD | FR-ENUM-1..3, FR-ENUM-6, §10.1, §10.3 |
| Acuan Features | F-01, §3.2, §3.3, §3.4, §3.5 |
| Acuan FigCraft | Frame `#9` (`CrabbyPart — Layar Utama`), `#1173` (`Disk Terblokir BitLocker`), `#1403` (`Pemblokir Disk Lainnya`) |

## Tujuan
Membangun layar utama **CrabbyPart** lengkap yang menampilkan data disk nyata secara read-only melalui worker thread (tidak pernah memanggil Win32 langsung dari Slint).

## Ruang Lingkup
- [x] Implementasikan `Toolbar` atas (`Shrink`, `Extend`, `Merge`, `Move/Resize`, `Undo`, `Redo`, `Apply`, `Refresh`, akses menu cepat) yang status aktif/nonaktifnya mengikuti `PartitionCapabilities`.
- [x] Implementasikan Panel Kiri **Daftar Disk** (`§3.3`): nomor disk, model, bus, kapasitas, sektor `512`/`512e`/`4Kn`, `GPT`/`MBR`, badge status (`Online`, `Offline`, `Read-only`, `LDM`, `Storage Spaces`).
- [x] Implementasikan Area Tengah **Peta Disk Grafis** (`§3.4`):
  - Blok proporsional dengan lebar minimum agar `ESP`, `MSR`, `Recovery` tetap mudah diklik.
  - Bar terpakai/kosong, label + ikon (aman buta warna), penanda blocker/warning.
- [x] Implementasikan Area Bawah **Tabel Partisi** (`§3.5`): huruf/path, label/nama GPT, FS, kapasitas/terpakai/kosong (mengikuti satuan biner/desimal), tipe/skema, offset awal–akhir, flag, status validasi + tooltip alasan.
- [x] Sinkronisasi seleksi dua arah antara blok Peta Disk, baris Tabel Partisi, dan tombol Toolbar.
- [x] Tampilkan banner state terblokir untuk BitLocker (`#1173`) dan pemblokir lain (`#1403`).
- [x] Hubungkan Refresh manual & event hot-plug (`013`) lewat channel async ke UI.
- [x] Verifikasi visual interaktif (`>= 30 fps`, navigasi keyboard live, dan klik-kanan live):
  - Multi-disk (`Disk 0` NVMe GPT BitLocker & `Disk 1` VHDX MBR `exFAT`/`FAT32`/NTFS), hot-plug attach/detach VHDX, klik kanan context menu, `Tab`/`Esc` (termasuk `capture-key-pressed` untuk modal), toggle `ID`/`EN`, toggle satuan `Binary`/`Decimal`, serta resize bebas telah diverifikasi langsung oleh user.
  - Perbaikan UI yang ikut dituntaskan: tinggi `AlertBanner`, filter path mentah `\\?\Volume{GUID}\` di Disk Map/Tabel/context menu, kesejajaran kolom Tabel Partisi, `max-height` `Flickable` (mengatasi lompatan tinggi saat pindah disk & resize window), padding toggle `ID`/`EN`, dan posisi tengah maskot empty state.

## Di Luar Lingkup
- Eksekusi perubahan disk & dialog Shrink/Extend/Merge/Move (`020`–`021`).

## Kriteria Selesai
- UI tampil sesuai `#9`, tetap responsif (>= 30 fps) selama enumerasi, dan lulus uji navigasi keyboard dasar.
- Semua string menggunakan `@tr()` (ID & EN).

## Catatan Teknis
- Isolasi worker enumerasi pada `std::thread` terpisah dan kirim model ke Slint lewat `slint::invoke_from_event_loop`.
