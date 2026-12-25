# Rincian Fitur & Menu — CrabbyPart

| Item | Nilai |
|---|---|
| Sumber spesifikasi | [PRD.md](./PRD.md) v1.0 (final) |
| Produk | **CrabbyPart** (Windows 10 1809+ / Windows 11, x64) |
| Antarmuka | Slint (Indonesia & English, `@tr()`) |
| Distribusi v1 | Portable (`.exe`, tanpa installer) |
| Repositori & Issues | https://github.com/anggavb/crabby-part/issues |

Dokumen ini memecah `PRD.md` menjadi daftar **layar, menu, dialog, fitur inti, serta komponen non-GUI** yang konkret sebagai acuan desain UI dan implementasi tiap milestone (`M0`–`M7`).

---

## 1. Peta Navigasi, Layar & Menu

```mermaid
flowchart TD
    Main["Layar Utama CrabbyPart"]
    Main --> DiskList["Panel Kiri: Daftar Disk"]
    Main --> DiskMap["Area Tengah: Peta Disk Grafis"]
    Main --> PartTable["Area Bawah: Tabel Partisi"]
    Main --> Queue["Panel Pending Operations"]

    Main --> Toolbar["Toolbar & Menu Utama"]
    Toolbar --> DShrink["Dialog Shrink"]
    Toolbar --> DExtend["Dialog Extend"]
    Toolbar --> DMerge["Dialog Merge"]
    Toolbar --> DMove["Dialog Move/Resize"]
    Toolbar --> DApply["Dialog Apply"]
    Toolbar --> DSettings["Menu Pengaturan"]
    Toolbar --> DLogs["Penampil Log & Ekspor Diagnosis"]
    Toolbar --> DRestore["Restore Tabel Partisi"]
    Toolbar --> DBug["Laporkan Bug / Feedback"]
    Toolbar --> DAbout["Halaman About"]

    DApply --> DProgress["Dialog Progres (Mode Online)"]
    DApply --> Staging["Staging WinPE/WinRE + Reboot"]
    Staging --> Runner["pm-runner (Konsol Pre-OS)"]
    DProgress --> DResult["Laporan Hasil"]
    Runner --> DResult

    DResult -.-> DCrash["Dialog Crash / Bug Report"]
    Main -.-> DCrash
    DCrash --> GHIssue["GitHub Issues (pre-filled URL)"]
```

---

## 2. Ringkasan Matriks Fitur

| ID | Fitur / Modul | Lokasi UI | Acuan PRD | Milestone | Mode Eksekusi |
|---|---|---|---|---|---|
| F-01 | Enumerasi & Inspeksi Disk/Partisi | Panel Kiri, Peta Disk, Tabel | FR-ENUM-1..6 | M1 | Read-only |
| F-02 | Shrink Partisi NTFS | Toolbar / Klik-kanan → Dialog Shrink | FR-SHR-1..5 | M3 (kanan), M4 (kiri) | Online / Pre-OS |
| F-03 | Extend Partisi NTFS | Toolbar / Klik-kanan → Dialog Extend | FR-EXT-1..4 | M3 (kanan), M4–M5 (kiri/terhalang) | Online / Pre-OS |
| F-04 | Merge Unallocated & Partisi NTFS | Toolbar / Klik-kanan → Dialog Merge | FR-MRG-1..7 | M5 | Online / Pre-OS |
| F-05 | Move / Resize Interaktif | Toolbar / Klik-kanan → Dialog Move/Resize | FR-MOV-1..6 | M4 | Online / Pre-OS |
| F-06 | Antrian Operasi, Pratinjau Virtual & Apply | Panel Pending + Dialog Apply | FR-Q-1..5 | M2 | Simulasi lokal |
| F-07 | Eksekutor Online & Progres | Dialog Progres | FR-ON-1..3 | M3–M5 | Online |
| F-08 | Eksekutor Pre-OS (WinPE/WinRE) | Staging → Reboot → `pm-runner` | FR-PRE-1..7 | M6 | Pre-OS (RAM disk) |
| F-09 | Keamanan Data, Cadangan, Journal & Fixup | Otomatis + Menu Restore Tabel + CLI | FR-SAFE-1..7, §9.4 | M3–M6 | Online / Pre-OS |
| F-10 | Pengaturan Aplikasi | Menu Pengaturan | FR-SET-1..2 | M0, M2+ | Lokal |
| F-11 | Penampil Log & Ekspor Diagnosis | Menu Log / Laporan Hasil | FR-SET-3 | M0–M1 | Lokal |
| F-12 | Pelaporan Crash & Bug ke GitHub Issues | Toolbar / About / Laporan Hasil / Panic | FR-SET-5 | M0, M6 | Lokal + Browser |
| F-13 | Halaman About & Atribusi | Menu About | FR-SET-4 | M0 | Lokal |
| F-14 | Mode Portable | Perilaku runtime aplikasi | FR-SET-6 | M0, M7 | Lokal |
| F-15 | Runner Pre-OS (`pm-runner.exe`) | Konsol teks saat boot WinPE/WinRE | FR-PRE-5..6 | M6 | Pre-OS |
| F-16 | CLI Pengembangan & Pemulihan (`pm-cli`) | Terminal (Administrator) | FR-SAFE-2, §9.1 | M1–M6 | Online / Pre-OS |

