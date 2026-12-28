//! Native integration on a private non-input desktop in session zero.
//! The client is a second copy of this test binary. No screen, keyboard,
//! process injection, appbar, logon change or interactive desktop access.
use super::*;
use std::{cell::Cell, process::Command};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, SetLastError},
        System::{
            Com::CoCreateGuid, RemoteDesktop::ProcessIdToSessionId, StationsAndDesktops::*,
            Threading::GetCurrentThreadId,
        },
        UI::Shell::{
            NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_STATE, NIM_ADD, NIM_DELETE, NIM_MODIFY,
            NIM_SETVERSION, NIS_HIDDEN, NOTIFYICONDATAW, Shell_NotifyIconW,
        },
    },
    core::GUID,
};

const ACCESS: u32 =
    DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS | DESKTOP_ENUMERATE;
const CHILD: &str = "LEGION_TEST_INACTIVE_DESKTOP";
thread_local! {
    static PID: Cell<u32> = const { Cell::new(0) };
    static SEEN: RefCell<Vec<Vec<Notification>>> = const { RefCell::new(Vec::new()) };
}

fn service() -> bool {
    let mut id = u32::MAX;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut id) != 0 && id == 0 }
}

struct Temporary {
    previous: HDESK,
    desktop: HDESK,
}
impl Temporary {
    fn enter(name: &str, create: bool) -> Self {
        assert!(service());
        assert!(
            name.strip_prefix("LegionTest")
                .is_some_and(|id| id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()))
        );
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        unsafe {
            let previous = GetThreadDesktop(GetCurrentThreadId());
            assert!(!previous.is_null());
            SetLastError(0);
            let desktop = if create {
                let fresh = CreateDesktopW(wide.as_ptr(), null(), null(), 0, ACCESS, null());
                assert_ne!(GetLastError(), ERROR_ALREADY_EXISTS);
                fresh
            } else {
                OpenDesktopW(wide.as_ptr(), 0, 0, ACCESS)
            };
            assert!(!desktop.is_null(), "private desktop {}", GetLastError());
            assert_ne!(
                SetThreadDesktop(desktop),
                0,
                "private thread {}",
                GetLastError()
            );
            let mut active = 1i32;
            let mut bytes = 0;
            assert_ne!(
                GetUserObjectInformationW(desktop, UOI_IO, (&raw mut active).cast(), 4, &mut bytes),
                0
            );
            assert_eq!((bytes, active), (4, 0));
            assert!(GetShellWindow().is_null());
            Self { previous, desktop }
        }
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        unsafe {
            let restored = SetThreadDesktop(self.previous);
            let closed = CloseDesktop(self.desktop);
            if !thread::panicking() {
                assert!(restored != 0 && closed != 0);
            }
        }
    }
}

fn window(class: PCWSTR, parent: HWND) -> HWND {
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class,
            null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            parent,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!hwnd.is_null());
        assert_eq!(IsWindowVisible(hwnd), 0);
        hwnd
    }
}

unsafe extern "system" fn test_proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg != WM_COPYDATA {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    let sender = |from: HWND| {
        let mut pid = 0;
        let tid = unsafe { GetWindowThreadProcessId(from, &mut pid) };
        if pid == 0 || tid == 0 || pid != PID.get() || !member(from) {
            return None;
        }
        Some(Owner {
            pid,
            tid,
            hwnd: from as u32,
            started: desktop::process_start(pid)?,
        })
    };
    INBOX.with(|slot| {
        let Ok(current) = slot.try_borrow() else {
            return 0;
        };
        let Some(book) = current.as_ref() else {
            return 0;
        };
        if !unsafe { receive(wp as HWND, lp, book, sender) } {
            return 0;
        }
        if let Ok(entries) = book.try_lock() {
            let snapshot = entries.notifications(|_| Some("Demo.exe".into()));
            SEEN.with(|log| log.borrow_mut().push(snapshot));
        }
        1
    })
}

