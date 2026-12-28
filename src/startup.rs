//! Opening the desktop when the user signs in: a shortcut in their Startup
//! folder, which Windows lists with the others and can switch off. Nothing
//! else of the session changes. A shortcut of somebody else is left alone.

/// How it is on this account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Startup {
    #[default]
    Unknown,
    Off,
    On,
    /// The shortcut is there, and switched off in the settings of Windows.
    Stopped,
    /// It opens another copy of the panel.
    Elsewhere,
    /// Something else has its name.
    Taken,
}

impl Startup {
    pub fn note(self) -> &'static str {
        match self {
            Self::Unknown => "Estado sin confirmar. Pulsa para volver a comprobarlo.",
            Self::Off => {
                "Actívalo para que el escritorio se abra solo cuando inicies sesión en esta cuenta."
            }
            Self::On => {
                "El escritorio se abre solo al iniciar sesión. Desactívalo antes de borrar su carpeta."
            }
            Self::Stopped => {
                "Está desactivado en las aplicaciones de inicio de Windows. Púlsalo para abrir ese ajuste."
            }
            Self::Elsewhere => {
                "El acceso de inicio lleva a otra copia del panel. Púlsalo para que lleve a esta."
            }
            Self::Taken => {
                "La carpeta Inicio de Windows ya tiene otro elemento con ese nombre. El panel no lo toca."
            }
        }
    }
}

/// The description identifies links created by this switch. A matching
/// filename alone does not give us permission to replace somebody else's link.
#[cfg(any(test, windows))]
const MARKER: &str = "Legion Panel · Abrir el escritorio al iniciar sesión";

#[cfg(any(test, windows))]
fn judge(
    target: &str,
    description: &str,
    has_arguments: bool,
    launcher: &str,
    stopped: bool,
) -> Startup {
    let (target, launcher) = (target.to_lowercase(), launcher.to_lowercase());
    if description != MARKER
        || has_arguments
        || !crate::launch::local_path(&target)
        || target.rsplit('\\').next() != launcher.rsplit('\\').next()
    {
        Startup::Taken
    } else if target != launcher {
        Startup::Elsewhere
    } else if stopped {
        Startup::Stopped
    } else {
        Startup::On
    }
}

#[test]
fn only_a_shortcut_to_this_copy_counts_and_any_other_is_told_apart() {
    const HERE: &str = r"C:\Users\José\Legion Panel\0.15.0\Escritorio.exe";
    assert_eq!(judge(HERE, MARKER, false, HERE, false), Startup::On);
    assert_eq!(judge(HERE, MARKER, false, HERE, true), Startup::Stopped);
    for path in [HERE, r"D:\Otra\Escritorio.exe"] {
        assert_eq!(judge(path, "", false, HERE, false), Startup::Taken);
        assert_eq!(judge(path, "Otra app", false, HERE, false), Startup::Taken);
    }
    // It has to lead here before being switched on is of any use.
    assert_eq!(
        judge(r"D:\Otra\Escritorio.exe", MARKER, false, HERE, true),
        Startup::Elsewhere
    );
    for (target, options, expected) in [
        (
            r"c:\users\josÉ\legion panel\0.15.0\escritorio.EXE",
            "",
            Startup::On,
        ),
        (r"D:\Otra\Escritorio.exe", "", Startup::Elsewhere),
        (HERE, "--recuperar", Startup::Taken),
        (r"C:\Windows\notepad.exe", "", Startup::Taken),
        (r"C:\Otra\legion-panel.exe", "", Startup::Taken),
        (r"C:\Otra\No es Escritorio.exe", "", Startup::Taken),
        (r"\\servidor\apps\Escritorio.exe", "", Startup::Taken),
        ("Escritorio.exe", "", Startup::Taken),
        ("", "", Startup::Taken),
    ] {
        assert_eq!(
            judge(target, MARKER, !options.is_empty(), HERE, false),
            expected,
            "{target} {options}"
        );
    }
}

#[cfg(windows)]
pub use native::{UNREAD, settle};

