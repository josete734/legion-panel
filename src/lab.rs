//! Observations for a physical PC or isolated test account. No launch, input, logon
//! changes, recovery, or automatic decision about switching the host shell.
use legion_panel::{
    area::{Kind, Listing},
    rescue::Desktop,
    shell_policy::{Policy, tray_owner},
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
    Rehearsal,
    Panel,
    Return,
    Reverted,
    Tray,
}

impl Phase {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "base" => Self::Base,
            "ensayo" => Self::Rehearsal,
            "panel" => Self::Panel,
            "vuelta" => Self::Return,
            "reversion" => Self::Reverted,
            "bandeja" => Self::Tray,
            _ => return None,
        })
    }

    fn accepts(self, s: Sample) -> bool {
        let expected = match self {
            Self::Base | Self::Reverted | Self::Tray | Self::Rehearsal => Policy::Default,
            Self::Panel | Self::Return => Policy::Package,
        };
        s.policy == expected
            && s.own_tray == (self == Self::Panel)
            && if self == Self::Panel {
                s.desktop == Desktop::Absent && matches!(s.panel, Panel::Ready(..))
            } else if self == Self::Rehearsal {
                s.desktop == Desktop::Ready && matches!(s.panel, Panel::Ready(..))
            } else {
                s.desktop == Desktop::Ready && s.panel == Panel::Absent
            }
    }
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
    own_tray: bool,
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
        let receiver = tray_owner(self.desktop, self.own_tray);
        format!(
            "Windows {} | Explorer {desktop} | Panel {panel} | Bandeja {receiver} | Configuración {policy}",
            self.build
        )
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