#[test]
#[ignore = "uses an inactive service desktop and a second process, only on the test PC"]
fn native_notification_lifetime() {
    if let Ok(name) = std::env::var(CHILD) {
        let _desktop = Temporary::enter(&name, false);
        let hwnd = window(w!("STATIC"), null_mut());
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 7,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_INFO,
            uCallbackMessage: WM_APP + 33,
            ..Default::default()
        };
        unsafe {
            let tray = FindWindowW(CLASS, null());
            let mut receiver = 0;
            assert_ne!(GetWindowThreadProcessId(tray, &mut receiver), 0);
            assert_ne!(receiver, std::process::id());
            assert_eq!(rescue::test_tray(receiver), Some(tray as isize));
            assert_eq!(rescue::test_tray(std::process::id()), None);
            // Even a verified peer must not qualify as an interactive panel.
            assert_eq!(rescue::panel_tray(receiver), None);
            data.szInfo[0] = b'!' as u16;
            data.hIcon = LoadIconW(null_mut(), IDI_INFORMATION);
            assert_ne!(
                Shell_NotifyIconW(NIM_ADD, &data),
                0,
                "add {}",
                GetLastError()
            );
            // Only our private owner receives these two synthetic actions.
            for event in [WM_LBUTTONUP, WM_RBUTTONUP] {
                let mut msg = MSG::default();
                let until = Instant::now() + Duration::from_secs(3);
                while PeekMessageW(&mut msg, hwnd, WM_APP + 33, WM_APP + 33, PM_REMOVE) == 0 {
                    assert!(Instant::now() < until, "missing icon action");
                    thread::sleep(Duration::from_millis(5));
                }
                assert_eq!(
                    (msg.message, msg.wParam, msg.lParam),
                    (WM_APP + 33, 7, event as isize)
                );
            }
            data.uFlags = NIF_STATE;
            data.dwState = NIS_HIDDEN;
            data.dwStateMask = NIS_HIDDEN;
            assert_ne!(Shell_NotifyIconW(NIM_MODIFY, &data), 0);
            data.dwState = 0;
            data.uFlags = NIF_STATE | NIF_ICON;
            data.hIcon = LoadIconW(null_mut(), IDI_WARNING);
            assert_ne!(Shell_NotifyIconW(NIM_MODIFY, &data), 0);
            assert_ne!(Shell_NotifyIconW(NIM_DELETE, &data), 0);
            data.uFlags = NIF_ICON;
            assert_ne!(Shell_NotifyIconW(NIM_ADD, &data), 0);
            assert_ne!(Shell_NotifyIconW(NIM_DELETE, &data), 0);
            // Toolkits that have no visible surface often register a
            // message-only HWND, which is absent from EnumWindows.
            let messages = window(w!("STATIC"), HWND_MESSAGE);
            assert!(member(messages));
            data.hWnd = messages;
            data.uID = 12;
            data.uFlags = NIF_ICON;
            data.hIcon = LoadIconW(null_mut(), IDI_INFORMATION);
            assert_ne!(Shell_NotifyIconW(NIM_ADD, &data), 0);
            data.Anonymous.uVersion = 3;
            assert_ne!(Shell_NotifyIconW(NIM_SETVERSION, &data), 0);
            // Same numeric ID on another window, then a different ID on
            // the first. Each registration has its own version and life.
            let mut other = data;
            other.hWnd = hwnd;
            other.hIcon = LoadIconW(null_mut(), IDI_WARNING);
            assert_ne!(Shell_NotifyIconW(NIM_ADD, &other), 0);
            other.Anonymous.uVersion = 4;
            assert_ne!(Shell_NotifyIconW(NIM_SETVERSION, &other), 0);
            let mut extra = data;
            extra.uID = 28;
            assert_ne!(Shell_NotifyIconW(NIM_ADD, &extra), 0);
            assert_ne!(Shell_NotifyIconW(NIM_DELETE, &data), 0);
            assert_ne!(Shell_NotifyIconW(NIM_DELETE, &extra), 0);
            assert_ne!(Shell_NotifyIconW(NIM_DELETE, &other), 0);
            assert_ne!(DestroyWindow(messages), 0);
            assert!(!member(messages));
            assert_ne!(DestroyWindow(hwnd), 0);
        }
        return;
    }
    assert!(service(), "Run only on the non-interactive test connection");
    let name = test_name();
    let _desktop = Temporary::enter(&name, true);
    let module = unsafe { GetModuleHandleW(null()) };
    let class = WNDCLASSW {
        lpfnWndProc: Some(test_proc),
        hInstance: module,
        lpszClassName: CLASS,
        ..Default::default()
    };
    assert!(unsafe { FindWindowW(CLASS, null()).is_null() });
    assert_ne!(unsafe { RegisterClassW(&class) }, 0);
    let hwnd = window(CLASS, null_mut());
    let book = Arc::new(Mutex::new(Book::default()));
    assert!(exclusive(hwnd));
    // A competing tray (as on Explorer's return) immediately makes the
    // reader ineligible. Both windows here are private and invisible.
    let reader = Reader {
        handle: hwnd as isize,
        book: Arc::clone(&book),
    };
    let competitor = window(CLASS, null_mut());
    assert!(!exclusive(hwnd));
    assert!(!exclusive(competitor));
    assert_eq!(rescue::test_tray(std::process::id()), None);
    assert_eq!(reader.read(&|| true), Listing::Unavailable);
    assert_ne!(unsafe { DestroyWindow(competitor) }, 0);
    assert!(exclusive(hwnd));
    assert_eq!(rescue::test_tray(std::process::id()), Some(hwnd as isize));
    INBOX.with(|slot| *slot.borrow_mut() = Some(Arc::clone(&book)));
    // A same-thread message with invalid pointers must be ignored.
    assert_eq!(unsafe { test_proc(hwnd, WM_COPYDATA, 1, 1) }, 0);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "native_area::integration::native_notification_lifetime",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(CHILD, &name)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    PID.set(child.id());
    let mut activated = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(result) = child.try_wait().unwrap() {
            break result;
        }
        assert!(Instant::now() < deadline, "private client did not finish");
        unsafe {
            let mut msg = MSG::default();
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
        }
        if !activated
            && let Some(icon) =
                SEEN.with(|log| log.borrow().first().and_then(|v| v.first().cloned()))
        {
            let mut entries = book.lock().unwrap();
            let owner = icon.owner();
            assert_eq!(owner.pid, child.id());
            assert!(entries.take_alert() == Some(owner));
            assert!(entries.take_alert().is_none());
            for context in [false, true] {
                let (code, wp, lp) = entries.event(&icon, context, (0, 0)).unwrap();
                let target = owner.hwnd as i32 as isize as HWND;
                let mut pid = 0;
                assert_eq!(
                    unsafe { GetWindowThreadProcessId(target, &mut pid) },
                    owner.tid
                );
                assert!(pid == child.id() && member(target));
                assert_ne!(unsafe { PostMessageW(target, code, wp, lp) }, 0);
            }
            activated = true;
        }
        thread::sleep(Duration::from_millis(5));
    };
    assert!(activated);
    INBOX.with(|slot| slot.borrow_mut().take());
    assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
    assert_eq!(rescue::test_tray(std::process::id()), None);
    assert_ne!(unsafe { UnregisterClassW(CLASS, module) }, 0);
    assert!(status.success(), "private client status {status}");
    SEEN.with(|log| {
        let seen = log.borrow();
        assert_eq!(
            seen.iter().map(Vec::len).collect::<Vec<_>>(),
            [1, 0, 1, 0, 1, 0, 1, 1, 2, 2, 3, 2, 1, 0]
        );
        assert_ne!(seen[0][0].art, seen[2][0].art);
        assert_ne!(seen[2][0], seen[4][0]);
        assert_eq!(seen[6], seen[7]);
        assert_eq!(seen[8], seen[9]);
        assert_ne!(seen[8][0].owner().hwnd, seen[8][1].owner().hwnd);
        assert_eq!(seen[10][0].owner().hwnd, seen[10][2].owner().hwnd);
        assert_ne!(seen[10][0], seen[10][2]);
        assert_eq!(seen[11], seen[10][1..]);
        assert_eq!(seen[12][0], seen[8][1]);
        assert!(!book.lock().unwrap().contains(&seen[0][0]));
    });
}

