//! One-shot return to an existing or newly started Windows shell. No logon
//! settings, restart loops, process termination or desktop switching.
#[cfg(any(test, windows))]
use {
    crate::desktop::Flight,
    std::time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// One small integer on the button strip, never a pointer or a window title.
/// A lost timer cannot keep reporting old success. Suspended is the only
/// state with no timer, and only matches a hidden strip and hidden Home.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarState {
    Open(usize),
    Folded,
    Overlay,
    Fullscreen,
    Keyboard,
    Suspended,
}

impl BarState {
    pub fn buttons(self) -> usize {
        match self {
            Self::Open(n) => n,
            Self::Folded => 1,
            _ => 0,
        }
    }

    fn code(self) -> Option<usize> {
        match self {
            Self::Open(n @ 1..=64) => Some(n),
            Self::Open(_) => None,
            Self::Folded => Some(65),
            Self::Overlay => Some(66),
            Self::Fullscreen => Some(67),
            Self::Keyboard => Some(68),
            Self::Suspended => Some(69),
        }
    }

    pub fn stamp(self, now: u64) -> Option<usize> {
        usize::try_from(now)
            .ok()?
            .checked_mul(256)?
            .checked_add(self.code()?)
    }

    pub fn read(value: usize, now: u64) -> Option<Self> {
        let state = match value % 256 {
            n @ 1..=64 => Self::Open(n),
            65 => Self::Folded,
            66 => Self::Overlay,
            67 => Self::Fullscreen,
            68 => Self::Keyboard,
            69 => Self::Suspended,
            _ => return None,
        };
        let age = now.checked_sub((value / 256) as u64)?;
        (state == Self::Suspended || age <= 3500).then_some(state)
    }
}

/// Never act on one sample of absence, or verify a different process or
/// window after a taskbar restart. Only used on the recovery path.
#[cfg(any(test, windows))]
fn stable_desktop<T: Eq>(
    mut sample: impl FnMut() -> Result<T, Desktop>,
    mut wait: impl FnMut(),
) -> Desktop {
    let first = sample();
    if matches!(first, Err(Desktop::Partial | Desktop::Ready)) {
        return Desktop::Partial;
    }
    for _ in 1..3 {
        wait();
        if sample() != first {
            return Desktop::Partial;
        }
    }
    if first.is_ok() {
        Desktop::Ready
    } else {
        Desktop::Absent
    }
}

#[test]
fn bar_states_expire_unless_the_screen_is_suspended() {
    for state in [
        BarState::Open(1),
        BarState::Open(18),
        BarState::Open(64),
        BarState::Folded,
        BarState::Fullscreen,
        BarState::Overlay,
        BarState::Keyboard,
        BarState::Suspended,
    ] {
        let raw = state.stamp(50).unwrap();
        assert_eq!(BarState::read(raw, 49), None);
        assert_eq!(BarState::read(raw, 3550), Some(state));
        assert_eq!(
            BarState::read(raw, 3551),
            (state == BarState::Suspended).then_some(state)
        );
        assert_eq!(
            state.buttons() > 0,
            matches!(state, BarState::Open(_) | BarState::Folded)
        );
    }
    for raw in [0, 70, 100, 255, 256] {
        assert_eq!(BarState::read(raw, 1000), None);
    }
    assert!(BarState::Open(0).stamp(1000).is_none());
    assert!(BarState::Open(65).stamp(1000).is_none());
    assert!(BarState::Overlay.stamp(u64::MAX).is_none());
}

#[test]
fn only_three_identical_observations_can_prove_absence_or_recovery() {
    let absent = Err(Desktop::Absent);
    let states = [
        absent,
        Err(Desktop::Partial),
        Ok((10, 20, 30)),
        Ok((10, 20, 31)),
        Ok((11, 20, 30)),
        Ok((10, 21, 30)),
    ];
    for a in states {
        for b in states {
            for c in states {
                let mut samples = [a, b, c].into_iter();
                let status = stable_desktop(|| samples.next().unwrap(), || {});
                assert_eq!(
                    status,
                    if a == b && b == c {
                        a.err().unwrap_or(Desktop::Ready)
                    } else {
                        Desktop::Partial
                    }
                );
            }
        }
    }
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

#[cfg(any(test, windows))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Active,
    Away,
    Stop,
}

