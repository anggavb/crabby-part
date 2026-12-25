# 029 — Engine Write-Ahead Journal & Resume

| Item | Nilai |
|---|---|
| ID | `029` |
| Milestone | M4 — Move Engine |
| Prioritas | P0 (Blocker) |
| Dependensi | `017`, `025` |
| Acuan PRD | FR-SAFE-3, FR-SAFE-4, FR-MOV-3, §9.1, §9.2 |
| Acuan Features | F-09, F-16 |

## Tujuan
Merancang dan mengimplementasikan format biner ringkas **journal write-ahead** untuk mencatat progres primitif move, mencadangkan chunk *overlap*, serta mendukung **resume otomatis** yang tahan listrik padam.

## Ruang Lingkup
- [ ] Definisikan format biner versioned `plan.jnl` (magic header, version, `plan_hmac`, `current_primitive_idx`, `last_verified_chunk`, status primitif, metadata chunk overlap, checksum `blake3` per record).
- [ ] Setiap pembaruan state wajib diikuti `FlushFileBuffers` sebelum chunk berikutnya ditulis (`FR-SAFE-3`).
- [ ] Implementasikan slot cadangan chunk *overlap* (`backup_overlap_chunk` & `restore_overlap_chunk`) untuk kasus `|new_start - old_start| < chunk_size` (`FR-MOV-3`).
- [ ] Implementasikan `Journal::detect_unfinished(staging_dirs)` untuk mendeteksi rencana belum selesai saat startup GUI maupun `pm-runner.exe` (`FR-SAFE-4`).
- [ ] Tambahkan subcommand **`pm-cli journal`** (inspeksi status, chunk terakhir, integritas HMAC/checksum).
- [ ] Unit test: round-trip format biner, deteksi record terpotong/corrupt (simulasi write setengah jalan), fallback ke record valid terakhir.

## Di Luar Lingkup
- Penyalinan blok fisik `MoveRaw` (`030`).

## Kriteria Selesai
- Memotong akhir file journal secara acak tidak merusak status terakhir yang sudah ter-flush.
- `pm-cli journal` mencetak ringkasan yang jelas dan akurat.

## Catatan Teknis
- Gunakan skema A/B double-buffered header (atau append + CRC/blake3) agar crash saat menulis header journal itu sendiri tidak membuat journal hilang.