fn test_name() -> String {
    let mut guid = GUID::default();
    assert_eq!(unsafe { CoCreateGuid(&mut guid) }, 0);
    format!(
        "LegionTest{:08x}{:04x}{:04x}{:016x}",
        guid.data1,
        guid.data2,
        guid.data3,
        u64::from_be_bytes(guid.data4)
    )
}

#[test]
#[ignore = "only on an inactive service desktop with a second process"]
fn losing_the_supervisor_releases_the_receiver_even_with_a_stalled_ui() {
    assert!(service());
    if let Ok(name) = std::env::var(CHILD) {
        let _desktop = Temporary::enter(&name, false);
        let client = window(w!("STATIC"), null_mut());
        let created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        assert_ne!(created, 0);
        // Publish readiness only after the client can hear the broadcast.
        let _stop = TrayStop::create().unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let mut msg = MSG::default();
            if unsafe { PeekMessageW(&mut msg, client, created, created, PM_REMOVE) } != 0 {
                assert_eq!(msg.message, created);
                assert!(!unsafe { FindWindowW(CLASS, null()) }.is_null());
                // Exit without requesting a release or running destructors.
                std::process::exit(23);
            }
            assert!(Instant::now() < deadline, "no TaskbarCreated broadcast");
            thread::sleep(Duration::from_millis(10));
        }
    }

    let name = test_name();
    let _desktop = Temporary::enter(&name, true);
    let ui = window(w!("STATIC"), null_mut());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "native_area::integration::losing_the_supervisor_releases_the_receiver_even_with_a_stalled_ui",
            "--test-threads=1",
        ])
        .env(CHILD, &name)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let panel = ui as isize;
    // The UI thread waits without pumping its queue. Run the production
    // receiver loop on its own thread on the same non-input desktop.
    let worker = thread::spawn(move || {
        let _desktop = Temporary::enter(&name, false);
        let guardian = Guardian::test_peer(pid).unwrap();
        let deadline = Instant::now() + Duration::from_secs(6);
        let stop = loop {
            if let Some(event) = TrayStop::listen(pid) {
                break event;
            }
            assert!(guardian.alive() && Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        };
        let module = unsafe { GetModuleHandleW(null()) };
        let class = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: module,
            lpszClassName: CLASS,
            ..Default::default()
        };
        assert_ne!(unsafe { RegisterClassW(&class) }, 0);
        let tray = window(CLASS, null_mut());
        assert!(exclusive(tray));
        let book = Arc::new(Mutex::new(Book::default()));
        let started = Instant::now();
        pump(
            tray,
            panel,
            &guardian,
            &book,
            &AtomicBool::new(false),
            &stop,
        );
        // Rule out the periodic policy check or a competing receiver.
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(!guardian.alive() && stop.running() && exclusive(tray));
        assert_ne!(unsafe { DestroyWindow(tray) }, 0);
        assert_ne!(unsafe { UnregisterClassW(CLASS, module) }, 0);
    });
    let result = worker.join();
    assert_eq!(child.wait().unwrap().code(), Some(23));
    result.unwrap();
    assert!(unsafe { FindWindowW(CLASS, null()) }.is_null());
    assert_ne!(unsafe { IsWindow(ui) }, 0);
    assert_ne!(unsafe { DestroyWindow(ui) }, 0);
}

