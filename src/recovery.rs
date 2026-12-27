//! One-shot desktop rehearsal. The supervisor never owns the UI, writes a
//! logon setting, kills another process or loops on a broken executable.
use std::{io, process::Child};

#[derive(Debug, PartialEq, Eq)]
enum Desktop {
    Ready,
    Partial,
    Absent,
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Unchanged,
    Restored,
    Unverified,
}

fn supervise(
    start: impl FnOnce() -> io::Result<Child>,
    wait: impl FnOnce(&mut Child),
    inspect: impl Fn() -> Desktop,
    restore: impl FnOnce() -> bool,
) -> Outcome {
    if let Ok(mut child) = start() {
        wait(&mut child);
    }
    match inspect() {
        Desktop::Ready => Outcome::Unchanged,
        // Never start a second Explorer to fix an ambiguous state.
        Desktop::Partial => Outcome::Unverified,
        Desktop::Absent => {
            if restore() && inspect() == Desktop::Ready {
                Outcome::Restored
            } else {
                Outcome::Unverified
            }
        }
    }
}

#[cfg(windows)]
pub(super) mod windows {
    use super::*;
    use crate::platform::{CLASS, warn};
    use legion_panel::desktop;
    use std::{
        ffi::OsString,
        os::windows::{ffi::OsStringExt, io::AsRawHandle},
        path::PathBuf,
        process::Command,
        ptr::{null, null_mut},
        time::{Duration, Instant},
    };
    use windows_sys::{
        Win32::{
            Foundation::{HWND, WAIT_OBJECT_0, WAIT_TIMEOUT},
            System::{
                RemoteDesktop::ProcessIdToSessionId, SystemInformation::GetWindowsDirectoryW,
                Threading::WaitForSingleObject,
            },
            UI::{Input::KeyboardAndMouse::*, Shell::IsUserAnAdmin, WindowsAndMessaging::*},
        },
        core::w,
    };

    const RETURN: i32 = 649;

    fn inspect() -> Desktop {
        // Both must be in this interactive desktop. An Explorer process
        // alone could be a folder window or belong to a different user.
        unsafe {
            match (
                !GetShellWindow().is_null(),
                !FindWindowW(w!("Shell_TrayWnd"), null()).is_null(),
            ) {
                (true, true) => Desktop::Ready,
                (false, false) => Desktop::Absent,
                _ => Desktop::Partial,
            }
        }
    }

    fn restore() -> bool {
        let mut path = [0u16; 32768];
        let count = unsafe { GetWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        if count == 0 || count >= path.len() || !desktop::allowed() {
            return false;
        }
        let directory = PathBuf::from(OsString::from_wide(&path[..count]));
        // Explorer may have recovered on its own since the previous check.
        if inspect() == Desktop::Absent
            && Command::new(directory.join("explorer.exe"))
                .current_dir(directory)
                .spawn()
                .is_err()
        {
            return false;
        }
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if inspect() == Desktop::Ready {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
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
        let handle = child.as_raw_handle();
        let mut responsive = Instant::now();
        // The child's process handle remains open until this loop exits.
        // No COM or shared UI thread is required by the escape shortcut.
        unsafe {
            loop {
                match MsgWaitForMultipleObjects(1, &handle, 0, 3000, QS_ALLINPUT) {
                    WAIT_OBJECT_0 => {
                        let _ = child.wait();
                        return true;
                    }
                    WAIT_TIMEOUT => {
                        if let Some(hwnd) = panel(child.id())
                            && SendMessageTimeoutW(
                                hwnd,
                                WM_NULL,
                                0,
                                0,
                                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                                500,
                                null_mut(),
                            ) != 0
                        {
                            responsive = Instant::now();
                        } else if responsive.elapsed() >= Duration::from_secs(15) {
                            break;
                        }
                    }
                    result if result == WAIT_OBJECT_0 + 1 => {
                        let mut msg = MSG::default();
                        let mut stop = false;
                        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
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
        let mut session = 0;
        if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0
            || session == 0
            || !desktop::allowed()
        {
            return;
        }
        if unsafe { IsUserAnAdmin() } != 0 {
            return warn("Abre el ensayo sin permisos de administrador.");
        }
        let registered = unsafe {
            RegisterHotKey(
                null_mut(),
                RETURN,
                MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT,
                VK_F11 as u32,
            ) != 0
        };
        let mut finished = false;
        let result = supervise(
            || {
                if !registered || !desktop::allowed() {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                Command::new(std::env::current_exe()?)
                    .arg("--panel-escritorio")
                    .spawn()
            },
            |child| finished = wait(child),
            inspect,
            restore,
        );
        if registered {
            unsafe {
                UnregisterHotKey(null_mut(), RETURN);
            }
        }
        if !desktop::allowed() {
            return;
        }
        if result == Outcome::Unverified {
            warn(
                "No se pudo confirmar el escritorio de Windows. Usa Ctrl + Alt + Supr y abre el Administrador de tareas.",
            );
        } else if !registered {
            warn("Ctrl + Mayús + F11 ya está ocupado. No se inició el ensayo.");
        } else if !finished {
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

        #[test]
        fn emergency_message_closes_only_our_hidden_child() {
            const TEST: &str = "LEGION_PANEL_TEST_WINDOW";
            if std::env::var_os(TEST).is_some() {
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
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "recovery::windows::tests::emergency_message_closes_only_our_hidden_child",
                ])
                .env(TEST, "1")
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let started = Instant::now();
            while panel(child.id()).is_none() {
                assert!(started.elapsed() < Duration::from_secs(6));
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(panel(std::process::id()).is_none());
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
