//! Windows-only interoperability test. The notification window is confined to
//! a fresh, inactive desktop. The calling thread stays on the normal desktop
//! to check that the original shell remains responsive.
use crate::{
    Mode, Report,
    tray_host::{CALLBACK, Owner, Receiver, Reply},
    tray_image, tray_sender, tray_wire,
};
use legion_panel::rescue::windows as rescue;
use std::{
    cell::RefCell,
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{
            Com::CoCreateGuid, DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW,
            StationsAndDesktops::*, Threading::*,
        },
        UI::{Shell::NIN_SELECT, WindowsAndMessaging::*},
    },
    core::{GUID, PCWSTR, w},
};

const HOST: PCWSTR = w!("Shell_TrayWnd");
const CLIENT: PCWSTR = w!("LegionPanel.TrayFixture.v1");
const PREFIX: &str = "LegionTray-";
const ISOLATION: u8 = 12;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn name(handle: HANDLE) -> Option<String> {
    let mut buffer = [0u16; 128];
    let mut bytes = 0;
    // SAFETY: UOI_NAME returns a nul-terminated string including the last unit.
    unsafe {
        if handle.is_null()
            || GetUserObjectInformationW(
                handle,
                UOI_NAME,
                buffer.as_mut_ptr().cast(),
                size_of_val(&buffer) as u32,
                &mut bytes,
            ) == 0
            || !bytes.is_multiple_of(2)
        {
            return None;
        }
    }
    String::from_utf16(buffer.get(..bytes as usize / 2)?.strip_suffix(&[0])?).ok()
}

fn input(desk: HDESK) -> Option<bool> {
    let mut value = 0i32;
    let mut len = 0;
    // SAFETY: UOI_IO accepts a desktop handle and a BOOL output.
    unsafe {
        (!desk.is_null()
            && GetUserObjectInformationW(desk, UOI_IO, (&raw mut value).cast(), 4, &mut len) != 0
            && len == 4)
            .then_some(value != 0)
    }
}

fn current() -> HDESK {
    // Borrowed; never close the handle returned by GetThreadDesktop.
    unsafe { GetThreadDesktop(GetCurrentThreadId()) }
}

fn station() -> bool {
    name(unsafe { GetProcessWindowStation() }).is_some_and(|s| s.eq_ignore_ascii_case("WinSta0"))
}

fn private(desk: HDESK, expected: &str) -> bool {
    input(desk) == Some(false) && name(desk).as_deref() == Some(expected)
}

fn isolated(expected: &str) -> bool {
    private(current(), expected) && unsafe { GetShellWindow().is_null() }
}

fn baseline() -> Option<(isize, isize, u32)> {
    if !station() || input(current()) != Some(true) || !rescue::permitted() {
        return None;
    }
    let shell = unsafe { GetShellWindow() };
    let (tray, pid) = rescue::explorer_tray()?;
    (!shell.is_null() && unsafe { GetShellWindow() } == shell).then_some((
        shell as isize,
        tray,
        pid,
    ))
}

fn unique() -> Option<String> {
    let mut id = GUID::default();
    if unsafe { CoCreateGuid(&mut id) } != 0 {
        return None;
    }
    Some(format!(
        "{PREFIX}{:08x}{:04x}{:04x}{:016x}",
        id.data1,
        id.data2,
        id.data3,
        u64::from_be_bytes(id.data4)
    ))
}

fn find(class: PCWSTR) -> HWND {
    unsafe { FindWindowW(class, null()) }
}

/// Validate membership by enumerating the verified private desktop.
/// Some processes have no usable handle for a foreign thread's desktop.
/// Never switch desktops or inspect any window text.
fn member(hwnd: HWND, expected: &str) -> bool {
    unsafe extern "system" fn visit(candidate: HWND, data: LPARAM) -> i32 {
        // SAFETY: EnumDesktopWindows is synchronous, with the stack pair
        // live until it returns. A match never prevents error detection.
        let (target, found) = unsafe { &mut *(data as *mut (HWND, bool)) };
        *found |= candidate == *target;
        1
    }
    let desktop = current();
    if hwnd.is_null() || !private(desktop, expected) {
        return false;
    }
    let mut check = (hwnd, false);
    // SAFETY: borrowed desktop of this thread. No callback outlives check.
    (unsafe { EnumDesktopWindows(desktop, Some(visit), (&raw mut check) as LPARAM) != 0 })
        && check.1
        && private(desktop, expected)
}

