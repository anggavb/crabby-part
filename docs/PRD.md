# PRD — CrabbyPart (Partition Manager untuk Windows, Rust + Slint)

| Item | Nilai |
|---|---|
| Versi dokumen | 1.0 (final) |
| Tanggal | 24 Desember 2026 |
| Status | Final (siap masuk M0) |
| Nama produk | **CrabbyPart** |
| Ikon | `public/CrabbyPart.ico` |
| Repositori & Issues | https://github.com/anggavb/crabby-part (Issues: `/issues`) |
| Distribusi v1 | Portable (`.exe` tanpa installer) |

---

## 1. Ringkasan

Aplikasi desktop Windows untuk mengelola partisi disk dengan tiga fitur utama: **Shrink**, **Extend**, dan **Merge**. Untuk mendukung ketiganya, aplikasi juga harus bisa **menggeser (move)** partisi. Aplikasi ditulis dalam **Rust** dan antarmukanya memakai **Slint**.

Aplikasi bisa mengoperasikan **semua partisi**, termasuk partisi sistem (C:) yang sedang dipakai Windows. Operasi yang tidak bisa dijalankan saat Windows aktif dieksekusi di lingkungan **WinPE/WinRE yang di-boot dari RAM disk**. Di sana partisi target benar-benar offline.

Pada versi 1, resize dan merge filesystem hanya untuk **NTFS**. Partisi non-NTFS boleh **digeser sebagai blok mentah** tanpa diubah ukurannya.

---

## 2. Latar belakang & hasil riset

| Kemampuan | Dukungan bawaan Windows | Implikasi |
|---|---|---|
| Shrink NTFS (ujung kanan) | Ada: `FSCTL_SHRINK_VOLUME` + `FSCTL_MOVE_FILE` + `IOCTL_DISK_GROW_PARTITION` (nilai negatif); WMI `MSFT_Partition.Resize` | Bisa online, kecuali volume sistem saat file sistem tidak bisa dipindah |
| Extend NTFS (ujung kanan) | Ada: `IOCTL_DISK_GROW_PARTITION` + `FSCTL_EXTEND_VOLUME` | Hanya jika ruang kosong (unallocated) **tepat di kanan** |
| Extend/Shrink sisi kiri | **Tidak ada** | Butuh mesin **move** sendiri (salin blok mentah) |
| Move partisi | **Tidak ada** | Dibangun sendiri: salin blok + journal + fixup |
| Merge | **Tidak ada** (Disk Management harus menghapus data) | Dibangun sendiri: salin file + hapus + move + extend |
| Operasi di C: yang sedang dipakai | Terbatas (file terkunci, pagefile, hiberfil, MFT) | Butuh mode **pre-OS (WinPE/WinRE)** |

API **VDS** (`IVdsVolume`, `IVdsVolumeShrink`) sudah **deprecated** sejak Windows 8, jadi **tidak dipakai**. Penggantinya Windows Storage Management API (WMI `ROOT\Microsoft\Windows\Storage`).

Keputusan arsitektur penting dari riset ini: **operasi pada level filesystem NTFS tetap dikerjakan oleh driver NTFS milik Windows** lewat FSCTL. Ini berlaku baik saat online maupun di dalam WinPE, karena di WinPE driver NTFS juga ada dan volume C: tidak sedang dipakai. Dengan begitu, v1 **tidak perlu membuat penulis NTFS sendiri**, sesuatu yang sangat berisiko. Kode buatan sendiri hanya untuk:
1. penyalinan blok mentah (move),
2. perubahan tabel partisi,
3. *fixup* pasca-move (boot sector, BCD, registry, WinRE),
4. relokasi file lewat `FSCTL_MOVE_FILE` (API defragmentasi resmi yang aman secara transaksional).

---

## 3. Keputusan yang sudah dikonfirmasi

| # | Topik | Keputusan |
|---|---|---|
| D1 | Framework GUI | **Slint** |
| D2 | Cakupan partisi | **Semua partisi**, termasuk sistem/boot (C:, ESP, MSR, Recovery) |
| D3 | Merge | Bisa merge dengan **unallocated** dan **partisi lain**. Partisi yang menghalangi **digeser otomatis** sampai target dan item merge bersebelahan. Unallocated boleh di kiri, kanan, atau tidak bersebelahan |
| D4 | Filesystem | **NTFS** untuk resize/merge |
| D5 | Mode pre-OS | **Reboot ke WinPE/WinRE dari RAM disk**, menjalankan engine Rust std biasa |
| D6 | Lisensi | **Freeware closed-source**, memakai **Slint Royalty-Free License** (wajib atribusi "Made with Slint") |
| D7 | Target OS | **Windows 10 (1809+) dan Windows 11, x64** |
| D8 | BitLocker | **Deteksi dan blokir**. User diminta decrypt dulu |
| D9 | Data merge partisi | Data partisi sumber dipindah ke folder `X:\Merged_<Label>` di target, partisi sumber dihapus, target diperluas. **Arah bebas** (target di kiri atau kanan) |
| D10 | Partisi non-NTFS | **Boleh digeser sebagai blok mentah**, tidak boleh di-resize |
| D11 | Tabel partisi | **GPT dan MBR** (termasuk extended/logical) |
| D12 | Bahasa UI | **Indonesia + English** (i18n) |
| D13 | Nama & identitas visual | **CrabbyPart** — nuansa ramah, santai, dan menggemaskan; ikon kepiting tersenyum memeluk dua balok penyimpanan berbeda warna (`public/CrabbyPart.ico`) |
| D14 | Bentuk distribusi v1 | **Portable** terlebih dahulu (tanpa installer MSI/MSIX) |
| D15 | Telemetri / crash report | Tidak ada telemetri latar otomatis. **Crash & bug report opt-in** diarahkan ke GitHub Issues (`https://github.com/anggavb/crabby-part/issues`) melalui alur aman tanpa menyimpan token GitHub di binary (lihat FR-SET-5) |
| D16 | Code signing | **Unsigned** untuk pengembangan (M0–M6) dan rilis awal + publikasi checksum **SHA-256**. Evaluasi **OV** atau **Azure Artifact Signing** menjelang rilis publik luas (M7) |

