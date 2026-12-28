//! Preferences live in the known local app data folder shared by portable
//! and managed editions. Reading cannot create it. Saving accepts only a
//! bounded, recognized document. Never follow a redirected profile root.
use crate::{dock::Modules, home::Theme, launch, maintenance::MAX_BYTES, ui::Preferences};
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    path::Path,
};

fn invalid() -> io::Error {
    ErrorKind::InvalidData.into()
}

fn contents(mut file: &File, limit: u64) -> io::Result<String> {
    let len = file.metadata()?.len();
    if !(1..=limit).contains(&len) {
        return Err(invalid());
    }
    #[cfg(windows)]
    crate::maintenance::windows::allocation(file, len).ok_or_else(invalid)?;
    let mut bytes = vec![0; len as usize];
    file.read_exact(&mut bytes)?;
    String::from_utf8(bytes).map_err(|_| invalid())
}

#[cfg(windows)]
fn open(path: &Path, writing: bool) -> io::Result<File> {
    crate::maintenance::windows::ordinary(path, writing).ok_or_else(invalid)
}

#[cfg(not(windows))]
fn open(path: &Path, _: bool) -> io::Result<File> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        return Err(invalid());
    }
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&metadata) != 1 {
        return Err(invalid());
    }
    File::open(path)
}

#[cfg(windows)]
fn guard(directory: &Path, create: bool) -> io::Result<Vec<File>> {
    use crate::maintenance::windows::{pin, system_disk};
    let disk = system_disk().ok_or_else(invalid)?;
    let _parent = pin(directory.parent().ok_or_else(invalid)?, disk).ok_or_else(invalid)?;
    if create && !directory.try_exists()? {
        fs::create_dir(directory)?;
    }
    Ok(pin(directory, disk).ok_or_else(invalid)?.0)
}

#[cfg(not(windows))]
fn guard(directory: &Path, _: bool) -> io::Result<Vec<File>> {
    // The portable test implementation never creates profile directories.
    if !fs::symlink_metadata(directory)?.is_dir() {
        return Err(invalid());
    }
    Ok(vec![])
}

pub(crate) fn read(path: &Path, limit: u64) -> Option<String> {
    let _guard = guard(path.parent()?, false).ok()?;
    contents(&open(path, false).ok()?, limit).ok()
}

pub(crate) fn update(
    path: &Path,
    limit: u64,
    edit: impl FnOnce(Option<&str>) -> Option<String>,
) -> io::Result<()> {
    let _guard = guard(path.parent().ok_or_else(invalid)?, true)?;
    let current = match fs::symlink_metadata(path) {
        Ok(_) => Some(open(path, true)?),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let old = current
        .as_ref()
        .map(|file| contents(file, limit))
        .transpose()?;
    let text = edit(old.as_deref()).ok_or_else(invalid)?;
    if !text.ends_with('\n') || text.len() as u64 > limit {
        return Err(invalid());
    }
    if old.as_deref() == Some(&text) {
        return Ok(());
    }
    let suffix = if path.file_name().is_some_and(|s| s == "appearance.txt") {
        "new"
    } else {
        "tmp"
    };
    let temp = path.with_extension(format!("{}.{suffix}", std::process::id()));
    publish(&temp, path, current.as_ref(), text.as_bytes())
}

#[cfg(windows)]
fn publish(temp: &Path, path: &Path, current: Option<&File>, data: &[u8]) -> io::Result<()> {
    use crate::files;
    use std::{io::Seek, os::windows::fs::OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::*;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(0)
        .open(temp)?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        file.rewind()?;
        files::identity(&file).map_err(|_| invalid())?;
        if contents(&file, data.len() as u64)?.as_bytes() != data {
            return Err(invalid());
        }
        if let Some(old) = current {
            publish_over(path, old, || files::rename(&file, temp, path))
        } else {
            files::rename(&file, temp, path)
        }
    })();
    if result.is_err() {
        files::discard(&file, temp);
    }
    result
}

