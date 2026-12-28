//! A non-activating layered strip, floating or with a shell-managed reservation.
//! Neither mode edits taskbar visibility or persists changes to the work area.
//! The desktop only covers the taskbar with a window of its own.
use super::{
    cover::{self, Cover, Look},
    keyboard,
    win::*,
};
use legion_panel::{
    canvas::Image,
    desktop,
    dock::{FOCUS_MS, Running, Shortcut, Status, Strip, reserved_height},
    input::Swipe,
    layout::Rect,
    rescue::{BarState, windows::publish_bar},
};
use windows_sys::Win32::UI::Shell::{
    ABE_BOTTOM, ABM_ACTIVATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_WINDOWPOSCHANGED,
    ABN_POSCHANGED, APPBARDATA, DefSubclassProc, QUNS_BUSY, QUNS_NOT_PRESENT,
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, RemoveWindowSubclass, SHAppBarMessage,
    SHQueryUserNotificationState, SetWindowSubclass,
};

pub(super) const REVEAL: u32 = WM_APP + 39;
const TIMER: usize = 35;
const MOTION: usize = 36;
const BAR_MESSAGE: u32 = WM_APP + 36;
pub(super) const INVOKE: u32 = WM_APP + 37;
pub(super) const LIFT: u32 = WM_APP + 38;
const CLASS: *const u16 = w!("LegionPanel.Strip.v1");
const COVER_CLASS: *const u16 = w!("LegionPanel.Cover.v1");
const INTERVAL: u32 = 500;

// Capture can be lost synchronously, even while the message loop is in Win32.
// The procedure must not borrow Dock, which owns the current press.
thread_local! {
    static CANCELLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static REGISTERED: std::cell::Cell<HWND> = const { std::cell::Cell::new(null_mut()) };
    static RESTARTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static NOTIFYING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static RECHECK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static TASKBAR_CREATED: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
}

fn message(hwnd: HWND, op: u32, area: &mut RECT) -> bool {
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: BAR_MESSAGE,
        uEdge: ABE_BOTTOM,
        rc: *area,
        ..Default::default()
    };
    // SAFETY: the shell copies APPBARDATA during this synchronous call.
    let ok = unsafe { SHAppBarMessage(op, &mut data) != 0 };
    *area = data.rc;
    ok
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        BAR_MESSAGE => {
            // SETPOS broadcasts to every AppBar, including this one. Coalesce
            // notifications and never negotiate space from inside the callback.
            if w as u32 == ABN_POSCHANGED {
                RECHECK.set(true);
            }
            0
        }
        WM_WINDOWPOSCHANGED | WM_ACTIVATE
            if REGISTERED.get() == hwnd && !NOTIFYING.replace(true) =>
        {
            let op = if msg == WM_ACTIVATE {
                ABM_ACTIVATE
            } else {
                ABM_WINDOWPOSCHANGED
            };
            message(hwnd, op, &mut RECT::default());
            NOTIFYING.set(false);
            unsafe { DefWindowProcW(hwnd, msg, w, l) }
        }
        _ if msg >= 0xc000 && TASKBAR_CREATED.with(|&m| m == msg) => {
            // TaskbarCreated can also follow a DPI change. Remove any old
            // registration before asking for a new one, outside this callback.
            RESTARTED.set(true);
            0
        }
        WM_COMMAND if w >> 16 == BN_CLICKED as usize && l != 0 => {
            unsafe { PostMessageW(hwnd, INVOKE, w & 0xffff, l) };
            0
        }
        WM_DRAWITEM => 1,
        WM_CTLCOLORBTN => unsafe { GetStockObject(NULL_BRUSH) as isize },
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            CANCELLED.set(true);
            unsafe { DefWindowProcW(hwnd, msg, w, l) }
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_CLOSE => 0,
        WM_NCDESTROY => {
            publish_bar(hwnd as isize, None);
            unsafe { DefWindowProcW(hwnd, msg, w, l) }
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

// Named native buttons supply Windows' standard accessibility providers.
// The parent already draws them and handles pointer capture and cancellation.
unsafe extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    w: usize,
    l: isize,
    id: usize,
    _: usize,
) -> isize {
    unsafe {
        match msg {
            WM_NCHITTEST => HTTRANSPARENT as isize,
            WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
            BM_CLICK => {
                PostMessageW(GetParent(hwnd), INVOKE, id, hwnd as isize);
                0
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(button_proc), id);
                DefSubclassProc(hwnd, msg, w, l)
            }
            _ => DefSubclassProc(hwnd, msg, w, l),
        }
    }
}

/// Native, named accessibility provider for a control painted by a layered
/// window. It must leave the foreground and all pointer input to the owner.
pub(super) fn named_button(parent: HWND, id: usize, label: &str, r: Rect) -> Option<HWND> {
    unsafe {
        let button = CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("BUTTON"),
            button_label(label).as_ptr(),
            WS_CHILD | BS_OWNERDRAW as u32,
            r.x,
            r.y,
            r.w,
            r.h,
            parent,
            id as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        if button.is_null() {
            return None;
        }
        if SetWindowSubclass(button, Some(button_proc), id, 0) == 0 {
            DestroyWindow(button);
            return None;
        }
        ShowWindow(button, SW_SHOWNOACTIVATE);
        Some(button)
    }
}

/// Over a covered taskbar only what is left of the strip needs a place.
fn request(screen: Rect, query: Rect, covered: i32) -> Option<Rect> {
    let h = (reserved_height(screen.w, screen.h) - covered).max(1);
    let slot = Rect::new(query.x, query.bottom() - h, query.w, h);
    (slot.w >= 320 && slot.y >= screen.y + 180 && screen.intersect(slot) == slot).then_some(slot)
}

#[derive(Default)]
struct AppBar {
    last: Option<Allocation>,
}

struct Allocation {
    screen: Rect,
    covered: i32,
    proposed: Rect,
    approved: Rect,
}

