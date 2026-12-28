//! Legion Panel is a client of Explorer's notification area. The panel
//! window owns the icon, even when the overlay and strip are both hidden.
use super::win::*;
use legion_panel::rescue::{Desktop, windows::permitted};
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, channel, sync_channel},
    },
    time::Duration,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETFOCUS, NIM_SETVERSION,
    NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};

// Keep the same HWND + ID for Windows' icon preferences. Give each
// registration a different callback so an old queued selection cannot
// fire after TaskbarCreated, unlock or a DPI change. Reserve a private
// range below the registered-message boundary (0xc000).
const CALLBACK: u32 = WM_APP + 0x1000;
const CALLBACK_END: u32 = CALLBACK + 0x2000;
fn callback_message(generation: u32) -> u32 {
    CALLBACK + generation % (CALLBACK_END - CALLBACK)
}
const RESTART: u32 = WM_APP + 18;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const ID: u32 = 1;
thread_local! {
    static CREATED: Cell<(HWND, u32)> = const { Cell::new((null_mut(), 0)) };
}

/// TaskbarCreated may be delivered during another Win32 call.
pub(super) fn broadcast(hwnd: HWND, message: u32) -> bool {
    if message < 0xc000 || CREATED.get() != (hwnd, message) {
        return false;
    }
    unsafe { PostMessageW(hwnd, RESTART, 0, 0) };
    true
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Event {
    Open,
    Tray,
    Exit,
    Restart,
    Ignore,
}

pub(super) struct Icon {
    hwnd: HWND,
    worker: Option<Worker>,
    enabled: bool,
    generation: u32,
}

impl Icon {
    pub(super) fn new(hwnd: HWND) -> Self {
        CREATED.set((hwnd, unsafe {
            RegisterWindowMessageW(w!("TaskbarCreated"))
        }));
        Self {
            hwnd,
            worker: None,
            enabled: false,
            generation: 0,
        }
    }

    pub(super) fn sync(&mut self, available: bool) {
        if self.enabled == available {
            return;
        }
        self.enabled = available;
        if available {
            self.generation = self.generation.wrapping_add(1).max(1);
            if self.worker.is_none() {
                self.worker = Worker::start(self.hwnd);
            }
        }
        if let Some(worker) = &self.worker {
            let target = if available { self.generation } else { 0 };
            worker.state.target.store(target, SeqCst);
            let _ = worker.wake.try_send(());
        }
    }

    pub(super) fn restart(&mut self) {
        // A primary DPI change may also broadcast TaskbarCreated while
        // the old registration still exists.
        self.sync(false);
    }

    pub(super) fn event(&self, msg: &MSG) -> Option<Event> {
        if msg.hwnd != self.hwnd {
            return None;
        }
        if msg.message == RESTART {
            return Some(Event::Restart);
        }
        if !(CALLBACK..CALLBACK_END).contains(&msg.message) {
            return None;
        }
        let Some(worker) = self.worker.as_ref() else {
            return Some(Event::Ignore);
        };
        if !self.enabled
            || worker.state.live.load(SeqCst) != self.generation
            || msg.message != callback_message(self.generation)
        {
            return Some(Event::Ignore);
        }
        Some(callback(
            msg,
            || super::available_session() && permitted(),
            |at| menu(self.hwnd, at),
            || {
                worker.state.focus.store(true, SeqCst);
                let _ = worker.wake.try_send(());
            },
        ))
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        CREATED.set((null_mut(), 0));
        self.sync(false);
        if let Some(worker) = self.worker.take() {
            drop(worker.wake);
            // Give NIM_DELETE a chance before DestroyWindow. A stalled
            // Explorer must not prevent exit or the desktop rehearsal.
            let _ = worker.done.recv_timeout(Duration::from_millis(100));
        }
    }
}

fn callback(
    msg: &MSG,
    mut allowed: impl FnMut() -> bool,
    show: impl FnOnce(POINT) -> Event,
    restore_focus: impl FnOnce(),
) -> Event {
    // v4 packs the icon ID into HIWORD(lParam). Do not also handle
    // button-up: Explorer sends it alongside the semantic selection.
    if msg.lParam as u32 >> 16 != ID {
        return Event::Ignore;
    }
    match msg.lParam as u32 & 0xffff {
        NIN_SELECT | NIN_KEYSELECT if allowed() => Event::Tray,
        WM_CONTEXTMENU if allowed() => {
            let action = show(anchor(msg));
            // TrackPopupMenu pumps messages. A lock or exclusion can
            // occur while the menu is open.
            if !allowed() {
                return Event::Ignore;
            }
            if action == Event::Ignore {
                restore_focus();
            }
            action
        }
        _ => Event::Ignore,
    }
}

fn anchor(msg: &MSG) -> POINT {
    if msg.wParam as u32 == u32::MAX {
        return msg.pt;
    }
    POINT {
        x: msg.wParam as i16 as i32,
        y: (msg.wParam >> 16) as i16 as i32,
    }
}

fn menu(hwnd: HWND, at: POINT) -> Event {
    // SAFETY: this thread owns hwnd and the temporary menu. Only the
    // synchronous return value can select a command, never WM_COMMAND.
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return Event::Ignore;
        }
        let complete = AppendMenuW(menu, MF_STRING, 1, w!("&Abrir panel")) != 0
            && AppendMenuW(menu, MF_STRING, 2, w!("&Bandeja del sistema")) != 0
            && AppendMenuW(menu, MF_SEPARATOR, 0, null()) != 0
            && AppendMenuW(menu, MF_STRING, 3, w!("&Salir del panel")) != 0;
        let mut selected = 0;
        if complete {
            SetMenuDefaultItem(menu, 2, 0);
            let align = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 {
                TPM_RIGHTALIGN
            } else {
                TPM_LEFTALIGN
            };
            SetForegroundWindow(hwnd);
            selected = TrackPopupMenu(
                menu,
                align | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY | TPM_WORKAREA,
                at.x,
                at.y,
                0,
                hwnd,
                null(),
            );
            PostMessageW(hwnd, WM_NULL, 0, 0);
        }
        DestroyMenu(menu);
        match selected {
            1 => Event::Open,
            2 => Event::Tray,
            3 => Event::Exit,
            _ => Event::Ignore,
        }
    }
}

