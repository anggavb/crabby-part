//! RAII wrapper for Win32 `HANDLE` values and sector-aligned read-only disk reading.

use std::io::{self, Read, Seek, SeekFrom};

use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_BEGIN, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FindVolumeClose, OPEN_EXISTING, ReadFile, SetFilePointerEx,
};
use windows::core::PCWSTR;

/// Exclusively owned Win32 `HANDLE` closed automatically via `CloseHandle` on drop.
pub struct OwnedHandle(HANDLE);

impl OwnedHandle {
    /// Wraps a raw Win32 handle.
    ///
    /// # Safety
    /// The caller must transfer exclusive ownership of a valid (or invalid sentinel) `HANDLE`.
    pub(crate) unsafe fn from_raw(handle: HANDLE) -> Self {
        Self(handle)
    }

    pub(crate) fn as_raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `OwnedHandle` holds exclusive ownership of the handle.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// Exclusively owned volume enumeration handle closed via `FindVolumeClose` on drop.
pub(crate) struct OwnedVolumeFindHandle(HANDLE);

impl OwnedVolumeFindHandle {
    /// # Safety
    /// Caller transfers exclusive ownership of a handle returned by `FindFirstVolumeW`.
    pub(crate) unsafe fn from_raw(handle: HANDLE) -> Self {
        Self(handle)
    }

    pub(crate) fn as_raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedVolumeFindHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Exclusively owned handle from `FindFirstVolumeW`.
            let _ = unsafe { FindVolumeClose(self.0) };
        }
    }
}

/// Opens a volume device (`\\?\Volume{GUID}` without trailing backslash) strictly read-only.
pub(crate) fn open_volume_read_only(
    volume_guid_no_trailing_slash: &str,
    read_data: bool,
) -> windows::core::Result<OwnedHandle> {
    let wide: Vec<u16> = volume_guid_no_trailing_slash
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let access = if read_data { GENERIC_READ.0 } else { 0 };
    // SAFETY: `wide` is null-terminated; strictly read-only/metadata access, never write.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )?
    };
    // SAFETY: Fresh handle owned exclusively by this caller.
    Ok(unsafe { OwnedHandle::from_raw(handle) })
}

/// Opens `\\.\PhysicalDrive{disk_number}` strictly read-only with shared read/write access.
pub(crate) fn open_physical_drive_read_only(
    disk_number: u32,
) -> windows::core::Result<OwnedHandle> {
    let path = format!(r"\\.\PhysicalDrive{disk_number}");
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is null-terminated and stays live for `CreateFileW`. Access is strictly
    // `GENERIC_READ` with `OPEN_EXISTING`; no write handle is ever requested.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )?
    };
    // SAFETY: `CreateFileW` returned a fresh handle owned exclusively by this caller.
    Ok(unsafe { OwnedHandle::from_raw(handle) })
}

/// Reads an exact byte range from an aligned offset on a read-only Win32 handle.
pub(crate) fn read_exact_at(handle: HANDLE, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    let offset_i64 = i64::try_from(offset)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "offset exceeds i64::MAX"))?;
    let mut new_pos = 0i64;
    // SAFETY: `handle` is a valid read-only disk handle and `new_pos` points to valid memory.
    unsafe {
        SetFilePointerEx(handle, offset_i64, Some(&mut new_pos), FILE_BEGIN)
            .map_err(|err| io::Error::from_raw_os_error(err.code().0))?;
    }

    let mut total_read = 0usize;
    while total_read < buf.len() {
        let mut bytes_read = 0u32;
        let remaining = &mut buf[total_read..];
        // SAFETY: `handle` is valid and `remaining` is a writable slice valid for the call.
        unsafe {
            ReadFile(handle, Some(remaining), Some(&mut bytes_read), None)
                .map_err(|err| io::Error::from_raw_os_error(err.code().0))?;
        }
        if bytes_read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected EOF while reading disk sectors",
            ));
        }
        total_read += bytes_read as usize;
    }
    Ok(())
}

/// Adapts a sector-aligned block reader into `Read + Seek` for unaligned parsers (`gptman`/`mbrman`).
pub(crate) struct SectorAlignedReader<F> {
    pos: u64,
    disk_len: u64,
    sector_size: u64,
    read_aligned: F,
    scratch: Vec<u8>,
}

impl<F> SectorAlignedReader<F>
where
    F: FnMut(u64, &mut [u8]) -> io::Result<()>,
{
    pub(crate) fn new(disk_len: u64, sector_size: u64, read_aligned: F) -> Self {
        let sector_size = sector_size.max(512);
        Self {
            pos: 0,
            disk_len,
            sector_size,
            read_aligned,
            scratch: Vec::new(),
        }
    }
}

impl<F> Read for SectorAlignedReader<F>
where
    F: FnMut(u64, &mut [u8]) -> io::Result<()>,
{
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.disk_len {
            return Ok(0);
        }

        let remaining = (self.disk_len - self.pos).min(buf.len() as u64) as usize;
        let aligned_start = (self.pos / self.sector_size) * self.sector_size;
        let end = self.pos.checked_add(remaining as u64).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "read end offset overflow")
        })?;
        let aligned_end = end.div_ceil(self.sector_size) * self.sector_size;
        let aligned_len = usize::try_from(aligned_end - aligned_start).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "aligned read size overflow")
        })?;

        self.scratch.resize(aligned_len, 0);
        (self.read_aligned)(aligned_start, &mut self.scratch)?;

        let inner_offset = (self.pos - aligned_start) as usize;
        buf[..remaining].copy_from_slice(&self.scratch[inner_offset..inner_offset + remaining]);
        self.pos += remaining as u64;
        Ok(remaining)
    }
}

impl<F> Seek for SectorAlignedReader<F>
where
    F: FnMut(u64, &mut [u8]) -> io::Result<()>,
{
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        let target: i128 = match style {
            SeekFrom::Start(offset) => offset as i128,
            SeekFrom::End(delta) => self.disk_len as i128 + delta as i128,
            SeekFrom::Current(delta) => self.pos as i128 + delta as i128,
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot seek before offset 0",
            ));
        }
        let next = u64::try_from(target).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "seek offset exceeds u64::MAX")
        })?;
        self.pos = next;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sector_aligned_reader_serves_unaligned_reads_and_seeks() {
        let data: Vec<u8> = (0..4096).map(|i| (i % 251) as u8).collect();
        let requests = std::cell::RefCell::new(Vec::new());
        let mut reader = SectorAlignedReader::new(data.len() as u64, 512, |offset, buf| {
            assert_eq!(offset % 512, 0, "offset must be sector-aligned");
            assert_eq!(buf.len() % 512, 0, "length must be sector-aligned");
            requests.borrow_mut().push((offset, buf.len()));
            let start = offset as usize;
            let end = (start + buf.len()).min(data.len());
            buf.fill(0);
            buf[..end - start].copy_from_slice(&data[start..end]);
            Ok(())
        });

        let mut slice = [0u8; 92];
        reader.seek(SeekFrom::Start(512 + 13)).expect("seek");
        reader.read_exact(&mut slice).expect("unaligned read");
        assert_eq!(&slice[..], &data[525..617]);
        assert_eq!(*requests.borrow(), vec![(512, 512)]);

        let mut cross_sector = [0u8; 600];
        reader.seek(SeekFrom::Current(-10)).expect("seek back");
        reader.read_exact(&mut cross_sector).expect("cross read");
        assert_eq!(&cross_sector[..], &data[607..1207]);
        assert_eq!(requests.borrow()[1], (512, 1024));
    }
}
