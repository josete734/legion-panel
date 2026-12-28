mod cover;
mod dock;
mod duplex;
mod edge;
mod floating;
mod home;
mod icons;
mod keyboard;
mod notification;
mod practice;
mod shell;
mod view;
mod voice;
mod win;
use self::shell::Shell;
use self::win::*;
use legion_panel::{
    desktop,
    home::Action as HomeAction,
    input::{Action, Release},
    panel::Session,
    rescue::windows::{Guardian, PANEL_CLASS as CLASS},
};

static SESSION: Session = Session::new();

/// Short-lived app-name-only notice over our own Home. Never activate the
/// window or display client text, and never cover a game or another app.
struct TrayNotice(HWND, u64);

impl TrayNotice {
    fn new(home: HWND, message: &str) -> Option<Self> {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut pid = 0;
        // SAFETY: all inputs are local to this call. STATIC copies its text.
        unsafe {
            if GetWindowThreadProcessId(home, &mut pid) == 0
                || pid != std::process::id()
                || GetMonitorInfoW(MonitorFromWindow(home, MONITOR_DEFAULTTONULL), &mut info) == 0
            {
                return None;
            }
            let work = info.rcWork;
            let scale = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(home).clamp(96, 384) as i32;
            let width = (340 * scale / 96).min(work.right - work.left - 32);
            if width < 160 {
                return None;
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                w!("STATIC"),
                wide(message).as_ptr(),
                WS_POPUP | WS_DISABLED | WS_BORDER | 0x0281, // center, center image, no prefix
                work.right - width - 16,
                work.top + 16,
                width,
                54 * scale / 96,
                home,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if hwnd.is_null() {
                return None;
            }
            SendMessageW(
                hwnd,
                WM_SETFONT,
                GetStockObject(DEFAULT_GUI_FONT) as usize,
                0,
            );
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Some(Self(hwnd, now() + 3200))
        }
    }
}

impl Drop for TrayNotice {
    fn drop(&mut self) {
        // SAFETY: this thread created the window and owns the handle.
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

// The window procedure can run during COM or DWM calls. Leave only flags
// here and let the main loop own the lifetime of the floating window.
thread_local! {
    static AWAY: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
    static DARK_SCREEN: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
}

fn available_session() -> bool {
    !AWAY.get() && !DARK_SCREEN.get()
}

const INVOKE: u32 = WM_APP + 10;
const GUIDE_REQUEST: usize = 1;
const CLICK: u32 = WM_APP + 11;
const DISMISS: u32 = WM_APP + 12;
const RESIZE: u32 = WM_APP + 13;
const RECONNECT: u32 = WM_APP + 16;
const DEVICE: u32 = WM_APP + 14;
/// An icon or the music is ready.
const NEWS: u32 = WM_APP + 15;
/// Marks the control id of a CLICK.
const AGAIN: usize = 1 << 15;
const HOTKEY: i32 = 648;
const KEYBOARD_KEY: i32 = 649;
const HOME_KEY: i32 = 650;
const FILES_KEY: i32 = 651;
const INPUT_TIMER: usize = 11;
const VERIFY_TIMER: usize = 12;
const TITLE: *const u16 = w!("Legion Panel");

/// Whether a key was down when the message in hand was sent. A remapped pad
/// button presses and releases a whole shortcut before its first message is
/// handled, so the live state would miss it.
fn down(v: u16) -> bool {
    unsafe { GetKeyState(v as i32) < 0 }
}
fn key(v: u16) -> Option<Action> {
    Some(match v {
        VK_LEFT => Action::Left,
        VK_RIGHT => Action::Right,
        VK_UP => Action::Up,
        VK_DOWN => Action::Down,
        VK_RETURN | VK_SPACE => Action::Confirm,
        VK_ESCAPE => Action::Back,
        VK_PRIOR if down(VK_SHIFT) => Action::PrevPage,
        VK_NEXT if down(VK_SHIFT) => Action::NextPage,
        VK_PRIOR => Action::PrevTab,
        VK_NEXT => Action::NextTab,
        VK_F1 => Action::Help,
        VK_F2 => Action::Context,
        _ => return None,
    })
}

fn invalidate(hwnd: HWND) {
    SESSION.invalidate();
    unsafe {
        PostMessageW(hwnd, DISMISS, 0, 0);
    }
}

// Do not mutate Shell from the synchronous window procedure. Windows can
// re-enter it during focus, DWM, COM or control changes.
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    if notification::broadcast(hwnd, msg) {
        return 0;
    }
    unsafe {
        match msg {
            WM_PAINT => {
                view::paint(hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_DRAWITEM if l != 0 && w > 0 => {
                view::draw(&*(l as *const DRAWITEMSTRUCT));
                1
            }
            // The buttons paint themselves whole: nothing to erase first.
            WM_CTLCOLORBTN => GetStockObject(NULL_BRUSH) as isize,
            WM_COMMAND if matches!((w >> 16) as u32, BN_CLICKED | BN_DOUBLECLICKED) && l != 0 => {
                // The second of two quick taps arrives as a double click.
                let again = if w >> 16 == 0 { 0 } else { AGAIN };
                let id = (view::generation() << 16) | again | (w & (AGAIN - 1));
                PostMessageW(hwnd, CLICK, id, l);
                0
            }
            WM_ACTIVATEAPP if w == 0 => {
                invalidate(hwnd);
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_ACTIVATE if w & 0xffff == WA_INACTIVE as usize => {
                invalidate(hwnd);
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_DEVICECHANGE => {
                PostMessageW(hwnd, DEVICE, 0, 0);
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_WTSSESSION_CHANGE => {
                match w as u32 {
                    WTS_SESSION_LOCK
                    | WTS_SESSION_LOGOFF
                    | WTS_CONSOLE_DISCONNECT
                    | WTS_REMOTE_DISCONNECT => {
                        AWAY.set(true);
                        invalidate(hwnd)
                    }
                    WTS_SESSION_UNLOCK => {
                        AWAY.set(false);
                        PostMessageW(hwnd, RESIZE, 0, 0);
                    }
                    WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => {
                        // A connection can land on the lock screen. Query WTS
                        // in the message loop, outside the window procedure.
                        AWAY.set(true);
                        invalidate(hwnd);
                        PostMessageW(hwnd, RECONNECT, 0, 0);
                    }
                    _ => (),
                }
                0
            }
            WM_POWERBROADCAST => {
                match w as u32 {
                    PBT_APMSUSPEND => {
                        DARK_SCREEN.set(true);
                        invalidate(hwnd);
                    }
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                        DARK_SCREEN.set(false);
                        PostMessageW(hwnd, RESIZE, 0, 0);
                    }
                    PBT_POWERSETTINGCHANGE if l != 0 => {
                        let data = &*(l as *const POWERBROADCAST_SETTING);
                        if data.DataLength >= 4 {
                            let off = data.Data.as_ptr().cast::<u32>().read_unaligned() == 0;
                            DARK_SCREEN.set(off);
                            if off {
                                invalidate(hwnd)
                            } else {
                                PostMessageW(hwnd, RESIZE, 0, 0);
                            }
                        }
                    }
                    _ => (),
                }
                1
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                PostMessageW(hwnd, RESIZE, 0, 0);
                0
            }
            WM_CLOSE => {
                SESSION.invalidate();
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

/// Remember only the application the rehearsal covered, never its title.
/// A session change, switching to a third application or losing Explorer
/// cancels the invitation to return there. Nothing is written to disk.
struct ReturnFocus {
    window: desktop::Window,
    started: u64,
    thread: u32,
    explorer: HWND,
}

impl ReturnFocus {
    fn capture(shell: &Shell) -> Option<Self> {
        // SAFETY: all window queries are read-only and use opaque handles.
        let explorer = unsafe { GetShellWindow() };
        if explorer.is_null() || !available_session() {
            return None;
        }
        let window = desktop::foreground_target()?;
        if shell.game_window(&window) {
            return None;
        }
        let started = desktop::process_start(window.pid)?;
        let thread = unsafe { GetWindowThreadProcessId(window.hwnd as HWND, null_mut()) };
        (thread != 0 && desktop::is_foreground(&window)).then_some(Self {
            window,
            started,
            thread,
            explorer,
        })
    }

    fn still_relevant(&self, front: HWND) -> bool {
        if !available_session() {
            return false;
        }
        if front.is_null() || front as isize == self.window.hwnd {
            return true;
        }
        let mut pid = 0;
        // SAFETY: the PID is local and a stale handle fails closed.
        unsafe { GetWindowThreadProcessId(front, &mut pid) != 0 && pid == std::process::id() }
    }

    fn restore(self) {
        // SAFETY: one best-effort foreground request from our own foreground
        // window. Neither unminimize a window nor force focus across queues.
        unsafe {
            let front = GetForegroundWindow();
            let mut pid = 0;
            let target = self.window.hwnd as HWND;
            if !front.is_null()
                && GetWindowThreadProcessId(front, &mut pid) != 0
                && pid == std::process::id()
                && legion_panel::rescue::windows::recovery_permitted()
                && desktop::process_start(self.window.pid) == Some(self.started)
                && desktop::valid(&self.window)
                && GetWindowThreadProcessId(target, null_mut()) == self.thread
                && IsIconic(target) == 0
                && IsHungAppWindow(target) == 0
                && GetShellWindow() == self.explorer
                && available_session()
                && GetForegroundWindow() == front
            {
                SetForegroundWindow(target);
            }
        }
    }
}

fn message_loop(
    hwnd: HWND,
    hotkey: bool,
    keyboard_key: bool,
    guardian: Option<&Guardian>,
    setup: bool,
) -> bool {
    use notification::Event;
    let mut dock = dock::Dock::default();
    let mut floating: Option<floating::Floating> = None;
    let mut shell = Shell::new(hwnd, hotkey);
    shell.keyboard_key = keyboard_key;
    shell.welcome_requested = guardian.is_none() && setup;
    // The guest desktop has its own strip. Never register the client
    // with an alternate shell or in the isolated practice mode.
    let mut icon = guardian.is_none().then(|| notification::Icon::new(hwnd));
    if let Some(icon) = &mut icon {
        icon.sync(available_session());
    }
    let mut home = if let Some(owner) = guardian {
        let Some(mut home) = home::Home::create() else {
            return false;
        };
        shell.open_desktop(owner);
        if available_session() {
            home.refresh_pins(shell.home_state());
        }
        home.sync(available_session(), shell.pad_enabled());
        Some(home)
    } else {
        None
    };
    let mut return_focus = home.as_ref().and_then(|_| ReturnFocus::capture(&shell));
    if let Some(home) = &mut home {
        if available_session() {
            home.summon();
        }
    } else {
        shell.open();
    }
    if available_session()
        && !shell.exit
        && !shell.visible()
        && shell.dock_enabled()
        && !dock.enable(&mut shell, home.as_ref().is_some_and(home::Home::in_front))
    {
        shell.dock_failed();
    }
    let mut msg = MSG::default();
    let mut check = 0;
    let mut notice: Option<TrayNotice> = None;
    let mut next_notice = 0;
    let mut previous = (available_session(), shell.pad_enabled());
    while !shell.exit {
        let was_visible = shell.visible();
        let mut resize = false;
        let next_message = next(&mut msg, shell.view.moving());
        if return_focus
            .as_ref()
            .is_some_and(|origin| !origin.still_relevant(unsafe { GetForegroundWindow() }))
        {
            return_focus = None;
        }
        if floating.is_some()
            && next_message == Some(true)
            && ((msg.hwnd == hwnd && matches!(msg.message, INVOKE | RESIZE))
                || (msg.message == WM_HOTKEY && msg.wParam != KEYBOARD_KEY as usize))
        {
            floating = None;
        }
        match next_message {
            Some(true) if shell.assistant_message(&msg) => {}
            Some(true) if floating.as_ref().is_some_and(|k| k.owns(&msg)) => {
                if !floating.as_mut().is_some_and(|k| k.handle(&msg)) {
                    floating = None;
                }
            }
            Some(true)
                if msg.hwnd == hwnd
                    && msg.message == WM_HOTKEY
                    && msg.wParam == KEYBOARD_KEY as usize =>
            {
                if floating.take().is_none() && available_session() {
                    if shell.active() {
                        shell.toggle_keyboard();
                    } else if !shell.visible() {
                        dock.conceal();
                        floating = floating::Floating::open(shell.home_state());
                    }
                }
            }
            Some(true) if let Some(event) = icon.as_ref().and_then(|i| i.event(&msg)) => {
                match event {
                    Event::Restart => {
                        if let Some(icon) = &mut icon {
                            icon.restart();
                        }
                    }
                    Event::Open | Event::Tray if available_session() && !shell.active() => {
                        floating = None;
                        dock.before_capture();
                        shell.open_at(
                            (event == Event::Tray).then_some(legion_panel::panel::Page::Tray),
                            home.as_mut(),
                        );
                    }
                    Event::Exit => {
                        dock.before_capture();
                        shell.quit();
                    }
                    _ => (),
                }
            }
            Some(true) if msg.hwnd == hwnd && msg.message == RECONNECT => {
                AWAY.set(!legion_panel::rescue::windows::interactive());
                resize = true;
            }
            Some(true) if home.as_ref().is_some_and(|h| h.owns(&msg)) => {
                if let Some(action) = home.as_mut().and_then(|h| h.handle(&msg))
                    && available_session()
                {
                    floating = None;
                    match action {
                        HomeAction::Open(page) => {
                            // Home supplies its own background. Leave the bar
                            // visible until the complete menu is presented.
                            shell.open_at(Some(page), home.as_mut());
                        }
                        HomeAction::Favorite(slot) => {
                            if let Some(index) = home
                                .as_ref()
                                .and_then(|h| h.favorite(slot, shell.home_state()))
                            {
                                dock.before_capture();
                                shell.shortcut(
                                    legion_panel::dock::Shortcut::Favorite(index),
                                    home.as_mut(),
                                );
                            }
                        }
                        HomeAction::Close => {
                            dock.before_capture();
                            shell.quit();
                        }
                    }
                }
            }
            Some(true) if dock.owns(&msg) && !available_session() => dock.pause(),
            Some(true) if dock.owns(&msg) => match dock.handle(&msg, &mut shell) {
                Ok(Some(legion_panel::dock::Shortcut::Keyboard)) => {
                    floating = floating::Floating::open(shell.home_state());
                    if floating.is_none() && home.as_ref().is_some_and(home::Home::active) {
                        shell.shortcut(legion_panel::dock::Shortcut::Search, home.as_mut());
                    }
                }
                Ok(Some(legion_panel::dock::Shortcut::Home)) => {
                    if let Some(home) = &mut home {
                        shell.show_home(home);
                        dock.focus_changed(&mut shell);
                    }
                }
                Ok(Some(action @ legion_panel::dock::Shortcut::Running(_))) => {
                    shell.shortcut(action, home.as_mut());
                    dock.focus_changed(&mut shell);
                }
                Ok(Some(action)) => shell.shortcut(action, home.as_mut()),
                Ok(None) => (),
                Err(()) => break,
            },
            Some(true)
                if msg.hwnd == hwnd
                    && msg.message == WM_HOTKEY
                    && msg.wParam == FILES_KEY as usize =>
            {
                if home.is_some() && available_session() {
                    if shell.visible() {
                        shell.turn_to_files();
                    } else {
                        dock.before_capture();
                        shell.open_at(Some(legion_panel::panel::Page::Files), home.as_mut());
                    }
                }
            }
            Some(true)
                if msg.hwnd == hwnd
                    && msg.message == WM_HOTKEY
                    && msg.wParam == HOME_KEY as usize =>
            {
                if let Some(home) = &mut home
                    && available_session()
                {
                    shell.show_home(home);
                }
            }
            Some(true) => {
                resize = msg.hwnd == hwnd && msg.message == RESIZE;
                if msg.hwnd == hwnd && matches!(msg.message, INVOKE | WM_HOTKEY) {
                    dock.before_capture();
                }
                handle(&mut shell, hwnd, &msg)
            }
            Some(false) => shell.view.step(),
            None => break,
        }
        if let Some(owner) = guardian
            && now() >= check
        {
            if !owner.alive() {
                break;
            }
            check = now() + 1000;
            if let Some(message) =
                shell.take_tray_alert(available_session() && now() >= next_notice)
                && home.as_ref().is_some_and(home::Home::in_front)
            {
                notice = TrayNotice::new(unsafe { GetForegroundWindow() }, &message);
                next_notice = now() + 6000;
            }
        }
        if notice.as_ref().is_some_and(|n| {
            !available_session() || now() >= n.1 || !home.as_ref().is_some_and(home::Home::in_front)
        }) {
            notice = None;
        }
        // Keep Home visible until focus can be returned. Hiding a foreground
        // Home first would let Windows select the desktop behind it.
        if shell.exit && return_focus.is_some() {
            break;
        }
        let current = (available_session() && !shell.exit, shell.pad_enabled());
        if let Some(icon) = &mut icon {
            icon.sync(current.0);
        }
        if previous.0 && !current.0 {
            shell.forget_tasks();
        }
        if let Some(home) = &mut home {
            let changed = current.0 && !shell.visible() && home.refresh_pins(shell.home_state());
            if changed || current != previous || was_visible != shell.visible() || resize {
                home.sync(current.0, current.1);
            }
        }
        if std::mem::take(&mut shell.return_home)
            && current.0
            && let Some(home) = &mut home
        {
            home.summon();
            shell.hide();
        }
        previous = current;
        if !current.0 || shell.visible() {
            floating = None;
        }
        if floating.is_some()
            || (shell.visible()
                && shell.dock_enabled()
                && (shell.dock_reserved() || home.is_some())
                && current.0)
        {
            dock.conceal();
        } else if shell.visible() || !shell.dock_enabled() || shell.exit || !available_session() {
            dock.pause();
        } else if !dock.enable(&mut shell, home.as_ref().is_some_and(home::Home::in_front)) {
            shell.dock_failed();
        }
    }
    if let Some(origin) = return_focus {
        origin.restore();
    }
    drop(floating);
    dock.pause();
    shell.exit = true;
    shell.hide();
    shell.start_rehearsal
}

fn handle(shell: &mut Shell, hwnd: HWND, msg: &MSG) {
    let (w, l) = (msg.wParam, msg.lParam);
    if msg.message == WM_MOUSEWHEEL
        && (msg.hwnd == hwnd || unsafe { IsChild(hwnd, msg.hwnd) != 0 })
        && shell.active()
    {
        shell.wheel((w >> 16) as i16);
        return;
    }
    if msg.hwnd != hwnd {
        // COM apartments and native controls can own other windows/timers
        // on this thread. Never interpret their messages as panel commands.
        let ours = unsafe { IsChild(hwnd, msg.hwnd) != 0 };
        if !ours || !matches!(msg.message, WM_KEYDOWN | WM_CHAR | WM_SYSKEYDOWN) {
            if ours && shell.active() {
                match shell.view.swipe(msg) {
                    Release::Tap => shell.view.follow(msg),
                    Release::Cancel => return,
                    Release::Page(action) => return shell.page_by_touch(action),
                }
            }
            return dispatch(msg);
        }
    }
    match msg.message {
        WM_HOTKEY if w == HOTKEY as usize && available_session() => {
            if shell.active() {
                shell.back_to_origin()
            } else {
                shell.open()
            }
        }
        INVOKE if available_session() => shell.invoke(w == GUIDE_REQUEST),
        DISMISS if shell.visible() && !shell.active() => shell.hide(),
        DEVICE if shell.active() => shell.devices_changed(),
        RESIZE if shell.active() => shell.relayout(),
        NEWS if shell.active() => shell.news(),
        WM_TIMER if w == INPUT_TIMER => shell.tick(),
        WM_TIMER if w == VERIFY_TIMER => shell.verify(),
        CLICK if shell.active() && w >> 16 == view::generation() => {
            shell.click(w & (AGAIN - 1), l, w & AGAIN != 0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP if shell.active() => {
            shell.behind(msg.message == WM_LBUTTONUP, l)
        }
        WM_KEYDOWN if shell.active() => {
            let v = w as u16;
            if !down(VK_MENU) && !down(VK_LWIN) && !down(VK_RWIN) {
                use legion_panel::keyboard::EditKey;
                let control = down(VK_CONTROL);
                if control && v == VK_TAB && l & (1 << 30) != 0 {
                    return;
                }
                if l & (1 << 30) == 0 && shell.file_key(v, control, down(VK_SHIFT)) {
                    return;
                }
                if control && v == VK_F && !down(VK_SHIFT) {
                    if l & (1 << 30) == 0 {
                        shell.find();
                    }
                    return;
                }
                let edit = match (control, v) {
                    (true, VK_A) => Some(EditKey::SelectAll),
                    (true, VK_Z) if !down(VK_SHIFT) => Some(EditKey::UndoClear),
                    (false, VK_HOME) => Some(EditKey::Home),
                    (false, VK_END) => Some(EditKey::End),
                    (false, VK_DELETE) => Some(EditKey::Delete),
                    _ => None,
                };
                if let Some(key) = edit {
                    shell.board_edit(key);
                    return;
                }
            }
            if v == VK_F5 {
                if l & (1 << 30) == 0 {
                    shell.reload();
                }
                return;
            }
            if v == VK_TAB {
                return shell.tab_focus(down(VK_SHIFT));
            }
            if v == VK_SPACE && shell.editing() {
                return;
            }
            if v == VK_SPACE && shell.searching() {
                if !down(VK_CONTROL) && !down(VK_MENU) {
                    shell.search(' ')
                }
                return;
            }
            if let Some(action) = key(v) {
                let arrow = matches!(
                    action,
                    Action::Left | Action::Right | Action::Up | Action::Down
                );
                if arrow || l & (1 << 30) == 0 {
                    shell.keyboard(action);
                }
                return;
            }
            if v == VK_F10 || down(VK_CONTROL) || down(VK_MENU) {
                return;
            }
            dispatch(msg)
        }
        WM_CHAR if shell.active() => {
            if let Some(c) = char::from_u32(w as u32) {
                shell.search(c)
            }
        }
        WM_SYSKEYDOWN if w == VK_F10 as usize => {}
        _ => dispatch(msg),
    }
}

pub(crate) fn warn(s: &str) {
    unsafe {
        MessageBoxW(null_mut(), wide(s).as_ptr(), TITLE, MB_OK | MB_ICONWARNING);
    }
}

fn same_executable(pid: u32) -> bool {
    let Some(actual) = icons::process_path(pid) else {
        return false;
    };
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.to_str().map(|name| {
                name.strip_prefix(r"\\?\")
                    .unwrap_or(name)
                    .eq_ignore_ascii_case(&actual)
            })
        })
        .unwrap_or(false)
}

#[test]
fn a_setup_request_can_identify_its_own_image_without_opening_it() {
    assert!(same_executable(std::process::id()));
    assert!(!same_executable(0));
}

pub fn run<const PRACTICE: bool>(guardian: Option<&Guardian>, setup: bool) -> bool {
    let mut rehearse = false;
    let class_name = if PRACTICE {
        w!("LegionPanel.Practice.v1")
    } else {
        CLASS
    };
    let title = if PRACTICE {
        w!("Legion Panel · Práctica")
    } else {
        TITLE
    };
    if !desktop::allowed() {
        return false;
    }
    // What is opened from here inherits the folder, and would lock that of the panel.
    if let Some(home) = std::env::home_dir() {
        let _ = std::env::set_current_dir(home);
    }
    // SAFETY: this is the only UI thread. All handles are released on exit.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let lock = CreateMutexW(null(), 0, w!("Local\\LegionPanel.Instance.v1"));
        if lock.is_null() {
            return false;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let first = FindWindowW(class_name, null());
            if first.is_null() || PRACTICE {
                CloseHandle(lock);
                warn("Cierra la otra instancia de Legion Panel o Práctica antes de continuar.");
                return false;
            }
            if !first.is_null() {
                let mut pid = 0u32;
                GetWindowThreadProcessId(first, &mut pid);
                if setup && !same_executable(pid) {
                    CloseHandle(lock);
                    warn("Sal de la otra copia de Legion Panel antes de abrir este asistente.");
                    return false;
                }
                if pid != 0 {
                    AllowSetForegroundWindow(pid);
                }
                let request = if setup { GUIDE_REQUEST } else { 0 };
                PostMessageW(first, INVOKE, request, 0);
            }
            CloseHandle(lock);
            return false;
        }
        let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if com < 0 {
            CloseHandle(lock);
            warn("Windows no pudo preparar el escritorio.");
            return false;
        }
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hIcon: LoadIconW(instance, 101 as *const u16),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class_name,
            ..Default::default()
        };
        // As a desktop it goes in front of its own bar and of the taskbar,
        // covered or not. It has to be born there: Windows says yes to a
        // later request and leaves the window as it was.
        let front = if guardian.is_some() { WS_EX_TOPMOST } else { 0 };
        let hwnd = if RegisterClassW(&class) != 0 {
            CreateWindowExW(
                WS_EX_APPWINDOW | front,
                class_name,
                title,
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
        } else {
            null_mut()
        };
        if hwnd.is_null() {
            warn("No se pudo crear el panel.");
        } else {
            no_gestures(hwnd);
            dwm(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, true);
            let hotkey = !PRACTICE
                && RegisterHotKey(
                    hwnd,
                    HOTKEY,
                    MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT,
                    VK_F10 as u32,
                ) != 0;
            let keyboard_key = !PRACTICE
                && RegisterHotKey(
                    hwnd,
                    KEYBOARD_KEY,
                    MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT,
                    VK_F8 as u32,
                ) != 0;
            let registered = WTSRegisterSessionNotification(hwnd, 0) != 0;
            let files_key = guardian.is_some()
                && RegisterHotKey(
                    hwnd,
                    FILES_KEY,
                    MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT,
                    VK_F7 as u32,
                ) != 0;
            let home_key = guardian.is_some()
                && RegisterHotKey(
                    hwnd,
                    HOME_KEY,
                    MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT,
                    VK_F9 as u32,
                ) != 0;
            let power = RegisterPowerSettingNotification(hwnd, &GUID_SESSION_DISPLAY_STATUS, 0);
            // Confirm the initial state after registering, closing the gap
            // between the check at process startup and notification delivery.
            if !registered || !legion_panel::rescue::windows::interactive() {
                AWAY.set(true);
            } else if PRACTICE {
                practice::run(hwnd);
            } else {
                rehearse = message_loop(hwnd, hotkey, keyboard_key, guardian, setup);
            }
            if power != 0 {
                UnregisterPowerSettingNotification(power);
            }
            if registered {
                WTSUnRegisterSessionNotification(hwnd);
            }
            if hotkey {
                UnregisterHotKey(hwnd, HOTKEY);
            }
            if keyboard_key {
                UnregisterHotKey(hwnd, KEYBOARD_KEY);
            }
            if files_key {
                UnregisterHotKey(hwnd, FILES_KEY);
            }
            if home_key {
                UnregisterHotKey(hwnd, HOME_KEY);
            }
            RemovePropW(hwnd, w!("NonRudeHWND"));
            DestroyWindow(hwnd);
        }
        CoUninitialize();
        CloseHandle(lock);
    }
    rehearse
}

#[cfg(test)]
mod session_tests {
    use super::*;
    #[test]
    fn a_rehearsal_never_carries_focus_across_a_lock_or_screen_off() {
        let origin = ReturnFocus {
            window: desktop::Window {
                hwnd: 2,
                pid: 3,
                title: String::new(),
                exe: "sample.exe".into(),
            },
            started: 4,
            thread: 5,
            explorer: null_mut(),
        };
        let front = origin.window.hwnd as HWND;
        assert!(origin.still_relevant(front));
        assert!(origin.still_relevant(null_mut()));
        AWAY.set(true);
        assert!(!origin.still_relevant(front));
        AWAY.set(false);
        DARK_SCREEN.set(true);
        assert!(!origin.still_relevant(null_mut()));
        DARK_SCREEN.set(false);
    }

    #[test]
    fn a_shortcut_sent_at_once_still_counts() {
        // Control the state seen by this queue without assuming anything
        // about the physical keyboard on the machine running the tests.
        let mut saved = [0; 256];
        // SAFETY: both buffers hold the 256 entries Win32 expects.
        unsafe {
            assert_ne!(GetKeyboardState(saved.as_mut_ptr()), 0);
            let mut keys = [0; 256];
            keys[VK_CONTROL as usize] = 0x80;
            assert_ne!(SetKeyboardState(keys.as_ptr()), 0);
            let control = (down(VK_CONTROL), key(VK_NEXT));
            keys[VK_CONTROL as usize] = 0;
            keys[VK_SHIFT as usize] = 0x80;
            assert_ne!(SetKeyboardState(keys.as_ptr()), 0);
            let shift = (down(VK_CONTROL), key(VK_NEXT));
            assert_ne!(SetKeyboardState(saved.as_ptr()), 0);
            assert_eq!(control, (true, Some(Action::NextTab)));
            assert_eq!(shift, (false, Some(Action::NextPage)));
        }
    }

    #[test]
    fn waking_a_locked_console_does_not_restore_the_strip() {
        AWAY.set(true);
        DARK_SCREEN.set(true);
        assert!(!available_session());
        DARK_SCREEN.set(false);
        assert!(!available_session());
        AWAY.set(false);
        assert!(available_session());
        DARK_SCREEN.set(true);
        assert!(!available_session());
        DARK_SCREEN.set(false);
    }
}