// Explorer probes and Shell_NotifyIcon are synchronous. Serialize them
// away from the UI, coalescing wakeups and sleeping between changes.
#[derive(Default)]
struct State {
    target: AtomicU32,
    live: AtomicU32,
    focus: AtomicBool,
}

struct Worker {
    state: Arc<State>,
    wake: SyncSender<()>,
    done: Receiver<()>,
}

impl Worker {
    fn start(hwnd: HWND) -> Option<Self> {
        let (wake, requests) = sync_channel(1);
        let (finish, done) = channel();
        let state = Arc::new(State::default());
        let work = state.clone();
        let raw = hwnd as isize;
        std::thread::Builder::new()
            .name("notification".into())
            .spawn(move || {
                let hwnd = raw as HWND;
                // TaskbarCreated can arrive before Explorer's desktop is
                // responsive. Retry registration only, never a user action.
                // Every wait is interrupted by lock, shutdown or a new shell.
                let mut retries = [].iter();
                let mut generation = 0;
                loop {
                    if let Some(&delay) = retries.next() {
                        if let Err(RecvTimeoutError::Disconnected) =
                            requests.recv_timeout(Duration::from_millis(delay))
                        {
                            break;
                        }
                    } else if requests.recv().is_err() {
                        break;
                    }
                    let target = work.target.load(SeqCst);
                    if target != generation {
                        generation = target;
                        retries = [300, 1200, 3000].iter();
                    }
                    let live = work.live.load(SeqCst);
                    let focus = work.focus.swap(false, SeqCst);
                    if live != target {
                        if work.live.swap(0, SeqCst) != 0 {
                            notify(hwnd, NIM_DELETE);
                        }
                        if target != 0
                            && permitted()
                            && legion_panel::rescue::windows::inspect() == Desktop::Ready
                            && permitted()
                            && work.target.load(SeqCst) == target
                            && add(hwnd, target)
                        {
                            work.live.store(target, SeqCst);
                        }
                    } else if focus && live != 0 {
                        notify(hwnd, NIM_SETFOCUS);
                    }
                    if target == 0 || work.live.load(SeqCst) == target {
                        retries = [].iter();
                    }
                }
                if work.live.load(SeqCst) != 0 {
                    notify(hwnd, NIM_DELETE);
                }
                let _ = finish.send(());
            })
            .ok()?;
        Some(Self { state, wake, done })
    }
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ID,
        ..Default::default()
    }
}

fn notify(hwnd: HWND, operation: u32) {
    unsafe { Shell_NotifyIconW(operation, &data(hwnd)) };
}