#[cfg(windows)]
mod native {
    use super::*;
    use crate::{
        files::{identity, lock_chain},
        launch::{Folder, known_folder},
        rescue::windows::LAUNCHER,
    };
    use std::{
        fs::{File, OpenOptions},
        io::{self, Read, Seek, Write},
        os::windows::{
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        },
        path::Path,
        ptr::null_mut,
    };
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize, IPersistStream, STREAM_SEEK_END, STREAM_SEEK_SET,
            },
            UI::Shell::{IShellLinkW, SHCreateMemStream, SLGP_RAWPATH, ShellLink},
        },
        core::{Interface, PCWSTR},
    };
    use windows_sys::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, MAX_PATH},
            Storage::FileSystem::*,
            System::Registry::*,
        },
        core::w,
    };

    const NAME: &str = "Legion Panel.lnk";
    pub const UNREAD: &str = "No se pudo comprobar qué se abre al iniciar sesión.";
    const UNCHANGED: &str = "No se pudo cambiar. Vuelve a intentarlo.";
    const LIMIT: u64 = 1024 * 1024;

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: balances the successful call in with_link on this thread.
            unsafe { CoUninitialize() };
        }
    }

    fn with_link<T>(work: impl FnOnce(IShellLinkW) -> Option<T>) -> Option<T> {
        // SAFETY: the apartment outlives the link and all its interfaces.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .ok()?;
        let _apartment = Apartment;
        work(unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?)
    }

    // Use the bytes from the open file. Looking the path up again through
    // Explorer would let the checked link and the one we change differ.
    fn inspect(bytes: &[u8], launcher: &str, stopped: bool) -> Option<Startup> {
        with_link(|link| {
            let mut path = [0; MAX_PATH as usize];
            let mut description = [0; 1024];
            // Only whether any arguments exist matters, never their contents.
            let mut args = [0; 260];
            // SAFETY: bounded input, writable buffers, no Resolve or execution.
            unsafe {
                let stream = SHCreateMemStream(Some(bytes))?;
                link.cast::<IPersistStream>().ok()?.Load(&stream).ok()?;
                link.GetDescription(&mut description).ok()?;
                link.GetArguments(&mut args).ok()?;
                link.GetPath(&mut path, null_mut(), SLGP_RAWPATH.0 as u32)
                    .ok()?;
            }
            let text = |b: &[u16]| {
                let n = b.iter().position(|&c| c == 0)?;
                // A completely full buffer may have been truncated.
                if n + 1 == b.len() {
                    return None;
                }
                String::from_utf16(&b[..n]).ok()
            };
            Some(judge(
                &text(&path)?,
                &text(&description)?,
                args[0] != 0,
                launcher,
                stopped,
            ))
        })
    }

    // Let Windows build the complete shortcut in memory before changing a file.
    fn shortcut(launcher: &str, description: &str) -> Option<Vec<u8>> {
        with_link(|link| {
            let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
            let (path, description) = (wide(launcher), wide(description));
            // SAFETY: the two names are terminated, the stream owns its
            // storage, and the checked length fits the destination buffer.
            unsafe {
                link.SetPath(PCWSTR(path.as_ptr())).ok()?;
                link.SetDescription(PCWSTR(description.as_ptr())).ok()?;
                let stream = SHCreateMemStream(None)?;
                link.cast::<IPersistStream>()
                    .ok()?
                    .Save(&stream, true)
                    .ok()?;
                let mut size = 0;
                stream.Seek(0, STREAM_SEEK_END, Some(&mut size)).ok()?;
                if !(1..=LIMIT).contains(&size) {
                    return None;
                }
                stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
                let mut bytes = vec![0; size as usize];
                let mut read = 0;
                stream
                    .Read(bytes.as_mut_ptr().cast(), size as u32, Some(&mut read))
                    .ok()
                    .ok()?;
                (read as u64 == size).then_some(bytes)
            }
        })
    }

    /// Remove only the open file whose contents we checked.
    fn remove(file: &File) -> bool {
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: the handle and the fixed-size structure outlive the call.
        unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileDispositionInfo,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            ) != 0
        }
    }

    fn write(file: &mut File, data: &[u8]) -> io::Result<()> {
        file.rewind()?;
        file.write_all(data)?;
        file.set_len(data.len() as u64)?;
        file.sync_all()
    }

    pub fn settle(
        seen: Option<Startup>,
        permitted: &dyn Fn() -> bool,
    ) -> Result<Startup, &'static str> {
        let folder = known_folder(Folder::Startup).ok_or(UNREAD)?;
        let program = std::env::current_exe().map_err(|_| UNREAD)?;
        let launcher = program.with_file_name(LAUNCHER);
        if matches!(seen, Some(Startup::Off | Startup::Elsewhere)) && !launcher.is_file() {
            return Err(UNCHANGED);
        }
        change(&folder.join(NAME), &launcher, stopped()?, seen, permitted)
    }

    /// Re-read before acting on the state that was visible when pressed.
    /// The original stays pinned throughout a change, even during the last
    /// permission check. A new shortcut must claim a genuinely free name.
    fn change(
        path: &Path,
        launcher: &Path,
        stopped: bool,
        seen: Option<Startup>,
        permitted: &dyn Fn() -> bool,
    ) -> Result<Startup, &'static str> {
        use Startup::*;
        let _parents = lock_chain(path.parent().ok_or(UNREAD)?).map_err(|_| UNREAD)?;
        let launcher = launcher.to_str().ok_or(UNREAD)?;
        let access = match seen {
            Some(On) => DELETE,
            Some(Elsewhere) => FILE_GENERIC_WRITE,
            _ => 0,
        };
        let mut original = Vec::new();
        let current = match open_link(path, access) {
            Ok(mut file) => {
                let m = file.metadata().map_err(|_| UNREAD)?;
                if !m.is_file()
                    || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
                    || identity(&file).is_err()
                    || m.len() > LIMIT
                {
                    return Ok(Taken);
                }
                (&mut file)
                    .take(LIMIT + 1)
                    .read_to_end(&mut original)
                    .map_err(|_| UNREAD)?;
                if original.len() as u64 > LIMIT {
                    return Ok(Taken);
                }
                Some(file)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => return Err(UNREAD),
        };
        let now = if current.is_some() {
            inspect(&original, launcher, stopped).ok_or(UNREAD)?
        } else {
            Off
        };
        if seen != Some(now) || !matches!(now, Off | On | Elsewhere) {
            return Ok(now);
        }
        if now == On {
            let file = current.as_ref().ok_or(UNREAD)?;
            return if permitted() && remove(file) {
                Ok(Off)
            } else {
                Err(UNCHANGED)
            };
        }
        let bytes = shortcut(launcher, MARKER).ok_or(UNCHANGED)?;
        let result = inspect(&bytes, launcher, stopped).ok_or(UNCHANGED)?;
        if !matches!(result, On | Stopped) || !permitted() {
            return Err(UNCHANGED);
        }
        let mut file = match current {
            Some(file) => file,
            None => OpenOptions::new()
                .write(true)
                .create_new(true)
                .access_mode(FILE_GENERIC_WRITE | DELETE)
                .share_mode(0)
                .open(path)
                .map_err(|_| UNCHANGED)?,
        };
        if write(&mut file, &bytes).is_err() {
            if now == Off {
                remove(&file);
            } else {
                let _ = write(&mut file, &original);
            }
            return Err(UNCHANGED);
        }
        Ok(result)
    }

    fn open_link(path: &Path, access: u32) -> io::Result<File> {
        // A superseded status read may still have the file open. Let the
        // press re-read it and take exclusive write/delete rights straight away.
        let sharing = if access == 0 {
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
        } else {
            FILE_SHARE_READ
        };
        OpenOptions::new()
            .access_mode(FILE_GENERIC_READ | access)
            .share_mode(sharing)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    }

    /// Windows keeps there what is switched off in its settings, by the name
    /// of each shortcut. The first byte is odd for those.
    fn stopped() -> Result<bool, &'static str> {
        let mut data = [0u8; 32];
        let mut bytes = data.len() as u32;
        // SAFETY: the names are static and terminated, and the size is that
        // of the writable buffer.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(
                    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder"
                ),
                w!("Legion Panel.lnk"),
                RRF_RT_REG_BINARY,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        approval(result, bytes, data[0])
    }

    fn approval(result: u32, bytes: u32, first: u8) -> Result<bool, &'static str> {
        match result {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(false),
            ERROR_SUCCESS if bytes > 0 => Ok(first & 1 != 0),
            _ => Err(UNREAD),
        }
    }

    #[test]
    fn missing_and_unreadable_startup_settings_are_different() {
        use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_MORE_DATA};
        assert_eq!(approval(ERROR_FILE_NOT_FOUND, 0, 0), Ok(false));
        assert_eq!(approval(ERROR_PATH_NOT_FOUND, 0, 0), Ok(false));
        assert_eq!(approval(ERROR_SUCCESS, 12, 2), Ok(false));
        assert_eq!(approval(ERROR_SUCCESS, 12, 3), Ok(true));
        assert_eq!(approval(ERROR_SUCCESS, 0, 0), Err(UNREAD));
        assert_eq!(approval(ERROR_MORE_DATA, 50, 0), Err(UNREAD));
        assert_eq!(approval(ERROR_ACCESS_DENIED, 32, 0), Err(UNREAD));
    }

    /// In a folder of its own, never in the one Windows reads.
    #[test]
    fn the_shortcut_comes_and_goes_and_one_of_somebody_else_stays() {
        use std::{fs, time::SystemTime};
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let folder = std::env::temp_dir().join(format!(
            "legion-panel-startup-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir(&folder).unwrap();
        let path = folder.join(NAME);
        let here = folder.join("Uno ñ").join(LAUNCHER);
        let other = folder.join("Dos").join(LAUNCHER);
        let settle = |launcher: &Path, seen, allowed: bool| {
            change(&path, launcher, false, seen, &|| allowed)
        };
        use Startup::*;
        assert_eq!(settle(&here, None, true), Ok(Off));
        assert_eq!(settle(&here, Some(Off), false), Err(UNCHANGED));
        // It is no longer what was on show.
        assert_eq!(settle(&here, Some(On), true), Ok(Off));
        assert!(!path.exists());

        // A file appeared between the first reading and the last check.
        let collision = change(&path, &here, false, Some(Off), &|| {
            fs::write(&path, "other program").unwrap();
            true
        });
        assert_eq!(collision, Err(UNCHANGED));
        assert_eq!(fs::read(&path).unwrap(), b"other program");
        fs::remove_file(&path).unwrap();

        assert_eq!(settle(&here, Some(Off), true), Ok(On));
        assert_eq!(settle(&here, None, true), Ok(On));
        let elsewhere = folder.join("Another.lnk");
        fs::hard_link(&path, &elsewhere).unwrap();
        assert_eq!(settle(&here, Some(On), true), Ok(Taken));
        assert_eq!(settle(&other, Some(Elsewhere), true), Ok(Taken));
        fs::remove_file(elsewhere).unwrap();
        assert_eq!(settle(&here, None, true), Ok(On));
        assert_eq!(
            change(&path, &here, true, Some(Stopped), &|| true),
            Ok(Stopped)
        );
        assert_eq!(settle(&here, Some(On), false), Err(UNCHANGED));
        assert!(path.exists());
        // From another copy it is taken over, not removed.
        assert_eq!(settle(&other, Some(On), true), Ok(Elsewhere));
        let reading = open_link(&path, 0).unwrap();
        assert_eq!(settle(&other, Some(Elsewhere), true), Ok(On));
        assert_eq!(settle(&here, None, true), Ok(Elsewhere));
        assert_eq!(settle(&other, Some(On), true), Ok(Off));
        drop(reading);
        assert!(!path.exists());

        let system = std::env::var("WINDIR").unwrap();
        let foreign = shortcut(here.to_str().unwrap(), "Acceso de otra app").unwrap();
        fs::write(&path, &foreign).unwrap();
        for seen in [None, Some(On), Some(Elsewhere), Some(Taken)] {
            assert_eq!(settle(&here, seen, true), Ok(Taken));
        }
        assert_eq!(fs::read(&path).unwrap(), foreign);
        fs::write(
            &path,
            shortcut(&format!(r"{system}\notepad.exe"), MARKER).unwrap(),
        )
        .unwrap();
        let foreign = fs::read(&path).unwrap();
        for seen in [None, Some(Off), Some(On), Some(Elsewhere), Some(Taken)] {
            assert_eq!(settle(&here, seen, true), Ok(Taken));
        }
        assert_eq!(fs::read(&path).unwrap(), foreign);
        fs::write(&path, "nada").unwrap();
        for seen in [None, Some(Unknown), Some(Off), Some(On)] {
            assert_eq!(settle(&here, seen, true), Err(UNREAD));
        }
        assert_eq!(fs::read(&path).unwrap(), b"nada");
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&folder).unwrap();
    }
}