#[test]
#[ignore = "only on an inactive service desktop with a second process"]
fn release_while_ui_is_stalled() {
    const PARENT: &str = "LEGION_TEST_TRAY_GUARDIAN";
    assert!(service());
    if let Ok(name) = std::env::var(CHILD) {
        let pid = std::env::var(PARENT).unwrap().parse().unwrap();
        let _desktop = Temporary::enter(&name, false);
        let ui = window(w!("STATIC"), null_mut());
        // This thread owns a window but never processes any messages. Only
        // the independent receiver will respond to the supervisor's request.
        let worker = thread::spawn(move || {
            let _desktop = Temporary::enter(&name, false);
            let stop = TrayStop::listen(pid).unwrap();
            let module = unsafe { GetModuleHandleW(null()) };
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: module,
                lpszClassName: CLASS,
                ..Default::default()
            };
            assert_ne!(unsafe { RegisterClassW(&class) }, 0);
            let tray = window(CLASS, null_mut());
            let deadline = Instant::now() + Duration::from_secs(8);
            while stop.running() {
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(10));
            }
            assert_ne!(unsafe { DestroyWindow(tray) }, 0);
            assert_ne!(unsafe { UnregisterClassW(CLASS, module) }, 0);
        });
        worker.join().unwrap();
        assert_ne!(unsafe { IsWindow(ui) }, 0);
        thread::sleep(Duration::from_millis(500));
        assert_ne!(unsafe { DestroyWindow(ui) }, 0);
        return;
    }
    let _lock = rescue::TRAY_STOP_FIXTURE.lock().unwrap();
    let name = test_name();
    let _desktop = Temporary::enter(&name, true);
    let supervisor = TrayStop::create().unwrap();
    assert!(unsafe { FindWindowW(CLASS, null()).is_null() });
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "native_area::integration::release_while_ui_is_stalled",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(CHILD, &name)
        .env(PARENT, std::process::id().to_string())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let mut pid = 0;
        let tray = unsafe { FindWindowW(CLASS, null()) };
        if !tray.is_null() && unsafe { GetWindowThreadProcessId(tray, &mut pid) } != 0 {
            assert_eq!(pid, child.id());
            // The receiver checks the stop event but never pumps messages.
            // A live process and an unchanged HWND are not enough.
            assert_eq!(rescue::test_tray(pid), None);
            assert_eq!(unsafe { FindWindowW(CLASS, null()) }, tray);
            break;
        }
        assert!(Instant::now() < deadline && child.try_wait().unwrap().is_none());
        thread::sleep(Duration::from_millis(20));
    }
    supervisor.release(&child);
    assert!(unsafe { FindWindowW(CLASS, null()).is_null() });
    assert!(child.try_wait().unwrap().is_none());
    assert!(child.wait().unwrap().success());
}