---

## 4. Tujuan & Non-Tujuan

### 4.1 Tujuan (v1)
- G1. User bisa **shrink** partisi NTFS dari sisi kanan maupun kiri.
- G2. User bisa **extend** partisi NTFS memakai unallocated di mana pun pada disk yang sama, dengan partisi penghalang digeser otomatis.
- G3. User bisa **merge** partisi NTFS dengan satu atau lebih area unallocated dan/atau satu partisi NTFS lain di disk yang sama.
- G4. Semua operasi bisa dijalankan pada **partisi sistem**. Aplikasi otomatis beralih ke mode WinPE/WinRE bila perlu.
- G5. **Tidak ada kehilangan data** pada skenario normal, dan operasi **bisa dilanjutkan (resume)** setelah listrik padam saat move.
- G6. Alur kerja **rencanakan → pratinjau → Apply** (antrian operasi), seperti GParted/MiniTool.

### 4.2 Non-Tujuan (v1)
- Resize filesystem selain NTFS (FAT32, exFAT, ReFS, ext4, dll.).
- Operasi pada volume **BitLocker** (termasuk *Device Encryption* Windows 11).
- **Dynamic disk** (LDM), **Storage Spaces**, RAID software/firmware, volume spanned/striped.
- Operasi **lintas disk** (memindah partisi ke disk lain, kloning disk).
- Konversi MBR↔GPT, konversi primary↔logical, buat/format/wipe partisi sebagai fitur mandiri.
- Installer MSI/MSIX (v1 fokus distribusi **portable** terlebih dahulu; installer kandidat pasca-v1).
- Telemetri/analytics otomatis di latar belakang (hanya pelaporan crash/bug **opt-in** ke GitHub Issues).
- Windows 7/8.1, ARM64, Windows Server (tidak diblokir, tapi tidak diuji).
- Penulis NTFS buatan sendiri (relokasi MFT tingkat rendah). Kandidat v2.

---

## 5. Pengguna & Skenario Utama

**Persona**
- **P1 — Pengguna rumahan/power user**: C: penuh dan ingin mengambil ruang dari D:.
- **P2 — Teknisi IT**: merapikan layout disk laptop OEM, misalnya partisi Recovery yang menghalangi extend C:.

**User story utama**
| ID | Cerita |
|---|---|
| US1 | Sebagai user, aku ingin **mengecilkan D:** supaya ada ruang kosong. |
| US2 | Sebagai user, aku ingin **memperluas C:** walaupun ruang kosongnya terhalang partisi Recovery. |
| US3 | Sebagai user, aku ingin **menggabungkan D: ke C:** tanpa kehilangan isi D:. |
| US4 | Sebagai user, aku ingin **menggabungkan unallocated di ujung disk** ke partisi yang ada di awal disk. |
| US5 | Sebagai user, aku ingin **melihat pratinjau** hasil akhir layout sebelum ada yang ditulis ke disk. |
| US6 | Sebagai user, aku ingin operasi **tetap aman** walaupun listrik padam di tengah proses. |

---

## 6. Konsep & Istilah

| Istilah | Arti |
|---|---|
| **Item layout** | Partisi atau area unallocated pada satu disk |
| **Operasi (Operation)** | Aksi tingkat user: Shrink, Extend, Merge, Move |
| **Primitif (Primitive)** | Langkah eksekusi tingkat rendah hasil kompilasi operasi (lihat §8) |
| **Rencana (Plan)** | Urutan primitif yang sudah divalidasi, disimpan sebagai file versioned |
| **Mode Online** | Eksekusi saat Windows berjalan normal |
| **Mode Pre-OS** | Eksekusi di WinPE/WinRE (RAM disk) setelah reboot |
| **Fixup** | Perbaikan referensi setelah partisi berpindah offset (boot sector, BCD, registry, WinRE, firmware) |
| **Journal** | Catatan progres persisten untuk resume setelah gangguan |

---

## 7. Kebutuhan Fungsional

### 7.1 Enumerasi & Tampilan Disk (FR-ENUM)
| ID | Kebutuhan |
|---|---|
| FR-ENUM-1 | Menampilkan semua disk fisik: nomor, model, bus (SATA/NVMe/USB/…), ukuran, ukuran sektor logis/fisik (512/512e/4Kn), gaya partisi (GPT/MBR), status (online/offline/read-only). |
| FR-ENUM-2 | Menampilkan semua item layout per disk: offset awal/akhir, ukuran, tipe partisi (GUID/ID MBR), nama GPT, huruf drive, label, filesystem, kapasitas, terpakai, kosong, flag (System/Boot/Active/ESP/MSR/Recovery/Hidden), primary/logical. |
| FR-ENUM-3 | Peta disk grafis proporsional (dengan lebar minimum untuk partisi kecil) yang menunjukkan porsi terpakai. |
| FR-ENUM-4 | Mendeteksi dan menandai kondisi yang **memblokir** operasi: BitLocker/terenkripsi (cek `ConversionStatus`, bukan hanya `ProtectionStatus`), dynamic disk, Storage Spaces, volume dirty, filesystem bukan NTFS (untuk resize), disk read-only, disk offline. |
| FR-ENUM-5 | Mendeteksi kondisi yang perlu **peringatan**: Fast Startup/hibernasi aktif, shadow copy (VSS) ada, pagefile/hiberfil di volume, partisi Recovery terdaftar di WinRE, disk USB/removable. |
| FR-ENUM-6 | Tombol **Refresh** dan deteksi otomatis perubahan disk (hot-plug). |

