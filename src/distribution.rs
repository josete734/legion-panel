//! One fixed inventory shared by the read-only lab, setup and first run.
//! A matching local manifest establishes consistency, not publisher identity.
pub const CONTENTS: [&str; 11] = [
    "Escritorio.exe",
    "LABORATORIO.md",
    "LEEME.txt",
    "Laboratorio.exe",
    "Practicar.exe",
    "legion-panel.exe",
    "licenses/dependencies.txt",
    "licenses/llvm-mingw.txt",
    "licenses/rust-library.html",
    "scripts/create-shortcut.ps1",
    "scripts/verify-windows.ps1",
];

/// Only the built-in inventory can name a file. Parse the entire manifest
/// before opening any member, so a malformed line cannot widen the read.
pub fn manifest_matches(manifest: &str, mut digest: impl FnMut(&str) -> Option<[u8; 32]>) -> bool {
    let mut expected = [None; CONTENTS.len()];
    for line in manifest.lines() {
        let Some((hex, name)) = line.split_once("  ") else {
            return false;
        };
        let Some(i) = CONTENTS.iter().position(|&s| s == name) else {
            return false;
        };
        if expected[i].is_some() || hex.len() != 64 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return false;
        }
        let mut bytes = [0; 32];
        for (index, byte) in bytes.iter_mut().enumerate() {
            let at = index * 2;
            let Ok(value) = u8::from_str_radix(&hex[at..at + 2], 16) else {
                return false;
            };
            *byte = value;
        }
        expected[i] = Some(bytes);
    }
    expected.iter().all(Option::is_some)
        && CONTENTS
            .iter()
            .zip(expected)
            .all(|(name, wanted)| digest(name) == wanted)
}

#[cfg(windows)]
pub fn sha256(bytes: &[u8]) -> Option<[u8; 32]> {
    // Windows 10 and later provide a built-in SHA-256 CNG pseudo-handle.
    // https://learn.microsoft.com/windows/win32/seccng/cng-algorithm-pseudo-handles
    use std::ffi::c_void;
    const SHA256: *mut c_void = 0x41usize as _;
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptHash(
            algorithm: *mut c_void,
            key: *const u8,
            key_len: u32,
            input: *const u8,
            len: u32,
            output: *mut u8,
            size: u32,
        ) -> i32;
    }
    let mut sum = [0; 32];
    let len = u32::try_from(bytes.len()).ok()?;
    // SAFETY: unkeyed operation, no callbacks or retained buffers. The
    // pseudo-handle is defined by the Windows SDK and must not be closed.
    let result = unsafe {
        BCryptHash(
            SHA256,
            std::ptr::null(),
            0,
            bytes.as_ptr(),
            len,
            sum.as_mut_ptr(),
            32,
        )
    };
    (result == 0).then_some(sum)
}

#[cfg(windows)]
pub fn current_package() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|path| verify_at(path.parent()?))
        .unwrap_or(false)
}

#[cfg(windows)]
pub fn verify_at(root: &std::path::Path) -> Option<bool> {
    use std::{
        io::Read,
        os::windows::fs::{MetadataExt, OpenOptionsExt},
        path::{Component, Prefix},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, GetDriveTypeW,
    };
    let Component::Prefix(prefix) = root.components().next()? else {
        return None;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return None;
    };
    let drive = [letter as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: drive is a local, NUL-terminated drive root.
    if !matches!(unsafe { GetDriveTypeW(drive.as_ptr()) }, 2 | 3) {
        return None;
    }
    // Keep every parent in place until the last hash, including the two
    // subdirectories. Never follow a junction, even if it appeared mid-read.
    let _licenses = crate::files::lock_chain(&root.join("licenses")).ok()?;
    let _scripts = crate::files::lock_chain(&root.join("scripts")).ok()?;
    let read = |name: &str, limit: u64| {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(root.join(name))
            .ok()?;
        let metadata = file.metadata().ok()?;
        crate::files::identity(&file).ok()?;
        if !metadata.is_file()
            || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || metadata.len() == 0
            || metadata.len() > limit
        {
            return None;
        }
        let mut data = Vec::new();
        file.take(limit + 1).read_to_end(&mut data).ok()?;
        (data.len() as u64 == metadata.len()).then_some(data)
    };
    let manifest = read("SHA256SUMS.txt", 4096)?;
    let text = std::str::from_utf8(&manifest).ok()?;
    Some(manifest_matches(text, |name| {
        sha256(&read(name, 16 << 20)?)
    }))
}