---

## 3. Rincian Layar & Menu Utama

### 3.1 Identitas Visual & Gaya Bahasa (CrabbyPart)
- **Ikon & maskot**: kepiting tersenyum memeluk dua balok penyimpanan berbeda warna (`public/CrabbyPart.ico`) pada ikon `.exe`, *title bar*, taskbar, *empty state*, dan halaman About.
- **Nuansa**: ramah, santai, menggemaskan (sudut membulat lembut, spasi lega, aksen warna hangat & cerah yang tetap kontras tinggi).
- **Variasi ekspresi kecil maskot**: *siap/senang*, *bekerja*, *hati-hati/peringatan*, *gagal/error* (ringkas, tidak menutupi peta disk).
- **Aksesibilitas warna**: setiap blok partisi di peta disk dibedakan dengan kombinasi **warna + label teks/ikon** (aman bagi pengguna buta warna).
- **Nada teks (ID & EN)**: santai dan ramah untuk panduan/status normal; **lugas, tenang, dan tegas** untuk peringatan berisiko tinggi (Apply, move partisi sistem/ESP, backup, BitLocker, error).
- **Standar UI**: mendukung DPI tinggi, navigasi keyboard, dan semua teks melalui `@tr()` (tanpa string *hard-coded*).

### 3.2 Toolbar & Menu Atas
| Tombol / Menu | Perilaku | Kondisi Aktif / Nonaktif |
|---|---|---|
| **Shrink** | Membuka Dialog Shrink untuk partisi terpilih | Aktif hanya untuk partisi NTFS tanpa status pemblokir |
| **Extend** | Membuka Dialog Extend untuk partisi terpilih | Aktif untuk partisi NTFS tanpa pemblokir & masih ada unallocated yang dapat dijangkau di disk yang sama |
| **Merge** | Membuka Dialog Merge dengan partisi terpilih sebagai target awal | Aktif untuk partisi NTFS tanpa pemblokir |
| **Move/Resize** | Membuka Dialog Move/Resize gabungan | Aktif untuk partisi NTFS (move + resize) atau non-NTFS (move saja, bila ada unallocated bersebelahan/bisa dicapai) |
| **Undo** | Membatalkan operasi terakhir di antrian *pending* | Aktif bila riwayat antrian > 0 |
| **Redo** | Mengembalikan operasi yang baru di-Undo | Aktif bila ada operasi di stack redo |
| **Apply** | Membuka Dialog Apply untuk meninjau rencana & memulai eksekusi (menampilkan badge jumlah operasi + indikator mode *Online* / *Reboot*) | Aktif bila ada ≥ 1 operasi valid di antrian |
| **Refresh** | Membaca ulang seluruh disk, partisi, volume, dan status keamanan | Nonaktif saat operasi sedang berjalan (peringatkan bila ada antrian *pending* sebelum reset layout virtual) |
| **Menu / Akses Cepat** | **Pengaturan**, **Log & Diagnosis**, **Restore Tabel Partisi**, **Laporkan Bug**, **About** | Selalu aktif (kecuali aksi modifikasi saat eksekusi berjalan) |

