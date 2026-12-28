//! Win32 desktop adapter. Never persist window titles or process paths.
//!
//! The flight-app checks are snapshots. They cannot exclude a concurrent
//! launch. Exit the panel and revert the controller profile before flying.
#![cfg_attr(not(any(windows, test)), allow(dead_code))]

#[derive(Clone, Debug)]
pub struct Window {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    /// File name (including extension), preserving the original case.
    pub exe: String,
}

/// Split along the long edge of the usable monitor. Recompute the work area
/// when applying an action so a rotation cannot silently change its meaning.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Half {
    Left,
    Right,
    Top,
    Bottom,
}

impl Half {
    pub fn choices([l, t, r, b]: [i32; 4]) -> Option<[Self; 2]> {
        let w = r.checked_sub(l)?;
        let h = b.checked_sub(t)?;
        if w >= h && w >= 640 && h >= 240 {
            Some([Self::Left, Self::Right])
        } else if h > w && h >= 480 && w >= 320 {
            Some([Self::Top, Self::Bottom])
        } else {
            None
        }
    }

    /// Convert a Win32 RECT into x, y, width and height. The second pane
    /// keeps the extra pixel on odd-sized screens, including negative origins.
    pub fn bounds(self, area: [i32; 4]) -> Option<[i32; 4]> {
        if !Self::choices(area)?.contains(&self) {
            return None;
        }
        let [l, t, r, b] = area;
        let (w, h) = (r - l, b - t);
        Some(match self {
            Self::Left => [l, t, w / 2, h],
            Self::Right => [l + w / 2, t, w - w / 2, h],
            Self::Top => [l, t, w, h / 2],
            Self::Bottom => [l, t + h / 2, w, h - h / 2],
        })
    }

    /// WINDOWPLACEMENT uses workspace coordinates for top-level non-tool
    /// windows. Keep the monitor origin, subtract only its toolbar insets
    /// and return RECT edges, never SetWindowPos widths and heights.
    pub fn workspace(self, work: [i32; 4], monitor: [i32; 4]) -> Option<[i32; 4]> {
        let [l, t, r, b] = work;
        let [ml, mt, mr, mb] = monitor;
        if l < ml || t < mt || r > mr || b > mb {
            return None;
        }
        let [x, y, w, h] = self.bounds(work)?;
        let left = ml.checked_add(x.checked_sub(l)?)?;
        let top = mt.checked_add(y.checked_sub(t)?)?;
        Some([left, top, left.checked_add(w)?, top.checked_add(h)?])
    }
}

fn permitted_image(image: &str) -> bool {
    let name = image.rsplit(['/', '\\']).next().unwrap_or_default();
    !name.is_empty()
        && !["cometa.exe", "ally-neo.exe", "Cometa-Setup-x64.exe"]
            .iter()
            .any(|blocked| name.eq_ignore_ascii_case(blocked))
}

pub(crate) fn same_target(saved: &Window, hwnd: isize, pid: u32, exe: &str) -> bool {
    hwnd != 0
        && pid != 0
        && hwnd == saved.hwnd
        && pid == saved.pid
        && exe.eq_ignore_ascii_case(&saved.exe)
        && permitted_image(exe)
}

/// Keep shell infrastructure and the rehearsal's own helpers off the strip.
/// Explorer folders and packaged apps hosted by ApplicationFrameHost are
/// switchable applications. Their shell-only surfaces are filtered by class.
pub(crate) fn running_image(exe: &str) -> bool {
    !exe.contains(['/', '\\'])
        && permitted_image(exe)
        && !crate::panel::is_game_client(exe)
        && ![
            "legion-panel.exe",
            "Escritorio.exe",
            "Practicar.exe",
            "Laboratorio.exe",
            "ShellExperienceHost.exe",
            "StartMenuExperienceHost.exe",
            "ShellHost.exe",
            "sihost.exe",
            "SearchHost.exe",
            "SearchApp.exe",
            "SearchUI.exe",
            "TextInputHost.exe",
            "LockApp.exe",
            "LogonUI.exe",
            "dwm.exe",
            "Widgets.exe",
            "GameBar.exe",
        ]
        .iter()
        .any(|name| exe.eq_ignore_ascii_case(name))
}

