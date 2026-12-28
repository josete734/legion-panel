//! A listing describes objects, not just paths. Request the identifiers
//! with each Windows directory batch to avoid opening every file on NTFS.
use super::ops::Identity;
use std::{fs, path::Path};

pub(super) fn directory(path: &Path) -> Option<Identity> {
    let m = fs::symlink_metadata(path).ok()?;
    if !m.is_dir() || m.is_symlink() {
        return None;
    }
    at(path, &m)
}

#[cfg(unix)]
pub(super) fn at(_: &Path, m: &fs::Metadata) -> Option<Identity> {
    use std::os::unix::fs::MetadataExt;
    Some((m.dev(), u128::from(m.ino())))
}

#[cfg(windows)]
pub(super) use windows::{at, enumerate};

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::files::{Entry, ops, shown_attributes};
    use std::{
        ffi::OsString,
        io,
        mem::offset_of,
        os::windows::{
            ffi::OsStringExt,
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        },
        time::{Duration, SystemTime},
    };
    use windows_sys::Win32::{
        Foundation::{
            ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES,
            ERROR_NOT_SUPPORTED,
        },
        Storage::FileSystem::*,
    };

    /// Attribute-only fallback on volumes without extended directory IDs.
    /// Do not recall offline contents or follow a reparse point.
    pub(in crate::files) fn at(path: &Path, m: &fs::Metadata) -> Option<Identity> {
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return None;
        }
        let file = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(
                FILE_FLAG_OPEN_REPARSE_POINT
                    | FILE_FLAG_BACKUP_SEMANTICS
                    | FILE_FLAG_OPEN_NO_RECALL,
            )
            .open(path)
            .ok()?;
        let actual = file.metadata().ok()?;
        if actual.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || m.is_dir() != actual.is_dir()
            || m.creation_time() != actual.creation_time()
        {
            return None;
        }
        ops::identity(&file).ok()
    }

    fn time(value: i64) -> Option<SystemTime> {
        let ticks = u64::try_from(value).ok()?;
        let epoch = SystemTime::UNIX_EPOCH - Duration::from_secs(11_644_473_600);
        epoch.checked_add(Duration::new(
            ticks / 10_000_000,
            (ticks % 10_000_000) as u32 * 100,
        ))
    }

    type Record = FILE_ID_EXTD_DIR_INFO;

    /// Walk variable-length, byte-counted records. Do not assume the last
    /// UTF-16 name has a terminator or that a record fills the buffer.
    fn batch(
        mut data: &[u8],
        volume: u64,
        permitted: &dyn Fn() -> bool,
        take: &mut dyn FnMut(Entry) -> bool,
    ) -> Option<bool> {
        const BASE: usize = offset_of!(Record, FileName);
        let mut count = 0usize;
        loop {
            if count.is_multiple_of(128) && !permitted() {
                return None;
            }
            count += 1;
            let header = data.get(..BASE)?;
            macro_rules! field {
                ($member:ident, $ty:ty) => {{
                    let at = offset_of!(Record, $member);
                    <$ty>::from_le_bytes(header.get(at..at + size_of::<$ty>())?.try_into().ok()?)
                }};
            }
            let next = field!(NextEntryOffset, u32) as usize;
            let len = field!(FileNameLength, u32) as usize;
            let end = BASE.checked_add(len)?;
            if len == 0 || !len.is_multiple_of(2) || next != 0 && (next < end || next > data.len())
            {
                return None;
            }
            let name = data.get(BASE..end)?;
            let flags = field!(FileAttributes, u32);
            if shown_attributes(flags) && name != b".\0" && name != b".\0.\0" {
                let id = (volume, field!(FileId, u128));
                let wide: Vec<u16> = name
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes)
                    .collect();
                if wide.contains(&0) || id.1 == 0 {
                    return None;
                }
                let entry = Entry::from_disk(
                    OsString::from_wide(&wide),
                    id,
                    flags & FILE_ATTRIBUTE_DIRECTORY != 0,
                    u64::try_from(field!(EndOfFile, i64)).ok()?,
                    time(field!(CreationTime, i64)),
                    time(field!(LastWriteTime, i64)),
                );
                if !take(entry) {
                    return Some(true);
                }
            }
            if next == 0 {
                return Some(false);
            }
            data = data.get(next..)?;
        }
    }

    /// Err requests the portable fallback, only before handing out any
    /// rows. Never restart a scan that has already produced a partial batch.
    pub(in crate::files) fn enumerate(
        path: &Path,
        expected: Option<Identity>,
        permitted: &dyn Fn() -> bool,
        take: &mut dyn FnMut(Entry) -> bool,
    ) -> Result<Option<bool>, ()> {
        let Ok(dir) = ops::pin_directory(path) else {
            return Ok(None);
        };
        let Ok(id) = ops::identity(&dir) else {
            return Ok(None);
        };
        if expected.is_some_and(|expected| id != expected) {
            return Ok(None);
        }
        let mut storage = vec![0u64; 8 * 1024];
        let bytes = size_of_val(storage.as_slice());
        let mut class = FileIdExtdDirectoryRestartInfo;
        loop {
            // SAFETY: the live directory and aligned, initialized allocation
            // remain ours throughout the call. Only this call writes to it.
            if unsafe {
                GetFileInformationByHandleEx(
                    dir.as_raw_handle(),
                    class,
                    storage.as_mut_ptr().cast(),
                    bytes as u32,
                )
            } == 0
            {
                let err = io::Error::last_os_error().raw_os_error().map(|n| n as u32);
                return match err {
                    Some(ERROR_NO_MORE_FILES) => Ok(Some(false)),
                    Some(
                        ERROR_NOT_SUPPORTED | ERROR_INVALID_FUNCTION | ERROR_INVALID_PARAMETER,
                    ) if class == FileIdExtdDirectoryRestartInfo => Err(()),
                    _ => Ok(None),
                };
            }
            // SAFETY: u64 has no padding, and the backing store was
            // initialized before Windows supplied its byte records.
            let data = unsafe { std::slice::from_raw_parts(storage.as_ptr().cast::<u8>(), bytes) };
            match batch(data, id.0, permitted, take) {
                Some(false) => class = FileIdExtdDirectoryInfo,
                result => return Ok(result),
            }
        }
    }

    #[test]
    fn a_directory_record_needs_a_full_id_a_whole_name_and_a_valid_next_offset() {
        const BASE: usize = offset_of!(Record, FileName);
        let mut row = vec![0u8; BASE + 2];
        row[BASE] = b'a';
        row[offset_of!(Record, FileNameLength)] = 2;
        row[offset_of!(Record, FileId) + 15] = 4;
        for end in 0..row.len() {
            assert_eq!(batch(&row[..end], 2, &|| true, &mut |_| panic!()), None);
        }
        assert_eq!(batch(&row, 2, &|| false, &mut |_| panic!()), None);
        let mut seen = 0;
        assert_eq!(
            batch(&row, 2, &|| true, &mut |e| {
                assert_eq!(e.id, Some((2, 4 << 120)));
                assert_eq!(e.label(), "a");
                seen += 1;
                true
            }),
            Some(false)
        );
        assert_eq!(seen, 1);
        for (field, value) in [
            (offset_of!(Record, FileNameLength), 1),
            (offset_of!(Record, FileNameLength), 0),
            (offset_of!(Record, FileId) + 15, 0),
            (offset_of!(Record, NextEntryOffset), 2),
            (offset_of!(Record, NextEntryOffset), 255),
            (BASE, 0),
        ] {
            let mut bad = row.clone();
            bad[field] = value;
            assert_eq!(batch(&bad, 2, &|| true, &mut |_| panic!()), None);
        }
    }
}