fn owner(hwnd: HWND, expected: &str) -> Option<Owner> {
    let mut pid = 0;
    let mut verified_pid = 0;
    // SAFETY: querying metadata only. Never read a window's text or memory.
    let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if tid == 0
        || pid == 0
        || pid == std::process::id()
        || !member(hwnd, expected)
        || unsafe { GetWindowThreadProcessId(hwnd, &mut verified_pid) } != tid
        || verified_pid != pid
    {
        return None;
    }
    Some(Owner {
        pid,
        tid,
        hwnd: hwnd as u32,
        started: legion_panel::desktop::process_start(pid)?,
    })
}

struct TestClient {
    process: HANDLE,
    pid: u32,
}

// Do not start a suspended process. If its parent exits during setup, the
// child times out by itself without registering anything on any desktop.
struct Ready(HANDLE);

impl Ready {
    fn address(desk: &str) -> Vec<u16> {
        wide(&format!(r"Local\{desk}-ready"))
    }

    fn create(desk: &str) -> Option<Self> {
        let address = Self::address(desk);
        unsafe {
            SetLastError(0);
            let event = CreateEventW(null(), 1, 0, address.as_ptr());
            if event.is_null() {
                return None;
            }
            let signal = Self(event);
            (GetLastError() != ERROR_ALREADY_EXISTS).then_some(signal)
        }
    }

    fn wait(desk: &str) -> bool {
        unsafe {
            let event = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, Self::address(desk).as_ptr());
            if event.is_null() {
                return false;
            }
            let signal = Self(event);
            WaitForSingleObject(signal.0, 3000) == WAIT_OBJECT_0
        }
    }
}

impl Drop for Ready {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

impl TestClient {
    fn launch(desk: &str, visual: bool) -> Option<Self> {
        let path: Vec<u16> = std::env::current_exe()
            .ok()?
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        let command = if visual {
            "--emisor-visual"
        } else {
            "--emisor"
        };
        let mut line = wide(&format!(
            "bandeja.exe {command} {desk} {}",
            std::process::id()
        ));
        let mut target = wide(&format!(r"WinSta0\{desk}"));
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: target.as_mut_ptr(),
            ..Default::default()
        };
        let mut proc = PROCESS_INFORMATION::default();
        // SAFETY: only this executable, full path and generated arguments.
        // No inherited handles, shell interpreter or console on the input desktop.
        unsafe {
            if CreateProcessW(
                path.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_NO_WINDOW,
                null(),
                null(),
                &start,
                &mut proc,
            ) == 0
            {
                return None;
            }
            CloseHandle(proc.hThread);
        }
        Some(Self {
            process: proc.hProcess,
            pid: proc.dwProcessId,
        })
    }

    fn result(&self) -> Option<Result<(), u8>> {
        let mut code = 1;
        // SAFETY: the retained process handle belongs to this fixture.
        // An unverified process or desktop is not a protocol mismatch.
        unsafe {
            match WaitForSingleObject(self.process, 0) {
                WAIT_TIMEOUT => None,
                WAIT_OBJECT_0 if GetExitCodeProcess(self.process, &mut code) != 0 => {
                    Some(match code {
                        0 => Ok(()),
                        n if n == u32::from(ISOLATION) => Err(ISOLATION),
                        _ => Err(1),
                    })
                }
                _ => Some(Err(ISOLATION)),
            }
        }
    }
}

impl Drop for TestClient {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.process);
        }
    }
}

