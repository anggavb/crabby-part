# Panduan Agen — CrabbyPart

## Alur Task
- Semua tugas yang akan dikerjakan berada di `docs/tasks/` (kerjakan satu per satu, ikuti skill `implement-task` jika tersedia).
- Semua tugas yang sudah selesai dan terverifikasi berada di `docs/tasks-done/`. **Dilarang mengubah, menambah, atau menghapus isi file yang sudah lebih dulu berada di `docs/tasks-done/`.** Pemindahan ke `docs/tasks-done/` hanya dilakukan setelah seluruh kriteria selesai lulus.
- Setelah sebuah task selesai diverifikasi dan dipindahkan ke `docs/tasks-done/`, sertakan saran pesan commit berformat **Conventional Commits** (`<type>(<scope>): <ringkasan>`) di response (jangan jalankan `git commit` otomatis kecuali diminta).

## Plugin & Skill Wajib (jika terpasang lokal atau global)
- **`rtk`**: output perintah dikondensasi untuk menghemat token. Jalankan perintah secara normal dan gabungkan perintah terkait agar hemat giliran. Gunakan `rtk bypass <cmd>` **hanya** jika hasil tidak bisa dipakai (kosong padahal seharusnya ada output, bertentangan dengan exit code, atau rusak).
- **`/ponytail`** (default level `full`, ubah bila diminta): pilih perubahan sekecil mungkin yang menyelesaikan masalah secara utuh — hindari abstraksi, wrapper, atau dependensi baru yang tidak diminta. Jangan pernah memangkas validasi batas kepercayaan, penanganan error yang mencegah kehilangan data, keamanan, aksesibilitas, atau kebutuhan eksplisit user.

## Keselamatan Disk & Arsitektur
- **Dilarang** menjalankan operasi tulis atau uji destruktif pada disk fisik (`\\.\PhysicalDriveN`) atau mengaktifkan `CRABBYPART_ALLOW_DISK_TESTS=1` tanpa izin eksplisit user. Semua uji otomatis wajib memakai VHDX terisolasi.
- Seluruh `unsafe` Win32/WMI hanya boleh berada di `crates/pm-platform` di balik API aman.
- `crates/pm-model` dan `crates/pm-planner` tetap murni (tanpa I/O); `crates/pm-gui` tidak boleh memanggil Win32 langsung.
- `gptman` dan `mbrman` khusus *read-only* pada disk aktif; semua perubahan tabel partisi wajib melalui `IOCTL_DISK_SET_DRIVE_LAYOUT_EX` + `IOCTL_DISK_UPDATE_PROPERTIES`.

## Verifikasi Standar
Sebelum menutup task kode, jalankan pemeriksaan yang relevan:
- `cargo fmt --all -- --check`
- `cargo check --workspace`
- `cargo clippy --workspace --all-targets`
- `cargo test --workspace` (unit test & `proptest`, tanpa disk fisik)
- `cargo deny check licenses` (wajib setiap kali dependensi berubah)

## Keamanan, Privasi & Lisensi
- **Dilarang** menanam token/kredensial GitHub atau API secret di source/binary, dan **dilarang** menambah telemetri latar otomatis.
- Sanitasi username, path pribadi, dan data user pada log serta laporan crash/diagnosis.
- Pertahankan atribusi `"Made with Slint"` dan pastikan semua dependensi lolos `deny.toml`.

## UI, i18n & Desain
- Semua string UI wajib melalui `@tr()` (ID & EN, tanpa string *hard-coded*).
- Ikuti token warna, radius, spacing, dan tipografi (`CrabbyPart Tokens`) dari `docs/partition-manager.figcraft` serta aset maskot di `public/`.
- Nada teks ramah untuk alur/status normal, namun lugas, tenang, dan tegas untuk peringatan berisiko tinggi (Apply, move sistem/ESP/Recovery, backup, BitLocker, error).

## Sumber Kebenaran, Bahasa & Git
- Urutan prioritas bila ada konflik: `docs/PRD.md` → `docs/features.md` → `docs/partition-manager.figcraft` → `docs/tasks/*.md`. Jika bertentangan, berhenti dan konfirmasi ke user.
- Gunakan Bahasa Indonesia untuk balasan (kode, identifier, dan nama file tetap Bahasa Inggris).
- **Dilarang** menjalankan `git commit`, `git push`, atau `git reset` otomatis kecuali diminta eksplisit oleh user.