impl AppBar {
    fn register(&mut self, hwnd: HWND) -> bool {
        if RESTARTED.replace(false) {
            self.release(hwnd);
        }
        if REGISTERED.get() == hwnd {
            return true;
        }
        self.last = None;
        if !message(hwnd, ABM_NEW, &mut RECT::default()) {
            return false;
        }
        REGISTERED.set(hwnd);
        true
    }

    fn place(&mut self, hwnd: HWND, screen: Rect, covered: i32) -> Option<Rect> {
        if !self.register(hwnd) {
            return None;
        }
        self.negotiate(screen, covered, RECHECK.replace(false), |op, rc| {
            message(hwnd, op, rc)
        })
    }

    fn negotiate(
        &mut self,
        screen: Rect,
        covered: i32,
        dirty: bool,
        mut send: impl FnMut(u32, &mut RECT) -> bool,
    ) -> Option<Rect> {
        let last = self.last.as_ref();
        let last = last.filter(|a| a.screen == screen && a.covered == covered);
        if !dirty && let Some(a) = last {
            return Some(a.approved);
        }
        // Start from rcMonitor, not rcWork, which already excludes our last
        // allocation. The Windows taskbar and other AppBars get first choice.
        let mut proposed = rect(request(screen, screen, covered)?);
        if !send(ABM_QUERYPOS, &mut proposed) {
            return None;
        }
        let desired = request(screen, from_rect(proposed), covered)?;
        if let Some(a) = last
            && a.proposed == desired
        {
            return Some(a.approved);
        }
        let mut approved = rect(desired);
        if !send(ABM_SETPOS, &mut approved) {
            return None;
        }
        let slot = from_rect(approved);
        if slot.w < 320 || slot.h < desired.h || slot.intersect(screen) != slot {
            return None;
        }
        // Another bar can be between this place and the taskbar.
        if covered > 0 && slot.bottom() != screen.bottom() - covered {
            return None;
        }
        let slot = Rect::new(slot.x, slot.y, slot.w, slot.h + covered);
        self.last = Some(Allocation {
            screen,
            covered,
            proposed: desired,
            approved: slot,
        });
        Some(slot)
    }

    fn release(&mut self, hwnd: HWND) {
        if !hwnd.is_null() && REGISTERED.get() == hwnd {
            REGISTERED.set(null_mut());
            message(hwnd, ABM_REMOVE, &mut RECT::default());
        }
        self.last = None;
    }
}

struct Motion {
    from: Strip,
    start: u64,
    focus_only: bool,
}

#[derive(Clone, Copy)]
struct Press {
    action: Shortcut,
    began: u64,
    drag: Swipe,
}

impl Press {
    fn cancelled(&self, time: u64) -> bool {
        CANCELLED.get() || time.saturating_sub(self.began) >= 2500
    }

    fn stays(&mut self, hit: Option<Shortcut>, x: i32, y: i32, time: u64) -> bool {
        !self.cancelled(time) && hit == Some(self.action) && !self.drag.track(x, y)
    }
}

/// The taskbar cover can outlive the button surface. A separate class
/// keeps it out of the supervisor's and lab's readiness checks.
pub(super) enum Layer {
    Controls,
    Cover,
}

pub(super) fn surface(layer: Layer) -> HWND {
    let (class_name, title) = match layer {
        Layer::Controls => (CLASS, w!("Legion Panel · Barra")),
        Layer::Cover => (COVER_CLASS, null()),
    };
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return null_mut();
        }
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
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
        );
        if !hwnd.is_null() {
            no_gestures(hwnd);
        }
        hwnd
    }
}

#[derive(Default)]
pub(super) struct Dock {
    edge: super::edge::Edge,
    reveal_until: u64,
    before_space: Option<bool>,
    hwnd: HWND,
    cover: Cover,
    covers: bool,
    shown: Option<(Status, Rect, Strip)>,
    pressed: Option<Press>,
    reserved: bool,
    floating_fallback: bool,
    unconfirmed: Option<(Rect, u64)>,
    appbar: AppBar,
    buttons: Vec<HWND>,
    bitmap: Option<Bitmap>,
    labels: Vec<(Shortcut, String)>,
    running: Vec<Running>,
    signals: legion_panel::tray::Signals,
    motion: Option<Motion>,
    folded: bool,
    home: bool,
    at_home: bool,
    theme: legion_panel::home::Theme,
    style: legion_panel::settings::Style,
    reduced: bool,
    modules: legion_panel::dock::Modules,
    timer: bool,
    last_release: u64,
    next_check: u64,
    pins: Vec<(usize, std::rc::Rc<Image>)>,
    copy: Option<u8>,
    last_report: Option<(BarState, u64)>,
}

impl Dock {
    fn report(&mut self, state: Option<BarState>) {
        if !self.home || self.hwnd.is_null() {
            return;
        }
        let t = now();
        if let Some((old, written)) = self.last_report {
            if Some(old) == state && t.saturating_sub(written) < 400 {
                return;
            }
        } else if state.is_none() {
            return;
        }
        publish_bar(self.hwnd as isize, state);
        self.last_report = state.map(|s| (s, t));
    }

    fn ready(&mut self) {
        let count = self.buttons.len();
        let valid = self
            .shown
            .as_ref()
            .is_some_and(|(_, _, strip)| strip.targets.len() == count);
        self.report(match (valid, self.folded, count) {
            (true, true, 1) => Some(BarState::Folded),
            (true, false, 1..=64) => Some(BarState::Open(count)),
            _ => None,
        });
    }

    fn buttons_intact(&self) -> bool {
        !self.buttons.is_empty()
            && self.buttons.iter().all(|&b| unsafe {
                GetParent(b) == self.hwnd && IsWindowVisible(b) != 0 && IsWindowEnabled(b) != 0
            })
    }

