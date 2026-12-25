use serde::{Deserialize, Serialize};

/// Default partition alignment boundary (1 MiB, FR-SHR-5).
pub const DEFAULT_ALIGNMENT_BYTES: u64 = 1024 * 1024;

/// Maximum single MBR partition size for 512-byte logical sectors.
///
/// MBR stores sector counts as a 32-bit unsigned integer, so the largest
/// representable partition is `u32::MAX * 512` bytes (2 TiB − 512 B).
pub const MBR_MAX_PARTITION_BYTES: u64 = (u32::MAX as u64) * 512;

/// Display unit system for byte sizes (FR-SET-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UnitSystem {
    #[default]
    Binary,
    Decimal,
}

/// Aligns `offset` downward to a multiple of `alignment`.
///
/// Returns `None` if `alignment` is `0`.
#[must_use]
pub const fn align_down(offset: u64, alignment: u64) -> Option<u64> {
    if alignment == 0 {
        return None;
    }
    Some(offset - (offset % alignment))
}

/// Aligns `offset` upward to a multiple of `alignment`.
///
/// Returns `None` if `alignment` is `0` or the aligned value overflows `u64`.
#[must_use]
pub fn align_up(offset: u64, alignment: u64) -> Option<u64> {
    if alignment == 0 {
        return None;
    }
    let rem = offset % alignment;
    if rem == 0 {
        Some(offset)
    } else {
        offset.checked_add(alignment - rem)
    }
}

/// Computes the smallest common alignment (`lcm`) satisfying both `base_alignment`
/// and `cluster_size`. Returns `None` if either input is `0` or the result overflows `u64`.
#[must_use]
pub fn effective_alignment(base_alignment: u64, cluster_size: u64) -> Option<u64> {
    if base_alignment == 0 || cluster_size == 0 {
        return None;
    }
    let g = gcd(base_alignment, cluster_size);
    (base_alignment / g).checked_mul(cluster_size)
}

const fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// Converts a logical block address (LBA) to a byte offset using checked arithmetic.
#[must_use]
pub fn lba_to_bytes(lba: u64, sector_size: u32) -> Option<u64> {
    if sector_size == 0 {
        return None;
    }
    lba.checked_mul(u64::from(sector_size))
}

/// Converts a byte offset/length to an LBA only if it is an exact multiple of `sector_size`.
#[must_use]
pub const fn bytes_to_lba_exact(bytes: u64, sector_size: u32) -> Option<u64> {
    if sector_size == 0 {
        return None;
    }
    let sector = sector_size as u64;
    if bytes.is_multiple_of(sector) {
        Some(bytes / sector)
    } else {
        None
    }
}

/// Converts a byte offset/length to an LBA, rounding down to the nearest sector.
#[must_use]
pub const fn bytes_to_lba_floor(bytes: u64, sector_size: u32) -> Option<u64> {
    if sector_size == 0 {
        return None;
    }
    Some(bytes / (sector_size as u64))
}

/// Converts a byte offset/length to an LBA, rounding up to the nearest sector.
#[must_use]
pub const fn bytes_to_lba_ceil(bytes: u64, sector_size: u32) -> Option<u64> {
    if sector_size == 0 {
        return None;
    }
    Some(bytes.div_ceil(sector_size as u64))
}

/// Formats `bytes` using either binary (IEC: `KiB`/`MiB`/`GiB`/`TiB`) or
/// decimal (SI: `KB`/`MB`/`GB`/`TB`) units.
#[must_use]
pub fn format_bytes(bytes: u64, unit_system: UnitSystem) -> String {
    match unit_system {
        UnitSystem::Binary => format_bytes_binary(bytes),
        UnitSystem::Decimal => format_bytes_decimal(bytes),
    }
}

/// Formats `bytes` using binary IEC units (`B`, `KiB`, `MiB`, `GiB`, `TiB`, `PiB`, `EiB`).
#[must_use]
pub fn format_bytes_binary(bytes: u64) -> String {
    const UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    format_with_base(bytes, 1024.0, &UNITS)
}

/// Formats `bytes` using decimal SI units (`B`, `KB`, `MB`, `GB`, `TB`, `PB`, `EB`).
#[must_use]
pub fn format_bytes_decimal(bytes: u64) -> String {
    const UNITS: [&str; 7] = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
    format_with_base(bytes, 1000.0, &UNITS)
}