Sumber data: `IOCTL_DISK_GET_DRIVE_LAYOUT_EX`, `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`, `IOCTL_STORAGE_QUERY_PROPERTY` (device, access alignment), `FindFirstVolumeW`/`GetVolumePathNamesForVolumeNameW`, `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, `GetVolumeInformationW`, `GetDiskFreeSpaceExW`, `FSCTL_GET_NTFS_VOLUME_DATA`, `FSCTL_IS_VOLUME_DIRTY`, WMI `MSFT_Disk`/`MSFT_Partition`/`MSFT_Volume`, WMI `Win32_EncryptableVolume` (`ROOT\CIMV2\Security\MicrosoftVolumeEncryption`).

### 7.2 Shrink (FR-SHR)
| ID | Kebutuhan |
|---|---|
| FR-SHR-1 | User memilih partisi NTFS dan ukuran baru lewat slider atau input angka (MB/GB). |
| FR-SHR-2 | User memilih posisi ruang yang dibebaskan: **kanan** (default), **kiri**, atau **dibagi** (misalnya lewat input "unallocated sebelum/sesudah"). |
| FR-SHR-3 | Aplikasi menghitung **ukuran minimum** dari analisis cluster (`FSCTL_GET_VOLUME_BITMAP` + `FSCTL_GET_RETRIEVAL_POINTERS`), lalu menampilkannya beserta **file penghambat** (misalnya `$MFT`, `pagefile.sys`). Perbandingan dengan `MSFT_Partition.GetSupportedSize` ditampilkan sebagai referensi. |
| FR-SHR-4 | Batas minimum yang lebih kecil tersedia di **mode Pre-OS**, karena pagefile/hiberfil/file terkunci bisa dipindah. UI menunjukkan dua angka: "minimum online" dan "minimum pre-OS". |
| FR-SHR-5 | Ukuran hasil selalu di-**align 1 MiB** (bisa diubah di Settings) dan kelipatan ukuran cluster. |

### 7.3 Extend (FR-EXT)
| ID | Kebutuhan |
|---|---|
| FR-EXT-1 | User memilih partisi NTFS dan ukuran baru. Sumber ruang adalah **unallocated di mana pun pada disk yang sama**. |
| FR-EXT-2 | Jika unallocated tidak bersebelahan, planner **menggeser partisi penghalang** (termasuk non-NTFS, sebagai blok mentah) sampai unallocated bersebelahan dengan target. |
| FR-EXT-3 | Extend ke **kiri** dilakukan dengan menggeser awal partisi target ke kiri (move), lalu memperbesar filesystem. |
| FR-EXT-4 | Ukuran maksimum yang ditampilkan memperhitungkan semua unallocated yang bisa dijangkau, batas MBR (2 TiB per partisi untuk sektor 512 B), dan alignment. |

### 7.4 Merge (FR-MRG)
| ID | Kebutuhan |
|---|---|
| FR-MRG-1 | User memilih **partisi target (NTFS)**, lalu memilih item yang digabung: **satu atau lebih area unallocated** dan/atau **satu partisi NTFS sumber** pada disk yang sama. |
| FR-MRG-2 | **Merge dengan unallocated**: setara dengan Extend multi-sumber. Partisi penghalang digeser otomatis sehingga semua unallocated terpilih bersatu dan bersebelahan dengan target, lalu target diperluas. |
| FR-MRG-3 | **Merge dengan partisi**, alur wajib:<br>1) Validasi: ruang kosong target ≥ data terpakai sumber + margin keamanan (default 5% atau 1 GiB). Kalau kurang, planner menawarkan langkah tambahan (misalnya memperluas target dulu dengan unallocated yang tersedia); kalau tetap kurang, operasi **ditolak** dengan penjelasan.<br>2) Salin seluruh isi sumber ke `Target:\Merged_<Label>` (nama folder bisa diedit; dibuat unik bila sudah ada), mempertahankan ACL, owner, ADS, atribut, timestamp, hardlink, dan reparse point (lewat `BackupRead`/`BackupWrite` dengan `SeBackupPrivilege`/`SeRestorePrivilege`).<br>3) **Verifikasi**: jumlah file, ukuran, dan hash (default: hash penuh; opsi: sampling).<br>4) Hapus partisi sumber.<br>5) Geser partisi penghalang bila ada.<br>6) Perluas target ke ruang bekas sumber (kiri/kanan). |
| FR-MRG-4 | Arah bebas: target boleh di kiri atau kanan sumber, bersebelahan atau tidak. |
| FR-MRG-5 | Partisi **sumber** tidak boleh berupa partisi sistem/boot Windows yang aktif, ESP, MSR, atau Recovery yang terdaftar di WinRE. Partisi **target** boleh partisi sistem (C:). |
| FR-MRG-6 | File di sumber yang tidak bisa disalin (rusak, path terlalu panjang, dsb.) menyebabkan merge **berhenti sebelum penghapusan**. Laporan rinci ditampilkan dan sumber tetap utuh. |
| FR-MRG-7 | Huruf drive sumber dilepas. Shortcut/path yang merujuk ke huruf drive lama tidak diperbaiki (hanya diinformasikan ke user). |

### 7.5 Move (FR-MOV) — fitur pendukung, juga tersedia di dialog Resize/Move
| ID | Kebutuhan |
|---|---|
| FR-MOV-1 | Menggeser partisi apa pun (NTFS maupun non-NTFS) ke kiri/kanan dalam area unallocated yang bersebelahan, tanpa mengubah ukuran. |
| FR-MOV-2 | Salin blok per potongan (default 16 MiB, bisa diatur) memakai I/O unbuffered dan write-through, dengan **arah salin yang benar** saat sumber dan tujuan tumpang tindih (geser kiri: maju dari awal; geser kanan: mundur dari akhir). |
| FR-MOV-3 | Jika jarak geser lebih kecil dari ukuran potongan, potongan yang akan ditimpa **dicadangkan dulu ke journal** sebelum ditulis, agar resume tetap aman. |
| FR-MOV-4 | Verifikasi baca-ulang (hash per potongan) aktif secara default. |
| FR-MOV-5 | *Fixup* wajib setelah move (lihat §9.4). |
| FR-MOV-6 | Planner meminimalkan total byte yang digeser dan **menghindari menggeser ESP/partisi sistem** bila ada alternatif. |

### 7.6 Antrian Operasi & Apply (FR-Q)
| ID | Kebutuhan |
|---|---|
| FR-Q-1 | Semua operasi masuk antrian **pending** dan disimulasikan pada **layout virtual**. Peta disk menampilkan hasil akhir. |
| FR-Q-2 | Undo, redo, hapus satu operasi, dan kosongkan antrian. |
| FR-Q-3 | Dialog **Apply** menampilkan: daftar langkah (primitif), estimasi waktu dan jumlah data yang digeser/disalin, **mode yang diperlukan** (Online atau Pre-OS dengan reboot), semua peringatan, dan checkbox konfirmasi "Saya sudah mem-backup data penting". |
| FR-Q-4 | Sebelum eksekusi, layout disk saat ini dicocokkan dengan **sidik jari layout** saat rencana dibuat (signature/GUID disk, offset, dan ukuran semua partisi). Kalau berbeda, eksekusi dibatalkan. |
| FR-Q-5 | Bila **satu saja** primitif butuh Pre-OS, **seluruh rencana** dijalankan di Pre-OS (bisa diatur: "jalankan bagian online lebih dulu" dimatikan secara default demi konsistensi). |

### 7.7 Eksekusi Online (FR-ON)
| ID | Kebutuhan |
|---|---|
| FR-ON-1 | Dipakai bila semua volume yang terlibat **bisa di-lock** (`FSCTL_LOCK_VOLUME`) saat dibutuhkan, dan bukan volume sistem/boot/pagefile aktif. Shrink/extend ujung kanan pada volume aktif boleh online lewat FSCTL. |
| FR-ON-2 | Tampilan progres per langkah dan total, kecepatan, ETA, serta log langsung. |
| FR-ON-3 | Tombol **Batal** hanya aktif di titik aman (sebelum commit tabel partisi atau di antara potongan move yang bisa di-rollback). |

### 7.8 Eksekusi Pre-OS / WinPE-WinRE (FR-PRE)
| ID | Kebutuhan |
|---|---|
| FR-PRE-1 | Membangun lingkungan pre-OS dari **WinRE lokal** (`winre.wim` di partisi Recovery atau `C:\Windows\System32\Recovery`). Kalau tidak tersedia: (a) pakai **Windows ADK + WinPE add-on** bila terpasang, atau (b) buat **USB bootable**. |
| FR-PRE-2 | Menyuntikkan `pm-runner.exe` + file rencana ke WIM (lewat WIMGAPI/DISM) dan mengatur `winpeshl.ini` supaya runner langsung berjalan. |
| FR-PRE-3 | File staging (WIM, `boot.sdi`, rencana, journal) diletakkan di **volume yang tidak terlibat** dalam rencana. Prioritas: partisi data lain → Recovery yang tidak terlibat → ESP bila cukup → USB. Kalau tidak ada, user diperingatkan bahwa **resume tidak terjamin** dan harus memberi persetujuan eksplisit. |
| FR-PRE-4 | Membuat entri BCD **ramdisk boot** dan menjadikannya **default** selama eksekusi (bukan `bootsequence` satu kali). Tujuannya: bila listrik padam, mesin kembali ke runner, bukan ke Windows yang layoutnya setengah jadi. Setelah sukses, default dikembalikan dan entri dihapus. |
| FR-PRE-5 | Runner berjalan tanpa interaksi: tampilan konsol/teks (bilingual) dengan progres, log, dan instruksi bila gagal. Setelah selesai, otomatis reboot ke Windows. |
| FR-PRE-6 | Di Pre-OS, volume diidentifikasi lewat **nomor disk + GUID partisi/offset**, **tidak pernah lewat huruf drive** (huruf di WinPE berbeda). |
| FR-PRE-7 | Setelah kembali ke Windows, aplikasi menampilkan **laporan hasil** (sukses/gagal, log lengkap) saat dibuka atau lewat notifikasi startup sekali jalan. |

### 7.9 Keamanan Data & Pemulihan (FR-SAFE)
| ID | Kebutuhan |
|---|---|
| FR-SAFE-1 | **Cadangan tabel partisi** sebelum setiap perubahan: sektor MBR, header + entri GPT primer dan cadangan, semua EBR. Disimpan di folder aplikasi dan di volume staging. |
| FR-SAFE-2 | Perintah **Restore partition table** dari cadangan (GUI + CLI). |
| FR-SAFE-3 | **Journal write-ahead** untuk primitif move: status primitif, indeks potongan terakhir yang terverifikasi, dan potongan cadangan untuk kasus overlap. Ditulis dengan `FlushFileBuffers` sebelum lanjut. |
| FR-SAFE-4 | **Resume otomatis** dari journal saat runner/aplikasi mendeteksi rencana yang belum selesai. |
| FR-SAFE-5 | Semua perubahan tabel partisi lewat `IOCTL_DISK_SET_DRIVE_LAYOUT_EX` (Windows menulis GPT primer, cadangan, dan CRC), diikuti `IOCTL_DISK_UPDATE_PROPERTIES`. Menulis tabel partisi mentah (gptman/mbrman) ke disk yang sedang dipakai **dilarang**. |
| FR-SAFE-6 | Sebelum mulai: volume yang terlibat dicek dirty bit dan kondisi NTFS-nya (`chkdsk /scan` read-only online). Volume bermasalah **memblokir** eksekusi. |
| FR-SAFE-7 | Setelah selesai: verifikasi volume bisa di-mount, ukuran filesystem sesuai partisi, `chkdsk /scan` lulus, dan (untuk merge) hasil verifikasi data. |

### 7.10 Pengaturan, Log, Bahasa, Portable & Pelaporan Crash (FR-SET)
| ID | Kebutuhan |
|---|---|
| FR-SET-1 | Bahasa: Indonesia / English. Default mengikuti bahasa OS, bisa diganti tanpa restart bila memungkinkan. |
| FR-SET-2 | Pengaturan: alignment (default 1 MiB), ukuran potongan move, verifikasi baca-ulang, mode hash verifikasi merge, lokasi staging/journal, satuan tampilan (MB/GB, desimal/biner). |
| FR-SET-3 | Log terstruktur per sesi (file berotasi), penampil log di aplikasi, dan tombol "Ekspor laporan diagnosis" (zip log + snapshot layout tersanitasi, tanpa data user). |
| FR-SET-4 | Halaman **About** dengan maskot **CrabbyPart**, tautan repositori/Issues, atribusi **"Made with Slint"** (`AboutSlint`) sesuai Royalty-Free License, plus daftar lisensi pihak ketiga. |
| FR-SET-5 | **Pelaporan crash & bug ke GitHub Issues (`https://github.com/anggavb/crabby-part/issues`)**:<br>1) Tanpa telemetri diam-diam; tidak ada data dikirim otomatis.<br>2) Saat terjadi panic/crash atau kegagalan operasi (Online maupun Pre-OS setelah kembali ke Windows), aplikasi menyimpan berkas laporan tersanitasi secara lokal: versi CrabbyPart, versi/build Windows & arsitektur, jenis operasi & primitif, kode error, pesan panic/backtrace, serta ringkasan layout anonim (**tanpa** nama file user, label sensitif, atau path pribadi).<br>3) Tombol **"Laporkan di GitHub Issues"** menampilkan pratinjau isi laporan, membuat paket `.zip` diagnostik untuk lampiran opsional, menyalin markdown lengkap ke clipboard, lalu membuka browser ke `https://github.com/anggavb/crabby-part/issues/new` dengan `title`, `labels` (mis. `crash`/`bug`), dan `body` *pre-filled* (dipotong aman di bawah batas panjang URL) agar user tinggal meninjau dan menekan submit.<br>4) Menu **"Laporkan Bug / Feedback"** juga tersedia manual dari toolbar/About.<br>5) **Keamanan**: binary freeware closed-source **dilarang** menanamkan Personal Access Token/kredensial GitHub. Jika di masa depan ingin auto-submit tanpa akun GitHub, wajib lewat backend relay terpisah (di luar cakupan v1). |
| FR-SET-6 | **Mode portable**: berjalan tanpa instalasi, tidak membuat layanan latar permanen atau entri uninstall. Konfigurasi, log, dan cadangan tabel disimpan di `./data/` di sebelah `CrabbyPart.exe` bila writable, dengan fallback ke `%LOCALAPPDATA%\CrabbyPart`. Bila dijalankan dari USB/volume yang terlibat operasi, staging Pre-OS tetap mengikuti prioritas FR-PRE-3. |

