# 017 — pm-planner Primitive Compiler & Mode

| Item | Nilai |
|---|---|
| ID | `017` |
| Milestone | M2 — Planner |
| Prioritas | P0 |
| Dependensi | `016` |
| Acuan PRD | §8, FR-MOV-6, FR-Q-3..5, FR-PRE-6, NFR-5 |
| Acuan Features | F-06, F-08 |

## Tujuan
Mengompilasi antrian `Operation` menjadi urutan `Primitive` eksekusi yang optimal, menentukan mode *Online* vs *Pre-OS*, serta menserialisasi `Plan` JSON berversi dengan tanda tangan HMAC lokal.

## Ruang Lingkup
- [x] Definisikan enum `Primitive` sesuai §8:
  - `ShrinkNtfsEnd { target, new_size }`
  - `GrowNtfsEnd { target, new_size }`
  - `MoveRaw { target, old_start, new_start, length, is_non_ntfs }`
  - `DeletePartition { target }`
  - `TransferFiles { source, target, dest_folder, hash_mode }`
  - `Fixup { kind, target }` (`HiddenSectors`, `MbrBcd`, `MbrMountedDevices`, `WinRe`, `EspBcdboot`, `MbrActiveVbr`, `VerifyGptGuid`)
  - `Verify { target, kind }`
- [x] Identifikasi partisi di `Primitive` menggunakan `(disk_number, partition_guid / start_offset)` — **bukan** huruf drive (`FR-PRE-6`).
- [x] Implementasikan optimasi urutan move (`FR-MOV-6`): minimalkan total byte digeser & hindari menggeser `ESP`/partisi sistem bila ada jalur alternatif.
- [x] Implementasikan penentuan mode eksekusi (`FR-Q-5`): bila 1 primitif saja butuh Pre-OS (volume sistem/terkunci, move Recovery aktif/ESP, shrink kiri C:), seluruh rencana default menjadi `ExecutionMode::PreOs` (hargai opsi `run_online_first` bila diaktifkan).
- [x] Hitung estimasi total byte disalin/digeser & estimasi durasi kasar.
- [x] Implementasikan `PlanFile` JSON versioned (`schema_version = 1`, `base_fingerprint`, `primitives`, `mode`, `warnings`) + tanda tangan HMAC-SHA256 lokal agar plan tidak bisa dimodifikasi sebelum dijalankan `pm-runner.exe` (`NFR-5`).

## Di Luar Lingkup
- Eksekusi nyata primitif (M3–M6).

## Kriteria Selesai
- Semua operasi turunan (shrink kiri, extend kiri, extend/merge tak bersebelahan, merge partisi arah kiri/kanan) terkompilasi menjadi urutan primitif valid beserta fixup wajibnya.
- Mengubah 1 byte isi `PlanFile` menyebabkan verifikasi HMAC gagal.

## Catatan Teknis
- Sertakan catatan `high_risk_warnings` (move partisi sistem/ESP, disk MBR dengan BCD) agar Dialog Apply dapat menampilkannya dengan banner merah tegas.
