//! A single-use notification client for the private desktop test.
use std::{
    cell::Cell,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_GUID, NIF_ICON, NIF_MESSAGE, NIF_STATE, NIF_TIP, NIM_ADD, NIM_DELETE,
                NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NIS_HIDDEN, NOTIFYICON_VERSION_4,
                NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, PCWSTR, w},
};

const CLASS: PCWSTR = w!("LegionPanel.TrayFixture.v1");
const CALLBACK: u32 = WM_APP + 37;
const NOTES: u32 = 7;
const CLOCK: u32 = 8;
const CLOCK_GUID: GUID = GUID::from_u128(0x899b_d09a_ab45_44bd_8f05_c745_9389_d86b);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reply {
    Pending,
    Selected,
    Invalid,
}

thread_local! {
    static REPLY: Cell<Reply> = const { Cell::new(Reply::Pending) };
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == CALLBACK {
        // A sent callback can arrive inside Shell_NotifyIconW, before we
        // start pumping posted messages. Both paths count toward the limit.
        let valid = REPLY.get() == Reply::Pending
            && wp == ((48 << 16) | 64)
            && lp == ((NOTES << 16) | NIN_SELECT) as isize;
        REPLY.set(if valid {
            Reply::Selected
        } else {
            Reply::Invalid
        });
        return valid as isize;
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn poll(hwnd: HWND) -> Reply {
    let mut msg = MSG::default();
    // SAFETY: this thread owns the only fixture window. Dispatch at most
    // one callback and reject a queued duplicate without draining forever.
    unsafe {
        if PeekMessageW(&mut msg, hwnd, CALLBACK, CALLBACK, PM_REMOVE) != 0 {
            if msg.hwnd != hwnd || msg.message != CALLBACK {
                return Reply::Invalid;
            }
            DispatchMessageW(&msg);
            if PeekMessageW(&mut msg, hwnd, CALLBACK, CALLBACK, PM_NOREMOVE) != 0 {
                return Reply::Invalid;
            }
        }
    }
    REPLY.get()
}

fn wait_for_selection(hwnd: HWND, allowed: impl Fn() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(3);
    while allowed() && Instant::now() < end {
        match poll(hwnd) {
            Reply::Selected => return Instant::now() < end,
            Reply::Invalid => return false,
            Reply::Pending => std::thread::sleep(
                end.saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(20)),
            ),
        }
    }
    false
}

fn data(hwnd: HWND, id: u32) -> NOTIFYICONDATAW {
    let mut item = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: id,
        ..Default::default()
    };
    if id == CLOCK {
        item.uFlags = NIF_GUID;
        item.guidItem = CLOCK_GUID;
    }
    item
}

fn tip(item: &mut NOTIFYICONDATAW, text: &str) {
    item.uFlags |= NIF_TIP;
    for (unit, value) in item.szTip.iter_mut().zip(text.encode_utf16()) {
        *unit = value;
    }
}

fn exercise(hwnd: HWND, allowed: impl Fn() -> bool, visual: bool) -> bool {
    // LoadIconW returns shared system icons. Their handles are borrowed.
    let stock = |name| unsafe { LoadIconW(null_mut(), name) };
    let mut notes = data(hwnd, NOTES);
    notes.uFlags |= NIF_MESSAGE | NIF_ICON;
    notes.uCallbackMessage = CALLBACK;
    notes.hIcon = stock(IDI_INFORMATION);
    tip(&mut notes, "Notas");
    let mut version = data(hwnd, NOTES);
    version.Anonymous.uVersion = NOTIFYICON_VERSION_4;

    let mut clock = data(hwnd, CLOCK);
    clock.uFlags |= NIF_ICON | NIF_STATE;
    clock.hIcon = stock(IDI_WARNING);
    clock.dwState = NIS_HIDDEN;
    clock.dwStateMask = NIS_HIDDEN;
    tip(&mut clock, "Reloj");
    let mut reveal = data(hwnd, CLOCK);
    reveal.uFlags |= NIF_STATE;
    reveal.dwStateMask = NIS_HIDDEN;
    tip(&mut reveal, "Temporizador");

    let mut update = data(hwnd, NOTES);
    update.uFlags |= NIF_ICON;
    update.hIcon = stock(IDI_APPLICATION);
    tip(&mut update, "Notas nuevas");
    if notes.hIcon.is_null() || clock.hIcon.is_null() || update.hIcon.is_null() {
        return false;
    }

    // Once isolation is lost, even cleanup must stop sending shell messages.
    let revoked = Cell::new(false);
    let active = || {
        let ok = !revoked.get()
            && allowed()
            && unsafe { IsWindow(hwnd) != 0 && IsWindowVisible(hwnd) == 0 };
        revoked.set(!ok);
        ok
    };
    let notify = |op, item: &NOTIFYICONDATAW| {
        let ok = active() && unsafe { Shell_NotifyIconW(op, item) != 0 };
        // Delay the next call only after the synchronous operation returned.
        if visual && ok {
            std::thread::sleep(Duration::from_millis(850));
        }
        ok
    };
    if !notify(NIM_ADD, &notes) {
        return false;
    }
    let added = notify(NIM_SETVERSION, &version) && notify(NIM_ADD, &clock);
    let selected = added
        && notify(NIM_MODIFY, &reveal)
        && notify(NIM_MODIFY, &update)
        && wait_for_selection(hwnd, active);
    // Always try to remove each accepted registration once, in reverse order.
    let clock_removed = !added || notify(NIM_DELETE, &data(hwnd, CLOCK));
    let notes_removed = notify(NIM_DELETE, &data(hwnd, NOTES));
    selected && clock_removed && notes_removed && active() && poll(hwnd) == Reply::Selected
}

pub fn run(allowed: impl Fn() -> bool, visual: bool) -> bool {
    if !allowed() {
        return false;
    }
    REPLY.set(Reply::Pending);
    // SAFETY: the module and static class name outlive the window. The
    // registering thread destroys its hidden popup before releasing the class.
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        };
        if instance.is_null() || RegisterClassW(&class) == 0 {
            return false;
        }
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
        let passed = !hwnd.is_null() && exercise(hwnd, allowed, visual);
        let closed = !hwnd.is_null() && DestroyWindow(hwnd) != 0;
        let released = UnregisterClassW(CLASS, instance) != 0;
        passed && closed && released
    }
}