/// An exclusive Windows handle prevents even a POSIX-style replacement.
/// Move the pinned original aside, then publish without replacement. If
/// either name is taken, keep the unexpected file and the verified original.
#[cfg(windows)]
fn publish_over(
    path: &Path,
    old: &File,
    commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    use crate::files;
    let backup = path.with_extension(format!("{}.previous", std::process::id()));
    files::identity(old).map_err(|_| invalid())?;
    files::rename(old, path, &backup)?;
    if let Err(e) = commit() {
        files::rename(old, &backup, path)?;
        return Err(e);
    }
    // A successful publication is final. A failed cleanup only leaves a
    // backup, never delete the newly published file as error recovery.
    files::discard(old, &backup);
    Ok(())
}

#[cfg(not(windows))]
fn publish(temp: &Path, path: &Path, current: Option<&File>, data: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(temp)?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        if current.is_none() {
            fs::hard_link(temp, path)?;
            fs::remove_file(temp)
        } else {
            fs::rename(temp, path)
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

/// All historic v1 profiles contain at least three booleans and two offsets.
/// A future extension or a damaged toggle must not overwrite the old file
/// or silently switch off controller navigation.
fn recognized(text: &str) -> bool {
    if text.lines().count() != 1 || text.len() as u64 > MAX_BYTES[0] {
        return false;
    }
    let fields = text.split_whitespace().collect::<Vec<_>>();
    if !matches!(fields.len(), 6..=11 | 13) || fields[0] != "v1" {
        return false;
    }
    for (i, &v) in fields.iter().enumerate().take(11).skip(1) {
        let ok = match i {
            4 | 5 => matches!(v, "-2" | "-1" | "0" | "1" | "2"),
            8 => v
                .parse::<u8>()
                .is_ok_and(|n| Theme::from_code(n) as u8 == n),
            9 => v.parse().ok().and_then(Modules::from_code).is_some(),
            _ => matches!(v, "0" | "1"),
        };
        if !ok {
            return false;
        }
    }
    fields.len() <= 11
        || Preferences::default()
            .read_extension(fields[11..].iter().copied())
            .is_some()
}

pub fn load_appearance() -> Option<String> {
    let path = launch::favorites_path()?.with_file_name("appearance.txt");
    read(&path, MAX_BYTES[0]).filter(|s| recognized(s))
}

fn save_at(path: &Path, text: &str) -> io::Result<()> {
    update(path, MAX_BYTES[0], |old| {
        (recognized(text) && old.is_none_or(recognized)).then(|| text.to_owned())
    })
}

pub fn save_appearance(text: &str) -> bool {
    launch::favorites_path()
        .is_some_and(|p| save_at(&p.with_file_name("appearance.txt"), text).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    const EARLY: &str = "v1 1 0 1 -1 2\n";
    const PREVIOUS: &str = "v1 0 1 0 0 0 1 0 3 6 1\n";
    const NOW: &str = "v1 1 0 0 -1 2 0 1 4 63 0 s3 10211011112210001\n";

    fn scratch() -> PathBuf {
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let folder = std::env::temp_dir().join(format!("lp-pref-{}-{n}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        folder.join("appearance.txt")
    }

    fn remove(path: &Path) {
        fs::remove_file(path).unwrap();
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn early_and_extended_settings_survive_repeated_switches() {
        let path = scratch();
        assert!(read(&path, MAX_BYTES[0]).is_none());
        for v in [EARLY, PREVIOUS, NOW, NOW, PREVIOUS, EARLY] {
            assert!(recognized(v));
            save_at(&path, v).unwrap();
            assert_eq!(read(&path, MAX_BYTES[0]).as_deref(), Some(v));
            assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        }
        remove(&path);
    }

    #[test]
    fn interrupted_unknown_and_future_formats_survive_failed_saves() {
        let path = scratch();
        for bad in [
            "",
            "v2 1 0 0 0 0\n",
            "v1 1 0 1\n",
            "v1 0 0 1 0 8\n",
            "v1 0 0 0 0 0 1 0 5 0 0\n",
            "v1 1 1 0 0 0 1 0 4 64 1\n",
            "v1 1 0 0 0 0 1 0 3 6 1 s3 000\n",
            "v1 1 0 0 0 0 1 0 3 6 1 s4 00000000000000000\n",
            "v1 1 0 0 0 0\nunrelated\n",
        ] {
            fs::write(&path, bad).unwrap();
            assert!(!recognized(bad));
            assert!(save_at(&path, NOW).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
        fs::write(&path, EARLY).unwrap();
        assert!(save_at(&path, "v1 1 1 1").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), EARLY);
        remove(&path);
    }

    #[test]
    fn links_collisions_and_invalid_bytes_are_never_replaced() {
        let path = scratch();
        let other = path.with_file_name("original");
        fs::write(&other, PREVIOUS).unwrap();
        fs::hard_link(&other, &path).unwrap();
        assert!(read(&path, MAX_BYTES[0]).is_none());
        assert!(save_at(&path, NOW).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), PREVIOUS);
        fs::remove_file(other).unwrap();
        let temp = path.with_extension(format!("{}.new", std::process::id()));
        fs::write(&temp, b"already there").unwrap();
        assert!(save_at(&path, NOW).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), PREVIOUS);
        assert_eq!(fs::read(&temp).unwrap(), b"already there");
        fs::remove_file(&temp).unwrap();
        fs::write(&path, b"\xff\xfe").unwrap();
        assert!(save_at(&path, NOW).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"\xff\xfe");
        remove(&path);
    }

    #[cfg(windows)]
    #[test]
    fn the_existing_handle_is_exclusive_through_publication_and_extra_streams_are_preserved() {
        let path = scratch();
        save_at(&path, PREVIOUS).unwrap();
        update(&path, MAX_BYTES[0], |old| {
            assert_eq!(old, Some(PREVIOUS));
            assert!(fs::rename(&path, path.with_file_name("other")).is_err());
            assert!(File::open(&path).is_err());
            Some(NOW.to_string())
        })
        .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), NOW);
        let stream = path.with_file_name("appearance.txt:notes");
        fs::write(&stream, b"keep").unwrap();
        assert!(read(&path, MAX_BYTES[0]).is_none());
        assert!(save_at(&path, PREVIOUS).is_err());
        assert_eq!(fs::read(&stream).unwrap(), b"keep");
        assert_eq!(fs::read_to_string(&path).unwrap(), NOW);
        remove(&path);
    }

    #[cfg(windows)]
    #[test]
    fn failed_publication_restores_the_original_without_overwriting_a_late_arrival() {
        let path = scratch();
        save_at(&path, EARLY).unwrap();
        let backup = path.with_extension(format!("{}.previous", std::process::id()));
        fs::write(&backup, b"reserved").unwrap();
        assert!(save_at(&path, NOW).is_err());
        assert_eq!(fs::read(&backup).unwrap(), b"reserved");
        assert_eq!(fs::read_to_string(&path).unwrap(), EARLY);
        fs::remove_file(&backup).unwrap();
        let old = open(&path, true).unwrap();
        assert!(publish_over(&path, &old, || Err(invalid())).is_err());
        drop(old);
        assert_eq!(fs::read_to_string(&path).unwrap(), EARLY);
        assert!(!backup.exists());
        let old = open(&path, true).unwrap();
        assert!(
            publish_over(&path, &old, || {
                fs::write(&path, b"incoming").unwrap();
                Err(invalid())
            })
            .is_err()
        );
        drop(old);
        assert_eq!(fs::read_to_string(&backup).unwrap(), EARLY);
        assert_eq!(fs::read(&path).unwrap(), b"incoming");
        fs::remove_file(backup).unwrap();
        remove(&path);
    }

    #[test]
    fn a_new_document_cannot_overwrite_a_file_created_after_the_edit_began() {
        let path = scratch();
        let result = update(&path, MAX_BYTES[0], |old| {
            assert_eq!(old, None);
            fs::write(&path, "untouched").unwrap();
            Some(NOW.into())
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "untouched");
        remove(&path);
    }
}