---

## 8. Model Operasi → Primitif

Planner mengompilasi operasi user menjadi primitif berikut:

| Primitif | Deskripsi | Implementasi |
|---|---|---|
| `ShrinkNtfsEnd(vol, newSize)` | Mengecilkan filesystem dan partisi dari kanan | `FSCTL_SHRINK_VOLUME(ShrinkPrepare)` → relokasi via `FSCTL_MOVE_FILE` → `FSCTL_SHRINK_VOLUME(ShrinkCommit)` → `IOCTL_DISK_GROW_PARTITION` (negatif) / set layout |
| `GrowNtfsEnd(vol, newSize)` | Memperbesar partisi lalu filesystem ke kanan | Set layout / `IOCTL_DISK_GROW_PARTITION` → `FSCTL_EXTEND_VOLUME` |
| `MoveRaw(part, newStart)` | Menggeser partisi tanpa mengubah ukuran | Lock + dismount → salin blok via `\\.\PhysicalDriveN` → set layout → fixup |
| `DeletePartition(part)` | Menghapus entri partisi | Set layout (dengan cadangan tabel) |
| `TransferFiles(src, dstFolder)` | Salin data untuk merge | `BackupRead`/`BackupWrite` + verifikasi hash |
| `Fixup(kind, …)` | Perbaikan referensi pasca-move | Lihat §9.4 |
| `Verify(vol)` | Pemeriksaan pasca-operasi | Mount, ukuran, `chkdsk /scan` |

