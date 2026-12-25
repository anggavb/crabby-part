# 001 — Prepare Cargo Workspace

| Item | Nilai |
|---|---|
| ID | `001` |
| Milestone | M0 — Fondasi |
| Prioritas | P0 (Blocker) |
| Dependensi | — |
| Acuan PRD | §9.1, §9.2, §9.3, §13 (M0), NFR-8 |
| Acuan Features | F-14, F-15, F-16 |

## Tujuan
Menyiapkan struktur workspace Cargo Rust (`x86_64-pc-windows-msvc`) untuk seluruh crate **CrabbyPart** serta konfigurasi lint dan audit lisensi dependensi.

## Ruang Lingkup
- [x] Inisialisasi `Cargo.toml` root workspace dengan 8 crate:
  - `crates/pm-model` (lib — murni, tanpa I/O)
  - `crates/pm-planner` (lib — deterministik, tanpa I/O)
  - `crates/pm-platform` (lib — seluruh `unsafe` Win32/WMI terisolasi di sini)
  - `crates/pm-engine` (lib — executor online & Pre-OS)
  - `crates/pm-preos` (lib — staging WinPE/WinRE)
  - `crates/pm-runner` (bin — runner Pre-OS)
  - `crates/pm-cli` (bin — CLI dev/tes/pemulihan)
  - `crates/pm-gui` (bin — aplikasi Slint utama `CrabbyPart.exe`)
- [x] Definisikan `[workspace.package]` (Rust edition, version `0.1.0`, repository `https://github.com/anggavb/crabby-part`) dan `[workspace.dependencies]` awal (`serde`, `thiserror`, `anyhow`, `tracing`, `windows`, `slint`).
- [x] Tambahkan `rust-toolchain.toml` (channel `stable`, target `x86_64-pc-windows-msvc`).
- [x] Tambahkan `deny.toml` untuk `cargo-deny` (hanya izinkan lisensi kompatibel distribusi *freeware closed-source*, termasuk Slint Royalty-Free License, MIT, Apache-2.0, BSD, CC0-1.0, ISC, Zlib).
- [x] Konfigurasi `.gitignore` (`target/`, `data/`, `*.bak`, `*.jnl`, `*.vhdx`, `*.log`, `*.zip`).

## Di Luar Lingkup
- Implementasi logika bisnis, Win32 wrapper, atau UI Slint.

## Kriteria Selesai
- `cargo check --workspace` lulus tanpa error.
- `cargo clippy --workspace --all-targets` lulus.
- `cargo-deny check licenses` lulus pada kerangka dependensi awal.

## Catatan Teknis
- Tetapkan `#![deny(unsafe_code)]` secara default di `pm-model`, `pm-planner`, `pm-gui`, dan `pm-runner`; izinkan `unsafe` hanya di `pm-platform` sesuai §9.3.
- Atur `[[bin]] name = "CrabbyPart"` untuk `pm-gui` bila ingin output executable sesuai nama produk.