    fn create(&mut self) -> bool {
        if self.hwnd.is_null() {
            self.hwnd = surface(Layer::Controls);
        }
        !self.hwnd.is_null()
    }
    fn hide(&mut self) {
        self.bitmap = None;
        self.finish_motion();
        self.release_if_folded();
        self.clear_buttons();
        if self.shown.take().is_some() {
            self.cancel();
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
    pub fn before_capture(&mut self) {
        let visible = self.shown.is_some();
        self.conceal();
        if visible {
            unsafe {
                DwmFlush();
            }
        }
    }
    /// Opening a panel hides the strip but retains the reservation. Otherwise
    /// maximized windows would resize twice on every panel interaction.
    pub fn conceal(&mut self) {
        self.edge.hide();
        self.reveal_until = 0;
        if self.timer {
            unsafe {
                KillTimer(self.hwnd, TIMER);
            }
            self.timer = false;
            self.pins.clear();
            self.running.clear();
            self.signals = Default::default();
            self.labels.clear();
        }
        self.hide();
        self.report(Some(BarState::Overlay));
    }
    pub fn pause(&mut self) {
        self.conceal();
        self.report((!super::available_session()).then_some(BarState::Suspended));
        self.cover.hide();
        self.appbar.release(self.hwnd);
        self.reserved = false;
        self.floating_fallback = false;
        self.unconfirmed = None;
    }
    fn cancel(&mut self) {
        self.pressed = None;
        unsafe {
            if !self.hwnd.is_null() && GetCapture() == self.hwnd {
                ReleaseCapture();
            }
        }
    }
    /// Run only when the panel is hidden and the option is on. A failure to
    /// create the strip must not take away the hotkey or the desktop.
    pub fn enable(&mut self, shell: &mut super::Shell, at_home: bool) -> bool {
        self.theme = shell.home_state().prefs.theme;
        self.style = shell.home_state().prefs.style;
        self.reduced = shell.home_state().prefs.reduced();
        self.modules = shell.home_state().prefs.modules;
        self.covers = shell.rehearsing() && !shell.home_state().prefs.taskbar;
        self.copy = shell.copy_percent();
        if self.reserved != shell.dock_reserved() {
            self.pause();
            self.reserved = shell.dock_reserved();
        }
        // Change the set of buttons only between gestures, never under a finger.
        if self.timer {
            if self.at_home != at_home && self.pressed.is_none() && self.motion.is_none() {
                self.at_home = at_home;
                self.refresh(true);
            }
            return true;
        }
        self.at_home = at_home;
        self.home = shell.rehearsing();
        shell.update_front();
        self.set_pins(shell);
        if !self.create() {
            self.pause();
            return false;
        }
        self.timer = unsafe { SetTimer(self.hwnd, TIMER, INTERVAL, None) != 0 };
        if self.timer {
            self.refresh(false);
            // That was the last thing known. Ask now, for the next tick.
            self.look(shell);
        } else {
            self.pause();
        }
        self.timer
    }
    fn look(&mut self, shell: &mut super::Shell) {
        let changed = self.pressed.is_none()
            && self.motion.is_none()
            && now().saturating_sub(self.last_release) > 240
            && shell.refresh_pins(self.shown.as_ref().map(|(_, _, strip)| strip))
            && self.set_pins(shell);
        // Nobody else watches the copy while the panel is hidden.
        shell.poll_copy();
        self.copy = shell.copy_percent();
        self.refresh(changed);
    }
    fn set_pins(&mut self, shell: &super::Shell) -> bool {
        self.signals = shell.signals();
        let next = if self.modules.visible(legion_panel::dock::Modules::FAVORITES) {
            shell.pins()
        } else {
            vec![]
        };
        let mut labels: Vec<_> = next
            .iter()
            .filter_map(|(id, _)| {
                shell
                    .dock_label(*id)
                    .map(|name| (Shortcut::Favorite(*id), name))
            })
            .collect();
        let running: Vec<_> = shell
            .running_items()
            .enumerate()
            .map(|(index, (name, item))| {
                labels.push((Shortcut::Running(index), name));
                item
            })
            .collect();
        if self.labels == labels
            && self.running.len() == running.len()
            && self.running.iter().zip(&running).all(|(a, b)| {
                a.active == b.active
                    && a.favorite == b.favorite
                    && match (&a.icon, &b.icon) {
                        (None, None) => true,
                        (Some(a), Some(b)) => std::rc::Rc::ptr_eq(a, b),
                        _ => false,
                    }
            })
            && self.pins.len() == next.len()
            && self
                .pins
                .iter()
                .zip(&next)
                .all(|((i, a), (j, b))| i == j && std::rc::Rc::ptr_eq(a, b))
        {
            return false;
        }
        if labels != self.labels {
            self.clear_buttons();
        }
        self.labels = labels;
        self.running = running;
        self.pins = next;
        true
    }

    fn refresh(&mut self, pins_changed: bool) {
        cover::WAKE.set(self.hwnd);
        // A strip in motion is still in the starting coordinate system.
        // Negotiate space once when the transition settles, never per frame.
        if self
            .motion
            .as_ref()
            .is_some_and(|motion| !motion.focus_only)
        {
            return;
        }
        // Nobody has the focus for an instant between two windows.
        if unsafe { GetForegroundWindow() }.is_null() {
            return;
        }
        let space = self.home && !self.at_home && super::edge::space().is_some();
        let requested = self.home && now() < self.reveal_until;
        self.space_mode(space, requested);
        self.release_if_folded();
        let (screen, work) = match available(self.reserving(), self.home, requested, space) {
            Ok(bounds) => bounds,
            Err(reason) => {
                self.cover.hide();
                self.hide();
                if let Obstruction::Fullscreen(bounds) = reason
                    && self.home
                    && !keyboard::shown()
                {
                    self.edge.show(self.hwnd, bounds);
                } else {
                    self.edge.hide();
                }
                self.report((reason != Obstruction::Unknown).then_some(BarState::Fullscreen));
                return;
            }
        };
        if self.home && self.folded && !keyboard::shown() {
            self.edge.show(self.hwnd, screen);
        } else {
            self.edge.hide();
        }
        let tray = (self.covers && !space)
            .then(|| cover::taskbar(screen))
            .flatten();
        let covered = tray.map_or(0, |(_, h)| h);
        let current = clock();
        let palette =
            system_palette().unwrap_or_else(|| self.style.palette(self.theme, current.hour));
        let floor = match tray {
            Some(_) => Rect::new(work.x, work.y, work.w, screen.bottom() - work.y),
            None => work,
        };
        let slot = if self.reserving() {
            if let Some(r) = self.appbar.place(self.hwnd, screen, covered)
                && self.confirm_space(r, work, now())
            {
                r
            } else {
                self.appbar.release(self.hwnd);
                self.floating_fallback = true;
                floor
            }
        } else {
            floor
        };
        // The landscape goes on behind the bar, and down to the end of the
        // screen if the taskbar is there to be covered.
        let foot = if self.home && self.reserving() {
            Some((slot.y, tray.map_or(slot, |_| screen).bottom()))
        } else {
            tray.map(|(_, h)| (screen.bottom() - h, screen.bottom()))
        };
        if let Some((top, bottom)) = foot {
            let look = Look {
                area: Rect::new(screen.x, top, screen.w, bottom - top),
                screen,
                hour: current.hour,
                theme: self.theme,
                palette,
            };
            self.cover.show(self.hwnd, tray.map(|(tray, _)| tray), look);
        } else {
            self.cover.hide();
        }
        if keyboard::shown() {
            self.hide();
            return self.report(Some(BarState::Keyboard));
        }
        let status = Status {
            clock: current,
            battery: battery(),
            signals: self.signals,
            palette,
            folded: self.folded,
            width: slot.w,
            height: if self.reserved && !self.floating_fallback {
                screen.h
            } else {
                slot.h
            },
            copy: self.copy,
        };
        // At Home a copy brings its own button.
        let steady = |old: &Status| !self.at_home || old.copy.is_some() == self.copy.is_some();
        if !pins_changed
            && self.buttons_intact()
            && let Some((old, r, _)) = &self.shown
            && steady(old)
            && (Status {
                copy: old.copy,
                ..status
            }) == *old
            && *r == slot
        {
            // The progress alone never takes a press away.
            if self.pressed.is_some_and(|p| p.cancelled(now())) {
                self.cancel();
            } else if *old == status {
                self.ready();
                return;
            }
            self.paint(status, slot);
            return;
        }
        self.cancel();
        self.paint(status, slot);
    }
    fn draw(&self, status: Status, pressed: Option<Shortcut>) -> Strip {
        status.render(
            pressed,
            &self.pins,
            self.home && !self.at_home,
            &self.running,
            self.at_home,
            self.modules,
        )
    }
    fn paint(&mut self, status: Status, slot: Rect) {
        self.finish_motion();
        let strip = self.draw(status, self.pressed.map(|p| p.action));
        let changed = !self.buttons_intact()
            || self
                .shown
                .as_ref()
                .is_none_or(|(_, r, old)| *r != slot || old.targets != strip.targets);
        if !self.upload(&strip.image, slot) {
            self.report(None);
            self.cover.hide();
            return self.hide();
        }
        if changed {
            self.arrange(&strip, slot);
        }
        // The first ShowWindow may silently take STARTUPINFO.wShowWindow
        // instead. Reveal without activating and never claim invisible buttons.
        if unsafe { IsWindowVisible(self.hwnd) == 0 } {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
            }
        }
        self.shown = Some((status, slot, strip));
        self.ready();
    }
    fn space_mode(&mut self, space: bool, requested: bool) {
        if space {
            self.before_space.get_or_insert(self.folded);
            if self.pressed.is_none() {
                self.folded = !requested;
            }
        } else if let Some(previous) = self.before_space.take() {
            self.folded = previous;
            self.reveal_until = 0;
        }
    }

    fn reserving(&self) -> bool {
        self.before_space.is_none() && self.reserved && !self.folded && !self.floating_fallback
    }

    fn release_if_folded(&mut self) {
        if self.folded && self.appbar.last.is_some() {
            self.appbar.release(self.hwnd);
            self.unconfirmed = None;
        }
    }
    // SETPOS may return success before the work area changes. Give the
    // shell time to apply a new allocation and check the actual monitor.
    fn confirm_space(&mut self, slot: Rect, work: Rect, t: u64) -> bool {
        if work.bottom() <= slot.y {
            self.unconfirmed = None;
            return true;
        }
        if let Some((old, start)) = self.unconfirmed
            && old == slot
        {
            return t.saturating_sub(start) < 2000;
        }
        self.unconfirmed = Some((slot, t));
        true
    }
    fn surface(&self, slot: Rect, height: i32) -> Rect {
        // Use the actual allocation, even during folding. On the way back
        // the work area must never become a full-screen layered window.
        if self
            .appbar
            .last
            .as_ref()
            .is_some_and(|a| a.approved == slot)
        {
            slot
        } else {
            let margin = if self.reserved && !self.floating_fallback {
                height / 10
            } else {
                height / 6
            };
            Rect::new(slot.x, slot.bottom() - height - margin, slot.w, height)
        }
    }
    fn upload(&mut self, image: &Image, slot: Rect) -> bool {
        let surface_rect = self.surface(slot, image.h as i32);
        let (w, h) = (surface_rect.w, surface_rect.h);
        if image.w > w as usize || image.h > h as usize {
            return false;
        }
        if self.bitmap.as_ref().is_none_or(|s| s.w != w || s.h != h) {
            self.bitmap = Bitmap::new(w, h);
        }
        let Some(surface) = self.bitmap.as_mut() else {
            return false;
        };
        let x = (w as usize - image.w) / 2;
        let y = (h as usize - image.h) / 2;
        let dst = surface.pixels();
        dst.fill(0);
        for (row, src) in dst
            .chunks_exact_mut(w as usize)
            .skip(y)
            .zip(image.px.chunks_exact(image.w))
        {
            row[x..x + image.w].copy_from_slice(src);
        }
        // Neither the paint nor the initial reveal asks Windows for focus.
        surface.present(self.hwnd, surface_rect.x, surface_rect.y, 255)
    }
    fn clear_buttons(&mut self) {
        for hwnd in self.buttons.drain(..) {
            if unsafe { GetParent(hwnd) } == self.hwnd {
                unsafe { DestroyWindow(hwnd) };
            }
        }
    }

    fn offset(&self, strip: &Strip, slot: Rect) -> (i32, i32) {
        let surface = self.surface(slot, strip.image.h as i32);
        (
            (surface.w - strip.image.w as i32) / 2,
            (surface.h - strip.image.h as i32) / 2,
        )
    }

    fn arrange(&mut self, strip: &Strip, slot: Rect) {
        self.clear_buttons();
        let (x, y) = self.offset(strip, slot);
        for (i, &(r, action)) in strip.targets.iter().enumerate() {
            let name = self.labels.iter().find(|(j, _)| action == *j);
            let label = action.label(name.map(|(_, s)| s.as_str()), self.folded);
            let id = i + 1;
            let area = Rect::new(x + r.x, y + r.y, r.w, r.h);
            let Some(button) = named_button(self.hwnd, id, &label, area) else {
                self.clear_buttons();
                return;
            };
            self.buttons.push(button);
        }
    }

    fn finish_motion(&mut self) {
        if self.motion.take().is_some() {
            unsafe {
                KillTimer(self.hwnd, MOTION);
            }
        }
    }

    fn fold(&mut self) {
        let Some(&(mut status, slot, _)) = self.shown.as_ref() else {
            return;
        };
        self.finish_motion();
        self.clear_buttons();
        if self.before_space.is_some() {
            self.reveal_until = if self.folded { now() + 6500 } else { 0 };
            self.refresh(true);
            return;
        }
        self.folded = !self.folded;
        if !self.reduced
            && !calm()
            && !status.palette.high
            && unsafe { SetTimer(self.hwnd, MOTION, 12, None) != 0 }
        {
            self.motion = Some(Motion {
                from: self.draw(status, None),
                start: now(),
                focus_only: false,
            });
            status.folded = self.folded;
            self.shown = Some((status, slot, self.draw(status, None)));
            self.step();
        } else {
            self.refresh(true);
        }
    }

    /// React to the actual foreground after a tap, not a requested index.
    /// Keyboard and unrelated foreground changes keep the ordinary refresh.
    pub fn focus_changed(&mut self, shell: &mut super::Shell) {
        let Some(&(status, slot, _)) = self.shown.as_ref() else {
            return;
        };
        if !self.home
            || self.folded
            || !super::available_session()
            || !shell.update_front()
            || !self.set_pins(shell)
        {
            return;
        }
        self.finish_motion();
        let to = self.draw(status, None);
        if !status.palette.high
            && !self.reduced
            && !calm()
            && !self.buttons.is_empty()
            && let Some((_, _, from)) = self.shown.as_mut()
            && from.targets == to.targets
            && unsafe { SetTimer(self.hwnd, MOTION, 12, None) != 0 }
        {
            self.motion = Some(Motion {
                from: std::mem::replace(from, to),
                start: now(),
                focus_only: true,
            });
        } else {
            self.paint(status, slot);
        }
    }

    fn step(&mut self) {
        let (Some(motion), Some((status, slot, to))) = (&self.motion, &self.shown) else {
            return;
        };
        let elapsed = now().saturating_sub(motion.start);
        if motion.focus_only {
            let image = to.focus_frame(&motion.from, elapsed);
            let slot = *slot;
            if elapsed >= FOCUS_MS {
                self.finish_motion();
            }
            if !self.upload(&image, slot) {
                self.hide();
            }
            return;
        }
        let elapsed = elapsed as f32;
        let duration = if status.folded { 145. } else { 185. };
        if elapsed >= duration {
            self.finish_motion();
            self.refresh(true);
            return;
        }
        let remaining = (1. - elapsed / duration).powi(3);
        let image = if status.folded {
            motion.from.folding(to, remaining)
        } else {
            to.folding(&motion.from, 1. - remaining)
        };
        if !self.upload(&image, *slot) {
            self.hide();
        }
    }

    fn activate(&mut self, action: Shortcut) -> Option<Shortcut> {
        self.last_release = now();
        if action == Shortcut::Fold {
            self.fold();
            None
        } else if matches!(action, Shortcut::Running(_) | Shortcut::Home) {
            // A direct focus transfer needs neither panel nor backdrop.
            if let Some((status, slot, _)) = self.shown.as_ref() {
                self.paint(*status, *slot);
            }
            Some(action)
        } else {
            if !self.at_home {
                self.before_capture();
            }
            Some(action)
        }
    }

    pub fn owns(&self, msg: &MSG) -> bool {
        !self.hwnd.is_null() && msg.hwnd == self.hwnd
    }
    /// Returns Err when the flight exclusion check fails. No XInput or screen
    /// capture while hidden. Input is accepted only on release in the same pill.
    pub fn handle(&mut self, msg: &MSG, shell: &mut super::Shell) -> Result<Option<Shortcut>, ()> {
        if msg.message == REVEAL {
            if self.timer
                && self.home
                && self.edge.owns(msg.lParam as HWND)
                && super::available_session()
                && !keyboard::shown()
            {
                if !desktop::allowed() {
                    return Err(());
                }
                self.cancel();
                self.finish_motion();
                self.folded = false;
                self.reveal_until = now() + 6500;
                self.refresh(true);
                if self.shown.is_some() {
                    unsafe {
                        SetWindowPos(
                            self.hwnd,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                        );
                    }
                }
            }
            return Ok(None);
        }
        if msg.message == WM_TIMER && msg.wParam == MOTION {
            self.step();
            return Ok(None);
        }
        if msg.message == LIFT {
            // Only the cover, and now: the taskbar is already in sight.
            if self.timer {
                self.refresh(false);
            }
            return Ok(None);
        }
        if msg.message == WM_TIMER && msg.wParam == TIMER {
            if self.timer {
                if now() >= self.next_check {
                    if !desktop::allowed() {
                        return Err(());
                    }
                    self.next_check = now() + 2000;
                }
                self.look(shell);
            }
            return Ok(None);
        }
        if msg.message == INVOKE {
            let index = msg.wParam.wrapping_sub(1);
            if self.buttons.get(index) == Some(&(msg.lParam as HWND))
                && self.pressed.is_none()
                && now().saturating_sub(self.last_release) > 240
                && let Some((_, _, strip)) = &self.shown
                && let Some(&(_, action)) = strip.targets.get(index)
            {
                return Ok(self.activate(action));
            }
            return Ok(None);
        }
        if !matches!(
            msg.message,
            WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE
        ) {
            dispatch(msg);
            return Ok(None);
        }
        if self
            .motion
            .as_ref()
            .is_some_and(|motion| !motion.focus_only)
        {
            return Ok(None);
        }
        let Some((status, work, strip)) = &self.shown else {
            return Ok(None);
        };
        let (status, work) = (*status, *work);
        let (left, top) = self.offset(strip, work);
        let x = msg.lParam as i16 as i32 - left;
        let y = (msg.lParam >> 16) as i16 as i32 - top;
        let hit = strip.hit(x, y);
        if msg.message == WM_LBUTTONDOWN {
            if let Some(action) = hit
                && now().saturating_sub(self.last_release) > 240
            {
                CANCELLED.set(false);
                self.pressed = Some(Press {
                    action,
                    began: now(),
                    drag: Swipe::new(x, y, msg.time, strip.image.h as i32),
                });
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.paint(status, work);
            }
            return Ok(None);
        }
        let Some(press) = &mut self.pressed else {
            return Ok(None);
        };
        let action = press.action;
        let valid = press.stays(hit, x, y, now());
        if valid && msg.message == WM_MOUSEMOVE {
            return Ok(None);
        }
        self.cancel();
        if msg.message == WM_LBUTTONUP && valid {
            return Ok(self.activate(action));
        }
        self.paint(status, work);
        Ok(None)
    }
}
impl Drop for Dock {
    fn drop(&mut self) {
        self.pause();
        if !self.hwnd.is_null() {
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Obstruction {
    Fullscreen(Rect),
    Busy,
    Unknown,
}

/// A game has a right to hide the bar. A missing monitor or unreadable
/// geometry is tolerated during rotation, but must not signal health.
fn available(
    reserved: bool,
    home: bool,
    requested: bool,
    space: bool,
) -> Result<(Rect, Rect), Obstruction> {
    unsafe {
        let mut front = GetForegroundWindow();
        let used = MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY);
        let main = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let elsewhere = home && used != main;
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(if elsewhere { main } else { used }, &mut info) == 0 {
            return Err(Obstruction::Unknown);
        }
        let (area, work) = (info.rcMonitor, info.rcWork);
        if work.right - work.left < 320 || work.bottom - work.top < if reserved { 180 } else { 240 }
        {
            return Err(Obstruction::Unknown);
        }
        if elsewhere {
            // A game keeps this screen while the focus is on another one.
            let middle = POINT {
                x: (area.left + area.right) / 2,
                y: (area.top + area.bottom) / 2,
            };
            front = GetAncestor(WindowFromPoint(middle), GA_ROOT);
        }
        let mut bounds = RECT::default();
        let mut class = [0u16; 64];
        let n = GetClassNameW(front, class.as_mut_ptr(), class.len() as i32);
        let name = String::from_utf16_lossy(&class[..n.max(0) as usize]);
        let mut state = 0;
        let busy = SHQueryUserNotificationState(&mut state) >= 0 && occupied(state);
        if busy
            && matches!(
                state,
                QUNS_PRESENTATION_MODE | QUNS_NOT_PRESENT | QUNS_RUNNING_D3D_FULL_SCREEN
            )
        {
            return Err(Obstruction::Busy);
        }
        let blocked = || {
            if !elsewhere && space {
                Ok((from_rect(area), from_rect(area)))
            } else if elsewhere || !home || IsZoomed(front) == 0 {
                Err(Obstruction::Busy)
            } else if requested {
                Ok((from_rect(area), from_rect(work)))
            } else {
                Err(Obstruction::Fullscreen(from_rect(area)))
            }
        };
        if busy && !(state == QUNS_BUSY && (elsewhere || name == "LegionPanel.Home.v1")) {
            return blocked();
        }
        if !front.is_null()
            && !matches!(name.as_str(), "Progman" | "WorkerW" | "LegionPanel.Home.v1")
        {
            // The invisible resize border on maximized windows can extend
            // beyond the work area. Prefer the actual frame seen by the user.
            let framed = DwmGetWindowAttribute(
                front,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&raw mut bounds).cast(),
                size_of::<RECT>() as u32,
            ) >= 0;
            if !framed && GetWindowRect(front, &mut bounds) == 0 {
                return Err(Obstruction::Unknown);
            }
            if bounds.left <= area.left
                && bounds.top <= area.top
                && bounds.right >= area.right
                && bounds.bottom >= area.bottom
                && (framed || IsZoomed(front) == 0)
            {
                return blocked();
            }
        }
        Ok((from_rect(area), from_rect(work)))
    }
}

fn occupied(state: i32) -> bool {
    matches!(
        state,
        QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE | QUNS_NOT_PRESENT
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_and_real_strip_remain_distinguishable_with_no_visible_window() {
        use legion_panel::rescue::windows::{bar_state, strip_buttons};
        let mut dock = Dock::default();
        assert!(dock.create());
        dock.home = true;
        let cover = surface(Layer::Cover);
        assert!(!cover.is_null());
        let class = |hwnd| {
            let mut s = [0u16; 64];
            let n = unsafe { GetClassNameW(hwnd, s.as_mut_ptr(), s.len() as i32) };
            String::from_utf16_lossy(&s[..n as usize])
        };
        assert_eq!(class(cover), "LegionPanel.Cover.v1");
        assert_eq!(class(dock.hwnd), "LegionPanel.Strip.v1");
        let raw = dock.hwnd as isize;
        assert!(bar_state(cover as isize).is_none());
        assert!(bar_state(raw).is_none());
        for state in [
            BarState::Fullscreen,
            BarState::Overlay,
            BarState::Keyboard,
            BarState::Suspended,
        ] {
            dock.report(Some(state));
            assert_eq!(bar_state(raw), Some(state));
        }
        let b = named_button(dock.hwnd, 1, "Prueba", Rect::new(0, 0, 55, 50)).unwrap();
        dock.buttons.push(b);
        assert!(strip_buttons(raw, 1, false));
        unsafe { EnableWindow(b, 0) };
        assert!(!strip_buttons(raw, 1, false));
        unsafe { EnableWindow(b, 1) };
        assert!(strip_buttons(raw, 1, false));
        assert!(!strip_buttons(raw, 1, true));
        assert!(!strip_buttons(raw, 2, false));
        assert!(bar_state(raw).is_none());
        let other = named_button(dock.hwnd, 1, "Repetido", Rect::new(60, 0, 55, 50)).unwrap();
        dock.buttons.push(other);
        assert!(!strip_buttons(raw, 2, false));
        dock.conceal();
        assert_eq!(bar_state(raw), Some(BarState::Overlay));
        assert_eq!(unsafe { IsWindowVisible(dock.hwnd) }, 0);
        assert_eq!(unsafe { IsWindowVisible(cover) }, 0);
        unsafe { DestroyWindow(cover) };
    }

    #[test]
    fn dragging_back_or_losing_capture_cannot_launch_a_favorite() {
        let action = Shortcut::Favorite(2);
        CANCELLED.set(false);
        let mut tap = Press {
            action,
            began: 300,
            drag: Swipe::new(60, 60, 300, 120),
        };
        assert!(tap.stays(Some(action), 63, 54, 390));
        let mut drag = tap;
        assert!(!drag.stays(Some(action), 99, 60, 410));
        assert!(!drag.stays(Some(action), 60, 60, 440));
        assert!(!tap.stays(Some(Shortcut::Favorite(3)), 60, 60, 500));
        assert!(!tap.stays(Some(action), 60, 60, 2800));
        CANCELLED.set(true);
        assert!(!tap.stays(Some(action), 60, 60, 520));
        CANCELLED.set(false);
    }

    #[test]
    #[ignore = "Checks the native surface without revealing a window"]
    fn hidden_layered_surface() {
        let mut dock = Dock::default();
        assert!(dock.create());
        let styles = unsafe { GetWindowLongW(dock.hwnd, GWL_EXSTYLE) } as u32;
        for flag in [WS_EX_NOACTIVATE, WS_EX_LAYERED, WS_EX_TOOLWINDOW] {
            assert_ne!(styles & flag, 0)
        }
        let status = Status {
            width: 2560,
            height: 1504,
            palette: legion_panel::ui::DARK,
            folded: false,
            battery: Some((94, true)),
            signals: Default::default(),
            clock: Default::default(),
            copy: None,
        };
        let work = Rect::new(0, 0, 2560, 1504);
        for folded in [false, true, false] {
            let frame = Status { folded, ..status };
            let strip = frame.draw(None, &[]);
            dock.folded = folded;
            assert!(dock.upload(&strip.image, work));
            dock.arrange(&strip, work);
            assert_eq!(dock.buttons.len(), strip.targets.len());
            for (&button, &(_, action)) in dock.buttons.iter().zip(&strip.targets) {
                let mut text = [0u16; 64];
                let n = unsafe { GetWindowTextW(button, text.as_mut_ptr(), text.len() as i32) };
                assert_eq!(
                    String::from_utf16_lossy(&text[..n as usize]),
                    action.label(None, folded)
                );
                assert_eq!(
                    unsafe { SendMessageW(button, WM_NCHITTEST, 0, 0) },
                    HTTRANSPARENT as isize
                );
            }
            assert_eq!(unsafe { IsWindowVisible(dock.hwnd) }, 0);
        }
        let screen = Rect::new(0, 0, 2560, 1600);
        dock.reserved = true;
        dock.appbar.negotiate(screen, 0, true, |_, _| true).unwrap();
        dock.conceal();
        dock.conceal();
        assert!(dock.buttons.is_empty());
        assert!(dock.bitmap.is_none());
        assert!(dock.appbar.last.is_some());
        dock.pause();
        dock.pause();
        assert!(dock.appbar.last.is_none());
        assert!(!dock.reserved);
    }

    #[test]
    fn folding_returns_space_and_keeps_the_button_in_place() {
        let screen = Rect::new(0, 0, 2560, 1600);
        let work = Rect::new(0, 0, 2560, 1516);
        let mut dock = Dock::default();
        assert!(!dock.reserving());
        dock.reserved = true;
        assert!(dock.reserving());
        let allocate = |bar: &mut AppBar| {
            bar.negotiate(screen, 0, true, |op, rc| {
                if op == ABM_QUERYPOS {
                    rc.bottom = work.bottom();
                }
                true
            })
            .unwrap()
        };
        let slot = allocate(&mut dock.appbar);
        let height = 122;
        assert_eq!(dock.surface(slot, height), slot);
        dock.unconfirmed = Some((slot, 120));
        dock.folded = true;
        assert!(!dock.reserving());
        assert_eq!(dock.surface(slot, height), slot);
        dock.release_if_folded();
        dock.release_if_folded();
        assert!(dock.appbar.last.is_none() && dock.unconfirmed.is_none());
        let compact = dock.surface(work, height);
        assert_eq!(compact.h, height);
        assert_eq!(compact.y, slot.y + (slot.h - height) / 2);
        dock.folded = false;
        assert!(dock.reserving());
        assert_eq!(dock.surface(work, height), compact);
        assert_eq!(allocate(&mut dock.appbar), slot);
        dock.release_if_folded();
        assert_eq!(dock.surface(slot, height), slot);
    }

    #[test]
    fn unverified_reservations_degrade_after_the_grace_period() {
        let mut dock = Dock::default();
        let slot = Rect::new(0, 900, 1280, 80);
        let full = Rect::new(0, 0, 1280, 980);
        assert!(dock.confirm_space(slot, full, 100));
        assert!(dock.confirm_space(slot, full, 2099));
        assert!(!dock.confirm_space(slot, full, 2100));
        assert!(dock.confirm_space(slot, Rect::new(0, 0, 1280, 900), 2110));
        assert!(dock.confirm_space(slot, full, 2150));
    }
    #[test]
    fn appbar_uses_the_adjusted_edge_even_on_a_negative_origin_monitor() {
        let screen = Rect::new(-2560, -1600, 2560, 1600);
        let ours = request(screen, screen, 0).unwrap();
        assert_eq!(ours.bottom(), 0);
        let available = Rect::new(-2510, ours.y, 2510, ours.h - 96);
        let slot = request(screen, available, 0).unwrap();
        assert_eq!(slot.bottom(), -96);
        assert_eq!(slot.h, ours.h);
        assert_eq!(slot.x, -2510);
        assert_eq!(request(screen, slot, 0), Some(slot));
        assert_eq!(request(screen, Rect::new(0, 0, 1920, 1080), 0), None);
        assert_eq!(request(screen, Rect::new(-2560, -1600, 2560, 100), 0), None);
    }

    #[test]
    fn appbar_keeps_the_approved_slot_without_setting_it_again_on_its_own_notification() {
        let screen = Rect::new(0, 0, 2560, 1600);
        let mut bar = AppBar::default();
        let mut events = Vec::new();
        let mut shell = |op, rc: &mut RECT| {
            events.push(op);
            match op {
                ABM_QUERYPOS => rc.bottom -= 96,
                ABM_SETPOS => {
                    // The shell adjusted the position again between calls.
                    rc.bottom -= 4;
                    rc.top -= 4;
                }
                _ => panic!("unexpected message"),
            }
            true
        };
        let first = bar.negotiate(screen, 0, true, &mut shell).unwrap();
        assert_eq!(first.bottom(), 1500);
        assert_eq!(bar.negotiate(screen, 0, false, &mut shell), Some(first));
        assert_eq!(bar.negotiate(screen, 0, true, &mut shell), Some(first));
        assert_eq!(events, vec![ABM_QUERYPOS, ABM_SETPOS, ABM_QUERYPOS]);
        let moved = bar
            .negotiate(screen, 0, true, |op, rc| {
                if op == ABM_QUERYPOS {
                    rc.bottom -= 80;
                }
                true
            })
            .unwrap();
        assert_eq!(moved.bottom(), 1520);
        bar.release(null_mut());
        assert!(bar.last.is_none());
    }

    #[test]
    fn a_covered_taskbar_lends_its_place_to_the_strip() {
        let screen = Rect::new(0, 0, 2560, 1600);
        let full = reserved_height(screen.w, screen.h);
        let mut bar = AppBar::default();
        let mut asked = Vec::new();
        // Explorer puts every other bar on top of its own.
        let mut shell = |_, rc: &mut RECT| {
            rc.bottom = rc.bottom.min(1492);
            asked.push(rc.bottom - rc.top);
            true
        };
        let slot = bar.negotiate(screen, 108, true, &mut shell).unwrap();
        assert_eq!((slot.bottom(), slot.h), (1600, full));
        assert_eq!(bar.negotiate(screen, 108, false, &mut shell), Some(slot));
        // Back in sight it takes a whole place again, without a notification.
        let apart = bar.negotiate(screen, 0, false, &mut shell).unwrap();
        assert_eq!((apart.bottom(), apart.h), (1492, full));
        assert_eq!(asked.last(), Some(&full));
        // Taller than the strip: a single row keeps the reservation.
        let tall = request(screen, Rect::new(0, 0, 2560, 1400), 200).unwrap();
        assert_eq!((tall.y, tall.h), (1399, 1));
        // A bar of another program in between is not ours to hide.
        let other = |_, rc: &mut RECT| {
            rc.bottom = rc.bottom.min(1440);
            true
        };
        assert_eq!(bar.negotiate(screen, 108, true, other), None);
    }

    #[test]
    #[ignore = "Requires a non-interactive Windows service session"]
    fn supervisor_can_validate_the_real_strip_when_space_opens_and_closes() {
        use legion_panel::rescue::windows::bar_state;
        use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
        let mut session = u32::MAX;
        assert_ne!(
            unsafe { ProcessIdToSessionId(std::process::id(), &mut session) },
            0
        );
        assert_eq!(session, 0);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let screen = unsafe {
            let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            assert_ne!(GetMonitorInfoW(monitor, &mut info), 0);
            from_rect(info.rcMonitor)
        };
        let mut dock = Dock::default();
        dock.home = true;
        assert!(dock.create());
        let raw = dock.hwnd as isize;
        for (space, requested) in [
            (false, false),
            (true, false),
            (true, true),
            (true, false),
            (false, false),
        ] {
            dock.space_mode(space, requested);
            if dock.folded {
                dock.edge.show(dock.hwnd, screen);
            } else {
                dock.edge.hide();
            }
            dock.paint(
                Status {
                    width: screen.w,
                    height: screen.h,
                    palette: legion_panel::ui::DARK,
                    folded: dock.folded,
                    battery: Some((80, true)),
                    signals: Default::default(),
                    clock: Default::default(),
                    copy: None,
                },
                screen,
            );
            let expected = if dock.folded {
                BarState::Folded
            } else {
                BarState::Open(dock.buttons.len())
            };
            assert_eq!(
                bar_state(raw),
                Some(expected),
                "space={space} requested={requested}"
            );
        }
        dock.conceal();
        assert_eq!(bar_state(raw), Some(BarState::Overlay));
    }

    #[test]
    fn space_keeps_a_folded_exit_without_overwriting_the_desktop_preference() {
        for folded in [true, false] {
            let mut dock = Dock::default();
            dock.folded = folded;
            dock.reserved = true;
            dock.space_mode(true, false);
            assert!(dock.folded && !dock.reserving());
            dock.space_mode(true, true);
            assert!(!dock.folded && !dock.reserving());
            dock.space_mode(true, false);
            assert!(dock.folded);
            dock.space_mode(false, false);
            assert_eq!(dock.folded, folded);
        }
    }
    #[test]
    fn hide_on_lock_fullscreen_or_presentations() {
        for n in [
            QUNS_BUSY,
            QUNS_RUNNING_D3D_FULL_SCREEN,
            QUNS_PRESENTATION_MODE,
            QUNS_NOT_PRESENT,
        ] {
            assert!(occupied(n));
        }
        assert!(!occupied(
            windows_sys::Win32::UI::Shell::QUNS_ACCEPTS_NOTIFICATIONS
        ));
    }
}
