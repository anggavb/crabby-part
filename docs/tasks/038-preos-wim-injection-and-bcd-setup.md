# 038 — Pre-OS WIM Injection & BCD Setup

| Item | Nilai |
|---|---|
| ID | `038` |
| Milestone | M6 — Pre-OS (WinPE/WinRE) |
| Prioritas | P0 |
| Dependensi | `017`, `025`, `037` |
| Acuan PRD | FR-PRE-2, FR-PRE-4, §16 (catatan bundling `pm-runner.exe`), NFR-4, NFR-5 |
| Acuan Features | F-08 |

## Tujuan
Menyiapkan penyuntikan `pm-runner.exe` + `PlanFile` (HMAC lokal) + `winpeshl.ini` ke salinan WIM Pre-OS, serta pembuatan entri **BCD ramdisk boot** sebagai **default sementara** (plus pemulihannya).

## Ruang Lingkup
- [ ] Putuskan strategi bundling `pm-runner.exe` (§16 PRD): ditanam (*single-file portable*, `<= 40 MB`) atau dikirim berdampingan dalam folder/`.zip` portable (`CrabbyPart.exe <= 30 MB`, `pm-runner.exe <= 10 MB`). Catat keputusannya.
- [ ] Salin `winre.wim` (atau WIM ADK) dan `boot.sdi` ke `<staging>\CrabbyStage\` (tidak pernah memodifikasi `winre.wim` asli sistem!).
- [ ] Suntikkan ke dalam salinan WIM via **WIMGAPI / DISM**:
  - `pm-runner.exe`
  - File rencana (`plan.json` + HMAC lokal)
  - File konfigurasi bahasa (`id`/`en`)
  - `Windows\System32\winpeshl.ini` agar `pm-runner.exe` berjalan otomatis saat WinPE/WinRE boot (`FR-PRE-2`).
- [ ] Buat backup BCD (`bcdedit /export`), lalu buat entri **BCD ramdisk boot** baru yang menunjuk ke `<staging>\CrabbyStage\winre.wim` dan `boot.sdi`.
- [ ] Atur entri ramdisk sebagai **`default` sementara** (bukan `bootsequence` satu kali!) agar bila listrik padam, mesin otomatis kembali ke runner (`FR-PRE-4`).
- [ ] Implementasikan `restore_bcd_and_cleanup(stage_state)` (mengembalikan `{default}` asli & menghapus entri ramdisk sementara).
- [ ] Laporkan progres tahapan staging (persen & label langkah) untuk Dialog Staging `#918`.

## Di Luar Lingkup
- Eksekusi `pm-runner.exe` saat boot (`039`).

## Kriteria Selesai
- WIM hasil injeksi berisi `pm-runner.exe` + `winpeshl.ini` valid dan dapat di-boot di VM Hyper-V.
- `restore_bcd_and_cleanup` mengembalikan konfigurasi BCD persis seperti semula.

## Catatan Teknis
- Jangan pernah mengubah file `winre.wim` produksi secara in-place; selalu kerjakan di salinan folder staging.