Operasi turunan:
- **Shrink kiri** = `ShrinkNtfsEnd` → `MoveRaw` ke kanan.
- **Extend kiri** = `MoveRaw` ke kiri → `GrowNtfsEnd`.
- **Extend/Merge unallocated tidak bersebelahan** = serangkaian `MoveRaw` pada partisi penghalang → (opsional) `MoveRaw` target → `GrowNtfsEnd`.
- **Merge partisi** = `TransferFiles` → `Verify` → `DeletePartition` → `MoveRaw`* → `GrowNtfsEnd`/`MoveRaw` target.

```mermaid
flowchart LR
    A["Operasi user (Shrink/Extend/Merge/Move)"] --> B["Planner: layout virtual + validasi"]
    B --> C["Kompilasi ke primitif + urutan optimal"]
    C --> D{"Ada primitif butuh Pre-OS?"}
    D -- Tidak --> E["Executor Online"]
    D -- Ya --> F["Staging WinPE/WinRE + BCD default sementara"]
    F --> G["Reboot -> pm-runner di RAM disk"]
    G --> H["Executor (engine yang sama)"]
    E --> I["Verifikasi + laporan"]
    H --> I
```

---

## 9. Arsitektur Teknis

### 9.1 Workspace Cargo
| Crate | Tipe | Tanggung jawab |
|---|---|---|
| `pm-model` | lib | Tipe inti: Disk, Partition, Region, satuan, alignment, sidik jari layout. Murni, tanpa I/O |
| `pm-planner` | lib | Antrian operasi, simulasi layout virtual, validasi aturan, kompilasi ke primitif, pemilihan mode, optimasi urutan move |
| `pm-platform` | lib | Wrapper Win32/WMI aman di atas `unsafe`: enumerasi, handle disk/volume, lock/dismount, FSCTL/IOCTL, privilege, BitLocker, BCD, registry offline |
| `pm-engine` | lib | Executor primitif: mover blok, relokator NTFS (via FSCTL), transfer file, journal, cadangan/restore tabel, fixup, verifikasi. **Dipakai online dan di Pre-OS** |
| `pm-preos` | lib | Staging WinPE/WinRE: deteksi WinRE, modifikasi WIM, entri BCD ramdisk, serah-terima rencana dan hasil |
| `pm-runner` | bin | Program di WinPE: muat rencana → jalankan `pm-engine` → UI konsol → reboot |
| `pm-cli` | bin | CLI untuk pengembangan, pengujian otomatis, dan pemulihan (restore tabel, lihat journal) |
| `pm-gui` | bin | Aplikasi Slint utama |