### 3.3 Panel Kiri — Daftar Disk
Menampilkan setiap disk fisik yang terdeteksi (FR-ENUM-1):
- Nomor disk (`Disk 0`, `Disk 1`, …) dan model perangkat.
- Tipe bus (`NVMe`, `SATA`, `USB`, dll.).
- Kapasitas total & ukuran sektor logis/fisik (`512`, `512e`, `4Kn`).
- Gaya partisi (`GPT` / `MBR`).
- Status disk: `Online`, `Offline`, `Read-only`, `Dynamic (LDM)`, atau `Storage Spaces` (diberi badge bila terblokir).
- Memperbarui otomatis saat terjadi perubahan perangkat (*hot-plug*, FR-ENUM-6).

### 3.4 Area Tengah — Peta Disk Grafis
- Menampilkan semua *item layout* pada disk terpilih secara **proporsional** dengan **lebar minimum** agar partisi kecil (mis. MSR, ESP, Recovery) tetap mudah dilihat dan diklik (FR-ENUM-3).
- Tiap blok menampilkan: huruf drive / nama tipe, ukuran, *bar* porsi terpakai vs kosong, warna per filesystem/status, dan ikon indikator blokir/peringatan bila ada.
- Jika ada operasi *pending*, peta disk menampilkan **hasil akhir simulasi (layout virtual)** dengan penanda perubahan (FR-Q-1).
- Mengklik blok langsung menyinkronkan pilihan pada Tabel Partisi dan status tombol Toolbar.

### 3.5 Area Bawah — Tabel Partisi
Kolom yang ditampilkan (FR-ENUM-2):
- Huruf drive / mount path (atau `-` bila tidak bermount)
- Label volume / nama GPT
- Filesystem (`NTFS`, `FAT32`, `exFAT`, `ReFS`, `RAW`, `Unallocated`, dsb.)
- Kapasitas, Terpakai, Kosong (mengikuti satuan di Pengaturan)
- Tipe partisi (GUID GPT / ID MBR) & skema (`Primary` / `Logical` / `Extended`)
- Offset awal – akhir (sektor/byte untuk detail teknis)
- Flag (`System`, `Boot`, `Active`, `ESP`, `MSR`, `Recovery`, `Hidden`)
- Status validasi: ikon **blokir** atau **peringatan** dengan tooltip alasan yang jelas

**Menu konteks klik-kanan** pada blok peta disk atau baris tabel:
- *Shrink*, *Extend*, *Merge*, *Move/Resize* (sesuai kelayakan partisi)
- *Lihat Detail & File Penghambat* (menampilkan detail offset/GUID/status BitLocker/hasil analisis cluster bila NTFS)

### 3.6 Panel Kanan / Bawah — Pending Operations
- Daftar berurutan operasi yang sudah direncanakan user (mis. *"Shrink D: menjadi 120 GB"*, *"Extend C: +30 GB"*).
- Ringkasan jumlah byte yang akan disalin/digeser dan **indikator mode eksekusi** (*Online* atau *Butuh reboot ke Pre-OS*).
- Aksi per item: **Hapus satu operasi** (dan hitung ulang validasi antrian berikutnya).
- Aksi global: **Undo**, **Redo**, **Kosongkan antrian** (FR-Q-2).

---

## 4. Rincian Fitur & Dialog Operasi

