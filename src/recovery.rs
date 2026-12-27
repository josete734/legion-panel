//! One-shot desktop rehearsal. The supervisor never owns the UI, writes a
//! logon setting, kills another process or loops on a broken executable.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(any(test, windows))]
use legion_panel::rescue::{self, Desktop, Outcome};
#[cfg(any(test, windows))]
use std::{io, process::Child};

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    (windows::run() as u8).into()
}
#[cfg(not(windows))]
fn main() {
    eprintln!("El escritorio requiere Windows 11 x64.");
    std::process::exit(1);
}

/// Exit status for automated recovery checks. A successful process launch
/// alone never counts as a verified desktop.
#[cfg(any(test, windows))]
#[derive(Debug, PartialEq, Eq)]
#[repr(u8)]
enum Report {
    Ready = 0,
    Unavailable = 10,
    Excluded = 11,
    Missing = 12,
    Unverified = 13,
    #[cfg(windows)]
    StartFailed = 14,
    #[cfg(windows)]
    StillRunning = 15,
    #[cfg(windows)]
    Usage = 64,
}

#[cfg(any(test, windows))]
fn check(
    recover: bool,
    active: impl Fn() -> bool,
    allowed: impl Fn() -> bool,
    inspect: impl Fn() -> Desktop,
    restore: impl FnOnce() -> bool,
) -> Report {
    let blocked = || {
        if !active() {
            Some(Report::Unavailable)
        } else if !allowed() {
            Some(Report::Excluded)
        } else {
            None
        }
    };
    if let Some(reason) = blocked() {
        return reason;
    }
    let result = if recover {
        match rescue::ensure(
            || {
                if blocked().is_none() {
                    inspect()
                } else {
                    Desktop::Partial
                }
            },
            || blocked().is_none() && restore(),
        ) {
            Outcome::Unchanged | Outcome::Restored => Report::Ready,
            Outcome::Unverified => Report::Unverified,
        }
    } else {
        match inspect() {
            Desktop::Ready => Report::Ready,
            Desktop::Partial => Report::Unverified,
            Desktop::Absent => Report::Missing,
        }
    };
    blocked().unwrap_or(result)
}

#[cfg(any(test, windows))]
fn supervise(
    start: impl FnOnce() -> io::Result<Child>,
    wait: impl FnOnce(&mut Child),
    inspect: impl Fn() -> Desktop,
    restore: impl FnOnce() -> bool,
) -> Outcome {
    if let Ok(mut child) = start() {
        wait(&mut child);
    }
    rescue::ensure(inspect, restore)
}

#[cfg(windows)]
mod windows {
    use super::*;
    use legion_panel::rescue::windows::{
        FAILURE, PANEL_CLASS as CLASS, TrayStop, active_desktop, inspect, may_restore,
        recovery_permitted, responsive, restore, supervisor_ready,
    };
    use std::{
        os::windows::io::AsRawHandle,
        process::Command,
        ptr::{null, null_mut},
        time::{Duration, Instant},
    };
    use windows_sys::{
        Win32::{
            Foundation::{HWND, WAIT_OBJECT_0, WAIT_TIMEOUT},
            System::Threading::WaitForSingleObject,
            UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
        },
        core::w,
    };

