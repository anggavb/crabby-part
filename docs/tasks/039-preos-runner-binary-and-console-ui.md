# 039 — Pre-OS pm-runner.exe & Console UI

| Item | Nilai |
|---|---|
| ID | `039` |
| Milestone | M6 — Pre-OS (WinPE/WinRE) |
| Prioritas | P0 |
| Dependensi | `029`, `030`, `031`, `036`, `038` |
| Acuan PRD | D5, FR-PRE-5, FR-PRE-6, §9.1, §9.3, NFR-4 |
| Acuan Features | F-08, F-15 |
| Acuan FigCraft | Frame `#713` (`Konsol pm-runner.exe`), `#1370` (`Konsol pm-runner.exe Gagal`) |

## Tujuan
Membangun binary mandiri **`pm-runner.exe`** yang berjalan otomatis dari RAM disk WinPE/WinRE memakai `pm-engine` yang sama, tanpa huruf drive, dengan UI konsol dwibahasa (ID/EN).

## Ruang Lingkup
- [ ] Muat `plan.json` dari staging & verifikasi tanda tangan HMAC lokal (`NFR-5`).
- [ ] Identifikasi seluruh disk/partisi/volume staging **hanya** melalui `(disk_number, partition_guid / start_offset)` — **tidak pernah** mengandalkan huruf drive WinPE (`FR-PRE-6`).
- [ ] Deteksi & lanjutkan otomatis `plan.jnl` bila eksekusi sebelumnya terputus listrik/restart (`FR-SAFE-4`).
- [ ] Jalankan seluruh primitif lewat `pm-engine` (yang sama dengan mode online).
- [ ] Render tampilan konsol teks dwibahasa (`ID` / `EN`):
  - State berjalan (`#713`): langkah aktif, progres %, kecepatan, ETA, status journal & log.
  - State gagal (`#1370`): kode error, status keamanan overlap/backup tabel, lokasi log, langkah pemulihan, tombol `[R] Reboot ke Windows`, `[L] Buka Log`, `[C] Command Prompt` (`pm-cli.exe restore`).
- [ ] Simpan laporan hasil & log lengkap ke staging (`preos_result.json` + log sesi).
- [ ] Bila sukses: jalankan `restore_bcd_and_cleanup`, lalu reboot otomatis ke Windows (`ExitWindowsEx` / `wpeutil reboot`).
- [ ] Pastikan ukuran `pm-runner.exe` `<= 10 MB` (`NFR-4`).

## Di Luar Lingkup
- Fixup khusus MBR BCD / `MountedDevices` / `ReAgent.xml` / ESP (disambungkan dari task `040`).

## Kriteria Selesai
- `pm-runner.exe` berjalan otomatis tanpa interaksi user saat boot WinPE/WinRE di VM, menjalankan rencana lengkap, memulihkan BCD, dan kembali ke Windows.
- Simulasi error menampilkan konsol `#1370` dengan jelas tanpa memodifikasi BCD secara rusak.

## Catatan Teknis
- Sertakan salinan `pm-cli.exe` (atau mode pemulihan internal di `pm-runner.exe`) agar instruksi `[C] Command Prompt` → `pm-cli.exe restore` benar-benar berfungsi di dalam WinPE.
