//! One-shot return to an existing or newly started Windows shell. No logon
//! settings, restart loops, process termination or desktop switching.
#[derive(Debug, PartialEq, Eq)]
pub enum Desktop {
    Ready,
    Partial,
    Absent,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Unchanged,
    Restored,
    Unverified,
}

pub fn ensure(inspect: impl Fn() -> Desktop, restore: impl FnOnce() -> bool) -> Outcome {
    match inspect() {
        Desktop::Ready => Outcome::Unchanged,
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
pub mod windows {
    use super::*;
    use crate::desktop;
    use std::{
        ffi::OsString,
        os::windows::ffi::OsStringExt,
        path::PathBuf,
        process::Command,
        ptr::{null, null_mut},
        time::{Duration, Instant},
    };
    use windows_sys::{
        Win32::{
            Foundation::{CloseHandle, HANDLE, HWND, WAIT_TIMEOUT},
            System::{
                RemoteDesktop::ProcessIdToSessionId,
                SystemInformation::GetWindowsDirectoryW,
                Threading::{
                    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                    QueryFullProcessImageNameW, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
                },
            },
            UI::{Shell::IsUserAnAdmin, WindowsAndMessaging::*},
        },
        core::w,
    };

    pub const PANEL_CLASS: *const u16 = w!("LegionPanel.Window.v1");
    pub const LAUNCHER: &str = "Escritorio.exe";
    pub const FAILURE: &str = "No se pudo confirmar el escritorio de Windows. Usa Ctrl + Alt + Supr y abre el Administrador de tareas.";

    fn session(pid: u32) -> Option<u32> {
        let mut id = 0;
        (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0 && id != 0).then_some(id)
    }

    pub fn interactive() -> bool {
        session(std::process::id()).is_some() && unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) == 0 }
    }

    pub fn permitted() -> bool {
        interactive() && unsafe { IsUserAnAdmin() == 0 } && desktop::allowed()
    }

    /// Keep a handle instead of polling a numeric PID that can be reused.
    pub struct Guardian(HANDLE);
    impl Guardian {
        pub fn attach(pid: u32) -> Option<Self> {
            let own = session(std::process::id())?;
            if session(pid)? != own {
                return None;
            }
            let expected = std::env::current_exe().ok()?.with_file_name(LAUNCHER);
            Self::open_matching(pid, expected)
        }

        fn open_matching(pid: u32, expected: PathBuf) -> Option<Self> {
            let mut out = vec![0u16; 32768];
            let mut len = out.len() as u32;
            unsafe {
                let handle = OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZATION_SYNCHRONIZE,
                    0,
                    pid,
                );
                if handle.is_null() {
                    return None;
                }
                let owner = Self(handle);
                if QueryFullProcessImageNameW(
                    owner.0,
                    PROCESS_NAME_WIN32,
                    out.as_mut_ptr(),
                    &mut len,
                ) == 0
                {
                    return None;
                }
                let actual = PathBuf::from(OsString::from_wide(&out[..len as usize]));
                if actual.canonicalize().ok()? != expected.canonicalize().ok()? || !owner.alive() {
                    return None;
                }
                Some(owner)
            }
        }

        pub fn alive(&self) -> bool {
            unsafe { WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT }
        }
    }
    #[cfg(test)]
    #[test]
    fn guardian_tracks_a_matching_process_until_it_exits() {
        const MARKER: &str = "LEGION_TEST_OWNER";
        if std::env::var_os(MARKER).is_some() {
            std::thread::sleep(std::time::Duration::from_millis(750));
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let mut child = std::process::Command::new(&exe)
            .args([
                "--exact",
                "rescue::windows::guardian_tracks_a_matching_process_until_it_exits",
            ])
            .env(MARKER, "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let owner = Guardian::open_matching(child.id(), exe.clone()).unwrap();
        assert!(owner.alive());
        assert!(Guardian::open_matching(child.id(), exe.with_file_name(LAUNCHER)).is_none());
        assert!(child.wait().unwrap().success());
        assert!(!owner.alive());
    }

    impl Drop for Guardian {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub fn responsive(raw: isize) -> bool {
        let hwnd = raw as HWND;
        !hwnd.is_null()
            && unsafe {
                SendMessageTimeoutW(
                    hwnd,
                    WM_NULL,
                    0,
                    0,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                    500,
                    null_mut(),
                ) != 0
            }
    }

    pub fn inspect() -> Desktop {
        let (shell, tray) = unsafe { (GetShellWindow(), FindWindowW(w!("Shell_TrayWnd"), null())) };
        if shell.is_null() && tray.is_null() {
            Desktop::Absent
        } else if responsive(shell as isize) && responsive(tray as isize) {
            Desktop::Ready
        } else {
            Desktop::Partial
        }
    }

    pub fn restore() -> bool {
        let mut path = [0u16; 32768];
        let count = unsafe { GetWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        if count == 0 || count >= path.len() || !permitted() {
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
        while started.elapsed() < Duration::from_secs(10) && interactive() {
            if inspect() == Desktop::Ready {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    }
}
