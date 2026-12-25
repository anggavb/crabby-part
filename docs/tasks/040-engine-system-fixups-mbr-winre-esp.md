# 040 — Engine System Fixups (MBR, WinRE, ESP)

| Item | Nilai |
|---|---|
| ID | `040` |
| Milestone | M6 — Pre-OS (WinPE/WinRE) |
| Prioritas | P0 |
| Dependensi | `031`, `039` |
| Acuan PRD | FR-MOV-5, §9.4 (seluruh tabel fixup), §9.5 |
| Acuan Features | F-08, F-09 |

## Tujuan
Mengimplementasikan seluruh *fixup* pasca-move tingkat sistem di `pm-engine` / `pm-platform` agar Windows tetap boot normal setelah pergeseran partisi sistem, **Recovery/WinRE**, **ESP**, atau partisi **MBR**.

## Ruang Lingkup
- [ ] **Disk MBR — partisi Windows/boot berpindah**: perbarui elemen device di **BCD** (signature disk + offset baru).
- [ ] **Disk MBR — partisi berhuruf drive berpindah**: muat hive offline `HKLM\SYSTEM` (`RegLoadKeyW` → ubah `MountedDevices` dengan signature + offset baru → `RegUnLoadKeyW`) agar huruf drive tetap.
- [ ] **Disk MBR — partisi aktif berpindah**: pastikan flag `Active` dan boot code VBR tetap valid.
- [ ] **Partisi Recovery / WinRE berpindah**:
  - Online: `reagentc /disable` sebelum move, `reagentc /enable` sesudah.
  - Pre-OS: perbarui `ReAgent.xml` dengan GUID/offset baru; jadwalkan verifikasi `reagentc /info` saat kembali ke Windows.
- [ ] **ESP berpindah (GPT/UEFI)**: jalankan `bcdboot <WinDir> /s <ESP> /f UEFI` untuk memperbarui file boot & entri NVRAM firmware (`SeSystemEnvironmentPrivilege`).
- [ ] Sambungkan seluruh handler ke primitif `Fixup` pada `pm-engine` dan pastikan setiap fixup tercatat di log + `Verify`.

## Di Luar Lingkup
- Uji VM menyeluruh (`042`).

## Kriteria Selesai
- Setiap fixup memiliki unit test parser/serializer (khususnya `ReAgent.xml`, entry binary `MountedDevices` MBR, dan builder argumen `bcdboot`/`bcdedit`) serta terverifikasi di VM Hyper-V pada task `042`.

## Catatan Teknis
- Jangan pernah membiarkan hive registry offline dalam kondisi masih ter-mount saat `pm-runner` keluar (`Drop` guard wajib `RegUnLoadKeyW` setelah `RegFlushKey`).