### 9.2 Teknologi
| Kebutuhan | Pilihan |
|---|---|
| Bahasa / toolchain | Rust stable, target `x86_64-pc-windows-msvc` |
| Win32 API | `windows` (windows-rs), fitur `Win32_System_Ioctl`, `Win32_Storage_FileSystem`, `Win32_System_IO`, `Win32_Foundation`, `Win32_Security`, `Win32_System_Registry`, `Win32_Storage_Vhd` (untuk tes) |
| WMI | `wmi` + `serde` |
| Parsing GPT/MBR (analisis, validasi, cadangan) | `gptman`, `mbrman`, khusus **read-only** pada disk yang sedang dipakai |
| Analisis NTFS read-only (opsional, untuk diagnosis) | `ntfs` |
| GUI | `slint` + `slint-build`, i18n lewat `@tr()` + gettext (`.po`) dengan *bundled translations* |
| Manifest admin & ikon | `embed-manifest` (`requireAdministrator`, DPI-aware, `longPathAware`) + penyematan `public/CrabbyPart.ico` sebagai ikon `.exe` (`embed-resource` / `winresource`) |
| Serialisasi rencana/journal | `serde` + JSON (rencana, versioned) / format biner ringkas untuk journal |
| Hash verifikasi | `blake3` atau `xxhash` |
| Error, log & crash report | `thiserror`, `anyhow` (di bin), `tracing` + `tracing-appender`, `std::panic::set_hook` + pembuka URL `ShellExecuteW` / crate `open` untuk alur GitHub Issues |
| Kepatuhan lisensi dependensi | `cargo-deny` (hanya lisensi yang kompatibel dengan distribusi closed-source) |

### 9.3 Prinsip desain
- Semua `unsafe` terisolasi di `pm-platform` dengan API aman dan tes.
- `pm-model` dan `pm-planner` **100% deterministik dan bisa dites tanpa disk** (property-based testing).
- GUI tidak pernah memanggil Win32 langsung. GUI berkomunikasi dengan engine lewat channel/thread worker, sehingga UI tidak membeku.
- Satu engine yang sama untuk online dan pre-OS.

### 9.4 Fixup pasca-move
| Kondisi | Fixup |
|---|---|
| Partisi NTFS berpindah offset | Perbarui field **HiddenSectors** (offset `0x1C`) di boot sector primer dan cadangan (sektor terakhir volume) |
| Disk MBR, partisi berisi Windows/boot berpindah | Perbarui elemen device di **BCD** (MBR merujuk via signature + offset) |
| Disk MBR, partisi berhuruf drive berpindah | Perbarui `HKLM\SYSTEM\MountedDevices` di hive SYSTEM offline (signature + offset) supaya huruf drive tetap |
| Partisi Recovery/WinRE berpindah | Online: `reagentc /disable` sebelum, `reagentc /enable` sesudah. Pre-OS: perbarui `ReAgent.xml` lalu verifikasi `reagentc /info` saat kembali ke Windows |
| **ESP** berpindah (GPT/UEFI) | Jalankan `bcdboot <WinDir> /s <ESP> /f UEFI` untuk memperbarui file boot dan entri NVRAM firmware (device path UEFI memuat LBA awal + ukuran) |
| Partisi aktif MBR berpindah | Pastikan flag active dan boot code VBR tetap valid |
| Disk GPT | GUID partisi tidak berubah, sehingga BCD dan MountedDevices umumnya tidak perlu diubah (tetap diverifikasi) |

### 9.5 Privilege
Aplikasi berjalan sebagai Administrator (manifest) dan mengaktifkan `SeBackupPrivilege`, `SeRestorePrivilege`, `SeManageVolumePrivilege`, serta `SeSystemEnvironmentPrivilege` (untuk NVRAM bila perlu).

---

## 10. UX & Antarmuka (Slint)

### 10.0 Identitas Visual & Gaya Bahasa (**CrabbyPart**)
- **Nuansa & gaya**: ramah, santai, dan menggemaskan — terasa ringan digunakan dan tidak mengintimidasi seperti utilitas disk klasik.
- **Maskot & ikon**: karakter kepiting tersenyum memeluk dua balok penyimpanan (drive) dengan warna berbeda (`public/CrabbyPart.ico`), dipakai pada ikon executable, title bar, taskbar, splash/empty state, dan halaman About.
- **Elemen visual GUI**:
  - Warna peta disk mengambil aksen hangat & cerah yang serasi dengan kedua balok pada ikon maskot, namun tetap menjaga kontras tinggi dan mudah dibedakan (warna selalu disertai label teks/ikon, tidak bergantung pada warna saja).
  - Sudut membulat lembut, spasi lega, dan variasi ilustrasi/ikon kecil maskot pada keadaan tertentu (*siap/senang*, *bekerja*, *hati-hati/peringatan*, *gagal/error*).
  - **Nada teks (ID & EN)**: ramah dan santai pada status normal, panduan, dan pesan sukses; namun **lugas, tenang, dan tegas** pada peringatan berisiko tinggi (Apply, move partisi sistem/ESP, konfirmasi backup, BitLocker, atau error).

### 10.1 Layar utama
- **Panel kiri**: daftar disk.
- **Atas**: toolbar — *Shrink*, *Extend*, *Merge*, *Move/Resize*, *Undo*, *Redo*, *Apply*, *Refresh*, serta akses cepat *Pengaturan / About / Laporkan Bug*.
- **Tengah**: peta disk grafis per disk (blok proporsional, warna per filesystem, bar penggunaan). Bisa diklik untuk memilih item.
- **Bawah**: tabel partisi (huruf, label, FS, kapasitas, terpakai, kosong, tipe, status, flag).
- **Panel kanan / bawah**: **Pending Operations** dengan ringkasan dan indikator mode (Online / Butuh reboot).