pub fn sender(desk: &str, parent: u32, visual: bool) -> Result<(), u8> {
    if parent == 0
        || !desk
            .strip_prefix(PREFIX)
            .is_some_and(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        || !station()
        || !isolated(desk)
        || !rescue::permitted()
        || !Ready::wait(desk)
    {
        return Err(ISOLATION);
    }
    let host = find(HOST);
    let initial = owner(host, desk)
        .filter(|o| o.pid == parent)
        .ok_or(ISOLATION)?;
    let allowed = || {
        isolated(desk)
            && rescue::permitted()
            && find(HOST) == host
            && owner(host, desk) == Some(initial)
    };
    tray_sender::run(allowed, visual).then_some(()).ok_or(1)
}

struct State {
    desk: String,
    client: Option<TestClient>,
    receiver: Receiver,
    until: Instant,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

impl State {
    fn belongs(&self, hwnd: HWND) -> Option<Owner> {
        let source = owner(hwnd, &self.desk)?;
        if let Some(client) = &self.client
            && (client.result().is_some()
                || client.pid != source.pid
                || find(CLIENT) != hwnd
                || unsafe { IsWindowVisible(hwnd) } != 0)
        {
            return None;
        }
        Some(source)
    }

    fn active(&self, host: HWND) -> bool {
        Instant::now() < self.until
            && isolated(&self.desk)
            && find(HOST) == host
            && rescue::permitted()
    }

    fn incoming(&mut self, host: HWND, from: HWND, channel: usize, payload: &[u8]) -> bool {
        if !self.active(host) {
            return false;
        }
        let Some(source) = self.belongs(from) else {
            return false;
        };
        let reply = self
            .receiver
            .receive(source, channel, payload, self.client.is_some(), |raw| {
                tray_image::rasterize(raw as i32 as isize)
            });
        match reply {
            Reply::Accept => true,
            Reply::Reject => false,
            Reply::SelectFixture => {
                // A fixed response, solely to the fixture we started. No
                // message number or coordinate comes from an untrusted client.
                self.client.is_some()
                    && self.active(host)
                    && self.belongs(from) == Some(source)
                    && unsafe {
                        PostMessageW(
                            from,
                            CALLBACK,
                            (48 << 16) | 64,
                            ((7 << 16) | NIN_SELECT) as isize,
                        ) != 0
                    }
            }
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg != WM_COPYDATA {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    // Only synchronous transfers marshalled by USER32. Never dereference
    // a pointer supplied in a posted or same-thread message.
    if lp == 0 || wp == 0 || unsafe { InSendMessageEx(null()) } & ISMEX_SEND == 0 {
        return 0;
    }
    // SAFETY: WM_COPYDATA owns both buffers for the duration of this call.
    let data = unsafe { (lp as *const COPYDATASTRUCT).read_unaligned() };
    if data.dwData != 1 {
        return 0;
    }
    STATE.with(|slot| {
        let Ok(mut borrow) = slot.try_borrow_mut() else {
            return 0;
        };
        let Some(state) = borrow.as_mut() else {
            return 0;
        };
        if data.cbData as usize != tray_wire::MAX_PACKET || data.lpData.is_null() {
            state.receiver.report.rejected += 1;
            return 0;
        }
        let payload =
            unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), tray_wire::MAX_PACKET) };
        state.incoming(hwnd, wp as HWND, data.dwData, payload) as isize
    })
}

fn pump(
    host: HWND,
    mode: Mode,
    desk: &str,
    gate: &mpsc::Receiver<()>,
    child: &mut Option<TestClient>,
) -> Result<Report, u8> {
    let observe = mode == Mode::Observe;
    let duration = if observe { 30 } else { 15 };
    let until = Instant::now() + Duration::from_secs(duration);
    if !isolated(desk) || find(HOST) != host || !rescue::permitted() {
        return Err(ISOLATION);
    }
    let (signal, client) = if observe {
        println!(
            "Recepción pasiva durante 30 s en WinSta0\\{desk}. No se ejecutan aplicaciones externas."
        );
        (None, None)
    } else {
        let signal = Ready::create(desk).ok_or(ISOLATION)?;
        (
            Some(signal),
            Some(TestClient::launch(desk, mode == Mode::Watch).ok_or(1u8)?),
        )
    };
    STATE.with(|slot| {
        *slot.borrow_mut() = Some(State {
            desk: desk.into(),
            client,
            receiver: Receiver::default(),
            until,
        })
    });
    let started = signal
        .as_ref()
        .is_none_or(|s| unsafe { SetEvent(s.0) != 0 });
    let mut next = Instant::now();
    let mut drawn = 0;
    let result = loop {
        if !started {
            break Err(ISOLATION);
        }
        match gate.try_recv() {
            Ok(()) if observe => break Ok(()),
            Ok(()) => break Err(1),
            Err(mpsc::TryRecvError::Empty) => (),
            _ => break Err(ISOLATION),
        }
        let now = Instant::now();
        if now >= until {
            break if observe { Ok(()) } else { Err(1) };
        }
        if now >= next {
            if !rescue::permitted() || !isolated(desk) || find(HOST) != host {
                break Err(ISOLATION);
            }
            next = now + Duration::from_millis(200);
            if observe || mode == Mode::Watch {
                STATE.with(|s| {
                    let mut data = s.borrow_mut();
                    if let Some(state) = data.as_mut() {
                        let expired = observe
                            && state.receiver.book.prune(|old| {
                                owner(old.hwnd as i32 as isize as HWND, desk) == Some(old)
                            });
                        if (expired || drawn != state.receiver.report.accepted)
                            && let Ok(mut frame) = LATEST.lock()
                        {
                            *frame = Some(Snapshot {
                                icons: state.receiver.book.pixels(),
                                unshown: state.receiver.book.unshown(),
                                step: (!observe).then_some(state.receiver.report.step),
                            });
                            drawn = state.receiver.report.accepted;
                        }
                    }
                });
            }
        }
        // PeekMessage delivers synchronous notifications before returning.
        // Never hold a reference into STATE while pumping the window queue.
        let mut msg = MSG::default();
        unsafe {
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    break Err(ISOLATION);
                }
                DispatchMessageW(&msg);
            }
        }
        let done = STATE.with(|s| s.borrow().as_ref()?.client.as_ref()?.result());
        if let Some(result) = done {
            break result;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let state = STATE.with(|s| s.borrow_mut().take()).ok_or(ISOLATION)?;
    *child = state.client;
    let report = state.receiver.report;
    if result.is_err() || !observe && !report.complete() {
        eprintln!(
            "Secuencia interrumpida tras {} operaciones. Mensajes rechazados {}.",
            report.step, report.rejected
        );
    }
    result?;
    if !isolated(desk)
        || find(HOST) != host
        || !rescue::permitted()
        || !observe && !find(CLIENT).is_null()
    {
        return Err(ISOLATION);
    }
    Ok(report)
}

fn listen(
    desk: &str,
    mode: Mode,
    ready: mpsc::Sender<()>,
    gate: mpsc::Receiver<()>,
) -> Result<Report, u8> {
    if !isolated(desk) || !find(HOST).is_null() || !rescue::permitted() {
        return Err(ISOLATION);
    }
    // This class is registered only in the lab process. The only instance
    // must live entirely on the newly created non-input desktop.
    let instance = unsafe { GetModuleHandleW(null()) };
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        lpszClassName: HOST,
        ..Default::default()
    };
    if instance.is_null() || unsafe { RegisterClassW(&class) } == 0 {
        return Err(ISOLATION);
    }
    let host = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            HOST,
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
        )
    };
    let mut child = None;
    let result = if host.is_null()
        || !isolated(desk)
        || find(HOST) != host
        || ready.send(()).is_err()
        || gate.recv_timeout(Duration::from_secs(4)).is_err()
    {
        Err(ISOLATION)
    } else {
        pump(host, mode, desk, &gate, &mut child)
    };
    // This thread owns the window. Never send close requests to other HWNDs.
    let closed = unsafe { !host.is_null() && DestroyWindow(host) != 0 };
    let released = unsafe { UnregisterClassW(HOST, instance) != 0 };
    // A client blocked in a synchronous send can now finish. Retain the
    // process handle until it exits, including timeout and cancellation.
    let finished = child.is_none_or(|client| unsafe {
        WaitForSingleObject(client.process, 4_000) == WAIT_OBJECT_0
    });
    if !closed || !released || !finished || !find(HOST).is_null() {
        return Err(ISOLATION);
    }
    result
}

