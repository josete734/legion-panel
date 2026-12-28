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
            Self::Unknown => {
                "Con esto activado, el escritorio se abre solo al iniciar sesión en esta cuenta."
            }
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

/// From where the shortcut leads and its options, if there is one.
#[cfg(any(test, windows))]
fn judge(link: Option<&[String; 2]>, launcher: &str, stopped: bool) -> Startup {
    let Some([target, options]) = link else {
        return Startup::Off;
    };
    let (target, launcher) = (target.to_lowercase(), launcher.to_lowercase());
    let file = |path: &str| path.rsplit('\\').next().map(String::from);
    if !options.is_empty() || file(&target) != file(&launcher) {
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
    let link = |target: &str, options: &str| [target.to_string(), options.to_string()];
    assert_eq!(judge(None, HERE, false), Startup::Off);
    // Switched off once, and removed since.
    assert_eq!(judge(None, HERE, true), Startup::Off);
    assert_eq!(judge(Some(&link(HERE, "")), HERE, false), Startup::On);
    assert_eq!(judge(Some(&link(HERE, "")), HERE, true), Startup::Stopped);
    // It has to lead here before being switched on is of any use.
    let other = link(r"D:\Otra\Escritorio.exe", "");
    assert_eq!(judge(Some(&other), HERE, true), Startup::Elsewhere);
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
        ("", "", Startup::Taken),
    ] {
        assert_eq!(
            judge(Some(&link(target, options)), HERE, false),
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
        files::{link, save_link},
        launch::{Folder, known_folder},
        rescue::windows::LAUNCHER,
    };
    use std::{fs, io, path::Path, ptr::null_mut};
    use windows_sys::{
        Win32::{Foundation::ERROR_SUCCESS, System::Registry::*},
        core::w,
    };

    const NAME: &str = "Legion Panel.lnk";
    pub const UNREAD: &str = "No se pudo comprobar qué se abre al iniciar sesión.";
    const UNCHANGED: &str = "No se pudo cambiar. Vuelve a intentarlo.";

    /// Says how it is. Given what was on show when it was pressed it changes
    /// it first, unless it has become something else meanwhile.
    pub fn settle(
        seen: Option<Startup>,
        permitted: &dyn Fn() -> bool,
    ) -> Result<Startup, &'static str> {
        let folder = known_folder(Folder::Startup).ok_or(UNREAD)?;
        let program = std::env::current_exe().map_err(|_| UNREAD)?;
        change(
            &folder.join(NAME),
            &program.with_file_name(LAUNCHER),
            stopped(),
            seen,
            permitted,
        )
    }

    fn change(
        path: &Path,
        launcher: &Path,
        stopped: bool,
        seen: Option<Startup>,
        permitted: &dyn Fn() -> bool,
    ) -> Result<Startup, &'static str> {
        let look = || {
            let link = match path.symlink_metadata() {
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                _ => Some(link(path).ok_or(UNREAD)?),
            };
            Ok(judge(link.as_ref(), &launcher.to_string_lossy(), stopped))
        };
        let now = look()?;
        if seen != Some(now) {
            return Ok(now);
        }
        let done = match now {
            Startup::Off | Startup::Elsewhere => permitted() && save_link(path, launcher).is_ok(),
            Startup::On => permitted() && fs::remove_file(path).is_ok(),
            Startup::Unknown | Startup::Stopped | Startup::Taken => return Ok(now),
        };
        if done { look() } else { Err(UNCHANGED) }
    }

    /// Windows keeps there what is switched off in its settings, by the name
    /// of each shortcut. The first byte is odd for those.
    fn stopped() -> bool {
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
        result == ERROR_SUCCESS && bytes > 0 && data[0] & 1 != 0
    }

    /// In a folder of its own, never in the one Windows reads.
    #[test]
    fn the_shortcut_comes_and_goes_and_one_of_somebody_else_stays() {
        let folder =
            std::env::temp_dir().join(format!("legion-panel-startup-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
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

        assert_eq!(settle(&here, Some(Off), true), Ok(On));
        assert_eq!(settle(&here, None, true), Ok(On));
        assert_eq!(
            change(&path, &here, true, Some(Stopped), &|| true),
            Ok(Stopped)
        );
        assert_eq!(settle(&here, Some(On), false), Err(UNCHANGED));
        assert!(path.exists());
        // From another copy it is taken over, not removed.
        assert_eq!(settle(&other, Some(On), true), Ok(Elsewhere));
        assert_eq!(settle(&other, Some(Elsewhere), true), Ok(On));
        assert_eq!(settle(&here, None, true), Ok(Elsewhere));
        assert_eq!(settle(&other, Some(On), true), Ok(Off));
        assert!(!path.exists());

        let system = std::env::var("WINDIR").unwrap();
        save_link(&path, &Path::new(&system).join("notepad.exe")).unwrap();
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