### 10.2 Dialog
| Dialog | Isi |
|---|---|
| **Move/Resize** | Bar interaktif dengan pegangan kiri/kanan (resize) dan seret blok (move); input angka: unallocated sebelum, ukuran, unallocated sesudah; menampilkan min/max (online vs pre-OS) dan file penghambat |
| **Shrink** | Versi sederhana Move/Resize: ukuran baru + pilihan posisi ruang kosong |
| **Extend** | Pilih ukuran baru; sumber unallocated ditandai di peta; partisi yang akan digeser otomatis ditandai |
| **Merge** | Pilih target → checklist item (unallocated/partisi) → pratinjau layout akhir + nama folder tujuan + kecukupan ruang |
| **Apply** | Langkah, estimasi, mode, peringatan, checkbox konfirmasi backup |
| **Progres** | Progres langkah dan total, kecepatan, ETA, log; tombol Batal hanya aktif di titik aman |
| **Laporan hasil** | Ringkasan sukses/gagal + tautan log + tombol **"Laporkan di GitHub Issues"** bila gagal |
| **Crash / Bug Report** | Pratinjau laporan tersanitasi, tombol ekspor `.zip` diagnostik, salin ke clipboard, dan buka form GitHub Issues |

### 10.3 Prinsip UX
- Tidak ada perubahan disk sebelum **Apply**.
- Peringatan merah tegas untuk operasi berisiko tinggi (move partisi sistem/ESP, disk MBR dengan BCD), meski nuansa umum aplikasi ramah dan santai.
- Semua string melalui `@tr()`, tidak ada string hard-coded.
- Mendukung DPI tinggi dan navigasi keyboard.

---

## 11. Kebutuhan Non-Fungsional

| ID | Kebutuhan |
|---|---|
| NFR-1 Keandalan | 0 kehilangan data pada seluruh matriks uji (§12), termasuk simulasi listrik padam saat move |
| NFR-2 Kinerja | Throughput move ≥ 80% kecepatan baca/tulis sekuensial disk; enumerasi < 2 detik untuk ≤ 8 disk; UI tetap responsif (≥ 30 fps) selama operasi |
| NFR-3 Kompatibilitas | Windows 10 1809+ / 11 x64; sektor 512, 512e, 4Kn; NVMe, SATA, USB |
| NFR-4 Ukuran | `CrabbyPart.exe` portable ≤ 30 MB (atau ≤ 40 MB bila membundel/menanamkan `pm-runner.exe`); `pm-runner.exe` ≤ 10 MB |
| NFR-5 Keamanan | Elevasi hanya via manifest; tidak ada layanan latar permanen; file rencana ditandatangani HMAC lokal agar tidak bisa dimodifikasi pihak lain sebelum dieksekusi runner; **tidak ada token/kredensial GitHub atau API secret** yang ditanam di binary |
| NFR-6 Observabilitas | Setiap primitif tercatat (mulai, parameter, hasil, durasi); log & laporan crash tersanitasi (GitHub Issues opt-in) tidak memuat isi file user atau data pribadi |
| NFR-7 Lokalisasi | 100% string tersedia dalam ID dan EN |
| NFR-8 Lisensi | Memenuhi Slint Royalty-Free License (atribusi); semua dependensi lolos `cargo-deny` |

---

## 12. Strategi Pengujian

| Level | Isi |
|---|---|
| Unit | `pm-model`, `pm-planner`: alignment, batas MBR/GPT, simulasi layout, kompilasi primitif, urutan move. Property-based (`proptest`): layout hasil tidak pernah tumpang tindih dan data tidak pernah ditimpa sebelum disalin |
| Integrasi (VHDX) | Membuat dan meng-attach VHDX otomatis (`CreateVirtualDisk`/`AttachVirtualDisk`). Isi dengan data uji + manifest hash, jalankan operasi, lalu verifikasi semua hash. **Tidak pernah dijalankan pada disk fisik di CI** |
| Simulasi gangguan | Proses engine di-kill pada potongan acak saat move, lalu resume dan verifikasi. Di VM, hard reset saat Pre-OS |
| Sistem (VM Hyper-V) | Win10 & Win11, BIOS/MBR dan UEFI/GPT: extend C: melewati Recovery, merge D: ke C:, shrink C: di pre-OS, move ESP, partisi logical MBR |
| Matriks | Gaya partisi (GPT/MBR) × sektor (512/4Kn) × posisi (kiri/kanan/tidak bersebelahan) × online/pre-OS × ukuran data (kosong/penuh 90%) |
| Manual | Uji pada perangkat fisik cadangan sebelum rilis |

---

## 13. Roadmap & Milestone

| Milestone | Isi | Kriteria selesai |
|---|---|---|
| **M0 — Fondasi** | Workspace, CI (build, clippy, test, cargo-deny), manifest admin + ikon `CrabbyPart.ico`, logging, panic/crash report hook (ke GitHub Issues), kerangka Slint bertema CrabbyPart + i18n | Build dan tes hijau; app tampil dengan identitas visual CrabbyPart & dua bahasa |
| **M1 — Enumerasi (read-only)** | FR-ENUM lengkap, peta disk, tabel, deteksi blokir/peringatan | Data sesuai Disk Management di ≥ 5 konfigurasi |
| **M2 — Planner** | Antrian, layout virtual, validasi, kompilasi primitif, dialog-dialog (tanpa eksekusi) | Semua skenario US1–US5 bisa direncanakan dan dipratinjau |
| **M3 — Shrink/Extend online** | `ShrinkNtfsEnd`, `GrowNtfsEnd`, relokator FSCTL, cadangan tabel, verifikasi | Lulus matriks VHDX untuk partisi data |
| **M4 — Move engine** | `MoveRaw`, journal, resume, fixup HiddenSectors, shrink/extend sisi kiri | Lulus uji gangguan di VHDX |
| **M5 — Merge** | Merge unallocated (tidak bersebelahan) + merge partisi (`TransferFiles`) | US3 & US4 lulus di VHDX |
| **M6 — Pre-OS** | Staging WinRE/WinPE, BCD default sementara, runner, fixup BCD/MountedDevices/WinRE/ESP, laporan hasil | US2 & US3 untuk C: lulus di VM BIOS dan UEFI, termasuk hard reset |
| **M7 — Rilis v1** | Hardening, uji fisik, dokumentasi user, paket distribusi **portable** (unsigned) + SHA-256 checksum, evaluasi ulang OV / Azure Artifact Signing untuk rilis publik luas | Checklist rilis terpenuhi |