fn worker(mode: Mode, ready: mpsc::Sender<()>, gate: mpsc::Receiver<()>) -> Result<Report, u8> {
    let old = current();
    if input(old) != Some(true) || !station() || !rescue::permitted() {
        return Err(ISOLATION);
    }
    let desk = unique().ok_or(ISOLATION)?;
    let wide = wide(&desk);
    let access =
        DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS | DESKTOP_ENUMERATE;
    // Do not request switch, hooks or journaling. CreateDesktop may return
    // an existing desktop, so preflight the unique name and check ownership.
    let handle = unsafe {
        let existing = OpenDesktopW(wide.as_ptr(), 0, 0, DESKTOP_READOBJECTS);
        if !existing.is_null() {
            CloseDesktop(existing);
            return Err(ISOLATION);
        }
        SetLastError(0);
        let fresh = CreateDesktopW(wide.as_ptr(), null(), null(), 0, access, null());
        if fresh.is_null() {
            return Err(ISOLATION);
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            SetThreadDesktop(old);
            CloseDesktop(fresh);
            return Err(ISOLATION);
        }
        fresh
    };
    let result = if private(handle, &desk) && unsafe { SetThreadDesktop(handle) } != 0 {
        listen(&desk, mode, ready, gate)
    } else {
        Err(ISOLATION)
    };
    // Only the worker was ever associated with this desktop. No visible
    // desktop switch, Explorer recovery or user-session change is involved.
    let back = unsafe { SetThreadDesktop(old) != 0 };
    let closed = unsafe { CloseDesktop(handle) != 0 };
    if !back || !closed || input(current()) != Some(true) {
        return Err(ISOLATION);
    }
    result
}

