//! Read-only shell selection shared by the independent diagnostic and the
//! supervised desktop. Registry strings are compared, never executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Default,
    Package,
    Other,
}

pub fn policy(user: Result<Option<String>, ()>, expected: &str) -> Policy {
    match user {
        Ok(None) => Policy::Default,
        // Never resolve or execute the registry contents. Reject arguments,
        // relative paths, partial quotes, other installations and extra data.
        Ok(Some(path))
            if !expected.is_empty()
                && (path.eq_ignore_ascii_case(expected)
                    || path.eq_ignore_ascii_case(&format!("\"{expected}\""))) =>
        {
            Policy::Package
        }
        _ => Policy::Other,
    }
}

/// A diagnostic is never permission to install or change a shell. Only
/// report stable observations, and keep identifiers out of display state.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Report {
    #[default]
    Reading,
    Unavailable,
    Observed {
        policy: Policy,
        explorer: crate::rescue::Desktop,
        supervised: bool,
        own_tray: bool,
    },
}

/// A missing private receiver is expected while Explorer owns the desktop.
/// A conflict or a partial probe cannot establish who handles tray icons.
pub fn tray_owner(explorer: crate::rescue::Desktop, own_tray: bool) -> &'static str {
    use crate::rescue::Desktop;
    match (explorer, own_tray) {
        (Desktop::Ready, false) => "Explorer",
        (Desktop::Absent, true) => "Legion Panel",
        _ => "Sin verificar",
    }
}

impl Report {
    pub fn rows(self) -> [(&'static str, &'static str); 4] {
        use crate::rescue::Desktop;
        let mut rows = [
            ("Escritorio de la cuenta", "—"),
            ("Explorer", "—"),
            ("Bandeja", "—"),
            ("Supervisor", "—"),
        ];
        if let Report::Observed {
            policy,
            explorer,
            supervised,
            own_tray,
        } = self
        {
            rows[0].1 = match policy {
                Policy::Default => "Windows",
                Policy::Package => "Legion Panel",
                Policy::Other => "Sin verificar",
            };
            rows[1].1 = match explorer {
                Desktop::Ready => "Responde",
                Desktop::Partial => "Sin verificar",
                Desktop::Absent => "Ausente",
            };
            rows[2].1 = tray_owner(explorer, own_tray);
            rows[3].1 = if supervised {
                "Activo"
            } else {
                "Sin verificar"
            };
        }
        rows
    }

    pub fn title(self) -> &'static str {
        use crate::rescue::Desktop;
        match self {
            Report::Reading => "Comprobando…",
            Report::Observed {
                policy: Policy::Default,
                explorer: Desktop::Ready,
                supervised: true,
                own_tray: false,
            } => "Escritorio con Explorer",
            Report::Observed {
                policy: Policy::Package,
                explorer: Desktop::Absent,
                supervised: true,
                own_tray: true,
            } => "Escritorio alternativo",
            _ => "Estado sin confirmar",
        }
    }
}

#[test]
fn desktop_reading_distinguishes_ownership_from_a_recovery_test() {
    use crate::rescue::Desktop;
    let sample = |policy, explorer, supervised, own_tray| Report::Observed {
        policy,
        explorer,
        supervised,
        own_tray,
    };
    let normal = sample(Policy::Default, Desktop::Ready, true, false);
    assert_eq!(normal.title(), "Escritorio con Explorer");
    assert_eq!(normal.rows()[2].1, "Explorer");
    let own = sample(Policy::Package, Desktop::Absent, true, true);
    assert_eq!(own.title(), "Escritorio alternativo");
    assert_eq!(own.rows()[2].1, "Legion Panel");
    for inconclusive in [
        sample(Policy::Package, Desktop::Absent, false, true),
        sample(Policy::Default, Desktop::Ready, true, true),
        sample(Policy::Other, Desktop::Partial, true, false),
        sample(Policy::Package, Desktop::Ready, true, false),
        Report::Unavailable,
    ] {
        assert_eq!(inconclusive.title(), "Estado sin confirmar");
    }
}