fn format_with_base(bytes: u64, base: f64, units: &[&str]) -> String {
    let mut value = bytes as f64;
    if value < base {
        return format!("{bytes} {}", units[0]);
    }

    let mut unit_idx = 0usize;
    while unit_idx + 1 < units.len() && value >= base {
        value /= base;
        unit_idx += 1;
    }

    // Avoid displaying "1024.00 KiB" or "1000.00 KB" after rounding to 2 decimals.
    if unit_idx + 1 < units.len() && (value * 100.0).round() / 100.0 >= base {
        value /= base;
        unit_idx += 1;
    }

    format!("{value:.2} {}", units[unit_idx])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_up_and_down_handle_standard_and_edge_cases() {
        assert_eq!(align_down(0, DEFAULT_ALIGNMENT_BYTES), Some(0));
        assert_eq!(align_up(0, DEFAULT_ALIGNMENT_BYTES), Some(0));
        assert_eq!(align_down(1024, 0), None);
        assert_eq!(align_up(1024, 0), None);

        assert_eq!(
            align_down(DEFAULT_ALIGNMENT_BYTES + 512, DEFAULT_ALIGNMENT_BYTES),
            Some(DEFAULT_ALIGNMENT_BYTES)
        );
        assert_eq!(
            align_up(DEFAULT_ALIGNMENT_BYTES + 512, DEFAULT_ALIGNMENT_BYTES),
            Some(2 * DEFAULT_ALIGNMENT_BYTES)
        );
        assert_eq!(
            align_up(DEFAULT_ALIGNMENT_BYTES, DEFAULT_ALIGNMENT_BYTES),
            Some(DEFAULT_ALIGNMENT_BYTES)
        );

        // Non-power-of-two alignment works too.
        assert_eq!(align_down(17, 6), Some(12));
        assert_eq!(align_up(17, 6), Some(18));

        // Near u64::MAX must not spuriously overflow if already aligned.
        let max_aligned = align_down(u64::MAX, 4).unwrap();
        assert_eq!(align_up(max_aligned, 4), Some(max_aligned));
        assert_eq!(align_up(u64::MAX, 4), None);
    }

    #[test]
    fn effective_alignment_handles_cluster_multiples() {
        assert_eq!(
            effective_alignment(DEFAULT_ALIGNMENT_BYTES, 4096),
            Some(DEFAULT_ALIGNMENT_BYTES)
        );
        // 1 MiB and 3 MiB cluster -> 3 MiB.
        assert_eq!(
            effective_alignment(DEFAULT_ALIGNMENT_BYTES, 3 * DEFAULT_ALIGNMENT_BYTES),
            Some(3 * DEFAULT_ALIGNMENT_BYTES)
        );
        assert_eq!(effective_alignment(0, 4096), None);
        assert_eq!(effective_alignment(4096, 0), None);
        assert_eq!(effective_alignment(u64::MAX, 2), None);
    }

    #[test]
    fn lba_conversions_use_checked_arithmetic() {
        assert_eq!(lba_to_bytes(2048, 512), Some(DEFAULT_ALIGNMENT_BYTES));
        assert_eq!(lba_to_bytes(256, 4096), Some(DEFAULT_ALIGNMENT_BYTES));
        assert_eq!(lba_to_bytes(1, 0), None);
        assert_eq!(lba_to_bytes(u64::MAX, 512), None);

        assert_eq!(bytes_to_lba_exact(DEFAULT_ALIGNMENT_BYTES, 512), Some(2048));
        assert_eq!(bytes_to_lba_exact(DEFAULT_ALIGNMENT_BYTES + 1, 512), None);
        assert_eq!(bytes_to_lba_exact(512, 0), None);

        assert_eq!(bytes_to_lba_floor(1023, 512), Some(1));
        assert_eq!(bytes_to_lba_ceil(1023, 512), Some(2));
        assert_eq!(bytes_to_lba_ceil(1024, 512), Some(2));
        assert_eq!(bytes_to_lba_floor(1024, 0), None);
        assert_eq!(bytes_to_lba_ceil(1024, 0), None);
    }

    #[test]
    fn mbr_limit_fits_in_u32_sectors_for_512_byte_sectors() {
        assert_eq!(MBR_MAX_PARTITION_BYTES, 2_199_023_255_040);
        assert_eq!(
            bytes_to_lba_exact(MBR_MAX_PARTITION_BYTES, 512),
            Some(u64::from(u32::MAX))
        );
        const { assert!(MBR_MAX_PARTITION_BYTES < 2 * (1_u64 << 40)) };
    }

    #[test]
    fn byte_formatters_cover_binary_and_decimal_units() {
        assert_eq!(format_bytes_binary(0), "0 B");
        assert_eq!(format_bytes_binary(512), "512 B");
        assert_eq!(format_bytes_binary(1024), "1.00 KiB");
        assert_eq!(format_bytes_binary(1024 * 1024), "1.00 MiB");
        assert_eq!(format_bytes_binary(1024 * 1024 - 1), "1.00 MiB");
        assert_eq!(format_bytes_binary(1_u64 << 30), "1.00 GiB");
        assert_eq!(format_bytes_binary(1_u64 << 40), "1.00 TiB");
        assert_eq!(format_bytes_binary(u64::MAX), "16.00 EiB");

        assert_eq!(format_bytes_decimal(0), "0 B");
        assert_eq!(format_bytes_decimal(999), "999 B");
        assert_eq!(format_bytes_decimal(1000), "1.00 KB");
        assert_eq!(format_bytes_decimal(1_000_000), "1.00 MB");
        assert_eq!(format_bytes_decimal(1_000_000 - 1), "1.00 MB");
        assert_eq!(format_bytes_decimal(1_500_000_000), "1.50 GB");
        assert_eq!(format_bytes_decimal(1_000_000_000_000), "1.00 TB");
        assert_eq!(format_bytes_decimal(u64::MAX), "18.45 EB");

        assert_eq!(format_bytes(1024, UnitSystem::Binary), "1.00 KiB");
        assert_eq!(format_bytes(1000, UnitSystem::Decimal), "1.00 KB");
    }
}