pub fn run(mode: Mode) -> Result<Report, u8> {
    if !rescue::permitted() {
        return Err(10);
    }
    let before = baseline().ok_or(11u8)?;
    let (ready, rx) = mpsc::channel();
    let (gate, go) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("tray-receiver".into())
        .spawn(move || worker(mode, ready, go))
        .map_err(|_| ISOLATION)?;
    // The test window is intentionally not pumping until the ordinary
    // desktop passes the very same Explorer checks used for recovery.
    let ready = rx.recv_timeout(Duration::from_secs(5)).is_ok() && baseline() == Some(before);
    let visual = matches!(mode, Mode::Observe | Mode::Watch);
    let mut viewer = (ready && visual).then(|| Viewer::open(mode)).flatten();
    let mut healthy = ready && (!visual || viewer.is_some()) && gate.send(()).is_ok();
    let limit = Instant::now() + Duration::from_secs(38);
    let mut next = Instant::now();
    while healthy && !thread.is_finished() && Instant::now() < limit {
        if Instant::now() >= next {
            healthy = baseline() == Some(before);
            next = Instant::now() + Duration::from_millis(400);
        }
        if viewer.as_mut().is_some_and(|v| !v.tick()) {
            viewer = None;
            let _ = gate.send(());
        }
        std::thread::sleep(Duration::from_millis(
            if viewer.as_ref().is_some_and(|v| v.1.is_some()) {
                12
            } else {
                25
            },
        ));
    }
    drop(viewer);
    drop(gate);
    let stop = Instant::now() + Duration::from_secs(6);
    while !thread.is_finished() && Instant::now() < stop {
        std::thread::sleep(Duration::from_millis(10));
    }
    if !thread.is_finished() {
        return Err(ISOLATION);
    }
    let result = thread.join().map_err(|_| ISOLATION)?;
    if !healthy || baseline() != Some(before) {
        return Err(ISOLATION);
    }
    let report = result?;
    println!("Receptor cerrado. Explorer respondió antes, durante y después de la prueba.");
    Ok(report)
}

// Only the normal desktop uses this window. It displays no text from
// another process and handles no activations. One replaceable frame,
// bounded by the Book capacity, keeps the receiver independent of paint.
use crate::canvas::Image;
use windows_sys::Win32::Graphics::Gdi::*;
const VIEW: PCWSTR = w!("LegionPanel.TrayObserver.v1");
struct Snapshot {
    icons: Vec<Image>,
    unshown: crate::tray_host::Unshown,
    step: Option<usize>,
}
static LATEST: std::sync::Mutex<Option<Snapshot>> = std::sync::Mutex::new(None);
thread_local! {
    static FACE: RefCell<Option<Image>> = const { RefCell::new(None) };
}