fn is_shell_class(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "LegionPanel.Window.v1"
            | "LegionPanel.Home.v1"
            | "LegionPanel.Strip.v1"
            | "LegionPanel.Cover.v1"
            | "LegionPanel.Practice.v1"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "TaskListThumbnailWnd"
            | "tooltips_class32"
            | "SysShadow"
            | "#32768" // Menu
    )
}

fn prioritize(windows: &mut [Window], foreground: isize) {
    if let Some(position) = windows.iter().position(|w| w.hwnd == foreground) {
        windows[..=position].rotate_right(1);
    }
}

/// What the flight check found, ordered by how much it rules out.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Flight {
    Clear,
    /// The mutex or the process list could not be read.
    Unknown,
    Running,
}

// Require positive evidence for both checks. A mutex can appear while
// Toolhelp is walking the process list, so check again after a clean scan.
fn exclusions(mut mutex: impl FnMut() -> Flight, snapshot: impl FnOnce() -> Flight) -> Flight {
    let first = mutex();
    if first == Flight::Running {
        return first;
    }
    first.max(snapshot()).max(mutex())
}

// A process may still have no image name while starting. Back-to-back
// snapshots can all catch the same gap. Retry the whole check, including
// both mutex probes. A positive sighting never waits or gets voted down.
fn insist(mut look: impl FnMut() -> Flight, mut wait: impl FnMut(std::time::Duration)) -> Flight {
    for _ in 0..2 {
        let flight = look();
        if flight != Flight::Unknown {
            return flight;
        }
        wait(std::time::Duration::from_millis(20));
    }
    look()
}