### F-01 — Deteksi, Validasi, Blokir & Peringatan
- **Sumber data** (FR-ENUM): `IOCTL_DISK_GET_DRIVE_LAYOUT_EX`, `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`, `IOCTL_STORAGE_QUERY_PROPERTY`, `FindFirstVolumeW`/`GetVolumePathNamesForVolumeNameW`, `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, `GetVolumeInformationW`, `GetDiskFreeSpaceExW`, `FSCTL_GET_NTFS_VOLUME_DATA`, `FSCTL_IS_VOLUME_DIRTY`, WMI `MSFT_Disk`/`MSFT_Partition`/`MSFT_Volume`, WMI `Win32_EncryptableVolume`.
- **Kondisi pemblokir (FR-ENUM-4)** — mencegah operasi dijalankan dan menjelaskan alasannya:
  - Volume **BitLocker / Device Encryption** (memeriksa `ConversionStatus` & `EncryptionPercentage`, bukan hanya `ProtectionStatus`) → minta user decrypt dulu (D8).
  - **Dynamic disk (LDM)** dan **Storage Spaces**.
  - Volume **dirty** / error NTFS (diverifikasi ulang dengan `chkdsk /scan` sebelum eksekusi).
  - Filesystem **selain NTFS** untuk aksi resize/shrink/extend/merge (masih boleh di-*move* mentah).
  - Disk **read-only** atau **offline**.
- **Kondisi peringatan (FR-ENUM-5)** — operasi tetap boleh direncanakan, peringatan ditampilkan jelas di dialog operasi & Apply:
  - Fast Startup / hibernasi aktif.
  - Shadow copy (VSS) ada (berisiko ikut terhapus saat shrink).
  - `pagefile.sys` / `hiberfil.sys` berada pada volume target.
  - Partisi Recovery terdaftar di WinRE.
  - Disk USB / removable.

### F-02 — Shrink Partisi NTFS (`Shrink`)
- **Dialog Shrink** (versi ringkas dari Move/Resize):
  - Pilihan ukuran baru lewat **slider** dan **input angka** (MB/GB).
  - Pilihan posisi ruang kosong yang dibebaskan: **Kanan** (default), **Kiri**, atau **Dibagi** (*unallocated sebelum / sesudah*).
  - Menampilkan dua batas ukuran minimum (FR-SHR-3..4):
    - **Minimum Online**: dihitung dari analisis cluster (`FSCTL_GET_VOLUME_BITMAP` + `FSCTL_GET_RETRIEVAL_POINTERS`), lengkap dengan perbandingan referensi `MSFT_Partition.GetSupportedSize`.
    - **Minimum Pre-OS**: lebih kecil bila sebelumnya tertahan file terkunci seperti `pagefile.sys`/`hiberfil.sys`.
  - Daftar **file penghambat** yang membatasi shrink (mis. `$MFT`, `pagefile.sys`, `$UsnJrnl`).
  - Penyelarasan otomatis ke **alignment 1 MiB** (mengikuti Pengaturan) dan kelipatan ukuran cluster.
- **Perilaku kompilasi**:
  - Shrink kanan → `ShrinkNtfsEnd` (bisa Online bila bukan file sistem yang terkunci).
  - Shrink kiri / dibagi → `ShrinkNtfsEnd` + `MoveRaw` ke kanan (umumnya memicu Pre-OS untuk volume sistem).
- **Keluaran**: operasi ditambahkan ke antrian *pending*, tidak langsung menulis ke disk.

### F-03 — Extend Partisi NTFS (`Extend`)
- **Dialog Extend**:
  - Slider / input ukuran baru hingga ukuran maksimum yang bisa dijangkau.
  - Peta pratinjau menandai area **unallocated sumber** (boleh di kanan, kiri, atau **tidak bersebelahan** di mana pun pada disk yang sama).
  - Daftar partisi penghalang yang akan **digeser otomatis** (termasuk partisi non-NTFS sebagai blok mentah, mis. Recovery di kanan C:).
  - Peringatan khusus bila pergeseran melibatkan partisi berisiko tinggi (ESP, Recovery aktif, atau partisi pada disk MBR).
  - Batas maksimum otomatis menghitung: total unallocated yang dapat dijangkau, alignment, dan batas **2 TiB per partisi pada MBR sektor 512 B**.
- **Perilaku kompilasi**:
  - Unallocated tepat di kanan → `GrowNtfsEnd`.
  - Unallocated di kiri → `MoveRaw` target ke kiri + `GrowNtfsEnd`.
  - Unallocated terhalang → serangkaian `MoveRaw` partisi penghalang (dioptimalkan agar total byte yang digeser minimal & menghindari move ESP bila ada alternatif) → `GrowNtfsEnd`.

### F-04 — Merge (`Merge`)
- **Dialog Merge**:
  1. Memilih **partisi target (NTFS)** — boleh partisi sistem (`C:`).
  2. *Checklist* item pada disk yang sama untuk digabung: **satu atau lebih area unallocated** dan/atau **satu partisi NTFS sumber**.
  3. Bila ada partisi sumber:
     - Validasi kelayakan: sumber **tidak boleh** berupa partisi sistem/boot Windows aktif, ESP, MSR, atau Recovery yang terdaftar di WinRE.
     - Validasi ruang: `ruang kosong target >= data terpakai sumber + margin keamanan` (default **5%** atau **1 GiB**). Bila kurang, tawarkan penambahan langkah memperluas target dulu dengan unallocated yang tersedia; bila tetap kurang, tolak dengan penjelasan.
     - Input **nama folder tujuan** (default: `Target:\Merged_<Label>`, otomatis dibuat unik jika nama sudah ada).
     - Info bahwa huruf drive sumber akan dilepas dan shortcut/path yang merujuk ke huruf lama tidak diubah otomatis.
  4. Pratinjau layout akhir, penanda partisi yang akan digeser, estimasi data disalin & digeser.
- **Alur eksekusi wajib**:
  - *Merge unallocated saja*: sama dengan Extend multi-sumber (geser penghalang → `GrowNtfsEnd`).
  - *Merge partisi*: `TransferFiles` (`BackupRead`/`BackupWrite` dengan `SeBackupPrivilege`/`SeRestorePrivilege`, menjaga ACL, owner, ADS, atribut, timestamp, hardlink, reparse point) → `Verify` (jumlah file, ukuran, hash penuh default / opsi sampling) → berhenti & biarkan sumber utuh jika ada satu file pun gagal disalin/diverifikasi → `DeletePartition` sumber → `MoveRaw` penghalang bila ada → `MoveRaw`/`GrowNtfsEnd` target.
- Arah bebas (target boleh di kiri maupun kanan sumber, bersebelahan atau tidak).

### F-05 — Move / Resize Interaktif (`Move/Resize`)
- **Dialog Move/Resize**:
  - **Bar interaktif**: seret pegangan kiri/kanan untuk *resize* (khusus NTFS) dan seret seluruh blok untuk *move* ke area unallocated.
  - **Tiga input angka sinkron**: *Unallocated sebelum*, *Ukuran partisi*, *Unallocated sesudah*.
  - Untuk partisi **non-NTFS**: pegangan resize dikunci, hanya fitur **move** yang aktif (digeser sebagai blok mentah tanpa mengubah isi/ukuran).
  - Menampilkan batas min/max (online vs pre-OS), file penghambat (untuk NTFS), dan dampak alignment.
- **Mekanisme mesin `MoveRaw`**:
  - Salin per potongan (default **16 MiB**, bisa diatur) memakai I/O unbuffered & *write-through*.
  - Arah salin aman untuk area tumpang tindih: geser kiri = maju dari awal; geser kanan = mundur dari akhir.
  - Bila jarak geser < ukuran potongan, potongan yang akan ditimpa **dicadangkan dulu ke journal** sebelum ditulis.
  - Verifikasi baca-ulang (hash per potongan) aktif secara default.
  - Diakhiri dengan pembaruan layout (`IOCTL_DISK_SET_DRIVE_LAYOUT_EX` + `IOCTL_DISK_UPDATE_PROPERTIES`) dan *fixup* pasca-move (lihat F-09).

### F-06 — Antrian Operasi, Pratinjau Virtual & Dialog Apply
- Setiap operasi dari F-02..F-05 disimulasikan ke **layout virtual** sehingga user bisa merangkai beberapa langkah sekaligus (mis. shrink D: → extend C:).
- **Dialog Apply** menampilkan:
  - Daftar lengkap langkah primitif hasil kompilasi (mis. `ShrinkNtfsEnd`, `MoveRaw`, `TransferFiles`, `DeletePartition`, `GrowNtfsEnd`, `Fixup`, `Verify`).
  - Estimasi waktu dan total byte yang disalin/digeser.
  - **Mode eksekusi**: *Online* atau *Pre-OS (butuh restart)*. Secara default, bila **satu primitif saja** butuh Pre-OS, **seluruh rencana** dijalankan di Pre-OS.
  - Seluruh peringatan aktif; **peringatan merah tegas** untuk operasi berisiko tinggi (move partisi sistem/ESP, disk MBR dengan BCD).
  - **Checkbox wajib**: *"Saya sudah mem-backup data penting"* sebelum tombol **Jalankan** aktif.
- Sebelum eksekusi dimulai, **sidik jari layout** (signature/GUID disk, offset, dan ukuran seluruh partisi) dicocokkan ulang dengan kondisi disk saat ini. Bila berbeda, eksekusi dibatalkan otomatis.

---

## 5. Rincian Mesin Eksekusi & Keamanan Data

### F-07 — Eksekusi Mode Online & Dialog Progres
- Digunakan bila seluruh volume yang terlibat dapat di-lock (`FSCTL_LOCK_VOLUME`) dan bukan volume sistem/boot/pagefile aktif (pengecualian: shrink/extend ujung kanan pada volume aktif lewat FSCTL).
- **Dialog Progres** menampilkan:
  - Nama & nomor langkah aktif, progres per langkah & progres total.
  - Kecepatan (MB/s), perkiraan waktu selesai (ETA), dan panel log langsung.
  - Maskot CrabbyPart mode *bekerja*.
  - **Tombol Batal**: hanya aktif di **titik aman** (sebelum commit tabel partisi atau di antara potongan move yang masih bisa di-rollback).
- Setelah selesai, langsung menampilkan **Laporan Hasil** (sukses/gagal, ringkasan verifikasi, tautan log, dan tombol *"Laporkan di GitHub Issues"* bila gagal).

### F-08 — Eksekusi Mode Pre-OS (WinPE/WinRE)
- **Sumber lingkungan Pre-OS** (FR-PRE-1):
  1. `winre.wim` lokal (di partisi Recovery atau `C:\Windows\System32\Recovery`).
  2. Fallback: **Windows ADK + WinPE add-on** bila terpasang.
  3. Fallback: pembuatan **USB bootable**.
- **Persiapan (staging)** (FR-PRE-2..4):
  - Menyuntikkan `pm-runner.exe` + file rencana (ditandatangani HMAC lokal) ke WIM via WIMGAPI/DISM, serta mengatur `winpeshl.ini` agar runner otomatis berjalan saat boot.
  - Prioritas lokasi staging (WIM, `boot.sdi`, rencana, journal, cadangan tabel) di volume yang **tidak terlibat** rencana: partisi data lain → Recovery tidak terlibat → ESP (bila cukup) → USB. Jika tidak ada ruang terpisah, tampilkan peringatan bahwa *resume* tidak terjamin dan minta persetujuan eksplisit.
  - Membuat entri BCD **ramdisk boot** dan menjadikannya **default sementara** (bukan `bootsequence` satu kali) agar bila listrik padam komputer otomatis kembali ke runner. Setelah sukses, default dikembalikan & entri dihapus.
- **Identifikasi volume**: di Pre-OS selalu memakai **nomor disk + GUID partisi/offset**, tidak pernah huruf drive.
- **Pasca-reboot**: saat user kembali ke Windows dan membuka CrabbyPart (atau lewat notifikasi startup sekali jalan), ditampilkan **Laporan Hasil** lengkap dari log Pre-OS.

### F-09 — Keamanan Data, Cadangan, Journal, Fixup & Pemulihan
- **Pemeriksaan awal** (FR-SAFE-6): cek *dirty bit* dan `chkdsk /scan` read-only online; hentikan rencana bila volume bermasalah.
- **Cadangan tabel partisi otomatis** (FR-SAFE-1): sektor MBR, header + entri GPT primer & cadangan, serta seluruh EBR disimpan sebelum setiap perubahan (di folder data aplikasi dan di volume staging).
- **Menu Restore Tabel Partisi** (FR-SAFE-2): memilih berkas cadangan, meninjau perbedaan layout, dan memulihkannya (tersedia di GUI dan `pm-cli`).
- **Journal write-ahead & Resume otomatis** (FR-SAFE-3..4): mencatat status primitif, indeks potongan terakhir yang terverifikasi, dan potongan cadangan *overlap* dengan `FlushFileBuffers`. Runner/aplikasi otomatis melanjutkan rencana yang belum selesai bila terdeteksi.
- **Aturan tulis tabel partisi** (FR-SAFE-5): selalu via `IOCTL_DISK_SET_DRIVE_LAYOUT_EX` + `IOCTL_DISK_UPDATE_PROPERTIES`. Penulisan tabel mentah (`gptman`/`mbrman`) ke disk yang sedang dipakai **dilarang**.
- **Fixup pasca-move** (§9.4):
  - NTFS berpindah offset → perbarui `HiddenSectors` (offset `0x1C`) pada boot sector primer & cadangan.
  - MBR: partisi Windows/boot berpindah → perbarui elemen device di **BCD**.
  - MBR: partisi berhuruf drive berpindah → perbarui `HKLM\SYSTEM\MountedDevices` (hive offline).
  - Recovery/WinRE berpindah → online: `reagentc /disable` & `/enable`; Pre-OS: perbarui `ReAgent.xml` + verifikasi `reagentc /info` saat kembali ke Windows.
  - ESP berpindah (GPT/UEFI) → `bcdboot <WinDir> /s <ESP> /f UEFI`.
  - Partisi aktif MBR berpindah → pastikan flag *active* dan boot code VBR tetap valid.
  - GPT → verifikasi GUID partisi tetap cocok.
- **Verifikasi akhir** (FR-SAFE-7): volume bisa di-mount, ukuran filesystem sesuai partisi, `chkdsk /scan` lulus, dan (khusus merge) validasi data lulus.

---

## 6. Rincian Menu Pendukung

### F-10 — Pengaturan (`Pengaturan`)
| Pengaturan | Default | Keterangan |
|---|---|---|
| Bahasa | Ikuti OS | Indonesia / English; diganti tanpa restart bila memungkinkan |
| Satuan tampilan | Biner / Desimal | Pilihan tampilan MB/GB |
| Alignment partisi | `1 MiB` | Batas penyelarasan hasil shrink/extend/move |
| Ukuran potongan move | `16 MiB` | Memengaruhi memori buffer & efisiensi I/O `MoveRaw` |
| Verifikasi baca-ulang saat move | Aktif | Hash per potongan (`blake3` / `xxhash`) |
| Mode hash verifikasi merge | Hash penuh | Opsi: hash penuh atau *sampling* |
| Margin keamanan ruang merge | `5%` atau `1 GiB` | Cadangan ruang kosong minimum pada target |
| Lokasi staging / journal | Otomatis | Mengikuti prioritas FR-PRE-3, dapat disesuaikan |
| Jalankan bagian online dulu | Nonaktif | Default: seluruh rencana dijalankan dalam satu mode konsisten |

### F-11 — Log & Ekspor Laporan Diagnosis
- Log terstruktur per sesi dengan rotasi berkas otomatis (mencatat mulai, parameter, hasil, durasi tiap primitif — **tanpa** isi file user).
- **Penampil Log** di dalam aplikasi (filter tingkat log, salin, buka folder log).
- Tombol **Ekspor laporan diagnosis**: membuat arsip `.zip` berisi log sesi + snapshot layout yang sudah disanitasi untuk dibagikan/dilampirkan saat *troubleshooting*.

### F-12 — Pelaporan Crash & Bug ke GitHub Issues
- **Prinsip privasi & keamanan**: tidak ada telemetri otomatis di latar belakang; tidak ada token/kredensial GitHub di dalam `CrabbyPart.exe`.
- **Pemicu**:
  1. Otomatis membuka tawaran lapor saat terjadi panic/crash (`std::panic::set_hook`) atau kegagalan eksekusi (Online maupun pasca-Pre-OS).
  2. Manual lewat menu **"Laporkan Bug / Feedback"** di toolbar / About.
- **Dialog Crash / Bug Report**:
  - Menampilkan **pratinjau isi laporan** yang sudah disanitasi (versi CrabbyPart, versi/build Windows & arsitektur, jenis operasi & primitif, kode error, pesan panic/backtrace, ringkasan layout anonim — tanpa nama file user, label sensitif, atau path pribadi).
  - Tombol **Ekspor `.zip` Diagnostik** (untuk lampiran manual opsional di GitHub).
  - Tombol **Salin Markdown ke Clipboard**.
  - Tombol **Laporkan di GitHub Issues**: membuka browser ke `https://github.com/anggavb/crabby-part/issues/new` dengan `title`, `labels` (mis. `crash`/`bug`), dan `body` *pre-filled* (dipotong aman di bawah batas panjang URL).

