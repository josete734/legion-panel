//! Operations on a selected item or the folder shown in the panel. None of the
//! public entry points accept a path or a command to execute.
use super::{Browser, Entry, Location};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Item {
    parent: Location,
    entry: Entry,
}

#[derive(Clone, Debug)]
pub enum Operation {
    CreateFolder(String),
    Rename(Item, String),
    Copy(Item),
    Move(Item),
}

impl Browser {
    pub fn item(&self, i: usize) -> Option<Item> {
        if self.home() || self.is_drive_list() || self.loading || self.failed {
            return None;
        }
        Some(Item {
            parent: self.location.clone(),
            entry: self.at(i)?.clone(),
        })
    }
}

/// A single ordinary Win32 path component. Reject ambiguous device names even
/// before an extension, trailing whitespace, alternate streams and bidi tricks.
pub fn valid_name(name: &str) -> bool {
    if name.is_empty()
        || name.trim() != name
        || name.starts_with('.')
        || name.ends_with('.')
        || name.contains(".{")
        || name.encode_utf16().count() > 255
        || name.chars().any(|c| {
            c.is_control()
                || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                    | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}' | '\u{feff}')
        })
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "AUX" | "CON" | "NUL" | "PRN" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) && !["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p).is_some_and(|s| {
            matches!(
                s,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    }) && !name.eq_ignore_ascii_case("desktop.ini")
        && !name.eq_ignore_ascii_case("autorun.inf")
}

impl Item {
    pub fn label(&self) -> String {
        self.entry.label()
    }
    pub fn is_dir(&self) -> bool {
        self.entry.directory
    }
    pub fn can_open(&self) -> bool {
        let Some(name) = self.entry.name.to_str() else {
            return false;
        };
        if self.is_dir() || !valid_name(name) {
            return false;
        }
        let extension = Path::new(name)
            .extension()
            .unwrap_or_default()
            .to_ascii_lowercase();
        matches!(
            extension.to_str(),
            Some(
                "txt"
                    | "pdf"
                    | "png"
                    | "jpg"
                    | "jpeg"
                    | "heic"
                    | "gif"
                    | "webp"
                    | "mp3"
                    | "wav"
                    | "flac"
                    | "m4a"
                    | "mp4"
                    | "mkv"
                    | "webm"
                    | "mov"
            )
        )
    }
    /// Invoke only in response to an explicit Open confirmation. The argument
    /// is an ordinary local document, with a fixed verb and no parameters.
    #[cfg(windows)]
    pub fn open(&self, permitted: impl Fn() -> bool) -> bool {
        use std::ptr::{null, null_mut};
        use windows_sys::{
            Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
            core::w,
        };
        if !self.can_open() || !permitted() {
            return false;
        }
        let Some(_quiet) = super::media::Quiet::begin() else {
            return false;
        };
        let Ok((_parent, path, _file)) = self.locked(false) else {
            return false;
        };
        let Some(path) = self.parent.shell_path(path) else {
            return false;
        };
        let wide = os::wide(&path);
        if !permitted() {
            return false;
        }
        // SAFETY: the absolute path and verb are NUL-terminated, and the
        // directory chain and document are held against replacement here.
        unsafe {
            ShellExecuteW(
                null_mut(),
                w!("open"),
                wide.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            ) as isize
                > 32
        }
    }

    fn locked(&self, moving: bool) -> Result<(FolderGuard, PathBuf, fs::File), &'static str> {
        if moving && self.parent.read_only() {
            return Err(READ_ONLY);
        }
        let parent = self.parent.locked()?;
        let name = self
            .entry
            .name
            .to_str()
            .filter(|n| valid_name(n))
            .ok_or(INVALID)?;
        let path = parent.path.join(name);
        let file = os::source(&path, moving).map_err(error)?;
        let m = file.metadata().map_err(error)?;
        if !super::ordinary(&m)
            || m.is_dir() != self.is_dir()
            || self.entry.created != m.created().ok()
            || (!self.is_dir()
                && (m.len() != self.entry.bytes || m.modified().ok() != self.entry.modified))
        {
            return Err(STALE);
        }
        Ok((parent, path, file))
    }
}