#[cfg(windows)]
pub(crate) use native::session_executable;
#[cfg(windows)]
pub use native::{
    activate, allowed, flight, foreground, foreground_target, is_foreground, list, process_start,
    running, shows_beside, valid,
};

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        collections::HashMap,
        mem::{size_of, size_of_val},
    };
    use windows_sys::{
        Win32::{
            Foundation::{
                CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES,
                GetLastError, HWND, INVALID_HANDLE_VALUE, LPARAM, SetLastError,
            },
            Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                    TH32CS_SNAPPROCESS,
                },
                RemoteDesktop::ProcessIdToSessionId,
                Threading::{
                    GetCurrentProcessId, OpenMutexW, OpenProcess, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
                    SYNCHRONIZATION_SYNCHRONIZE,
                },
            },
            UI::{
                Input::KeyboardAndMouse::IsWindowEnabled,
                WindowsAndMessaging::{
                    EnumWindows, GW_HWNDNEXT, GW_HWNDPREV, GW_OWNER, GWL_EXSTYLE, GetClassNameW,
                    GetForegroundWindow, GetLastActivePopup, GetWindow, GetWindowLongW,
                    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
                    SW_RESTORE, SetForegroundWindow, ShowWindowAsync, WS_EX_APPWINDOW,
                    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                },
            },
        },
        core::{BOOL, w},
    };

    fn mutex() -> Flight {
        // SAFETY: name is a NUL-terminated UTF-16 string. No wait, creation
        // or ownership transfer. Release an existing mutex handle immediately.
        unsafe {
            let mutex = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, w!("Local\\cometa-rs"));
            if !mutex.is_null() {
                CloseHandle(mutex);
                return Flight::Running;
            }
            match GetLastError() {
                ERROR_FILE_NOT_FOUND => Flight::Clear,
                // It exists, but belongs to a process with more rights.
                ERROR_ACCESS_DENIED => Flight::Running,
                _ => Flight::Unknown,
            }
        }
    }

    fn snapshot() -> Flight {
        // SAFETY: local, zero-initialized POD with SDK size, valid for all
        // writes until enumeration finishes. The handle is closed once.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
                return Flight::Unknown;
            }
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut available = Process32FirstW(snapshot, &mut entry) != 0;
            let mut found = Flight::Unknown;
            while available {
                let Some(end) = entry.szExeFile.iter().position(|&unit| unit == 0) else {
                    break;
                };
                let Ok(image) = String::from_utf16(&entry.szExeFile[..end]) else {
                    break;
                };
                if !permitted_image(&image) {
                    if !image.is_empty() {
                        found = Flight::Running;
                    }
                    break;
                }
                available = Process32NextW(snapshot, &mut entry) != 0;
                if !available && GetLastError() == ERROR_NO_MORE_FILES {
                    found = Flight::Clear;
                }
            }
            CloseHandle(snapshot);
            found
        }
    }

    pub fn flight() -> Flight {
        insist(|| exclusions(mutex, snapshot), std::thread::sleep)
    }

    /// False also covers inaccessible mutexes and incomplete process scans.
    pub fn allowed() -> bool {
        flight() == Flight::Clear
    }

    fn process_id(hwnd: HWND) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: writable PID. A stale HWND fails without a process ID.
        unsafe {
            (GetWindowThreadProcessId(hwnd, &mut pid) != 0
                && pid != 0
                && pid != GetCurrentProcessId())
            .then_some(pid)
        }
    }

    fn session(pid: u32) -> Option<u32> {
        let mut id = 0;
        // An unknown session or a service desktop is never a candidate.
        (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0 && id != 0 && id != u32::MAX)
            .then_some(id)
    }

    /// Distinguish a registration from a later process reusing its PID.
    pub fn process_start(pid: u32) -> Option<u64> {
        use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetProcessTimes};
        // SAFETY: the process handle is query-only and closed on every path.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let mut created = FILETIME::default();
            let ok = GetProcessTimes(
                process,
                &mut created,
                &mut FILETIME::default(),
                &mut FILETIME::default(),
                &mut FILETIME::default(),
            );
            CloseHandle(process);
            let started =
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
            (ok != 0 && started != 0).then_some(started)
        }
    }

    /// Audio sessions can outlive an app or belong to a service. Restrict
    /// the mixer to applications in this interactive Windows session.
    pub(crate) fn session_executable(pid: u32) -> Option<String> {
        if session(pid)? != session(std::process::id())? {
            return None;
        }
        executable(pid)
    }

    fn executable(pid: u32) -> Option<String> {
        // SAFETY: only query the process image. len is measured in UTF-16
        // code units, including space for a terminator on input.
        let mut out = [0u16; 32768];
        let mut len = out.len() as u32;
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let ok =
                QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, out.as_mut_ptr(), &mut len);
            CloseHandle(process);
            if ok == 0 {
                return None;
            }
        }
        let path = out.get(..len as usize)?;
        let name = path
            .rsplit(|&u| u == b'\\' as u16 || u == b'/' as u16)
            .next()?;
        String::from_utf16(name).ok().filter(|s| permitted_image(s))
    }

    fn switchable(hwnd: HWND) -> bool {
        // SAFETY: only inspect top-level metadata. Invalid/stale handles
        // and unavailable compositor metadata are rejected.
        unsafe {
            if hwnd.is_null() || IsWindowVisible(hwnd) == 0 || IsWindowEnabled(hwnd) == 0 {
                return false;
            }
            SetLastError(0);
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex == 0 && GetLastError() != 0) || ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0 {
                return false;
            }
            // Includes windows cloaked by the shell on other virtual desktops.
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&raw mut cloaked).cast(),
                size_of_val(&cloaked) as u32,
            ) != 0
                || cloaked != 0
            {
                return false;
            }
            let mut buffer = [0u16; 256];
            let length = GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
            if length <= 0 {
                return false;
            }
            let class = String::from_utf16_lossy(&buffer[..length as usize]);
            if is_shell_class(&class) {
                return false;
            }
            // Select a visible modal instead of its disabled owner. An
            // independent app window can still have an invisible owner.
            let owner = GetWindow(hwnd, GW_OWNER);
            owner.is_null()
                || ex & WS_EX_APPWINDOW != 0
                || IsWindowVisible(owner) == 0
                || ((IsWindowEnabled(owner) == 0 || class == "#32770")
                    && GetLastActivePopup(owner) == hwnd)
        }
    }

    fn describe(hwnd: HWND) -> Option<Window> {
        if !switchable(hwnd) {
            return None;
        }
        let pid = process_id(hwnd)?;
        let exe = executable(pid)?;
        let mut text = [0u16; 256];
        // SAFETY: only the foreign window's caption, never child control text.
        let length = unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) };
        let title = String::from_utf16_lossy(&text[..length.max(0) as usize]);
        let title = title.trim();
        if process_id(hwnd)? != pid {
            return None;
        }
        Some(Window {
            hwnd: hwnd as isize,
            pid,
            title: if title.is_empty() {
                exe.clone()
            } else {
                title.into()
            },
            exe,
        })
    }

    /// Identify an input destination without reading a window title.
    pub fn foreground_target() -> Option<Window> {
        let hwnd = unsafe { GetForegroundWindow() };
        let pid = process_id(hwnd)?;
        let w = Window {
            hwnd: hwnd as isize,
            pid,
            title: String::new(),
            exe: executable(pid)?,
        };
        is_foreground(&w).then_some(w)
    }

    pub fn foreground() -> Option<Window> {
        // SAFETY: current desktop, no retained references.
        describe(unsafe { GetForegroundWindow() })
    }

    /// Whether some application shows above that window, or below it.
    pub fn shows_beside(hwnd: isize, above: bool) -> bool {
        let way = if above { GW_HWNDPREV } else { GW_HWNDNEXT };
        let mut at = hwnd as HWND;
        // Windows that move meanwhile could make this go round for ever.
        for _ in 0..1024 {
            // SAFETY: read-only queries on handles that can go at any moment.
            at = unsafe { GetWindow(at, way) };
            if at.is_null() {
                break;
            }
            if switchable(at)
                && unsafe { IsIconic(at) } == 0
                && process_id(at)
                    .and_then(executable)
                    .is_some_and(|exe| running_image(&exe))
            {
                return true;
            }
        }
        false
    }

    fn handles() -> Vec<HWND> {
        unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
            // SAFETY: EnumWindows runs synchronously. The callback has
            // exclusive access to this vector for this invocation.
            unsafe { &mut *(data as *mut Vec<HWND>) }.push(hwnd);
            1
        }
        let mut handles: Vec<HWND> = Vec::new();
        // SAFETY: handles remains alive at a stable address during enumeration.
        if unsafe { EnumWindows(Some(collect), (&raw mut handles) as isize) } == 0 {
            return Vec::new();
        }
        handles
    }

    pub fn list(panel: isize) -> Vec<Window> {
        let foreground = unsafe { GetForegroundWindow() };
        let mut windows: Vec<_> = handles()
            .into_iter()
            .filter(|&hwnd| hwnd as isize != panel)
            .filter_map(describe)
            .collect();
        prioritize(&mut windows, foreground as isize);
        windows
    }

    /// A short-lived snapshot for the strip. Never call describe() here:
    /// even reading then discarding a caption would expose document names.
    pub fn running() -> Vec<Window> {
        if !crate::rescue::windows::interactive() || !allowed() {
            return Vec::new();
        }
        let Some(ours) = session(std::process::id()) else {
            return Vec::new();
        };
        let foreground = unsafe { GetForegroundWindow() };
        // Query each candidate process once per snapshot. Never cache a PID
        // across refreshes: the process or a window handle can be recycled.
        let mut images = HashMap::new();
        let mut windows: Vec<_> = handles()
            .into_iter()
            .filter_map(|hwnd| {
                let pid = process_id(hwnd)?;
                if !switchable(hwnd) {
                    return None;
                }
                let exe = images
                    .entry(pid)
                    .or_insert_with(|| {
                        if session(pid)? != ours {
                            return None;
                        }
                        executable(pid).filter(|exe| running_image(exe))
                    })
                    .as_ref()?;
                (process_id(hwnd)? == pid).then(|| Window {
                    hwnd: hwnd as isize,
                    pid,
                    title: String::new(),
                    exe: exe.clone(),
                })
            })
            .collect();
        if mutex() != Flight::Clear {
            return Vec::new();
        }
        prioritize(&mut windows, foreground as isize);
        windows
    }

    /// Recheck the handle, owning process and image, never the mutable caption.
    pub fn valid(w: &Window) -> bool {
        let hwnd = w.hwnd as HWND;
        switchable(hwnd)
            && process_id(hwnd) == Some(w.pid)
            && session(std::process::id()).is_some_and(|id| session(w.pid) == Some(id))
            && executable(w.pid).is_some_and(|exe| {
                process_id(hwnd).is_some_and(|pid| same_target(w, hwnd as isize, pid, &exe))
            })
    }

    pub fn is_foreground(w: &Window) -> bool {
        let hwnd = w.hwnd as HWND;
        // A successful restore request may still be pending. Only report
        // success once the actual foreground window is no longer minimized.
        // SAFETY: read-only queries on a freshly validated target.
        valid(w) && unsafe { GetForegroundWindow() == hwnd && IsIconic(hwnd) == 0 }
    }

    /// Request focus once. The caller must verify it later, without retrying.
    pub fn activate(w: &Window, still_active: impl Fn() -> bool) -> bool {
        if !allowed() || !still_active() || !valid(w) {
            return false;
        }
        // SAFETY: cross-process window operations accept opaque handles.
        // Never attach input queues, synthesize keypresses or wait on the app.
        unsafe {
            let hwnd = w.hwnd as HWND;
            if IsIconic(hwnd) != 0 {
                if ShowWindowAsync(hwnd, SW_RESTORE) == 0 || !allowed() || !valid(w) {
                    return false;
                }
                // SW_RESTORE can transfer focus itself. Never reissue a
                // request while waiting for the target to paint.
                if GetForegroundWindow() == hwnd {
                    return true;
                }
            }
            still_active() && valid(w) && SetForegroundWindow(hwnd) != 0
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn restored_halves_account_for_toolbars_and_negative_monitor_origins() {
        use super::Half::*;
        let monitor = [-1920, -180, 0, 900];
        let work = [-1859, -140, 0, 900];
        assert_eq!(
            Left.workspace(work, monitor),
            Some([-1920, -180, -991, 860])
        );
        assert_eq!(Right.workspace(work, monitor), Some([-991, -180, -61, 860]));
        let portrait = [0, 0, 1080, 1920];
        assert_eq!(
            Bottom.workspace([0, 80, 1080, 1920], portrait),
            Some([0, 920, 1080, 1840])
        );
        assert!(Left.workspace([0, 80, 1080, 1920], portrait).is_none());
        assert!(Top.workspace([0, -1, 1080, 1920], portrait).is_none());
        assert!(Top.workspace([0, 0, 1080, 1921], portrait).is_none());
    }

    #[test]
    fn halves_stay_inside_work_area_and_reject_a_changed_orientation() {
        use super::Half::*;
        let wide = [-1921, -70, 0, 980];
        assert_eq!(Left.bounds(wide), Some([-1921, -70, 960, 1050]));
        assert_eq!(Right.bounds(wide), Some([-961, -70, 961, 1050]));
        assert_eq!(Top.bounds(wide), None);
        let tall = [49, 1, 849, 1282];
        assert_eq!(Top.bounds(tall), Some([49, 1, 800, 640]));
        assert_eq!(Bottom.bounds(tall), Some([49, 641, 800, 641]));
        assert_eq!(Right.bounds(tall), None);
        for bad in [
            [0; 4],
            [500, 60, 2, 400],
            [0, 0, 320, 240],
            [i32::MIN, 0, i32::MAX, 800],
        ] {
            assert!(super::Half::choices(bad).is_none());
        }
    }

    use super::*;

    fn browser(hwnd: isize) -> Window {
        Window {
            hwnd,
            pid: 10,
            title: String::from("Example"),
            exe: String::from("browser.exe"),
        }
    }

    #[test]
    fn flight_exclusions_do_not_depend_on_path_or_case() {
        for image in [
            "COMETA.EXE",
            r"D:\Program Files\Cometa\Cometa.exe",
            "ally-NEO.exe",
            "Downloads/cOmEtA-seTup-X64.exe",
            "",
        ] {
            assert!(!permitted_image(image), "{image}");
        }
        assert!(permitted_image("mycometa.exe"));
        assert!(permitted_image("explorer.exe"));
    }

    #[test]
    fn a_reused_window_handle_is_not_enough() {
        let mut w = browser(42);
        assert_eq!(w.title, "Example");
        assert!(same_target(&w, 42, 10, "BROWSER.EXE"));
        w.title.clear();
        assert!(same_target(&w, 42, 10, "BROWSER.EXE"));
        assert!(!same_target(&w, 42, 11, "browser.exe"));
        assert!(!same_target(&w, 42, 10, "other.exe"));
        assert!(!same_target(&w, 43, 10, "browser.exe"));
        assert!(!same_target(&browser(0), 0, 10, "browser.exe"));
    }

    #[test]
    fn running_images_are_plain_app_names_without_system_or_game_overlays() {
        for exe in [
            "",
            "Cometa.exe",
            "ALLY-NEO.exe",
            "steamwebhelper.exe",
            "Legion-Panel.exe",
            "Escritorio.exe",
            "Practicar.exe",
            "Laboratorio.exe",
            "ShellExperienceHost.exe",
            "StartMenuExperienceHost.exe",
            "TextInputHost.exe",
            "SearchHost.exe",
            "GameBar.exe",
            r"C:\apps\editor.exe",
            "folder/app.exe",
        ] {
            assert!(!running_image(exe), "{exe}");
        }
        for exe in [
            "Explorer.exe",
            "ApplicationFrameHost.exe",
            "T3 Code.exe",
            "Taskmgr.exe",
        ] {
            assert!(running_image(exe), "{exe}");
        }
    }

    #[test]
    fn checks_before_and_after_process_scan_fail_closed() {
        use Flight::*;
        assert_eq!(
            exclusions(|| Running, || panic!("skip process scan")),
            Running
        );
        assert_eq!(exclusions(|| Clear, || Unknown), Unknown);
        // A mutex that cannot be read must not hide the process itself.
        assert_eq!(exclusions(|| Unknown, || Running), Running);
        let mut scans = [Clear, Running].into_iter();
        assert_eq!(exclusions(|| scans.next().unwrap(), || Clear), Running);
        assert_eq!(exclusions(|| Clear, || Clear), Clear);
    }

    #[test]
    fn one_unreadable_pass_is_not_an_answer() {
        use Flight::*;
        for (passes, answer, read) in [
            ([Clear, Running, Running], Clear, 1),
            ([Running, Clear, Clear], Running, 1),
            ([Unknown, Clear, Running], Clear, 2),
            ([Unknown, Running, Clear], Running, 2),
            ([Unknown, Unknown, Running], Running, 3),
            ([Unknown; 3], Unknown, 3),
        ] {
            let elapsed = std::cell::Cell::new(0);
            let mut seen = 0;
            let found = insist(
                || {
                    assert_eq!(elapsed.get(), seen * 20);
                    seen += 1;
                    passes[seen - 1]
                },
                |delay| elapsed.set(elapsed.get() + delay.as_millis() as usize),
            );
            assert_eq!((found, seen), (answer, read), "{passes:?}");
            assert_eq!(elapsed.get(), (read - 1) * 20);
        }
    }

    #[test]
    fn a_flight_starting_between_snapshots_stops_the_retry_before_another_scan() {
        use Flight::*;
        let started = std::cell::Cell::new(false);
        let mut scans = 0;
        let result = insist(
            || {
                exclusions(
                    || if started.get() { Running } else { Clear },
                    || {
                        scans += 1;
                        Unknown
                    },
                )
            },
            |_| started.set(true),
        );
        assert_eq!((result, scans), (Running, 1));
    }

    #[test]
    fn keep_same_process_windows_and_relative_z_order() {
        let mut v = [browser(4), browser(2), browser(1), browser(3)];
        prioritize(&mut v, 1);
        prioritize(&mut v, 0);
        assert_eq!(v.map(|w| w.hwnd), [1, 4, 2, 3]);
    }

    #[test]
    fn skip_taskbars_and_menus_but_keep_dialogs_and_folders() {
        assert!(is_shell_class("Shell_SecondaryTrayWnd"));
        assert!(is_shell_class("LegionPanel.Home.v1"));
        assert!(is_shell_class("LegionPanel.Strip.v1"));
        assert!(is_shell_class("LegionPanel.Cover.v1"));
        assert!(is_shell_class("LegionPanel.Window.v1"));
        assert!(is_shell_class("LegionPanel.Practice.v1"));
        assert!(is_shell_class("#32768"));
        assert!(!is_shell_class("#32770"));
        assert!(!is_shell_class("CabinetWClass"));
    }
}