### F-13 — Halaman About
- Maskot & logo **CrabbyPart**, nomor versi, tanggal build, dan ringkasan singkat.
- Tautan ke repositori GitHub dan halaman Issues (`https://github.com/anggavb/crabby-part/issues`).
- Atribusi wajib **"Made with Slint"** (`AboutSlint`) sesuai Slint Royalty-Free License.
- Daftar lisensi dependensi pihak ketiga (terverifikasi `cargo-deny`).

### F-14 — Mode Portable
- Berjalan langsung tanpa instalasi, tidak memasang layanan latar permanen atau entri *Add/Remove Programs*.
- Penyimpanan data aplikasi (pengaturan, log, cadangan tabel, laporan crash):
  - Utama: `./data/` di sebelah `CrabbyPart.exe` bila folder *writable*.
  - Fallback: `%LOCALAPPDATA%\CrabbyPart` bila dijalankan dari lokasi *read-only*.
- Jika `CrabbyPart.exe` dijalankan dari USB/volume yang terlibat operasi, berkas rencana/journal/cadangan tetap disalin ke volume staging terpisah (FR-PRE-3).
- Meminta elevasi Administrator otomatis lewat *manifest* (`requireAdministrator`, DPI-aware, `longPathAware`).

---

## 7. Komponen Non-GUI