    const RETURN: i32 = 649;
    fn warn(message: &str) {
        let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
        unsafe {
            MessageBoxW(
                null_mut(),
                text.as_ptr(),
                w!("Legion Panel · Escritorio"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Surface {
        Panel,
        Home,
        Strip,
    }

    fn surface(pid: u32, hwnd: HWND) -> Option<Surface> {
        let mut owner = 0;
        if pid == 0 || unsafe { GetWindowThreadProcessId(hwnd, &mut owner) } == 0 || owner != pid {
            return None;
        }
        let mut name = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
        match String::from_utf16_lossy(&name[..n as usize]).as_str() {
            "LegionPanel.Window.v1" => Some(Surface::Panel),
            "LegionPanel.Home.v1" => Some(Surface::Home),
            "LegionPanel.Strip.v1" => Some(Surface::Strip),
            _ => None,
        }
    }

    // FindWindowW returns just the first match, possibly another instance.
    // Collect top-level handles without asking any UI thread for its title.
    fn surfaces(pid: u32) -> impl Iterator<Item = (HWND, Surface)> {
        unsafe extern "system" fn collect(hwnd: HWND, data: isize) -> i32 {
            // EnumWindows calls back synchronously and never keeps the pointer.
            unsafe { &mut *(data as *mut Vec<HWND>) }.push(hwnd);
            1
        }
        let mut handles: Vec<HWND> = Vec::new();
        if unsafe { EnumWindows(Some(collect), (&raw mut handles) as isize) } == 0 {
            handles.clear();
        }
        handles
            .into_iter()
            .filter_map(move |hwnd| Some((hwnd, surface(pid, hwnd)?)))
    }

    fn panel(pid: u32) -> Option<HWND> {
        surfaces(pid).find_map(|(hwnd, kind)| (kind == Surface::Panel).then_some(hwnd))
    }

    /// The base overlay is normally hidden. A surviving overlay alone
    /// must not mask a lost desktop. The strip may pause or be recreated.
    fn healthy(pid: u32) -> bool {
        let mut main = None;
        let mut home = None;
        for (hwnd, kind) in surfaces(pid) {
            let slot = match kind {
                Surface::Panel => &mut main,
                Surface::Home => &mut home,
                Surface::Strip => continue,
            };
            if slot.replace(hwnd).is_some() {
                return false;
            }
        }
        let (Some(main), Some(home)) = (main, home) else {
            return false;
        };
        responsive(main as isize)
            && responsive(home as isize)
            && surface(pid, main) == Some(Surface::Panel)
            && surface(pid, home) == Some(Surface::Home)
    }

    fn visible_surfaces(child: &Child) -> impl Iterator<Item = HWND> {
        let pid = child.id();
        surfaces(pid).filter_map(move |(hwnd, kind)| unsafe {
            (IsWindowVisible(hwnd) != 0
                && WaitForSingleObject(child.as_raw_handle(), 0) == WAIT_TIMEOUT
                && surface(pid, hwnd) == Some(kind))
            .then_some(hwnd)
        })
    }

    pub(super) fn wait(child: &mut Child) -> bool {
        monitor(child, Duration::from_secs(3), Duration::from_secs(15))
    }

    fn monitor(child: &mut Child, interval: Duration, timeout: Duration) -> bool {
        let handle = child.as_raw_handle();
        let mut responsive_at = Instant::now();
        // The child's process handle remains open until this loop exits.
        // No COM or shared UI thread is required by the escape shortcut.
        unsafe {
            let mut next = Instant::now() + interval;
            loop {
                // Check the deadline even with a continuously busy queue.
                let now = Instant::now();
                if now >= next {
                    if healthy(child.id()) {
                        responsive_at = Instant::now();
                    } else if responsive_at.elapsed() >= timeout {
                        break;
                    }
                    next = Instant::now() + interval;
                }
                let remaining = next
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .max(1) as u32;
                match MsgWaitForMultipleObjectsEx(
                    1,
                    &handle,
                    remaining,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                ) {
                    WAIT_OBJECT_0 => {
                        let _ = child.wait();
                        return true;
                    }
                    WAIT_TIMEOUT => continue,
                    result if result == WAIT_OBJECT_0 + 1 => {
                        let mut msg = MSG::default();
                        let mut stop = false;
                        for _ in 0..64 {
                            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                                break;
                            }
                            if msg.message == WM_QUIT
                                || msg.message == WM_HOTKEY && msg.wParam == RETURN as usize
                            {
                                stop = true;
                                break;
                            }
                            DispatchMessageW(&msg);
                        }
                        if stop {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        }
        request_exit(child, 2000)
    }

    fn request_exit(child: &Child, grace_ms: u32) -> bool {
        let (pid, handle) = (child.id(), child.as_raw_handle());
        // The shortcut may precede CreateWindow. WM_CLOSE always goes to
        // the base panel, including when Home or the strip is the only UI.
        let deadline = Instant::now() + Duration::from_secs(1);
        unsafe {
            loop {
                match WaitForSingleObject(handle, 0) {
                    WAIT_OBJECT_0 => return true,
                    WAIT_TIMEOUT => (),
                    _ => return false,
                }
                if let Some(hwnd) = panel(pid)
                    && WaitForSingleObject(handle, 0) == WAIT_TIMEOUT
                    && surface(pid, hwnd) == Some(Surface::Panel)
                    && PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0
                {
                    if WaitForSingleObject(handle, grace_ms) == WAIT_OBJECT_0 {
                        return true;
                    }
                    break;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                WaitForSingleObject(handle, remaining.as_millis().clamp(1, 50) as u32);
            }

            // The base window can be hidden or already gone. Re-enumerate
            // after the grace period. Recheck ownership before each request
            // and never wait for the stalled UI thread to process it.
            for hwnd in visible_surfaces(child) {
                ShowWindowAsync(hwnd, SW_FORCEMINIMIZE);
            }
            // Posting a request is not confirmation that the child exited.
            WaitForSingleObject(handle, 0) == WAIT_OBJECT_0
        }
    }

    pub fn run() -> Report {
        let mut args = std::env::args_os().skip(1);
        if let Some(mode) = args.next() {
            if args.next().is_some() || (mode != "--comprobar" && mode != "--recuperar") {
                return Report::Usage;
            }
            let recover = mode == "--recuperar";
            let report = check(recover, active_desktop, may_restore, inspect, restore);
            if recover && report == Report::Unverified && may_restore() {
                warn(FAILURE);
            }
            return report;
        }
        use legion_panel::shell_policy::{Policy, configuration};
        let alternative = configuration() == Policy::Package;
        if !supervisor_ready() {
            return if active_desktop() {
                Report::Excluded
            } else {
                Report::Unavailable
            };
        }
        // In a replacement, whatever keeps the panel from starting still has
        // to end in Explorer: leaving here would leave an empty screen.
        if !alternative && !recovery_permitted() {
            if active_desktop() && legion_panel::desktop::allowed() {
                warn("Abre el escritorio sin permisos de administrador.");
            }
            return Report::Excluded;
        }
        // A second launch must never supervise an unrelated instance.
        if unsafe { !FindWindowW(CLASS, null()).is_null() } {
            warn("Cierra el panel abierto antes de iniciar el escritorio.");
            return Report::StartFailed;
        }
        let registered = unsafe {
            RegisterHotKey(
                null_mut(),
                RETURN,
                MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT,
                VK_F11 as u32,
            ) != 0
        };
        let release = alternative.then(TrayStop::create).flatten();
        let mut finished = None;
        let result = supervise(
            || {
                if !registered || (alternative && release.is_none()) || !recovery_permitted() {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                Command::new(std::env::current_exe()?.with_file_name("legion-panel.exe"))
                    .arg("--panel-escritorio")
                    .arg(std::process::id().to_string())
                    .spawn()
            },
            |child| {
                let exited = wait(child);
                if !exited && let Some(event) = &release {
                    event.release(child);
                }
                finished = Some(exited);
                // Do not mistake a locked session or a flight for a verified
                // recovery. This only waits in a real, explicitly configured
                // replacement.
                supervisor_ready();
            },
            || {
                if may_restore() {
                    inspect()
                } else {
                    Desktop::Partial
                }
            },
            restore,
        );
        if registered {
            unsafe {
                UnregisterHotKey(null_mut(), RETURN);
            }
        }
        if !active_desktop() {
            return Report::Unavailable;
        }
        if !may_restore() {
            return Report::Excluded;
        }
        if result == Outcome::Unverified {
            warn(FAILURE);
            Report::Unverified
        } else if !registered {
            warn("Ctrl + Mayús + F11 ya está ocupado. No se inició el ensayo.");
            Report::StartFailed
        } else if finished.is_none() {
            warn("No se pudo abrir legion-panel.exe. Comprueba los archivos del paquete.");
            Report::StartFailed
        } else if finished == Some(false) {
            warn(
                "No se pudo confirmar la salida del ensayo. Comprueba Legion Panel en el Administrador de tareas.",
            );
            Report::StillRunning
        } else {
            Report::Ready
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::System::{
            LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId,
        };

        const TEST: &str = "LEGION_PANEL_TEST_WINDOW";
        static FIXTURE: std::sync::Mutex<()> = std::sync::Mutex::new(());

        #[test]
        fn hidden_panel_fixture() {
            if let Some(scenario) = std::env::var_os(TEST) {
                // This copy owns hidden test windows. No desktop capture,
                // hotkey registration, appbar, or Explorer process is used.
                unsafe {
                    let instance = GetModuleHandleW(null());
                    // The base window is created last as a readiness signal.
                    let windows = [
                        if scenario == "missing-home" {
                            w!("LegionPanel.Home.v1.extra")
                        } else {
                            w!("LegionPanel.Home.v1")
                        },
                        w!("LegionPanel.Strip.v1"),
                        w!("LegionPanel.Window.v1.extra"),
                        CLASS,
                    ]
                    .map(|name| {
                        let class = WNDCLASSW {
                            lpfnWndProc: Some(DefWindowProcW),
                            hInstance: instance,
                            lpszClassName: name,
                            ..Default::default()
                        };
                        assert_ne!(RegisterClassW(&class), 0);
                        let hwnd = CreateWindowExW(
                            0,
                            name,
                            null(),
                            WS_POPUP,
                            0,
                            0,
                            1,
                            1,
                            null_mut(),
                            null_mut(),
                            instance,
                            null(),
                        );
                        assert!(!hwnd.is_null());
                        hwnd
                    });
                    let start = Instant::now();
                    let mut defer = scenario == "defer";
                    if scenario == "hung" {
                        std::thread::sleep(Duration::from_millis(1350));
                    }
                    loop {
                        assert!(start.elapsed() < Duration::from_secs(8));
                        assert!(windows.iter().all(|&h| IsWindowVisible(h) == 0));
                        let mut msg = MSG::default();
                        if PeekMessageW(&mut msg, null_mut(), WM_CLOSE, WM_CLOSE, PM_REMOVE) != 0 {
                            assert_eq!(msg.message, WM_CLOSE);
                            assert_eq!(msg.hwnd, windows[3]);
                            if std::mem::take(&mut defer) {
                                continue;
                            }
                            for hwnd in windows {
                                assert_ne!(DestroyWindow(hwnd), 0);
                            }
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        }

        #[test]
        fn timeout_filters_hidden_windows_by_pid_and_exact_class_without_killing_the_child() {
            let _guard = FIXTURE.lock().unwrap();
            let mut child = fixture("defer");
            let mut other = fixture("live");
            for (own, foreign) in [(&child, &other), (&other, &child)] {
                let known: Vec<_> = surfaces(own.id()).collect();
                assert_eq!(known.len(), 3);
                for kind in [Surface::Panel, Surface::Home, Surface::Strip] {
                    let &(hwnd, _) = known.iter().find(|(_, k)| *k == kind).unwrap();
                    assert_eq!(surface(foreign.id(), hwnd), None);
                    assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
                }
                assert_eq!(visible_surfaces(own).count(), 0);
            }
            let start = Instant::now();
            assert!(!request_exit(&child, 100));
            assert!((Duration::from_millis(70)..Duration::from_secs(2)).contains(&start.elapsed()));
            assert!(child.try_wait().unwrap().is_none());
            assert!(other.try_wait().unwrap().is_none());
            // Only our child defers its first WM_CLOSE. Both exit voluntarily.
            assert!(request_exit(&child, 2000));
            assert!(child.wait().unwrap().success());
            assert!(other.try_wait().unwrap().is_none());
            assert!(request_exit(&other, 2000));
            assert!(other.wait().unwrap().success());
        }

        fn fixture(scenario: &str) -> Child {
            let child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "windows::tests::hidden_panel_fixture"])
                .env(TEST, scenario)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let started = Instant::now();
            while panel(child.id()).is_none() {
                assert!(started.elapsed() < Duration::from_secs(6));
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(panel(std::process::id()).is_none());
            child
        }

        #[test]
        fn a_live_overlay_cannot_cover_up_a_lost_home_window() {
            let _guard = FIXTURE.lock().unwrap();
            let mut child = fixture("missing-home");
            let mut foreign = fixture("live");
            assert!(responsive(panel(child.id()).unwrap() as isize));
            assert!(!healthy(child.id()));
            assert!(healthy(foreign.id()));
            let start = Instant::now();
            assert!(monitor(
                &mut child,
                Duration::from_millis(40),
                Duration::from_millis(160)
            ));
            assert!(child.wait().unwrap().success());
            assert!(start.elapsed() < Duration::from_secs(4));
            assert!(healthy(foreign.id()));
            assert!(request_exit(&foreign, 2000));
            assert!(foreign.wait().unwrap().success());
        }

        #[test]
        fn hung_hidden_child_gets_a_close_request_without_a_shortcut() {
            let _guard = FIXTURE.lock().unwrap();
            let mut child = fixture("hung");
            let start = Instant::now();
            assert!(monitor(
                &mut child,
                Duration::from_millis(40),
                Duration::from_millis(180)
            ));
            assert!(child.wait().unwrap().success());
            assert!(start.elapsed() < Duration::from_secs(5));
        }

        #[test]
        fn missing_panel_starts_and_checks_a_live_recovery_fixture() {
            let _guard = FIXTURE.lock().unwrap();
            let mut fallback = None;
            let pid = std::cell::Cell::new(0);
            let result = supervise(
                || Command::new(std::env::current_exe()?.join("missing-panel.exe")).spawn(),
                |_| panic!("unexpected child"),
                || match panel(pid.get()) {
                    Some(h) if responsive(h as isize) => Desktop::Ready,
                    Some(_) => Desktop::Partial,
                    None => Desktop::Absent,
                },
                || {
                    let child = fixture("live");
                    pid.set(child.id());
                    fallback = Some(child);
                    true
                },
            );
            let mut child = fallback.unwrap();
            let hwnd = panel(child.id()).unwrap();
            assert_ne!(unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) }, 0);
            assert!(child.wait().unwrap().success());
            assert_eq!(result, Outcome::Restored);
        }

        #[test]
        fn emergency_message_closes_only_our_hidden_child() {
            let _guard = FIXTURE.lock().unwrap();
            let mut child = fixture("live");
            unsafe {
                PeekMessageW(&mut MSG::default(), null_mut(), 0, 0, PM_NOREMOVE);
                assert_ne!(
                    PostThreadMessageW(GetCurrentThreadId(), WM_HOTKEY, RETURN as usize, 0),
                    0
                );
            }
            assert!(wait(&mut child));
            assert!(child.wait().unwrap().success());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, process::Command};

    #[test]
    fn read_only_check_never_launches_or_succeeds_on_a_partial_desktop() {
        for (state, expected) in [
            (Desktop::Ready, Report::Ready),
            (Desktop::Partial, Report::Unverified),
            (Desktop::Absent, Report::Missing),
        ] {
            assert_eq!(
                check(
                    false,
                    || true,
                    || true,
                    || state,
                    || panic!("read-only check launched a shell")
                ),
                expected
            );
        }
    }

    #[test]
    fn blocked_session_or_flight_never_checks_or_starts_the_shell() {
        for recover in [true, false] {
            for (active, expected) in [(false, Report::Unavailable), (true, Report::Excluded)] {
                assert_eq!(
                    check(
                        recover,
                        || active,
                        || false,
                        || panic!("examined unavailable shell"),
                        || panic!("attempted recovery")
                    ),
                    expected
                );
            }
        }
    }

    #[test]
    fn lock_or_exclusion_during_inspection_cannot_return_success() {
        for recover in [true, false] {
            for locked in [true, false] {
                let changed = std::cell::Cell::new(false);
                let status = check(
                    recover,
                    || !(locked && changed.get()),
                    || !changed.get(),
                    || {
                        changed.set(true);
                        if recover {
                            Desktop::Absent
                        } else {
                            Desktop::Ready
                        }
                    },
                    || panic!("late recovery after session changed"),
                );
                assert_eq!(
                    status,
                    if locked {
                        Report::Unavailable
                    } else {
                        Report::Excluded
                    }
                );
            }
        }
    }

    fn run_child(fail: bool) -> io::Result<Child> {
        Command::new(std::env::current_exe()?)
            .arg(if fail {
                "--invalid-test-option"
            } else {
                "--list"
            })
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
    }
    fn wait(child: &mut Child) {
        #[cfg(windows)]
        assert!(super::windows::wait(child));
        #[cfg(not(windows))]
        child.wait().unwrap();
    }
    #[test]
    fn normal_exit_keeps_the_existing_desktop() {
        let result = supervise(
            || run_child(false),
            |c| {
                wait(c);
                assert!(c.try_wait().unwrap().unwrap().success());
            },
            || Desktop::Ready,
            || panic!("duplicate desktop"),
        );
        assert_eq!(result, Outcome::Unchanged);
    }
    #[test]
    fn abnormal_child_exit_requests_recovery_once_and_rechecks() {
        let recovered = Cell::new(false);
        let result = supervise(
            || run_child(true),
            |c| {
                wait(c);
                assert!(!c.try_wait().unwrap().unwrap().success());
            },
            || {
                if recovered.get() {
                    Desktop::Ready
                } else {
                    Desktop::Absent
                }
            },
            || {
                assert!(!recovered.replace(true));
                true
            },
        );
        assert_eq!(result, Outcome::Restored);
    }
    #[test]
    fn failed_launch_cannot_report_success_without_a_desktop() {
        let calls = Cell::new(0);
        let result = supervise(
            || Command::new(std::env::current_exe()?.join("missing-panel.exe")).spawn(),
            |_| panic!("unexpected process"),
            || Desktop::Absent,
            || {
                calls.set(calls.get() + 1);
                true
            },
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(result, Outcome::Unverified);
    }
    #[test]
    fn incomplete_desktop_does_not_trigger_a_second_shell() {
        assert_eq!(
            supervise(
                || Err(io::ErrorKind::NotFound.into()),
                |_| unreachable!(),
                || Desktop::Partial,
                || panic!("duplicate desktop")
            ),
            Outcome::Unverified
        );
    }
}
