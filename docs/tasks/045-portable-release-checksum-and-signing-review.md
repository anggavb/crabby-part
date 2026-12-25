# 045 — Portable Release, Checksum & Signing Review

| Item | Nilai |
|---|---|
| ID | `045` |
| Milestone | M7 — Rilis v1 |
| Prioritas | P0 |
| Dependensi | `044` |
| Acuan PRD | D14, D15, D16, §13 (M7), §16, NFR-4, NFR-5 |
| Acuan Features | F-12, F-14 |

## Tujuan
Membangun paket rilis **portable v1.0.0** (unsigned), menerbitkan checksum **SHA-256**, memverifikasi keamanan & aksesibilitas GitHub Issues, serta mengevaluasi opsi **code signing** untuk rilis publik luas.

## Ruang Lingkup
- [ ] Build rilis `--release --target x86_64-pc-windows-msvc` dan kemas artefak portable (`CrabbyPart.exe` + sesuai keputusan bundling `pm-runner.exe` / `pm-cli.exe` dari `038`).
- [ ] Hitung dan simpan berkas `SHA256SUMS.txt` untuk setiap executable/arsip `.zip` rilis (`D16`).
- [ ] Audit keamanan rilis (`NFR-5`):
  - Pindai binary/source memastikan **0 embedded GitHub token / API secret**.
  - Pastikan mode portable tidak menulis layanan latar permanen atau entry *Add/Remove Programs*.
- [ ] Pastikan tab Issues pada `https://github.com/anggavb/crabby-part/issues` dapat diakses publik (bila pengguna akhir akan melaporkan bug/crash) dan template issue cocok dengan format URL pre-filled (`005`).
- [ ] Tulis catatan evaluasi **code signing** (`D16`): bandingkan **OV Certificate** vs **Azure Artifact Signing** (biaya, verifikasi identitas, reputasi SmartScreen) untuk keputusan rilis publik luas.
- [ ] Tandai tag `v1.0.0` dan publikasikan release notes (menyertakan peringatan SmartScreen unsigned + SHA-256 + atribusi Slint).

## Di Luar Lingkup
- Pembuatan installer MSI/MSIX (di luar cakupan v1).

## Kriteria Selesai
- Artefak portable `v1.0.0` lolos uji jalan dari folder *writable* (`./data/`) dan *read-only* (`%LOCALAPPDATA%\CrabbyPart`).
- `SHA256SUMS.txt` terverifikasi cocok, audit secret bersih, dan checklist rilis M7 terpenuhi.

## Catatan Teknis
- Catat ulang pada release notes: sertifikat EV tidak lagi memberikan reputasi SmartScreen instan, jadi evaluasi cukup berfokus pada **OV** atau **Azure Artifact Signing** (§14 PRD).