### F-15 — `pm-runner.exe` (Runner Pre-OS)
- Dijalankan otomatis dari RAM disk WinPE/WinRE lewat `winpeshl.ini` tanpa interaksi user.
- Tampilan konsol/teks dwibahasa (ID / EN): status primitif, progres persen, kecepatan, ETA, dan log.
- Otomatis mendeteksi & melanjutkan *journal* yang belum selesai bila sebelumnya terputus.
- Jika sukses: mengembalikan entri BCD default, menghapus entri ramdisk sementara, menyimpan log hasil, lalu *reboot* otomatis ke Windows.
- Jika gagal: berhenti dengan pesan error jelas, lokasi log, dan instruksi pemulihan.

### F-16 — `pm-cli` (CLI Pengembangan, Uji & Pemulihan)
- Dipakai untuk pengembangan, pengujian otomatis di VHDX (`CreateVirtualDisk`/`AttachVirtualDisk`), dan skenario darurat.
- Kemampuan utama sesuai PRD:
  - Inspeksi disk/partisi & cetak snapshot layout.
  - Melihat status dan isi berkas **journal**.
  - **Restore partition table** dari berkas cadangan (FR-SAFE-2).
  - Menjalankan rencana primitif pada VHDX untuk pengujian integrasi & simulasi *kill/resume*.

---

## 8. Di Luar Cakupan v1 (Non-Fitur)

Untuk menjaga fokus implementasi, hal berikut **tidak** muncul sebagai menu/fitur di v1 (sesuai PRD §4.2):
- Resize/merge filesystem non-NTFS (FAT32, exFAT, ReFS, ext4, dll. — hanya boleh di-*move* mentah).
- Membuka/mengubah volume terenkripsi BitLocker atau Device Encryption secara langsung.
- Dynamic disk (LDM), Storage Spaces, RAID software/firmware, volume spanned/striped.
- Operasi lintas disk (pindah partisi ke disk lain, kloning disk).
- Konversi MBR ↔ GPT, konversi primary ↔ logical, serta fitur mandiri buat/format/wipe partisi.
- Installer MSI/MSIX.
- Telemetri/analytics otomatis atau auto-submit GitHub Issue memakai embedded token.
- Penulis NTFS buatan sendiri (kandidat v2).
