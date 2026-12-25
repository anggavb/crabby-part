# 006 — App Manifest, Icon & Privileges

| Item | Nilai |
|---|---|
| ID | `006` |
| Milestone | M0 — Fondasi |
| Prioritas | P0 |
| Dependensi | `001` |
| Acuan PRD | D13, §9.2, §9.5, FR-SET-6, NFR-5 |
| Acuan Features | F-14 |

## Tujuan
Menyematkan manifest UAC (`requireAdministrator`, DPI-aware, `longPathAware`), ikon `public/CrabbyPart.ico` pada `.exe`, serta helper aktivasi privilege proses di `pm-platform`.

## Ruang Lingkup
- [ ] Tambahkan `build.rs` di `crates/pm-gui` (dan `pm-cli`/`pm-runner` sesuai kebutuhan):
  - `embed-manifest`: `requireAdministrator`, `PerMonitorV2` DPI-aware, `longPathAware=true`, kompatibilitas Windows 10/11.
  - `winresource` / `embed-resource`: sematkan `public/CrabbyPart.ico` + metadata versi (`ProductName = "CrabbyPart"`, `FileDescription`, `FileVersion`).
- [ ] Di `pm-platform`, implementasikan helper aman `enable_privileges(&[Privilege])`:
  - `SeBackupPrivilege`
  - `SeRestorePrivilege`
  - `SeManageVolumePrivilege`
  - `SeSystemEnvironmentPrivilege` (opsional, untuk fixup NVRAM bila diperlukan)
- [ ] Catat hasil aktivasi tiap privilege (log warning bila `ERROR_NOT_ALL_ASSIGNED`, tidak panic).
- [ ] Pastikan tidak ada layanan Windows latar permanen yang didaftarkan.

## Di Luar Lingkup
- Code signing certificate (evaluasi di M7 task `045`).

## Kriteria Selesai
- Binary hasil build `pm-gui` menampilkan ikon **CrabbyPart** di Explorer/title bar dan memicu prompt UAC Administrator saat dijalankan.
- Helper `enable_privileges` terisolasi di `pm-platform` dengan unit test parsing error aman.

## Catatan Teknis
- Gunakan path relatif yang benar ke `../../public/CrabbyPart.ico` dari `crates/pm-gui/build.rs`.