fn add(hwnd: HWND, generation: u32) -> bool {
    let mut icon = data(hwnd);
    icon.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    icon.uCallbackMessage = callback_message(generation);
    for (unit, value) in icon.szTip.iter_mut().zip("Legion Panel".encode_utf16()) {
        *unit = value;
    }
    // SAFETY: resource 101 belongs to this module. LoadImage without
    // LR_SHARED returns a private icon, copied by the synchronous NIM_ADD.
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(hwnd, &mut pid) == 0 || pid != std::process::id() {
            return false;
        }
        icon.hIcon = LoadImageW(
            GetModuleHandleW(null()),
            101 as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        );
        if icon.hIcon.is_null() {
            return false;
        }
        let added = Shell_NotifyIconW(NIM_ADD, &icon) != 0;
        DestroyIcon(icon.hIcon);
        if !added {
            return false;
        }
        let mut version = data(hwnd);
        version.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        if Shell_NotifyIconW(NIM_SETVERSION, &version) == 0 {
            notify(hwnd, NIM_DELETE);
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(code: u32) -> MSG {
        MSG {
            message: callback_message(1),
            lParam: ((ID << 16) | code) as isize,
            ..Default::default()
        }
    }

    #[test]
    fn registration_only_wakes_on_transitions_and_rejects_stale_events() {
        let (wake, requests) = sync_channel(1);
        let (finish, done) = channel();
        let state = Arc::new(State::default());
        let mut icon = Icon {
            hwnd: null_mut(),
            worker: Some(Worker {
                state: state.clone(),
                wake,
                done,
            }),
            enabled: false,
            generation: 0,
        };
        icon.sync(true);
        requests.try_recv().unwrap();
        icon.sync(true);
        assert!(requests.try_recv().is_err());
        state.live.store(state.target.load(SeqCst), SeqCst);
        icon.restart();
        assert_eq!(state.target.load(SeqCst), 0);
        icon.sync(true);
        assert_ne!(state.live.load(SeqCst), state.target.load(SeqCst));
        assert_eq!(icon.event(&message(NIN_SELECT)), Some(Event::Ignore));
        state.live.store(state.target.load(SeqCst), SeqCst);
        assert_ne!(
            callback_message(icon.generation),
            message(NIN_SELECT).message
        );
        for stale in [NIN_SELECT, NIN_KEYSELECT, WM_CONTEXTMENU] {
            assert_eq!(icon.event(&message(stale)), Some(Event::Ignore));
        }
        let command = MSG {
            message: WM_COMMAND,
            wParam: 3,
            ..Default::default()
        };
        assert_eq!(icon.event(&command), None);
        finish.send(()).unwrap();
        drop(icon);
        assert_eq!(state.target.load(SeqCst), 0);
    }

    #[test]
    fn new_registration_drops_old_callbacks_but_keeps_the_same_tray_id() {
        assert_eq!(data(null_mut()).uID, ID);
        for n in [1, 2, 4095, 8191, 8192, u32::MAX] {
            let code = callback_message(n);
            assert!((CALLBACK..CALLBACK_END).contains(&code));
            assert!(code < 0xc000 && code != RESTART);
            assert_ne!(code, callback_message(n.wrapping_add(1).max(1)));
        }
    }

    #[test]
    fn only_semantic_selections_open_the_tray() {
        let direct = |msg: &MSG, allowed| {
            callback(msg, || allowed, |_| panic!("unexpected menu"), || panic!())
        };
        for code in [NIN_SELECT, NIN_KEYSELECT] {
            assert_eq!(direct(&message(code), true), Event::Tray);
            assert_eq!(direct(&message(code), false), Event::Ignore);
        }
        for code in [
            WM_LBUTTONUP,
            WM_RBUTTONUP,
            WM_COMMAND,
            WM_CLOSE,
            WM_MOUSEMOVE,
        ] {
            assert_eq!(direct(&message(code), true), Event::Ignore);
        }
        let mut other = message(NIN_SELECT);
        other.lParam += 1 << 16;
        assert_eq!(direct(&other, true), Event::Ignore);
        assert_eq!(direct(&message(WM_CONTEXTMENU), false), Event::Ignore);
    }

    #[test]
    fn menu_rechecks_permission_and_preserves_signed_screen_coordinates() {
        let mut msg = message(WM_CONTEXTMENU);
        msg.wParam = (23 << 16) | (-42i16 as u16 as usize);
        let mut allowed = [true, false].into_iter();
        let result = callback(
            &msg,
            || allowed.next().unwrap(),
            |point| {
                assert_eq!((point.x, point.y), (-42, 23));
                Event::Exit
            },
            || panic!(),
        );
        assert_eq!(result, Event::Ignore);
        let mut focus = false;
        let result = callback(&msg, || true, |_| Event::Ignore, || focus = true);
        assert_eq!(result, Event::Ignore);
        assert!(focus);
        assert_eq!(
            callback(&msg, || true, |_| Event::Exit, || panic!()),
            Event::Exit
        );
    }
}