---

## 14. Risiko & Mitigasi

| Risiko | Dampak | Mitigasi |
|---|---|---|
| Listrik padam saat move | Data rusak | Journal write-ahead, cadangan potongan overlap, BCD default ke runner, staging di volume yang tidak terlibat |
| Metadata NTFS tidak bisa dipindah oleh `FSCTL_MOVE_FILE` | Batas shrink kurang optimal | Tampilkan penghambat; manfaatkan pre-OS; penulis NTFS sendiri dijadwalkan v2 |
| Windows gagal boot setelah move partisi sistem/ESP | Sistem tidak bisa boot | Fixup BCD/ESP/MountedDevices, hindari move ESP bila bisa, verifikasi, panduan pemulihan (bcdboot dari WinRE) |
| WinRE tidak ada/dinonaktifkan | Pre-OS tidak tersedia | Fallback ADK WinPE atau USB bootable |
| Device Encryption Windows 11 tidak terdeteksi | Kerusakan volume terenkripsi | Cek `ConversionStatus`/`EncryptionPercentage`, bukan hanya status proteksi |
| Antivirus/EDR memblokir akses disk mentah / SmartScreen | Operasi gagal / pengguna ragu menjalankan `.exe` | Pesan error jelas; rilis awal menyertakan checksum SHA-256; dokumentasi pengecualian; evaluasi OV atau Azure Artifact Signing sebelum rilis publik luas (catatan: EV tidak lagi memberi reputasi SmartScreen instan) |
| Fast Startup/hibernasi | Volume tampak "in use"/dirty | Deteksi; minta dimatikan atau shutdown penuh sebelum operasi |
| Perubahan layout oleh proses lain di antara rencana dan eksekusi | Rencana tidak valid | Sidik jari layout (FR-Q-4) |
| Kebocoran data pribadi / token lewat pelaporan bug GitHub Issues | Risiko privasi atau penyalahgunaan repo | Tanpa embedded token; sanitasi otomatis log/snapshot; pratinjau wajib sebelum user membuka/mengirim issue |
| Lisensi Slint | Pelanggaran lisensi | Atribusi di About + situs; review lisensi saat rilis |

---

## 15. Metrik Keberhasilan v1
- 0 laporan kehilangan data pada uji internal dan beta.
- ≥ 95% operasi pada matriks uji sukses pada percobaan pertama.
- Waktu dari buka aplikasi sampai Apply untuk skenario "extend C: melewati Recovery" ≤ 2 menit bagi pengguna baru.

---

## 16. Status Keputusan Pra-Rilis (semua sudah diputuskan)
1. ~~Nama produk final dan ikon~~ → **Diputuskan**: **CrabbyPart** (`public/CrabbyPart.ico`, D13).
2. ~~Bentuk distribusi~~ → **Diputuskan**: **Portable** terlebih dahulu (D14).
3. ~~Sertifikat code signing (OV/EV)~~ → **Diputuskan**: **Unsigned** untuk pengembangan & rilis awal + publikasi checksum **SHA-256**, dengan evaluasi **OV** atau **Azure Artifact Signing** menjelang rilis publik luas (D16).
4. ~~Telemetri / crash report~~ → **Diputuskan**: tidak ada telemetri otomatis; crash/bug report opt-in diarahkan ke GitHub Issues `https://github.com/anggavb/crabby-part/issues` (D15, FR-SET-5).

*Catatan teknis kecil untuk diputuskan saat implementasi M0/M6:*
- Apakah `pm-runner.exe` ditanam di dalam satu berkas `CrabbyPart.exe` (single-file portable) atau dikirim berdampingan dalam satu folder/`.zip` portable.
- Pastikan repositori `anggavb/crabby-part` (Issues) dapat diakses publik bila ingin pengguna akhir langsung mengirimkan laporan bug/crash.

---

## 17. Referensi
- Microsoft Learn: `FSCTL_SHRINK_VOLUME`, `SHRINK_VOLUME_INFORMATION`, `FSCTL_EXTEND_VOLUME`, `IOCTL_DISK_GROW_PARTITION` / `DISK_GROW_PARTITION`, `IOCTL_DISK_GET/SET_DRIVE_LAYOUT_EX`, `IOCTL_DISK_UPDATE_PROPERTIES`, `FSCTL_LOCK_VOLUME`, `FSCTL_DISMOUNT_VOLUME`, `FSCTL_GET_VOLUME_BITMAP`, `FSCTL_GET_RETRIEVAL_POINTERS`, `FSCTL_MOVE_FILE`, *Defragmenting Files*.
- Microsoft Learn: Windows Storage Management API — `MSFT_Partition` (`Resize`, `GetSupportedSize`), `MSFT_Disk`, `MSFT_Volume`; catatan deprecation VDS.
- Microsoft Learn: WinPE/WinRE, `winpeshl.ini`, BCD ramdisk boot, `bcdboot`, `reagentc`, `Win32_EncryptableVolume`.
- GitHub: `microsoft/windows-rs`, `ohadravid/wmi-rs`, `rust-disk-partition-management/gptman` & `mbrman`, `ColinFinck/ntfs`, `slint-ui/slint`, `pbatard/rufus` (`src/drive.c` — pola lock/dismount/set layout), `tuxera/ntfs-3g` (`ntfsprogs/ntfsresize.c` — algoritma relokasi), GParted (algoritma move blok).
- Forum: SuperUser, ElevenForum, Reddit r/WindowsHelp (kasus Recovery menghalangi extend C:, BitLocker & resize), dokumentasi AOMEI/MiniTool (konsep PreOS mode).