unsafe extern "system" fn viewer_proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut rect = RECT::default();
                if !dc.is_null() && GetClientRect(hwnd, &mut rect) != 0 {
                    FACE.with(|slot| {
                        let Ok(face) = slot.try_borrow() else {
                            return;
                        };
                        if let Some(img) = face.as_ref() {
                            let info = BITMAPINFO {
                                bmiHeader: BITMAPINFOHEADER {
                                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                                    biWidth: img.w as i32,
                                    biHeight: -(img.h as i32),
                                    biPlanes: 1,
                                    biBitCount: 32,
                                    ..Default::default()
                                },
                                ..Default::default()
                            };
                            StretchDIBits(
                                dc,
                                0,
                                0,
                                rect.right,
                                rect.bottom,
                                0,
                                0,
                                img.w as i32,
                                img.h as i32,
                                img.px.as_ptr().cast(),
                                &info,
                                DIB_RGB_COLORS,
                                SRCCOPY,
                            );
                        }
                    });
                }
                EndPaint(hwnd, &ps);
                0
            }
            WM_KEYDOWN if w == 27 => {
                DestroyWindow(hwnd);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

struct Viewer(HWND, Option<(Image, Image, Instant)>);
impl Viewer {
    fn open(mode: Mode) -> Option<Self> {
        if input(current()) != Some(true) || !rescue::permitted() {
            return None;
        }
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(viewer_proc),
                hInstance: instance,
                lpszClassName: VIEW,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            };
            if instance.is_null() || RegisterClassW(&class) == 0 {
                return None;
            }
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 552,
                bottom: 612,
            };
            if AdjustWindowRect(&mut r, style, 0) == 0 {
                UnregisterClassW(VIEW, instance);
                return None;
            }
            let hwnd = CreateWindowExW(
                0,
                VIEW,
                w!("Legion Panel · Iconos de prueba"),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                r.right - r.left,
                r.bottom - r.top,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                UnregisterClassW(VIEW, instance);
                return None;
            }
            FACE.with(|slot| {
                *slot.borrow_mut() = Some(crate::live(
                    &[],
                    (mode == Mode::Watch).then_some(0),
                    Default::default(),
                ))
            });
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Some(Self(hwnd, None))
        }
    }

    fn tick(&mut self) -> bool {
        let pixels = LATEST.lock().ok().and_then(|mut slot| slot.take());
        if let Some(images) = pixels {
            let next = crate::live(&images.icons, images.step, images.unshown);
            let mut animate = 0i32;
            unsafe {
                SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animate).cast(), 0);
            }
            // External app updates may be frequent. Animate the paced
            // fixture only, always starting at the currently painted image.
            if animate != 0
                && images.step.is_some()
                && let Some(old) = FACE.with(|slot| slot.borrow().clone())
            {
                self.1 = Some((old, next, Instant::now()));
            } else {
                self.1 = None;
                FACE.with(|slot| *slot.borrow_mut() = Some(next));
            }
            unsafe {
                InvalidateRect(self.0, null(), 0);
            }
        }
        if let Some((from, to, start)) = &self.1 {
            let ms = start.elapsed().as_millis();
            FACE.with(|slot| *slot.borrow_mut() = Some(crate::transition(from, to, ms)));
            if ms >= 160 {
                self.1 = None;
            }
            unsafe {
                InvalidateRect(self.0, null(), 0);
            }
        }
        let mut msg = MSG::default();
        for _ in 0..32 {
            unsafe {
                if IsWindow(self.0) == 0 || PeekMessageW(&mut msg, self.0, 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                DispatchMessageW(&msg);
            }
        }
        unsafe { IsWindow(self.0) != 0 }
    }
}
impl Drop for Viewer {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(self.0) != 0 {
                DestroyWindow(self.0);
            }
            UnregisterClassW(VIEW, GetModuleHandleW(null()));
        }
        FACE.with(|slot| *slot.borrow_mut() = None);
        if let Ok(mut slot) = LATEST.lock() {
            *slot = None;
        }
    }
}
