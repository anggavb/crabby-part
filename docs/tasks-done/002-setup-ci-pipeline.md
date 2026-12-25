# 002 — Setup CI Pipeline

| Item | Nilai |
|---|---|
| ID | `002` |
| Milestone | M0 — Fondasi |
| Prioritas | P0 |
| Dependensi | `001` |
| Acuan PRD | §12, §13 (M0), NFR-8 |
| Acuan Features | F-13 |

## Tujuan
Menyiapkan workflow GitHub Actions pada runner Windows untuk memvalidasi build, lint, unit test, dan kepatuhan lisensi secara otomatis di setiap push/PR.

## Ruang Lingkup
- [x] Buat `.github/workflows/ci.yml` dengan runner `windows-latest` dan target `x86_64-pc-windows-msvc`.
- [x] Tambahkan cache cargo (`~/.cargo/registry`, `~/.cargo/git`, `target/`).
- [x] Jalankan job pemeriksaan:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace` (hanya unit test & `proptest` — **tanpa** menyentuh disk fisik)
  - `cargo build --workspace`
  - `cargo deny check` (`licenses`, `bans`, `advisories`)
- [x] Tambahkan guard env (mis. `CRABBYPART_ALLOW_DISK_TESTS=0`) agar tes disk/VHDX destruktif tidak pernah berjalan di CI.

## Di Luar Lingkup
- Rilis otomatis / code signing / installer (ditangani pada M7).

## Kriteria Selesai
- Workflow valid (YAML bersih) dan seluruh job hijau pada commit awal.
- Tidak ada step CI yang mengakses `\\.\PhysicalDriveN`.

## Catatan Teknis
- Sertakan catatan lisensi Slint (Royalty-Free License) di `deny.toml` agar `cargo-deny` tidak memblokir `slint` / `slint-build`.