const INVALID: &str = "Elige un nombre válido sin rutas ni caracteres reservados.";
const STALE: &str = "El elemento cambió. Vuelve a abrir la carpeta.";
const CONFLICT: &str = "Ya existe ese nombre. No se reemplazó nada.";
const CANCELLED: &str = "Operación cancelada.";
const READ_ONLY: &str = "Unidad de solo lectura. Elige una de las seis carpetas de inicio.";
const VOLUME: &str = "Solo puedes mover dentro de la misma unidad.";

fn error(e: io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::AlreadyExists => CONFLICT,
        io::ErrorKind::PermissionDenied => "Acceso denegado. Comprueba los permisos.",
        io::ErrorKind::NotFound => STALE,
        io::ErrorKind::StorageFull => "No hay espacio suficiente.",
        io::ErrorKind::CrossesDevices => VOLUME,
        io::ErrorKind::Interrupted => CANCELLED,
        _ => "No se pudo completar. Comprueba si el elemento está en uso.",
    }
}

struct FolderGuard {
    path: PathBuf,
    #[cfg(windows)]
    _parents: Vec<fs::File>,
}

impl Location {
    fn locked(&self) -> Result<FolderGuard, &'static str> {
        let path = self.resolve().ok_or(STALE)?;
        #[cfg(windows)]
        let _parents = os::lock_chain(&path).map_err(error)?;
        // Recheck the selected directories after pinning their names.
        if self.resolve().as_ref() != Some(&path) {
            return Err(STALE);
        }
        Ok(FolderGuard {
            path,
            #[cfg(windows)]
            _parents,
        })
    }

    /// The caller confirms the command and supplies the current destination.
    /// On success refresh the destination and select the returned basename.
    pub fn apply(
        &self,
        op: Operation,
        permitted: &dyn Fn() -> bool,
    ) -> Result<String, &'static str> {
        if !permitted() {
            return Err(CANCELLED);
        }
        if self.read_only()
            || matches!(&op, Operation::Move(item) | Operation::Rename(item, _) if item.parent.read_only())
        {
            return Err(READ_ONLY);
        }
        let dest = self.locked()?;
        let name = match &op {
            Operation::CreateFolder(s) | Operation::Rename(_, s) => s.clone(),
            Operation::Copy(item) | Operation::Move(item) => item.label(),
        };
        if !valid_name(&name) {
            return Err(INVALID);
        }
        let target = dest.path.join(&name);
        // Preflight for a useful error even on dangling links. Exclusivity
        // itself is enforced by each OS operation, never by this check.
        match fs::symlink_metadata(&target) {
            Ok(_) => return Err(CONFLICT),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(error(e)),
        }
        let depth_limit = self.stack.len() >= super::DEPTH;
        let too_deep = "Se ha alcanzado la profundidad máxima.";
        match op {
            Operation::CreateFolder(_) => {
                if depth_limit {
                    return Err(too_deep);
                }
                if !permitted() {
                    return Err(CANCELLED);
                }
                fs::create_dir(&target).map_err(error)?;
            }
            Operation::Copy(item) => {
                if item.is_dir() {
                    return Err("Solo puedes copiar archivos.");
                }
                let _quiet = super::media::Quiet::begin().ok_or(STALE)?;
                let (_parent, source, _file) = item.locked(false)?;
                let still_here = || permitted() && item.parent.current();
                if !still_here() {
                    return Err(CANCELLED);
                }
                os::copy(&source, &target, &still_here).map_err(error)?;
            }
            Operation::Rename(ref item, _) | Operation::Move(ref item) => {
                let (parent, source, file) = item.locked(true)?;
                if matches!(op, Operation::Rename(..)) {
                    if parent.path != dest.path {
                        return Err(STALE);
                    }
                    if !item.is_dir()
                        && !source
                            .extension()
                            .unwrap_or_default()
                            .eq_ignore_ascii_case(target.extension().unwrap_or_default())
                    {
                        return Err("Conserva la extensión original del archivo.");
                    }
                }
                if item.is_dir() {
                    if depth_limit {
                        return Err(too_deep);
                    }
                    if dest.path.starts_with(&source) {
                        return Err("No puedes mover una carpeta dentro de sí misma.");
                    }
                }
                if !permitted() {
                    return Err(CANCELLED);
                }
                os::rename(&file, &source, &target).map_err(error)?;
            }
        }
        Ok(name)
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::{
        ffi::c_void,
        os::windows::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        },
        ptr::null_mut,
    };
    use windows_sys::Win32::{Foundation::HANDLE, Storage::FileSystem::*};

    pub fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    /// Pin every directory from the drive down, opening reparse points as
    /// such instead of following them. Do not share delete/rename access.
    pub fn lock_chain(path: &Path) -> io::Result<Vec<fs::File>> {
        let mut chain: Vec<_> = path.ancestors().collect();
        chain.pop(); // The drive root has already passed GetDriveTypeW.
        chain
            .into_iter()
            .rev()
            .map(|dir| {
                let f = fs::OpenOptions::new()
                    // Attribute-only opens are exempt from Win32 sharing rules.
                    .access_mode(FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
                    .open(dir)?;
                let m = f.metadata()?;
                if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(io::ErrorKind::NotFound.into());
                }
                Ok(f)
            })
            .collect()
    }

    pub fn source(path: &Path, moving: bool) -> io::Result<fs::File> {
        fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES | if moving { DELETE } else { FILE_READ_DATA })
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    }

    pub fn rename(file: &fs::File, _: &Path, target: &Path) -> io::Result<()> {
        let dest = wide(target);
        let len = (dest.len() - 1) * size_of::<u16>();
        let bytes = size_of::<FILE_RENAME_INFO>() + len;
        // The extra allocation holds the variable-length FileName. Zero
        // initialization selects ReplaceIfExists=false and no RootDirectory.
        let mut buf = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        // SAFETY: usize alignment covers the pointer-aligned struct, the
        // inline first WCHAR plus len bytes fit dest including its NUL.
        // The handle with DELETE rights remains live throughout the call.
        let ok = unsafe {
            (*info).FileNameLength = len as u32;
            std::ptr::copy_nonoverlapping(
                dest.as_ptr(),
                (&raw mut (*info).FileName).cast::<u16>(),
                dest.len(),
            );
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileRenameInfo,
                info.cast(),
                bytes as u32,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    struct Check<'a> {
        permit: &'a dyn Fn() -> bool,
        last: std::cell::Cell<Option<std::time::Instant>>,
    }

    unsafe extern "system" fn progress(
        total: i64,
        done: i64,
        _: i64,
        _: i64,
        _: u32,
        _: u32,
        _: HANDLE,
        _: HANDLE,
        data: *const c_void,
    ) -> u32 {
        // SAFETY: CopyFileExW invokes this callback synchronously and the
        // pointer refers to the check in copy() for the entire call.
        let check = unsafe { &*data.cast::<Check<'_>>() };
        // Permission includes a process scan. Always check at the start and
        // end, but do not repeat it for every block of a large file.
        let now = std::time::Instant::now();
        if done < total
            && check
                .last
                .get()
                .is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(20))
        {
            return PROGRESS_CONTINUE;
        }
        check.last.set(Some(now));
        if (check.permit)() {
            PROGRESS_CONTINUE
        } else {
            PROGRESS_CANCEL
        }
    }

    pub fn copy(source: &Path, target: &Path, permitted: &dyn Fn() -> bool) -> io::Result<()> {
        // Use the native copier to retain NTFS streams, including zone
        // information. COPY_SYMLINK makes even a dangling destination link
        // conflict. The source is already verified and pinned, never a link.
        let (from, to) = (wide(source), wide(target));
        let check = Check {
            permit: permitted,
            last: Default::default(),
        };
        // SAFETY: both paths are NUL-terminated. All callback state is kept
        // on this stack for the duration of the synchronous operation.
        let ok = unsafe {
            CopyFileExW(
                from.as_ptr(),
                to.as_ptr(),
                Some(progress),
                (&raw const check).cast(),
                null_mut(),
                COPY_FILE_FAIL_IF_EXISTS | COPY_FILE_COPY_SYMLINK,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_REQUEST_ABORTED as i32)
        {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Err(err)
    }
}

// Portable test host. The GUI is only built for Windows.
#[cfg(not(windows))]
mod os {
    use super::*;
    use std::io::{Read, Write};

    pub fn source(path: &Path, _: bool) -> io::Result<fs::File> {
        if !super::super::ordinary(&fs::symlink_metadata(path)?) {
            return Err(io::ErrorKind::NotFound.into());
        }
        fs::File::open(path)
    }

    pub fn copy(source: &Path, target: &Path, permitted: &dyn Fn() -> bool) -> io::Result<()> {
        let mut input = fs::File::open(source)?;
        let mut output = fs::File::create_new(target)?;
        let mut buf = vec![0; 65536];
        let result = (|| {
            loop {
                if !permitted() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let n = input.read(&mut buf)?;
                if n == 0 {
                    return output.flush();
                }
                output.write_all(&buf[..n])?;
            }
        })();
        if result.is_err() {
            use std::os::unix::fs::MetadataExt;
            if let (Ok(a), Ok(b)) = (output.metadata(), fs::symlink_metadata(target))
                && (a.dev(), a.ino()) == (b.dev(), b.ino())
            {
                let _ = fs::remove_file(target);
            }
        }
        result
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn rename(_: &fs::File, source: &Path, target: &Path) -> io::Result<()> {
        use std::{
            ffi::{CString, c_char},
            os::unix::ffi::OsStrExt,
        };
        let src = CString::new(source.as_os_str().as_bytes())?;
        let dst = CString::new(target.as_os_str().as_bytes())?;
        unsafe extern "C" {
            #[cfg(target_os = "macos")]
            fn renamex_np(from: *const c_char, to: *const c_char, flags: u32) -> i32;
            #[cfg(target_os = "linux")]
            fn renameat2(
                oldfd: i32,
                from: *const c_char,
                newfd: i32,
                to: *const c_char,
                flags: u32,
            ) -> i32;
        }
        // SAFETY: C strings live across the native no-replace rename.
        #[cfg(target_os = "macos")]
        let result = unsafe {
            renamex_np(src.as_ptr(), dst.as_ptr(), 4 /* RENAME_EXCL */)
        };
        #[cfg(target_os = "linux")]
        let result = unsafe {
            renameat2(
                -100,
                src.as_ptr(),
                -100,
                dst.as_ptr(),
                1, /* RENAME_NOREPLACE */
            )
        };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub fn rename(_: &fs::File, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir();
            #[cfg(unix)]
            let dir = dir.canonicalize().unwrap();
            let root = dir.join(format!(
                "legion-panel-files-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
        // Only the test can inject a private root. No lookup of user folders.
        fn browser(&self) -> Browser {
            let mut b = Browser::default();
            b.location.root = Some(self.0.clone());
            b.location.stack.push((b.list.entries[0].clone(), 0));
            refresh(&mut b);
            b
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn refresh(b: &mut Browser) {
        let listing = b.location.read(&|| true).unwrap();
        b.finish(Some(listing), None);
    }

    #[test]
    fn drive_views_cannot_be_write_targets_or_sources_of_moves() {
        let mut b = Browser::default();
        let mut document = b.list.entries.remove(0);
        document.name = "photo.jpg".into();
        document.directory = false;
        b.drives();
        let create = || Operation::CreateFolder("New".into());
        assert_eq!(b.location.apply(create(), &|| true), Err(READ_ONLY));
        b.finish(Some(super::super::Listing::sample_drives()), None);
        b.enter(1);
        b.finish(
            Some(super::super::Listing {
                entries: vec![document],
                partial: false,
            }),
            None,
        );
        let item = b.item(0).unwrap();
        assert!(item.can_open());
        assert_eq!(b.location.apply(create(), &|| true), Err(READ_ONLY));
        assert_eq!(
            b.location.apply(Operation::Copy(item.clone()), &|| true),
            Err(READ_ONLY)
        );
        // The captured source retains the restriction even after navigating away.
        b.up();
        b.up();
        assert_eq!(
            b.location.apply(Operation::Move(item.clone()), &|| true),
            Err(READ_ONLY)
        );
        assert_eq!(
            b.location
                .apply(Operation::Rename(item.clone(), "new.jpg".into()), &|| true),
            Err(READ_ONLY)
        );
        assert_eq!(item.locked(false).err(), Some(STALE));
        assert_eq!(item.locked(true).err(), Some(READ_ONLY));
    }

    #[test]
    fn names_are_single_windows_components() {
        for name in [
            "",
            ".",
            "..",
            ".secret",
            "a/b",
            r"..\s",
            r"C:\test",
            "file:stream",
            "CON",
            "con.txt",
            "PRN",
            "NUL .txt",
            "Aux.doc",
            "LPT2",
            "Com9.A.B",
            "COM¹",
            "lpt³.exe",
            "CONOUT$",
            "file.",
            "a ",
            " a",
            "a?",
            "a*",
            "name\u{202e}txt",
            "a\0b",
            "System.{id}",
            "Desktop.ini",
            "AUTORUN.inf",
        ] {
            assert!(!valid_name(name), "{name:?}");
        }
        assert!(!valid_name(&"😀".repeat(128)));
        for name in ["Día 1", "Café & notas (2).txt", "COM10", "Las fotos de Ana"] {
            assert!(valid_name(name), "{name}");
        }
    }

    #[test]
    fn opening_is_limited_to_documents_even_with_multiple_extensions() {
        assert!(Browser::default().item(0).is_none());
        let dir = Fixture::new();
        for name in [
            "nota.txt",
            "a.PDF",
            "prueba.heic",
            "programa.exe",
            "nota.pdf.lnk",
            "a.url",
            "clip.jpg.cmd",
            "run.ps1",
            "index.html",
            "documento.docm",
            "datos",
        ] {
            fs::write(dir.0.join(name), []).unwrap();
        }
        fs::create_dir(dir.0.join("folder.txt")).unwrap();
        let b = dir.browser();
        assert_eq!(b.count(), 12);
        for i in 0..b.count() {
            let item = b.item(i).unwrap();
            assert_eq!(
                item.can_open(),
                matches!(item.label().as_str(), "nota.txt" | "a.PDF" | "prueba.heic")
            );
            #[cfg(windows)]
            assert!(!item.open(|| false));
        }
    }

    #[test]
    fn native_operations_bind_origin_keep_extension_and_restore_selection() {
        use Operation::*;
        let dir = Fixture::new();
        let original = dir.0.join("Mi foto.txt");
        fs::write(&original, b"original").unwrap();
        let mut b = dir.browser();
        let yes = || true;
        let src = b.item(0).unwrap();
        assert!(
            b.location
                .apply(Rename(src.clone(), "Demo.exe".into()), &yes)
                .is_err()
        );
        let renamed = b
            .location
            .apply(Rename(src, "Álbum.txt".into()), &yes)
            .unwrap();
        assert!(!original.exists());
        b.location
            .apply(CreateFolder("Destino".into()), &yes)
            .unwrap();
        let listing = b.location.read(&yes);
        assert_eq!(b.finish(listing, Some((renamed, 0))), 1);
        b.filter("album", 0);
        let picked = b.item(0).unwrap();
        b.filter("", 0);
        assert!(b.enter(0));
        refresh(&mut b);
        assert_eq!(
            b.location.apply(Copy(picked.clone()), &yes).unwrap(),
            "Álbum.txt"
        );
        assert_eq!(
            fs::read(dir.0.join("Destino/Álbum.txt")).unwrap(),
            b"original"
        );
        assert_eq!(b.location.apply(Move(picked.clone()), &yes), Err(CONFLICT));
        assert_eq!(fs::read(dir.0.join("Álbum.txt")).unwrap(), b"original");
        refresh(&mut b);
        b.location
            .apply(Rename(b.item(0).unwrap(), "Copia.txt".into()), &yes)
            .unwrap();
        assert_eq!(b.location.apply(Move(picked), &yes).unwrap(), "Álbum.txt");
        assert!(!dir.0.join("Álbum.txt").exists());
        assert_eq!(
            fs::read(dir.0.join("Destino/Álbum.txt")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn folder_move_never_merges_or_descends_into_itself() {
        use Operation::*;
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("A")).unwrap();
        fs::create_dir(dir.0.join("B")).unwrap();
        fs::write(dir.0.join("A/file.txt"), b"preserve").unwrap();
        let mut b = dir.browser();
        let yes = || true;
        let folder = b.item(0).unwrap();
        assert_eq!(
            b.location.apply(Rename(folder.clone(), "B".into()), &yes),
            Err(CONFLICT)
        );
        b.enter(0);
        assert!(b.location.apply(Move(folder.clone()), &yes).is_err());
        b.up().unwrap();
        refresh(&mut b);
        b.enter(1);
        assert!(b.location.apply(Copy(folder.clone()), &yes).is_err());
        b.location.apply(Move(folder), &yes).unwrap();
        refresh(&mut b);
        b.location
            .apply(Rename(b.item(0).unwrap(), "Nueva".into()), &yes)
            .unwrap();
        assert_eq!(
            fs::read(dir.0.join("B/Nueva/file.txt")).unwrap(),
            b"preserve"
        );
    }

    #[test]
    fn conflicts_after_validation_never_replace_a_new_destination() {
        use Operation::*;
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("B")).unwrap();
        fs::write(dir.0.join("f.txt"), b"source").unwrap();
        let mut b = dir.browser();
        let source = b.item(1).unwrap();
        let dst = dir.0.join("B/f.txt");
        b.enter(0);
        for op in [Copy(source.clone()), Move(source.clone())] {
            let calls = Cell::new(0);
            let race = || {
                calls.set(calls.get() + 1);
                if calls.get() == 2 {
                    fs::write(&dst, b"other").unwrap();
                }
                true
            };
            assert!(b.location.apply(op, &race).is_err());
            assert_eq!(fs::read(&dst).unwrap(), b"other");
            assert_eq!(fs::read(dir.0.join("f.txt")).unwrap(), b"source");
            fs::remove_file(&dst).unwrap();
        }
    }

    #[test]
    fn cancelled_and_stale_operations_leave_the_source_intact() {
        use Operation::*;
        let dir = Fixture::new();
        let source = dir.0.join("big.txt");
        fs::write(&source, vec![42u8; 2 * 1024 * 1024]).unwrap();
        fs::create_dir(dir.0.join("B")).unwrap();
        let mut b = dir.browser();
        let picked = b.item(1).unwrap();
        assert!(
            b.location
                .apply(CreateFolder("../bad".into()), &|| true)
                .is_err()
        );
        assert_eq!(
            b.location.apply(CreateFolder("ok".into()), &|| false),
            Err(CANCELLED)
        );
        assert!(!dir.0.join("ok").exists());
        b.enter(0);
        let n = Cell::new(0);
        assert_eq!(
            b.location.apply(Copy(picked.clone()), &|| {
                n.set(n.get() + 1);
                n.get() <= 2
            }),
            Err(CANCELLED)
        );
        assert!(!dir.0.join("B/big.txt").exists());
        assert_eq!(fs::metadata(&source).unwrap().len(), 2 * 1024 * 1024);
        fs::write(&source, b"changed").unwrap();
        assert_eq!(b.location.apply(Move(picked), &|| true), Err(STALE));
        assert_eq!(fs::read(&source).unwrap(), b"changed");
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_redirect_a_saved_item_or_the_destination() {
        use std::os::unix::fs::symlink;
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("folder")).unwrap();
        fs::write(dir.0.join("note.txt"), b"source").unwrap();
        let mut b = dir.browser();
        let item = b.item(1).unwrap();
        b.enter(0);
        let yes = || true;
        let source = dir.0.join("note.txt");
        let target = dir.0.join("folder/note.txt");
        symlink(dir.0.join("absent"), &target).unwrap();
        assert_eq!(
            b.location.apply(Operation::Copy(item.clone()), &yes),
            Err(CONFLICT)
        );
        assert!(!dir.0.join("absent").exists());
        fs::remove_file(&target).unwrap();
        fs::remove_file(&source).unwrap();
        symlink(dir.0.join("absent"), &source).unwrap();
        assert!(b.location.apply(Operation::Move(item), &yes).is_err());
        fs::remove_dir(dir.0.join("folder")).unwrap();
        symlink(&dir.0, dir.0.join("folder")).unwrap();
        assert!(
            b.location
                .apply(Operation::CreateFolder("out".into()), &yes)
                .is_err()
        );
        assert!(!dir.0.join("out").exists());
    }
}