/// A replacement shell can lose its child while the user is locked out.
/// Wait only while this very package is still the selected shell. The
/// ordinary panel, diagnostic and rescue command always return immediately.
#[cfg(any(test, windows))]
fn wait_for_input(
    mut probe: impl FnMut() -> Access,
    selected: impl Fn() -> bool,
    mut pause: impl FnMut(),
) -> bool {
    loop {
        if !selected() {
            return false;
        }
        match probe() {
            Access::Active => return selected(),
            Access::Stop => return false,
            Access::Away => pause(),
        }
    }
}

/// A flight is waited out, however long it takes. A check that only fails is
/// not: after half a minute with an empty screen, some desktop has to return.
#[cfg(any(test, windows))]
fn settled(flight: Flight, blind: &mut Option<Instant>, now: Instant) -> bool {
    if flight != Flight::Unknown {
        *blind = None;
        return flight == Flight::Clear;
    }
    now.saturating_duration_since(*blind.get_or_insert(now)) >= Duration::from_secs(30)
}

#[test]
fn a_flight_is_waited_out_but_a_broken_check_is_not() {
    let start = Instant::now();
    let at = |s| start + Duration::from_secs(s);
    let mut blind = None;
    assert!(settled(Flight::Clear, &mut blind, at(0)));
    assert!(!settled(Flight::Running, &mut blind, at(9000)));
    assert!(!settled(Flight::Unknown, &mut blind, at(9001)));
    assert!(!settled(Flight::Unknown, &mut blind, at(9030)));
    // Seeing the app again starts the count over.
    assert!(!settled(Flight::Running, &mut blind, at(9031)));
    assert!(!settled(Flight::Unknown, &mut blind, at(9032)));
    assert!(!settled(Flight::Unknown, &mut blind, at(9061)));
    assert!(settled(Flight::Unknown, &mut blind, at(9062)));
}

#[test]
fn only_the_configured_supervisor_may_defer_recovery_until_unlock() {
    use std::cell::Cell;
    let pauses = Cell::new(0);
    let mut samples = [Access::Away, Access::Away, Access::Active].into_iter();
    assert!(wait_for_input(
        || samples.next().unwrap(),
        || true,
        || pauses.set(pauses.get() + 1)
    ));
    assert_eq!(pauses.get(), 2);
    assert!(!wait_for_input(
        || Access::Stop,
        || true,
        || panic!("shutdown must stop")
    ));
    assert!(!wait_for_input(
        || panic!("no policy"),
        || false,
        || panic!("no policy")
    ));
    let active = Cell::new(true);
    assert!(!wait_for_input(
        || Access::Away,
        || active.get(),
        || active.set(false)
    ));
    active.set(true);
    assert!(!wait_for_input(
        || {
            active.set(false);
            Access::Active
        },
        || active.get(),
        || panic!()
    ));
}

#[cfg(any(test, windows))]
fn sample_desktop(
    active: impl Fn() -> bool,
    probe: impl FnOnce() -> Result<(isize, u32), Desktop>,
) -> Result<(isize, u32), Desktop> {
    if !active() {
        return Err(Desktop::Partial);
    }
    let result = probe();
    // Both positive and negative results matter: absence authorizes a launch.
    if !active() {
        return Err(Desktop::Partial);
    }
    result
}

#[test]
fn probing_requires_an_active_desktop_and_preserves_stable_results() {
    assert_eq!(
        sample_desktop(|| false, || panic!("probed inactive desktop")),
        Err(Desktop::Partial)
    );
    for sample in [Ok((1, 2)), Err(Desktop::Absent), Err(Desktop::Partial)] {
        assert_eq!(sample_desktop(|| true, || sample), sample);
    }
}

