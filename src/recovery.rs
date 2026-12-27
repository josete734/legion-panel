//! One-shot desktop rehearsal. The supervisor never owns the UI, writes a
//! logon setting, kills another process or loops on a broken executable.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(any(test, windows))]
use legion_panel::rescue::{self, Desktop, Outcome};
#[cfg(any(test, windows))]
use std::{io, process::Child};

#[cfg(windows)]
fn main() {
    windows::run();
}
#[cfg(not(windows))]
fn main() {
    eprintln!("El escritorio requiere Windows 11 x64.");
    std::process::exit(1);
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
        FAILURE, PANEL_CLASS as CLASS, inspect, interactive, permitted, responsive, restore,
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

    fn panel(pid: u32) -> Option<HWND> {
        unsafe {
            let hwnd = FindWindowW(CLASS, null());
            let mut owner = 0;
            (!hwnd.is_null() && GetWindowThreadProcessId(hwnd, &mut owner) != 0 && owner == pid)
                .then_some(hwnd)
        }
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
                    if panel(child.id()).is_some_and(|hwnd| responsive(hwnd as isize)) {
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
            // The shortcut can arrive before CreateWindow. Only touch the
            // child whose process handle we still hold, and never force exit.
            for _ in 0..20 {
                if WaitForSingleObject(handle, 50) == WAIT_OBJECT_0 {
                    return true;
                }
                if let Some(hwnd) = panel(child.id()) {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    if WaitForSingleObject(handle, 2000) == WAIT_OBJECT_0 {
                        return true;
                    }
                    if panel(child.id()) == Some(hwnd) && IsWindowVisible(hwnd) != 0 {
                        ShowWindow(hwnd, SW_FORCEMINIMIZE);
                    }
                    return false;
                }
            }
            false
        }
    }

    pub fn run() {
        if !interactive() || !legion_panel::desktop::allowed() {
            return;
        }
        if !permitted() {
            return warn("Abre el escritorio sin permisos de administrador.");
        }
        if let Some(mode) = std::env::args_os().nth(1) {
            if mode == "--recuperar" && rescue::ensure(inspect, restore) == Outcome::Unverified {
                warn(FAILURE);
            }
            return;
        }
        // A second launch must never supervise an unrelated instance.
        if unsafe { !FindWindowW(CLASS, null()).is_null() } {
            return warn("Cierra el panel abierto antes de iniciar el escritorio.");
        }
        let registered = unsafe {
            RegisterHotKey(
                null_mut(),
                RETURN,
                MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT,
                VK_F11 as u32,
            ) != 0
        };
        let mut finished = None;
        let result = supervise(
            || {
                if !registered || !permitted() {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                Command::new(std::env::current_exe()?.with_file_name("legion-panel.exe"))
                    .arg("--panel-escritorio")
                    .arg(std::process::id().to_string())
                    .spawn()
            },
            |child| finished = Some(wait(child)),
            inspect,
            restore,
        );
        if registered {
            unsafe {
                UnregisterHotKey(null_mut(), RETURN);
            }
        }
        if !permitted() {
            return;
        }
        if result == Outcome::Unverified {
            warn(FAILURE);
        } else if !registered {
            warn("Ctrl + Mayús + F11 ya está ocupado. No se inició el ensayo.");
        } else if finished.is_none() {
            warn("No se pudo abrir legion-panel.exe. Comprueba los archivos del paquete.");
        } else if finished == Some(false) {
            warn(
                "No se pudo confirmar la salida del ensayo. Comprueba Legion Panel en el Administrador de tareas.",
            );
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
                // This copy owns a hidden test window. No desktop capture,
                // hotkey registration, appbar, or Explorer process is used.
                unsafe {
                    let instance = GetModuleHandleW(null());
                    let class = WNDCLASSW {
                        lpfnWndProc: Some(DefWindowProcW),
                        hInstance: instance,
                        lpszClassName: CLASS,
                        ..Default::default()
                    };
                    assert_ne!(RegisterClassW(&class), 0);
                    let hwnd = CreateWindowExW(
                        0,
                        CLASS,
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
                    let start = Instant::now();
                    if scenario == "hung" {
                        std::thread::sleep(Duration::from_millis(1350));
                    }
                    loop {
                        assert!(start.elapsed() < Duration::from_secs(8));
                        assert_eq!(IsWindowVisible(hwnd), 0);
                        let mut msg = MSG::default();
                        if PeekMessageW(&mut msg, hwnd, WM_CLOSE, WM_CLOSE, PM_REMOVE) != 0 {
                            assert_eq!(msg.message, WM_CLOSE);
                            assert_ne!(DestroyWindow(hwnd), 0);
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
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