const CONTENTS: [&str; 11] = [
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
#[cfg(any(windows, test))]
fn manifest_matches(manifest: &str, mut digest: impl FnMut(&str) -> Option<[u8; 32]>) -> bool {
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

fn run() -> Result<u8, u8> {
    let mut args = std::env::args_os().skip(1);
    let name = args.next().and_then(|a| a.into_string().ok()).ok_or(64)?;
    if name == "verificar" {
        if args.next().is_some() {
            return Err(64);
        }
        return if platform::package()? {
            println!(
                "SHA-256 correcto en los {} archivos del manifiesto. Comprueba también el ZIP original.",
                CONTENTS.len()
            );
            Ok(0)
        } else {
            eprintln!(
                "No se pudo verificar el paquete. Revisa el ZIP y extrae todos los archivos en una carpeta local nueva."
            );
            Ok(1)
        };
    }
    if name == "equipo" {
        if args.next().is_some() {
            return Err(64);
        }
        let (build, policy) = platform::equipment()?;
        let setting = match policy {
            Policy::Default => "Explorer",
            Policy::Package => "Escritorio del paquete",
            Policy::Other => "distinta o desconocida",
        };
        println!("Windows 11 Pro x64 | {build} | Configuración de esta cuenta · {setting}");
        println!("Solo configuración. Sin prueba de sesión, pantalla ni recuperación.");
        return Ok(if policy == Policy::Default { 0 } else { 1 });
    }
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
                    64 =>
                        "Uso de Laboratorio.exe  verificar, equipo o base|ensayo|panel|vuelta|reversion|bandeja [--guardar]",
                    74 => "No se pudo completar el registro. Descarta cualquier informe parcial.",
                    _ => "No se pudo confirmar Windows 11 Pro x64.",
                }
            );
            code.into()
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn package() -> Result<bool, u8> {
        Err(11)
    }
    pub fn equipment() -> Result<(u32, super::Policy), u8> {
        Err(11)
    }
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
    use std::ptr::null;
    use windows_sys::{
        Win32::{
            Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE},
            Graphics::{
                Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
                Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow},
            },
            System::Diagnostics::ToolHelp::*,
            UI::WindowsAndMessaging::*,
        },
        core::w,
    };

    fn sha256(bytes: &[u8]) -> Option<[u8; 32]> {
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
        let result =
            unsafe { BCryptHash(SHA256, null(), 0, bytes.as_ptr(), len, sum.as_mut_ptr(), 32) };
        (result == 0).then_some(sum)
    }

    fn local_package() -> Option<bool> {
        use std::{
            io::Read,
            os::windows::fs::{MetadataExt, OpenOptionsExt},
            path::{Component, Prefix},
        };
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
            GetDriveTypeW,
        };
        let exe = std::env::current_exe().ok()?;
        let root = exe.parent()?;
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
        let directory = |path: &Path| {
            std::fs::symlink_metadata(path).is_ok_and(|m| {
                m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            })
        };
        if !root.ancestors().all(directory)
            || !directory(&root.join("licenses"))
            || !directory(&root.join("scripts"))
        {
            return None;
        }
        let read = |name: &str, limit: u64| {
            let file = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(root.join(name))
                .ok()?;
            let metadata = file.metadata().ok()?;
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

    pub fn package() -> Result<bool, u8> {
        if !legion_panel::desktop::allowed() {
            return Err(10);
        }
        let result = local_package().unwrap_or(false);
        legion_panel::desktop::allowed().then_some(result).ok_or(10)
    }

    #[test]
    fn native_hash_matches_the_distribution_format() {
        let sum = sha256(b"abc").unwrap();
        let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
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
            && rescue::bar_state(ids[2] as isize).is_some_and(|s| s.buttons() > 0)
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

    /// No session enumeration, UI interaction, logging or process launch.
    /// SSH can verify the calling account's configuration even when locked.
    pub fn equipment() -> Result<(u32, Policy), u8> {
        use legion_panel::{desktop, shell_policy};
        if !desktop::allowed() {
            return Err(10);
        }
        let build = shell_policy::system_build().ok_or(11)?;
        let policy = shell_policy::configuration();
        desktop::allowed().then_some((build, policy)).ok_or(10)
    }

    pub fn sample() -> Result<Sample, u8> {
        if !rescue::permitted() {
            return Err(10);
        }
        let (build, policy) = equipment()?;
        let panel = panel();
        let mut desktop = rescue::inspect();
        // A live replacement's own notification receiver deliberately
        // prevents a second shell from starting. Only classify this here,
        // never in the code that authorizes a recovery launch.
        let own_tray = desktop == Desktop::Partial
            && policy == Policy::Package
            && matches!(panel, Panel::Ready(pid, _) if rescue::owns_tray(pid));
        if own_tray {
            desktop = Desktop::Absent;
        }
        let result = Sample {
            own_tray,
            build,
            desktop,
            panel,
            policy,
        };
        rescue::permitted().then_some(result).ok_or(10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BASE: Sample = Sample {
        own_tray: false,
        build: 26300,
        desktop: Desktop::Ready,
        panel: Panel::Absent,
        policy: Policy::Default,
    };
    const LIVE: Sample = Sample {
        own_tray: true,
        build: 26300,
        desktop: Desktop::Absent,
        panel: Panel::Ready(4827, 5631),
        policy: Policy::Package,
    };

    #[test]
    fn summary_identifies_the_actual_tray_or_reports_uncertainty() {
        assert!(BASE.summary().contains("| Bandeja Explorer |"));
        assert!(LIVE.summary().contains("| Bandeja Legion Panel |"));
        for sample in [
            Sample {
                own_tray: true,
                ..BASE
            },
            Sample {
                own_tray: false,
                ..LIVE
            },
            Sample {
                desktop: Desktop::Partial,
                ..BASE
            },
            Sample {
                desktop: Desktop::Partial,
                ..LIVE
            },
        ] {
            assert!(sample.summary().contains("| Bandeja Sin verificar |"));
        }
    }

    #[test]
    fn package_manifest_rejects_missing_changed_duplicate_and_external_entries() {
        let make = |name: &str| format!("{}  {name}\n", "ab".repeat(32));
        let manifest: String = CONTENTS.iter().map(|n| make(n)).collect();
        assert!(manifest_matches(&manifest, |_| Some([0xab; 32])));
        assert!(!manifest_matches(&manifest, |_| Some([0xad; 32])));
        assert!(!manifest_matches(&manifest, |_| None));
        for bad in [
            manifest.replace(&make("Practicar.exe"), ""),
            manifest.clone() + &make("Escritorio.exe"),
            manifest.replace("LEEME.txt", "../LEEME.txt"),
            manifest.replace("Laboratorio.exe", r"C:\User\Laboratorio.exe"),
            manifest.replace("licenses/dependencies.txt", "device:stream"),
            manifest.replacen("ab", "ñ", 1),
        ] {
            assert!(!manifest_matches(&bad, |_| panic!("unexpected read")));
        }
    }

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
                    Phase::Tray | Phase::Rehearsal => false,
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
    fn physical_rehearsal_confirms_coexistence_and_never_certifies_replacement() {
        let session = Sample {
            panel: LIVE.panel,
            ..BASE
        };
        let phase = Phase::parse("ensayo").unwrap();
        assert!(evaluate(phase, [session, session]));
        assert!(!evaluate(phase, [session, BASE]));
        assert!(!evaluate(Phase::Panel, [session, session]));
        assert!(!evaluate(phase, [LIVE, LIVE]));
        assert!(!evaluate(phase, [BASE, BASE]));
        assert!(!evaluate(Phase::Reverted, [session, session]));
    }

    #[test]
    fn absence_of_explorer_is_not_proof_of_tray_ownership() {
        let missing = Sample {
            own_tray: false,
            ..LIVE
        };
        assert!(!evaluate(Phase::Panel, [missing, missing]));
        assert!(!evaluate(Phase::Panel, [LIVE, missing]));
        let foreign = Sample {
            own_tray: true,
            ..BASE
        };
        assert!(!evaluate(Phase::Reverted, [foreign, foreign]));
        assert!(!evaluate(Phase::Base, [foreign, foreign]));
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
        use legion_panel::shell_policy::policy;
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
