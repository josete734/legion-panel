//! Observations for the disposable Hyper-V guest. No launch, input, logon
//! changes, recovery, or automatic decision about switching the host shell.
use legion_panel::{
    area::{Kind, Listing},
    rescue::Desktop,
};
use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::Path,
    process::ExitCode,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Base,
    Panel,
    Return,
    Reverted,
    Tray,
}

impl Phase {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "base" => Self::Base,
            "panel" => Self::Panel,
            "vuelta" => Self::Return,
            "reversion" => Self::Reverted,
            "bandeja" => Self::Tray,
            _ => return None,
        })
    }

    fn accepts(self, s: Sample) -> bool {
        let expected = match self {
            Self::Base | Self::Reverted | Self::Tray => Policy::Default,
            Self::Panel | Self::Return => Policy::Package,
        };
        s.policy == expected
            && if self == Self::Panel {
                s.desktop == Desktop::Absent && matches!(s.panel, Panel::Ready(..))
            } else {
                s.desktop == Desktop::Ready && s.panel == Panel::Absent
            }
    }
}

#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only Win32 can observe policy")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Policy {
    Default,
    Package,
    Other,
}

#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only Win32 can observe a live panel")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Panel {
    Absent,
    Partial,
    // Used only in memory to reject a child or parent restart between probes.
    Ready(u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample {
    desktop: Desktop,
    panel: Panel,
    policy: Policy,
    build: u32,
}

impl Sample {
    fn summary(self) -> String {
        let desktop = match self.desktop {
            Desktop::Ready => "responde",
            Desktop::Absent => "ausente",
            Desktop::Partial => "sin verificar",
        };
        let panel = match self.panel {
            Panel::Ready(..) => "responde con supervisor",
            Panel::Absent => "sin ventanas",
            Panel::Partial => "sin verificar",
        };
        let policy = match self.policy {
            Policy::Default => "Explorer",
            Policy::Package => "Escritorio del paquete",
            Policy::Other => "distinta o desconocida",
        };
        format!(
            "Windows {} | Explorer {desktop} | Panel {panel} | Configuración {policy}",
            self.build
        )
    }
}

#[cfg(any(test, windows))]
fn policy(user: Result<Option<String>, ()>, expected: &str) -> Policy {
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

struct Observation {
    desktop: Sample,
    icons: Option<Listing>,
}

impl Observation {
    fn read(phase: Phase) -> Result<Self, u8> {
        let desktop = platform::sample()?;
        // A separate measurement. The recovery probes never depend on UIA.
        let icons = if phase == Phase::Tray && phase.accepts(desktop) {
            Some(platform::icons()?)
        } else {
            None
        };
        Ok(Self { desktop, icons })
    }

    fn agrees(&self, phase: Phase, other: &Self) -> bool {
        self.desktop == other.desktop
            && phase.accepts(self.desktop)
            && (phase != Phase::Tray
                || (self.icons == other.icons
                    && matches!(&self.icons, Some(Listing::Ready(rows)) if !rows.is_empty())))
    }

    // Keep UIA labels, runtime IDs and per-session stamps out of the report.
    fn summary(&self) -> String {
        let mut line = self.desktop.summary();
        match &self.icons {
            Some(Listing::Ready(rows)) => {
                let count = |kind| rows.iter().filter(|row| row.kind == kind).count();
                line.push_str(&format!(" | Botones de apps {} · Desplegable {} · Ajustes rápidos {} · Notificaciones {}",
                    count(Kind::App), count(Kind::Overflow), count(Kind::QuickSettings), count(Kind::Notifications)));
            }
            Some(_) => line.push_str(" | Botones sin verificar"),
            None => (),
        }
        line
    }
}

#[cfg(test)]
fn evaluate(phase: Phase, [a, b]: [Sample; 2]) -> bool {
    Observation {
        desktop: a,
        icons: None,
    }
    .agrees(
        phase,
        &Observation {
            desktop: b,
            icons: None,
        },
    )
}

fn save(path: &Path, report: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().create_new(true).write(true).open(path)?;
    file.write_all(report.as_bytes())?;
    file.sync_all()
}

fn run() -> Result<u8, u8> {
    let mut args = std::env::args_os().skip(1);
    let name = args.next().and_then(|a| a.into_string().ok()).ok_or(64)?;
    let phase = Phase::parse(&name).ok_or(64)?;
    let write = match args.next() {
        None => false,
        Some(arg) if arg == "--guardar" && args.next().is_none() => true,
        _ => return Err(64),
    };
    let first = Observation::read(phase)?;
    std::thread::sleep(Duration::from_secs(1));
    let second = Observation::read(phase)?;
    let ok = first.agrees(phase, &second);
    let result = if ok {
        "Coincide"
    } else {
        "No coincide o ha cambiado"
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| 74)?
        .as_millis();
    let report = format!(
        "Legion Lab {} | {name} | UTC Unix ms {stamp}\n1. {}\n2. {}\n{result}. Falta verificar el uso interactivo.\n",
        env!("CARGO_PKG_VERSION"),
        first.summary(),
        second.summary()
    );
    print!("{report}");
    if write {
        let filename = format!("Legion-{name}-{stamp}.txt");
        let file = std::env::current_exe()
            .map_err(|_| 74)?
            .with_file_name(&filename);
        save(&file, &report).map_err(|_| 74)?;
        println!("Registro local guardado en {filename}");
    }
    Ok(if ok { 0 } else { 1 })
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code.into(),
        Err(code) => {
            eprintln!(
                "{}",
                match code {
                    10 => "Se necesita una sesión desbloqueada, sin elevación y sin Cometa.",
                    64 => "Uso de Laboratorio.exe  base|panel|vuelta|reversion|bandeja [--guardar]",
                    74 => "No se pudo completar el registro. Descarta cualquier informe parcial.",
                    _ => "Se necesita el invitado de prueba de Hyper-V con Windows 11 Pro x64.",
                }
            );
            code.into()
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn icons() -> Result<super::Listing, u8> {
        Err(11)
    }
    pub fn sample() -> Result<super::Sample, u8> {
        Err(11)
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use legion_panel::rescue::windows::{self as rescue, Guardian};
    use std::ptr::{null, null_mut};
    use windows_sys::{
        Win32::{
            Foundation::{
                CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HWND, INVALID_HANDLE_VALUE,
            },
            Graphics::{
                Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
                Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow},
            },
            System::{Diagnostics::ToolHelp::*, Registry::*},
            UI::WindowsAndMessaging::*,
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

    fn guest() -> Option<u32> {
        const BIOS: PCWSTR = w!(r"HARDWARE\DESCRIPTION\System\BIOS");
        const OS: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let get = |key, name| read(HKEY_LOCAL_MACHINE, key, name).ok().flatten();
        let build = get(OS, w!("CurrentBuildNumber"))?.parse::<u32>().ok()?;
        // A lab precondition, not an attestation of the hypervisor.
        (build >= 22000
            && get(OS, w!("EditionID"))? == "Professional"
            && get(BIOS, w!("SystemManufacturer"))?.trim() == "Microsoft Corporation"
            && get(BIOS, w!("SystemProductName"))?.trim() == "Virtual Machine")
            .then_some(build)
    }

    fn configuration() -> Policy {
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

    fn supervisor(pid: u32) -> Option<u32> {
        // SAFETY: local, properly sized enumeration buffer. Close the snapshot
        // before opening a matching guardian in the same interactive session.
        let parent = unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot.is_null() || snapshot == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut item = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut next = Process32FirstW(snapshot, &mut item);
            while next != 0 && item.th32ProcessID != pid {
                next = Process32NextW(snapshot, &mut item);
            }
            CloseHandle(snapshot);
            (next != 0).then_some(item.th32ParentProcessID)?
        };
        Guardian::attach(parent)?.alive().then_some(parent)
    }

    fn panel() -> Panel {
        let surfaces = || unsafe {
            [
                rescue::PANEL_CLASS,
                w!("LegionPanel.Home.v1"),
                w!("LegionPanel.Strip.v1"),
            ]
            .map(|class| FindWindowW(class, null()))
        };
        let ids = surfaces();
        if ids.iter().all(|hwnd| hwnd.is_null()) {
            return Panel::Absent;
        }
        let [Some(pid), Some(home), Some(strip)] = ids.map(|h| rescue::panel_owner(h as isize))
        else {
            return Panel::Partial;
        };
        // A visible style alone also matches windows on other virtual
        // desktops. Reject cloak, off-screen surfaces and unknown DWM state.
        let visible = |hwnd: HWND| unsafe {
            let mut cloaked = 0u32;
            IsWindowVisible(hwnd) != 0
                && IsIconic(hwnd) == 0
                && !MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL).is_null()
                && DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAKED as u32,
                    (&raw mut cloaked).cast(),
                    size_of::<u32>() as u32,
                ) == 0
                && cloaked == 0
        };
        if home == pid
            && strip == pid
            && ids == surfaces()
            && visible(ids[1])
            && visible(ids[2])
            && let Some(parent) = supervisor(pid)
        {
            Panel::Ready(pid, parent)
        } else {
            Panel::Partial
        }
    }

    pub fn icons() -> Result<Listing, u8> {
        let start = std::time::Instant::now();
        let limit = Duration::from_secs(4);
        let listing = legion_panel::area::read(&|| start.elapsed() < limit && rescue::permitted());
        if !rescue::permitted() {
            return Err(10);
        }
        Ok(if start.elapsed() < limit {
            listing
        } else {
            Listing::Unavailable
        })
    }

    pub fn sample() -> Result<Sample, u8> {
        if !rescue::permitted() {
            return Err(10);
        }
        let build = guest().ok_or(11)?;
        let result = Sample {
            build,
            desktop: rescue::inspect(),
            panel: panel(),
            policy: configuration(),
        };
        rescue::permitted().then_some(result).ok_or(10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BASE: Sample = Sample {
        build: 26300,
        desktop: Desktop::Ready,
        panel: Panel::Absent,
        policy: Policy::Default,
    };
    const LIVE: Sample = Sample {
        build: 26300,
        desktop: Desktop::Absent,
        panel: Panel::Ready(4827, 5631),
        policy: Policy::Package,
    };

    #[test]
    fn temporary_return_is_not_a_persistent_reversal() {
        let back = Sample {
            policy: Policy::Package,
            ..BASE
        };
        for s in [BASE, LIVE, back] {
            for phase in [Phase::Base, Phase::Reverted, Phase::Panel, Phase::Return] {
                let expected = match phase {
                    Phase::Base | Phase::Reverted => s == BASE,
                    Phase::Tray => false,
                    Phase::Panel => s == LIVE,
                    Phase::Return => s == back,
                };
                assert_eq!(evaluate(phase, [s, s]), expected);
            }
        }
        assert_eq!(Phase::parse("reversion"), Some(Phase::Reverted));
        assert_eq!(Phase::parse("vuelta"), Some(Phase::Return));
        assert_eq!(Phase::parse("--recuperar"), None);
    }

    #[test]
    fn tray_requires_stable_nonempty_buttons_and_never_logs_names() {
        let phase = Phase::parse("bandeja").unwrap();
        let reading = |icons| Observation {
            desktop: BASE,
            icons: Some(icons),
        };
        let a = reading(legion_panel::area::demo());
        let mut b = reading(legion_panel::area::demo());
        assert!(a.agrees(phase, &b));
        let Some(Listing::Ready(rows)) = &mut b.icons else {
            panic!()
        };
        for row in rows.iter() {
            assert!(!a.summary().contains(&row.label) || row.kind != Kind::App);
        }
        rows[1].label = "Private".into();
        assert_eq!(a.summary(), b.summary());
        assert!(!a.agrees(phase, &b));
        assert!(!b.summary().contains("Private"));
        for icons in [
            Listing::Ready(vec![]),
            Listing::Unavailable,
            Listing::Loading,
            Listing::NoExplorer,
        ] {
            let failed = reading(icons);
            assert!(!failed.agrees(phase, &failed));
        }
        assert!(!evaluate(phase, [BASE, BASE]));
    }

    #[test]
    fn partial_recovery_and_residual_windows_are_inconclusive() {
        for phase in [Phase::Base, Phase::Panel, Phase::Return, Phase::Reverted] {
            for sample in [
                BASE,
                LIVE,
                Sample {
                    policy: Policy::Package,
                    ..BASE
                },
            ] {
                for bad in [
                    Sample {
                        policy: Policy::Other,
                        ..sample
                    },
                    Sample {
                        panel: Panel::Partial,
                        ..sample
                    },
                    Sample {
                        desktop: Desktop::Partial,
                        ..sample
                    },
                    Sample {
                        desktop: Desktop::Ready,
                        panel: LIVE.panel,
                        ..sample
                    },
                    Sample {
                        desktop: Desktop::Absent,
                        panel: Panel::Absent,
                        ..sample
                    },
                ] {
                    assert!(!evaluate(phase, [bad, bad]));
                    assert!(!evaluate(phase, [bad, sample]));
                    assert!(!evaluate(phase, [sample, bad]));
                }
            }
        }
    }

    #[test]
    fn restart_between_samples_fails_without_exposing_process_ids() {
        for panel in [Panel::Ready(4827, 1), Panel::Ready(2, 5631)] {
            let restarted = Sample { panel, ..LIVE };
            assert!(!evaluate(Phase::Panel, [LIVE, restarted]));
            assert_eq!(LIVE.summary(), restarted.summary());
        }
    }

    #[test]
    fn only_a_literal_package_path_is_accepted() {
        let path = r"C:\Lab 07\Escritorio.exe";
        for value in [path, r#""c:\Lab 07\escritorio.exe""#] {
            assert_eq!(policy(Ok(Some(value.into())), path), Policy::Package);
        }
        assert_eq!(policy(Ok(None), path), Policy::Default);
        assert_eq!(policy(Err(()), path), Policy::Other);
        for value in [
            "",
            "Escritorio.exe",
            r"C:\Escritorio.exe",
            r"\\server\Lab 07\Escritorio.exe",
            &format!("\"{path}"),
            &format!("{path} --recuperar"),
            &format!("{path}\0x"),
        ] {
            assert_eq!(policy(Ok(Some(value.into())), path), Policy::Other);
        }
    }

    #[test]
    fn existing_log_cannot_be_overwritten() {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("legion-lab-{}-{id}.txt", std::process::id()));
        save(&path, "original").unwrap();
        assert_eq!(
            save(&path, "new").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        std::fs::remove_file(path).unwrap();
    }
}