#[test]
fn losing_the_input_desktop_never_confirms_or_starts_explorer() {
    for sample in [Ok((1, 2)), Err(Desktop::Absent)] {
        let active = std::cell::Cell::new(true);
        let outcome = ensure(
            || {
                sample_desktop(
                    || active.get(),
                    || {
                        active.set(false);
                        sample
                    },
                )
                .err()
                .unwrap_or(Desktop::Ready)
            },
            || panic!("attempted recovery on an inactive desktop"),
        );
        assert_eq!(outcome, Outcome::Unverified);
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
    };
    use windows_sys::{
        Win32::{
            Foundation::{
                CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, WAIT_TIMEOUT,
            },
            Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect},
            System::{
                RemoteDesktop::{
                    ProcessIdToSessionId, WTS_CURRENT_SERVER_HANDLE, WTS_SESSIONSTATE_UNLOCK,
                    WTSActive, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW,
                    WTSSessionInfoEx,
                },
                StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_IO},
                SystemInformation::{GetTickCount64, GetWindowsDirectoryW},
                Threading::{
                    CreateMutexW, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
                    SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
                },
            },
            UI::{
                Input::KeyboardAndMouse::IsWindowEnabled, Shell::IsUserAnAdmin,
                WindowsAndMessaging::*,
            },
        },
        core::w,
    };

    pub const PANEL_CLASS: *const u16 = w!("LegionPanel.Window.v1");
    const BAR_HEALTH: *const u16 = w!("LegionPanel.BarState.v1");

    pub fn publish_bar(raw: isize, state: Option<BarState>) {
        let hwnd = raw as HWND;
        if hwnd.is_null() || owner(hwnd) != Some(std::process::id()) {
            return;
        }
        // SAFETY: this process owns the handle. Win32 stores an integer
        // value, no pointer is dereferenced by either process.
        unsafe {
            if let Some(value) = state.and_then(|s| s.stamp(GetTickCount64()))
                && SetPropW(hwnd, BAR_HEALTH, value as HANDLE) != 0
            {
                return;
            }
            RemovePropW(hwnd, BAR_HEALTH);
        }
    }

    /// Require real, named child buttons with the expected IDs and owner.
    /// Do not query their text, use UI Automation or send an invocation.
    pub fn strip_buttons(raw: isize, count: usize, visible: bool) -> bool {
        let hwnd = raw as HWND;
        if hwnd.is_null() || count > 64 {
            return false;
        }
        let Some(pid) = owner(hwnd) else {
            return false;
        };
        // SAFETY: lookups are bounded, class names are written to our
        // stack buffer, and no HWND is used as a memory address.
        unsafe {
            let mut bounds = std::mem::zeroed();
            if visible && (IsWindowEnabled(hwnd) == 0 || GetWindowRect(hwnd, &mut bounds) == 0) {
                return false;
            }
            let mut child = GetWindow(hwnd, GW_CHILD);
            let mut seen = 0u64;
            for _ in 0..count {
                if child.is_null() || owner(child) != Some(pid) || GetParent(child) != hwnd {
                    return false;
                }
                let mut class = [0u16; 32];
                let n = GetClassNameW(child, class.as_mut_ptr(), class.len() as i32);
                let id = GetDlgCtrlID(child);
                if n != 6
                    || !String::from_utf16_lossy(&class[..6]).eq_ignore_ascii_case("button")
                    || !(1..=count as i32).contains(&id)
                    || seen & (1u64 << (id - 1)) != 0
                    || IsWindowEnabled(child) == 0
                    || visible && IsWindowVisible(child) == 0
                {
                    return false;
                }
                let mut rect = std::mem::zeroed();
                if GetWindowRect(child, &mut rect) == 0
                    || rect.right <= rect.left
                    || rect.bottom <= rect.top
                {
                    return false;
                }
                if visible {
                    // The button must have at least one reachable pixel on
                    // its own surface and on a currently connected monitor.
                    rect.left = rect.left.max(bounds.left);
                    rect.top = rect.top.max(bounds.top);
                    rect.right = rect.right.min(bounds.right);
                    rect.bottom = rect.bottom.min(bounds.bottom);
                    if rect.right <= rect.left
                        || rect.bottom <= rect.top
                        || MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_null()
                    {
                        return false;
                    }
                }
                seen |= 1u64 << (id - 1);
                child = GetWindow(child, GW_HWNDNEXT);
            }
            child.is_null() && owner(hwnd) == Some(pid)
        }
    }

    pub fn bar_state(raw: isize) -> Option<BarState> {
        let hwnd = raw as HWND;
        if hwnd.is_null() {
            return None;
        }
        // SAFETY: GetPropW returns a numeric value; treat a missing
        // property, an expired report or mid-observation change as unknown.
        unsafe {
            let stamp = GetPropW(hwnd, BAR_HEALTH) as usize;
            let state = BarState::read(stamp, GetTickCount64())?;
            let shown = state.buttons() > 0;
            if shown != (IsWindowVisible(hwnd) != 0)
                || IsIconic(hwnd) != 0
                || !strip_buttons(raw, state.buttons(), shown)
            {
                return None;
            }
            (BarState::read(GetPropW(hwnd, BAR_HEALTH) as usize, GetTickCount64()) == Some(state))
                .then_some(state)
        }
    }
    pub const LAUNCHER: &str = "Escritorio.exe";
    pub const FAILURE: &str = "No se pudo confirmar el escritorio de Windows. Usa Ctrl + Alt + Supr y abre el Administrador de tareas.";

    fn process_session(pid: u32) -> Option<u32> {
        let mut id = 0;
        (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0).then_some(id)
    }

    fn session(pid: u32) -> Option<u32> {
        process_session(pid).filter(|id| *id != 0 && *id != u32::MAX)
    }

    // Session zero is never a user desktop. A connected WTS session can
    // still be showing the lock screen. Unknown states stay unavailable.
    fn unlocked(id: u32, info: &WTSINFOEXW) -> Option<bool> {
        if id == 0 || id == u32::MAX || info.Level != 1 {
            return None;
        }
        // SAFETY: level 1 selects this union member. Only read state fields.
        let data = unsafe { &info.Data.WTSInfoExLevel1 };
        if data.SessionId != id {
            return None;
        }
        match data.SessionFlags as u32 {
            WTS_SESSIONSTATE_UNLOCK => Some(data.SessionState == WTSActive),
            0 => Some(false),
            _ => None,
        }
    }

    fn query_unlocked(id: u32) -> Option<bool> {
        let mut ptr = null_mut();
        let mut len = 0;
        // SAFETY: WTS owns this allocation until WTSFreeMemory. Don't copy,
        // retain or log its strings. Reject truncated replies before casting.
        unsafe {
            if WTSQuerySessionInformationW(
                WTS_CURRENT_SERVER_HANDLE,
                id,
                WTSSessionInfoEx,
                &mut ptr,
                &mut len,
            ) == 0
                || ptr.is_null()
            {
                return None;
            }
            let result = if (len as usize) >= size_of::<WTSINFOEXW>()
                && ptr.cast::<WTSINFOEXW>().is_aligned()
            {
                unlocked(id, &*ptr.cast::<WTSINFOEXW>())
            } else {
                None
            };
            WTSFreeMemory(ptr.cast());
            result
        }
    }

    pub fn interactive() -> bool {
        (unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) == 0 })
            && session(std::process::id()).and_then(query_unlocked) == Some(true)
    }

    pub fn permitted() -> bool {
        interactive() && unsafe { IsUserAnAdmin() == 0 } && desktop::allowed()
    }

    // A single unlocked session may have several desktops. Only the one
    // receiving input can provide evidence of a missing user shell.
    fn receives_input() -> bool {
        let mut input = 0i32;
        let len = size_of_val(&input) as u32;
        let mut written = 0;
        // SAFETY: the thread desktop is borrowed. UOI_IO writes one BOOL.
        unsafe {
            let desk = GetThreadDesktop(GetCurrentThreadId());
            !desk.is_null()
                && GetUserObjectInformationW(
                    desk,
                    UOI_IO,
                    (&raw mut input).cast(),
                    len,
                    &mut written,
                ) != 0
                && written == len
                && input != 0
        }
    }

    pub fn active_desktop() -> bool {
        interactive() && receives_input()
    }

    /// Never touches the lock screen. In a configured shell session, an
    /// absent input desktop or a flight is a reason to postpone the single
    /// check, never evidence of an absent Explorer. The caller still
    /// revalidates access.
    pub fn supervisor_ready() -> bool {
        if active_desktop() && desktop::allowed() {
            return true;
        }
        let Some(id) = session(std::process::id()) else {
            return false;
        };
        let mut blind = None;
        wait_for_input(
            || {
                if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
                    return Access::Stop;
                }
                if !settled(desktop::flight(), &mut blind, Instant::now()) {
                    return Access::Away;
                }
                match query_unlocked(id) {
                    None => Access::Stop,
                    Some(true) if receives_input() => Access::Active,
                    Some(_) => Access::Away,
                }
            },
            replaced,
            || std::thread::sleep(Duration::from_secs(2)),
        )
    }

    pub fn recovery_permitted() -> bool {
        permitted() && receives_input()
    }

    /// Whether Explorer may be started. Once replaced there is nothing else
    /// on the screen, so only an unattended session or a flight that was seen
    /// keeps it away. Wait with `supervisor_ready` first.
    pub fn may_restore() -> bool {
        recovery_permitted()
            || replaced() && active_desktop() && desktop::flight() != Flight::Running
    }

    fn replaced() -> bool {
        use crate::shell_policy::{Policy, configuration};
        configuration() == Policy::Package
    }

    #[cfg(test)]
    #[test]
    fn reconnect_is_not_proof_of_unlock() {
        use windows_sys::Win32::System::RemoteDesktop::WTSDisconnected;
        let mut info = WTSINFOEXW {
            Level: 1,
            ..Default::default()
        };
        info.Data.WTSInfoExLevel1.SessionId = 2;
        info.Data.WTSInfoExLevel1.SessionState = WTSActive;
        assert_eq!(unlocked(2, &info), Some(false));
        info.Data.WTSInfoExLevel1.SessionFlags = -1;
        assert_eq!(unlocked(2, &info), None);
        info.Data.WTSInfoExLevel1.SessionFlags = 1;
        assert_eq!(unlocked(2, &info), Some(true));
        assert_eq!(unlocked(3, &info), None);
        info.Data.WTSInfoExLevel1.SessionState = WTSDisconnected;
        assert_eq!(unlocked(2, &info), Some(false));
        info.Level = 0;
        assert_eq!(unlocked(2, &info), None);
        assert_eq!(unlocked(0, &info), None);
    }

    #[cfg(test)]
    #[test]
    #[ignore = "read only the lock flag of an attached Windows console"]
    fn console_reports_an_explicit_lock_state() {
        use windows_sys::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
        let id = unsafe { WTSGetActiveConsoleSessionId() };
        let status = query_unlocked(id).expect("console state unavailable");
        println!("Console unlocked = {status}");
        if session(std::process::id()).is_none() {
            assert!(!interactive());
            assert_eq!(inspect(), Desktop::Partial);
        }
        let explorer = system_explorer().unwrap();
        assert!(explorer.is_absolute() && explorer.is_file());
        assert!(Guardian::open_matching(std::process::id(), explorer).is_none());
    }

    /// One manual-reset event for the lifetime of a supervised replacement.
    /// Its only effect is to release our own tray. This is intentionally
    /// independent of the UI's message pump and the availability of Explorer.
    /// The guardian handle and the normal session checks remain mandatory.
    pub struct TrayStop(HANDLE);

    impl TrayStop {
        fn name(supervisor: u32) -> Vec<u16> {
            format!(r"Local\LegionPanel.TrayStop.v1.{supervisor}")
                .encode_utf16()
                .chain([0])
                .collect()
        }

        pub fn create() -> Option<Self> {
            use windows_sys::Win32::System::Threading::CreateEventW;
            let name = Self::name(std::process::id());
            // SAFETY: private non-inheritable handle, default security. Never
            // accept a pre-existing event or reset a previous stop request.
            let handle = unsafe { CreateEventW(null(), 1, 0, name.as_ptr()) };
            if handle.is_null() {
                return None;
            }
            let event = Self(handle);
            (unsafe { GetLastError() } != ERROR_ALREADY_EXISTS).then_some(event)
        }

        pub(crate) fn listen(parent: u32) -> Option<Self> {
            use windows_sys::Win32::System::Threading::OpenEventW;
            let name = Self::name(parent);
            // SAFETY: a worker has wait rights only, never permission to reset.
            let handle = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()) };
            if handle.is_null() {
                return None;
            }
            let event = Self(handle);
            event.running().then_some(event)
        }

        pub(crate) fn running(&self) -> bool {
            unsafe { WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT }
        }

        fn request(&self) -> bool {
            use windows_sys::Win32::System::Threading::SetEvent;
            unsafe { SetEvent(self.0) != 0 }
        }

        // Release our own receiver even when the main window never processes
        // WM_CLOSE. Do not send any message to an HWND of the shell. A stuck
        // or foreign tray still prevents recovery in the independent probe.
        pub fn release(&self, child: &std::process::Child) {
            use std::os::windows::io::AsRawHandle;
            if !self.request() {
                return;
            }
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                let mut pid = 0;
                unsafe {
                    let window = FindWindowW(w!("Shell_TrayWnd"), null());
                    if window.is_null()
                        || GetWindowThreadProcessId(window, &mut pid) == 0
                        || pid != child.id()
                        || WaitForSingleObject(child.as_raw_handle(), 25) != WAIT_TIMEOUT
                    {
                        break;
                    }
                }
            }
        }
    }

    impl Drop for TrayStop {
        fn drop(&mut self) {
            // SAFETY: this wrapper owns one handle returned by Create/OpenEvent.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    #[cfg(test)]
    pub(crate) static TRAY_STOP_FIXTURE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[cfg(test)]
    #[test]
    fn tray_shutdown_is_one_way_and_blocks_late_receivers() {
        let _lock = TRAY_STOP_FIXTURE.lock().unwrap();
        let pid = std::process::id();
        let event = TrayStop::create().unwrap();
        assert!(TrayStop::create().is_none());
        let observer = TrayStop::listen(pid).unwrap();
        assert!(observer.running());
        assert!(!observer.request());
        assert!(event.request());
        assert!(!observer.running());
        assert!(TrayStop::listen(pid).is_none());
        drop(event);
        assert!(TrayStop::create().is_none());
        drop(observer);
        assert!(TrayStop::create().is_some());
    }

    /// Keep a handle instead of polling a numeric PID that can be reused.
    pub struct Guardian(HANDLE);
    impl Guardian {
        #[cfg(test)]
        pub(crate) fn test_peer(pid: u32) -> Option<Self> {
            if process_session(std::process::id()) != Some(0) || process_session(pid) != Some(0) {
                return None;
            }
            Self::open_matching(pid, std::env::current_exe().ok()?)
        }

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

        pub fn pid(&self) -> u32 {
            // SAFETY: this process handle stays open for this guardian's lifetime.
            unsafe { windows_sys::Win32::System::Threading::GetProcessId(self.0) }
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

    fn system_explorer() -> Option<PathBuf> {
        let mut path = vec![0u16; 32768];
        let n = unsafe { GetWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        (n > 0 && n < path.len())
            .then(|| PathBuf::from(OsString::from_wide(&path[..n])).join("explorer.exe"))
    }

    fn owner(hwnd: HWND) -> Option<u32> {
        let mut pid = 0;
        (!hwnd.is_null() && unsafe { GetWindowThreadProcessId(hwnd, &mut pid) != 0 } && pid != 0)
            .then_some(pid)
    }

    fn verified(hwnd: HWND, expected: &std::path::Path, own_session: u32) -> bool {
        let Some(pid) = owner(hwnd) else { return false };
        // Hold the original process object across the reply, then make sure
        // the HWND did not disappear or switch owners during the probe.
        let Some(process) = Guardian::open_matching(pid, expected.to_owned()) else {
            return false;
        };
        process_session(pid) == Some(own_session)
            && responsive(hwnd as isize)
            && owner(hwnd) == Some(pid)
            && process.alive()
    }

    fn windows() -> (HWND, HWND) {
        unsafe { (GetShellWindow(), FindWindowW(w!("Shell_TrayWnd"), null())) }
    }

    /// Only expose an owner after checking identity, session and responsiveness.
    pub fn panel_owner(raw: isize) -> Option<u32> {
        let id = session(std::process::id())?;
        let expected = std::env::current_exe()
            .ok()?
            .with_file_name("legion-panel.exe");
        verified_owner(raw as HWND, &expected, id)
    }

    fn verified_owner(hwnd: HWND, expected: &std::path::Path, id: u32) -> Option<u32> {
        let pid = owner(hwnd)?;
        (verified(hwnd, expected, id) && owner(hwnd) == Some(pid)).then_some(pid)
    }

    /// Identify a single responsive receiver for diagnostics and liveness.
    /// Failure is never evidence that it is safe to start another shell.
    pub fn panel_tray(pid: u32) -> Option<isize> {
        single_tray(pid, panel_owner)
    }

    // The test executable can only stand in for the panel on a service
    // desktop. Keep the same process, window and responsiveness checks.
    #[cfg(test)]
    pub(crate) fn test_tray(pid: u32) -> Option<isize> {
        if process_session(std::process::id()) != Some(0) {
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        single_tray(pid, |raw| verified_owner(raw as HWND, &exe, 0))
    }

    fn single_tray(pid: u32, identify: impl FnOnce(isize) -> Option<u32>) -> Option<isize> {
        let (shell, tray) = windows();
        (shell.is_null()
            && !tray.is_null()
            && identify(tray as isize) == Some(pid)
            && windows() == (shell, tray)
            && unsafe {
                FindWindowExW(std::ptr::null_mut(), tray, w!("Shell_TrayWnd"), null()).is_null()
            })
        .then_some(tray as isize)
    }

    pub fn owns_tray(pid: u32) -> bool {
        panel_tray(pid).is_some()
    }

    #[cfg(test)]
    #[test]
    fn window_needs_a_matching_process_session_and_live_owner() {
        let exe = std::env::current_exe().unwrap();
        let id = process_session(std::process::id()).unwrap();
        // A private, hidden system-class control owned by the test. No
        // Explorer, external session, activation, screen or keyboard access.
        let window = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!window.is_null());
        assert_eq!(unsafe { IsWindowVisible(window) }, 0);
        assert!(verified(window, &exe, id));
        assert!(!verified(window, &exe, id.wrapping_add(1)));
        assert!(!verified(window, &system_explorer().unwrap(), id));
        assert_ne!(unsafe { DestroyWindow(window) }, 0);
        assert!(!verified(window, &exe, id));
        assert!(!verified(null_mut(), &exe, id));
    }

    /// Keep a tray reference tied to the exact pair validated by recovery.
    fn checked_desktop() -> Result<(isize, u32), Desktop> {
        sample_desktop(active_desktop, probe_windows)
    }

    fn probe_windows() -> Result<(isize, u32), Desktop> {
        let (shell, tray) = windows();
        if shell.is_null() && tray.is_null() {
            Err(Desktop::Absent)
        } else if let (Some(id), Some(expected)) = (session(std::process::id()), system_explorer())
            && shell != tray
            && let Some(pid) = owner(tray)
            && verified(shell, &expected, id)
            && verified(tray, &expected, id)
            && windows() == (shell, tray)
            && owner(tray) == Some(pid)
        {
            Ok((tray as isize, pid))
        } else {
            Err(Desktop::Partial)
        }
    }

    pub fn inspect() -> Desktop {
        checked_desktop().err().unwrap_or(Desktop::Ready)
    }

    pub fn inspect_stable() -> Desktop {
        stable_desktop(
            || {
                let (shell, tray) = windows();
                let result = checked_desktop();
                if windows() != (shell, tray) {
                    return Err(Desktop::Partial);
                }
                result.map(|(handle, pid)| (shell as isize, handle, pid))
            },
            || std::thread::sleep(Duration::from_millis(120)),
        )
    }

    pub fn explorer_tray() -> Option<(isize, u32)> {
        checked_desktop().ok()
    }

    // Both the supervisor and the independent recovery command can be called
    // during the same failure. A session-local handle serializes the launch,
    // and disappears if its last process exits. No persisted recovery flag.
    struct Attempt(HANDLE);

    impl Attempt {
        fn claim(name: &str) -> Option<(Self, bool)> {
            let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
            unsafe {
                let handle = CreateMutexW(null(), 0, wide.as_ptr());
                if handle.is_null() {
                    return None;
                }
                Some((Self(handle), GetLastError() != ERROR_ALREADY_EXISTS))
            }
        }
    }

    impl Drop for Attempt {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    #[cfg(test)]
    #[test]
    fn simultaneous_requests_have_only_one_launcher() {
        let name = format!(r"Local\LegionPanel.Test.{}", std::process::id());
        let (one, first) = Attempt::claim(&name).unwrap();
        assert!(first);
        let (two, first) = Attempt::claim(&name).unwrap();
        assert!(!first);
        drop(one);
        assert!(!Attempt::claim(&name).unwrap().1);
        drop(two);
        assert!(Attempt::claim(&name).unwrap().1);
    }

    pub fn restore() -> bool {
        restore_when(may_restore)
    }

    /// The standalone escape route cannot inherit the configured shell's
    /// exception. Recheck its stricter guard even under the shared lock.
    pub fn restore_manually(idle: impl Fn() -> bool) -> bool {
        restore_when(|| recovery_permitted() && idle())
    }

    fn restore_when(allowed: impl Fn() -> bool) -> bool {
        let Some(explorer) = system_explorer() else {
            return false;
        };
        let Some(directory) = explorer.parent() else {
            return false;
        };
        if !allowed() {
            return false;
        }
        let Some((_attempt, first)) = Attempt::claim(r"Local\LegionPanel.Recovery.v1") else {
            return false;
        };
        // Explorer may have recovered on its own since the previous check.
        if first
            && inspect_stable() == Desktop::Absent
            && allowed()
            && Command::new(&explorer)
                .current_dir(directory)
                .spawn()
                .is_err()
        {
            return false;
        }
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) && allowed() {
            if inspect() == Desktop::Ready && inspect_stable() == Desktop::Ready {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    }
}