#[cfg(windows)]
pub use native::{configuration, report, system_build};

#[cfg(windows)]
mod native {
    use super::*;
    use crate::rescue::windows as rescue;
    use std::ptr::null_mut;
    use windows_sys::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
            System::{
                Registry::*,
                SystemInformation::{
                    GetNativeSystemInfo, PROCESSOR_ARCHITECTURE_AMD64, SYSTEM_INFO,
                },
            },
        },
        core::{PCWSTR, w},
    };

    // Missing is distinct from truncated, malformed, the wrong type or denied.
    fn read(root: HKEY, key: PCWSTR, value: PCWSTR) -> Result<Option<String>, ()> {
        let mut buf = vec![0u16; 32768];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: all callers pass static, terminated names and predefined keys.
        let result = unsafe {
            RegGetValueW(
                root,
                key,
                value,
                RRF_RT_REG_SZ,
                null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        match result {
            ERROR_FILE_NOT_FOUND => Ok(None),
            ERROR_SUCCESS if bytes >= 2 && bytes.is_multiple_of(2) => {
                let text = buf
                    .get(..bytes as usize / 2)
                    .and_then(|b| b.strip_suffix(&[0]))
                    .ok_or(())?;
                if text.contains(&0) {
                    return Err(());
                }
                String::from_utf16(text).map(Some).map_err(|_| ())
            }
            _ => Err(()),
        }
    }

    pub fn report(parent: u32, permitted: &dyn Fn() -> bool) -> Report {
        use crate::rescue::Desktop;
        let sample = || {
            if !permitted() || !rescue::active_desktop() {
                return Report::Unavailable;
            }
            let policy = configuration();
            let mut explorer = rescue::inspect();
            let own_tray = explorer == Desktop::Partial
                && policy == Policy::Package
                && rescue::owns_tray(std::process::id());
            if own_tray {
                explorer = Desktop::Absent;
            }
            let supervised = rescue::Guardian::attach(parent).is_some_and(|g| g.alive());
            if !permitted() || !rescue::active_desktop() {
                return Report::Unavailable;
            }
            Report::Observed {
                policy,
                explorer,
                supervised,
                own_tray,
            }
        };
        let first = sample();
        if first != Report::Unavailable {
            std::thread::sleep(std::time::Duration::from_millis(300));
            if first == sample() {
                return first;
            }
        }
        Report::Unavailable
    }

    pub fn system_build() -> Option<u32> {
        const OS: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let value = |name| read(HKEY_LOCAL_MACHINE, OS, name).ok().flatten();
        let build = value(w!("CurrentBuildNumber"))?.parse::<u32>().ok()?;
        let mut info = SYSTEM_INFO::default();
        // SAFETY: the OS writes a complete SYSTEM_INFO. Only read its architecture.
        unsafe {
            GetNativeSystemInfo(&mut info);
        }
        (build >= 22000
            && value(w!("EditionID"))? == "Professional"
            && unsafe { info.Anonymous.Anonymous.wProcessorArchitecture }
                == PROCESSOR_ARCHITECTURE_AMD64)
            .then_some(build)
    }

    pub fn configuration() -> Policy {
        const LOGON: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon");
        const SYSTEM: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Policies\System");
        let shell = |root, key| read(root, key, w!("Shell"));
        if !matches!(shell(HKEY_LOCAL_MACHINE, LOGON), Ok(Some(s)) if s.eq_ignore_ascii_case("explorer.exe"))
            || shell(HKEY_CURRENT_USER, LOGON) != Ok(None)
            || shell(HKEY_LOCAL_MACHINE, SYSTEM) != Ok(None)
        {
            return Policy::Other;
        }
        let Ok(path) = std::env::current_exe() else {
            return Policy::Other;
        };
        let launcher = path.with_file_name(rescue::LAUNCHER);
        let Some(expected) = launcher.to_str() else {
            return Policy::Other;
        };
        policy(shell(HKEY_CURRENT_USER, SYSTEM), expected)
    }
}
