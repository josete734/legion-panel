//! A normal, unowned window at the bottom of the Z order. It needs neither
//! Explorer's desktop window nor an AppBar registration to host the rehearsal.
use super::win::*;
use legion_panel::{
    canvas::Canvas,
    desktop,
    dock::reserved_height,
    home::{self, Action, Pin},
    input::{Action as Key, Input},
    layout::Rect,
    panel::{Guard, Page},
    ui::{Clock, Palette, State},
};
use std::cell::Cell;
use windows_sys::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
};

const CLASS: *const u16 = w!("LegionPanel.Home.v1");
const INVOKE: u32 = WM_APP + 51;
const REFRESH: u32 = WM_APP + 52;
const EXIT: u32 = WM_APP + 53;
const LOWER: u32 = WM_APP + 54;
const RAISE: u32 = WM_APP + 55;
const COVERED: u32 = WM_APP + 56;
/// The class reserves a single word for the explicit Show Desktop request.
const SUMMONED: i32 = 0;
const MINUTE: usize = 1;
const PAD: usize = 2;
const ICON: usize = 3;
const CHECK_SPACE: usize = 4;

thread_local! {
    /// Who has to know that the desktop of Windows has come forward.
    static HOME: Cell<HWND> = const { Cell::new(null_mut()) };
}

/// With Win + D Explorer puts its desktop in front of every window.
unsafe extern "system" fn came_forward(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if of_windows(hwnd) {
        // SAFETY: posting to a window that is gone only fails.
        unsafe { PostMessageW(HOME.get(), COVERED, 0, 0) };
    }
}

/// Whether that is the desktop of Windows, icons included.
fn of_windows(hwnd: HWND) -> bool {
    let mut class = [0u16; 16];
    let (mut pid, mut shell) = (0, 0);
    // SAFETY: only asks about windows, which can go at any moment.
    let len = unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
        GetWindowThreadProcessId(GetShellWindow(), &mut shell);
        GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32)
    };
    let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
    pid != 0 && pid == shell && matches!(&*class, "Progman" | "WorkerW")
}

/// User32 can re-enter while setting focus or creating children. It only
/// sees a borrowed HDC, never a pointer back into the Rust controller.
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            WM_WINDOWPOSCHANGING if l != 0 => {
                // Even an intentional click on the desktop must not lift
                // it above the other windows sharing the work area.
                let pos = &mut *(l as *mut WINDOWPOS);
                if pos.flags & SWP_NOZORDER == 0 && GetWindowLongPtrW(hwnd, SUMMONED) == 0 {
                    pos.hwndInsertAfter = HWND_BOTTOM;
                }
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let r = ps.rcPaint;
                let src = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HDC;
                if !src.is_null() {
                    BitBlt(
                        dc,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        src,
                        r.left,
                        r.top,
                        SRCCOPY,
                    );
                }
                EndPaint(hwnd, &ps);
                return 0;
            }
            WM_ERASEBKGND => return 1,
            WM_CTLCOLORBTN => return GetStockObject(NULL_BRUSH) as isize,
            WM_DRAWITEM if w != 0 && l != 0 => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                let src = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HDC;
                if !src.is_null() {
                    let mut at = POINT::default();
                    MapWindowPoints(item.hwndItem, hwnd, &mut at, 1);
                    BitBlt(
                        item.hDC,
                        0,
                        0,
                        item.rcItem.right,
                        item.rcItem.bottom,
                        src,
                        at.x,
                        at.y,
                        SRCCOPY,
                    );
                }
                return 1;
            }
            WM_COMMAND if l != 0 => {
                match (w >> 16) as u32 {
                    BN_CLICKED => {
                        PostMessageW(hwnd, INVOKE, w & 0xffff, l);
                    }
                    BN_SETFOCUS | BN_KILLFOCUS => {
                        PostMessageW(hwnd, REFRESH, 0, 0);
                    }
                    _ => (),
                }
                return 0;
            }
            WM_TIMECHANGE | WM_ACTIVATE | WM_DPICHANGED | WM_SYSCOLORCHANGE | WM_DEVICECHANGE => {
                match (msg, (w & 0xffff) as u32) {
                    (WM_ACTIVATE, WA_INACTIVE) => {
                        if SetWindowLongPtrW(hwnd, SUMMONED, 0) != 0 {
                            // Finish deactivation before changing the Z order again.
                            PostMessageW(hwnd, LOWER, 0, 0);
                        }
                    }
                    // Chosen with Alt + Tab, or nothing else was left. A touch
                    // on what shows of it leaves the other windows in front,
                    // and so does the panel, that gives way to something else.
                    (WM_ACTIVATE, WA_ACTIVE)
                        if GetWindowThreadProcessId(l as HWND, null_mut())
                            != GetCurrentThreadId() =>
                    {
                        PostMessageW(hwnd, RAISE, 0, 0);
                    }
                    _ => (),
                }
                PostMessageW(hwnd, REFRESH, msg as usize, 0);
            }
            WM_CLOSE => {
                PostMessageW(hwnd, EXIT, 0, 0);
                return 0;
            }
            _ => (),
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

/// The place for Home and how much of it is left above the bar. It goes down
/// to the foot of the screen in any case, and what it shows never moves: the
/// bar gives its space back when folded, and Windows takes a while to say so.
fn place(taskbar: bool) -> Option<(Rect, i32)> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
    }
    let screen = from_rect(info.rcMonitor);
    let work = clipped_area(info.rcMonitor, info.rcWork)?;
    let shown = taskbar.then(|| super::cover::taskbar(screen)).flatten();
    Some(home_bounds(screen, work, shown.map_or(0, |(_, h)| h)))
}

fn home_bounds(screen: Rect, work: Rect, taskbar_height: i32) -> (Rect, i32) {
    let area = Rect::new(work.x, work.y, work.w, screen.bottom() - work.y);
    let bars = reserved_height(screen.w, screen.h) + taskbar_height;
    (area, area.h - bars)
}

fn clipped_area(screen: RECT, work: RECT) -> Option<Rect> {
    let (x, y) = (work.left.max(screen.left), work.top.max(screen.top));
    let w = work.right.min(screen.right).checked_sub(x)?;
    let h = work.bottom.min(screen.bottom).checked_sub(y)?;
    (w >= 320 && h >= 240 && w.checked_mul(h)? <= 7680 * 4320).then_some(Rect::new(x, y, w, h))
}

#[derive(PartialEq, Eq)]
struct Frame {
    area: Rect,
    /// The rows above the bar.
    room: i32,
    clock: Clock,
    palette: Option<Palette>,
    focus: Option<usize>,
}

// During a rotation Windows can briefly report no usable monitor. The panel
// window may still answer WM_NULL even though Home has no drawing surface.
#[derive(Default)]
struct DisplayWait(Option<u64>);

impl DisplayWait {
    fn retry(&mut self, time: u64) -> bool {
        let started = *self.0.get_or_insert(time);
        time.saturating_sub(started) < 10_000
    }

    fn reset(&mut self) {
        self.0 = None;
    }
}

pub(super) struct Home {
    hwnd: HWND,
    hook: HWINEVENTHOOK,
    surface: Option<Bitmap>,
    frame: Option<Frame>,
    icon: Option<(usize, u64)>,
    lift: Option<home::Lift>,
    pins: Vec<Pin>,
    theme: home::Theme,
    contrast: Option<legion_panel::ui::Palette>,
    reduced: bool,
    /// Whether the one of Windows is in sight, below the bar.
    taskbar: bool,
    pins_changed: bool,
    restore_focus: Option<Action>,
    last: Option<Action>,
    first_id: usize,
    targets: Vec<(Rect, Action)>,
    buttons: Vec<HWND>,
    available: bool,
    pad: bool,
    input: Input,
    guard: Guard,
    next_check: u64,
    display_wait: DisplayWait,
}

impl Home {
    pub fn create() -> Option<Self> {
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                cbWndExtra: size_of::<isize>() as i32,
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: CLASS,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return None;
            }
            // Not a tool window: when the last application goes, Windows would
            // rather give the keyboard to its own taskbar, which is covered.
            let hwnd = CreateWindowExW(
                0,
                CLASS,
                w!("Legion Panel · Inicio"),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return None;
            }
            no_gestures(hwnd);
            dwm(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, true);
            // As tall as the screen, but not a full screen application.
            SetPropW(hwnd, w!("NonRudeHWND"), 1 as HANDLE);
            HOME.set(hwnd);
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                null_mut(),
                Some(came_forward),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            Some(Self {
                hwnd,
                hook,
                surface: None,
                frame: None,
                icon: None,
                lift: None,
                pins: Vec::new(),
                theme: home::Theme::Auto,
                contrast: None,
                reduced: false,
                taskbar: false,
                pins_changed: false,
                restore_focus: None,
                last: None,
                first_id: 1,
                targets: Vec::new(),
                buttons: Vec::new(),
                available: false,
                pad: false,
                input: Input::default(),
                guard: Guard::default(),
                next_check: 0,
                display_wait: DisplayWait::default(),
            })
        }
    }

    fn clear_buttons(&mut self) {
        // Even if User32 recycles an HWND, a queued click carries its old ID.
        self.first_id += self.buttons.len();
        if self.first_id > 0xff00 {
            self.first_id = 1;
        }
        self.targets.clear();
        for hwnd in self.buttons.drain(..) {
            unsafe { DestroyWindow(hwnd) };
        }
    }

    pub fn favorite(&self, slot: usize, state: &State) -> Option<usize> {
        self.pins.get(slot)?.resolve(slot, state)
    }

    pub fn refresh_pins(&mut self, state: &State) -> bool {
        let palette = state.prefs.palette(state.clock.hour);
        let look = (
            state.prefs.theme,
            state.prefs.taskbar,
            palette.high.then_some(palette),
            state.prefs.reduced(),
        );
        let changed = (self.theme, self.taskbar, self.contrast, self.reduced) != look;
        (self.theme, self.taskbar, self.contrast, self.reduced) = look;
        self.input.configure(state.prefs.profile.reserved());
        self.pins_changed |= changed;
        if home::current(&self.pins, state) {
            return changed;
        }
        let next = home::pins(state);
        if self.pins.len() != next.len()
            || !self.pins.iter().zip(&next).all(|(a, b)| a.same_target(b))
        {
            self.stop_icon();
            self.input.rearm();
            self.restore_focus = self
                .focus()
                .map(|i| self.targets[i].1.moved(&self.pins, &next));
            self.last = self.last.map(|a| a.moved(&self.pins, &next));
            self.clear_buttons();
        } else {
            // A running-state change updates the accessible name in place.
            // Do not interrupt a tap or move focus when only the dot changes.
            for (&button, &(_, action)) in self.buttons.iter().zip(&self.targets) {
                if matches!(action, Action::Favorite(_))
                    && action.button_name(&self.pins) != action.button_name(&next)
                {
                    unsafe {
                        SetWindowTextW(button, button_label(&action.button_name(&next)).as_ptr())
                    };
                }
            }
        }
        self.pins = next;
        self.pins_changed = true;
        true
    }

    fn stop_icon(&mut self) {
        if self.icon.take().is_some() {
            unsafe { KillTimer(self.hwnd, ICON) };
        }
    }

    /// Only the focused button's icon changes. Keep the landscape, other
    /// controls, clock and text in the existing DIB between timer messages.
    fn paint_icon(&mut self, index: usize, elapsed: u64) {
        let Some(bitmap) = self.surface.as_mut() else {
            return;
        };
        let (w, h) = (bitmap.w, bitmap.h);
        let mut canvas = Canvas::new(bitmap.pixels(), w, h);
        if let Some(lift) = &self.lift {
            lift.paint(&mut canvas, elapsed);
        } else {
            home::animate_icon(&mut canvas, self.targets[index].0, index, elapsed);
        }
        unsafe { InvalidateRect(self.buttons[index], null(), 0) };
    }

    fn step_icon(&mut self) {
        // KillTimer does not remove a WM_TIMER already in the queue.
        let Some((index, began)) = self.icon else {
            return;
        };
        let elapsed = now().saturating_sub(began);
        if elapsed >= home::ICON_MS
            || !self.active()
            || self.focus() != Some(index)
            || self.reduced
            || calm()
            || system_palette().is_some()
        {
            self.stop_icon();
            if self.available
                && super::available_session()
                && unsafe { IsWindowVisible(self.hwnd) } != 0
            {
                self.paint_icon(index, home::ICON_MS);
            }
        } else {
            self.paint_icon(index, elapsed);
        }
    }

    fn render(&mut self, frame: Frame) -> Option<()> {
        // Replacing the whole frame also restores any interrupted icon.
        self.stop_icon();
        let entered = frame.focus.filter(|&index| {
            self.targets
                .get(index)
                .is_some_and(|(_, action)| *action != Action::Open(legion_panel::panel::Page::Neo))
                && frame.palette.is_none()
                && self
                    .frame
                    .as_ref()
                    .is_some_and(|old| old.area == frame.area && old.focus != frame.focus)
        });
        let Rect { w, h, .. } = frame.area;
        if self.surface.as_ref().is_none_or(|b| (b.w, b.h) != (w, h)) {
            let bitmap = Bitmap::new(w, h)?;
            unsafe { SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, bitmap.dc as isize) };
            self.surface = Some(bitmap);
        }
        let output = home::themed(
            w,
            frame.room,
            h,
            frame.clock,
            frame.palette,
            frame.focus,
            &self.pins,
            self.theme,
        );
        self.lift = output.lift;
        self.surface
            .as_mut()?
            .pixels()
            .copy_from_slice(&output.image.px);
        if self.targets != output.targets {
            let restore = self.restore_focus.take().or_else(|| {
                self.focus()
                    .and_then(|i| self.targets.get(i).map(|(_, action)| *action))
            });
            self.input.rearm();
            self.clear_buttons();
            for (i, &(r, action)) in output.targets.iter().enumerate() {
                let hwnd = unsafe {
                    CreateWindowExW(
                        0,
                        w!("BUTTON"),
                        button_label(&action.button_name(&self.pins)).as_ptr(),
                        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32 | BS_NOTIFY as u32,
                        r.x,
                        r.y,
                        r.w,
                        r.h,
                        self.hwnd,
                        (self.first_id + i) as HMENU,
                        GetModuleHandleW(null()),
                        null(),
                    )
                };
                if hwnd.is_null() {
                    return None;
                }
                no_gestures(hwnd);
                self.buttons.push(hwnd);
            }
            self.targets = output.targets;
            if let Some(action) = restore
                && let Some(i) = self.targets.iter().position(|(_, a)| *a == action)
                && unsafe { GetForegroundWindow() == self.hwnd }
                && super::available_session()
            {
                unsafe { SetFocus(self.buttons[i]) };
            }
        }
        if let Some(i) = frame.focus
            && let Some(&(_, action)) = self.targets.get(i)
        {
            self.last = Some(action);
        }
        self.frame = Some(frame);
        if let Some(index) = entered
            && self.active()
            && self.focus() == Some(index)
            && !self.reduced
            && !calm()
            && unsafe { SetTimer(self.hwnd, ICON, 16, None) } != 0
        {
            self.icon = Some((index, now()));
            self.paint_icon(index, 0);
        }
        Some(())
    }

    fn hide(&mut self) {
        self.available = false;
        self.stop_icon();
        self.stop_pad();
        unsafe {
            KillTimer(self.hwnd, MINUTE);
            SetWindowLongPtrW(self.hwnd, SUMMONED, 0);
            ShowWindow(self.hwnd, SW_HIDE);
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
        }
        self.clear_buttons();
        self.pins.clear();
        self.lift = None;
        self.restore_focus = None;
        self.last = None;
        self.frame = None;
        self.surface = None;
        home::clear_cache();
    }

    fn update(&mut self, (area, room): (Rect, i32)) -> Option<()> {
        let frame = Frame {
            area,
            room,
            clock: clock(),
            palette: system_palette().or(self.contrast),
            focus: if self.active() { self.focus() } else { None },
        };
        let moved = self.frame.as_ref().is_none_or(|f| f.area != area);
        let changed = self.pins_changed || self.frame.as_ref() != Some(&frame);
        if changed {
            self.render(frame)?;
            self.pins_changed = false;
        }
        unsafe {
            let keep = if GetWindowLongPtrW(self.hwnd, SUMMONED) != 0 {
                SWP_NOZORDER
            } else {
                0
            };
            if moved
                && super::available_session()
                && SetWindowPos(
                    self.hwnd,
                    HWND_BOTTOM,
                    area.x,
                    area.y,
                    area.w,
                    area.h,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW | keep,
                ) == 0
            {
                return None;
            }
            if changed {
                // At once: buttons that moved are already in their new place.
                RedrawWindow(
                    self.hwnd,
                    null(),
                    null_mut(),
                    RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_NOERASE | RDW_UPDATENOW,
                );
            }
            // Align with the next minute, including after a system clock change.
            let mut time = SYSTEMTIME::default();
            GetLocalTime(&mut time);
            let elapsed = u32::from(time.wSecond) * 1000 + u32::from(time.wMilliseconds);
            let delay = 60_000u32.saturating_sub(elapsed);
            SetTimer(self.hwnd, MINUTE, delay + 30, None);
        }
        Some(())
    }

    pub fn sync(&mut self, available: bool, pad: bool) {
        self.pad = pad;
        if !available || !super::available_session() {
            self.display_wait.reset();
            if self.available || self.surface.is_some() {
                self.hide();
            }
            return;
        }
        let Some(area) = place(self.taskbar) else {
            // Rotation and resume can temporarily leave no usable monitor.
            self.hide();
            self.available = true;
            if !self.display_wait.retry(now())
                || unsafe { SetTimer(self.hwnd, MINUTE, 1000, None) } == 0
            {
                unsafe { PostMessageW(self.hwnd, EXIT, 0, 0) };
            }
            return;
        };
        self.display_wait.reset();
        self.available = true;
        if self.update(area).is_none() {
            self.hide();
            unsafe { PostMessageW(self.hwnd, EXIT, 0, 0) };
        } else if !super::available_session() {
            self.hide();
        } else if pad && self.active() {
            unsafe { SetTimer(self.hwnd, PAD, 24, None) };
        } else {
            self.stop_pad();
        }
    }

    pub fn owns(&self, msg: &MSG) -> bool {
        msg.hwnd == self.hwnd || self.buttons.contains(&msg.hwnd)
    }

    fn lower(&self) {
        unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }

    /// Whether the desktop of Windows has the focus where this one should be.
    /// With another screen it can have it there without covering anything.
    fn covered(&self) -> bool {
        let front = unsafe { GetForegroundWindow() };
        if !of_windows(front) {
            return false;
        }
        // SAFETY: read-only queries on handles that can go at any moment.
        let screens = unsafe { GetSystemMetrics(SM_CMONITORS) };
        let mut above = self.hwnd;
        screens == 1
            || (0..1024).any(|_| {
                above = unsafe { GetWindow(above, GW_HWNDPREV) };
                above == front
            })
    }

    /// Only the explicit Home command may raise the desktop. An ordinary refresh
    /// or resume must not activate it or change the current foreground app.
    pub fn summon(&mut self) {
        if !self.available || self.frame.is_none() || !super::available_session() {
            return;
        }
        self.stop_pad();
        let covered = self.covered();
        // Space may keep a borderless topmost window even after it loses
        // focus. Only a deliberate Home request may minimize that window.
        let space = super::edge::space();
        unsafe {
            if let Some(window) = &space
                && legion_panel::desktop::is_foreground(window)
            {
                ShowWindowAsync(window.hwnd as HWND, SW_MINIMIZE);
            }
            SetWindowLongPtrW(self.hwnd, SUMMONED, 1);
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            }
            SetWindowPos(
                self.hwnd,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            SetForegroundWindow(self.hwnd);
            if (covered || space.is_some()) && GetForegroundWindow() != self.hwnd {
                // The keys were for Explorer, so Windows denies the request
                // above. This is the way of the task switcher.
                SwitchToThisWindow(self.hwnd, 1);
            }
            if GetForegroundWindow() != self.hwnd || !super::available_session() {
                SetWindowLongPtrW(self.hwnd, SUMMONED, 0);
                self.lower();
                return;
            }
            if space.is_some() {
                SetTimer(self.hwnd, CHECK_SPACE, 300, None);
            }
            let index = self
                .targets
                .iter()
                .position(|&(_, action)| Some(action) == self.last)
                .unwrap_or(0);
            if let Some(&button) = self.buttons.get(index) {
                SetFocus(button);
            }
        }
        self.sync(true, self.pad);
    }

    fn focus(&self) -> Option<usize> {
        let hwnd = unsafe { GetFocus() };
        self.buttons.iter().position(|&b| b == hwnd)
    }

    pub(super) fn active(&self) -> bool {
        self.available
            && super::available_session()
            && unsafe {
                let focus = GetFocus();
                GetForegroundWindow() == self.hwnd
                    && (focus == self.hwnd || self.buttons.contains(&focus))
                    && IsWindowVisible(self.hwnd) != 0
                    && IsIconic(self.hwnd) == 0
            }
    }

    /// Whether it is what the user sees and uses. An application can open in
    /// front without taking the focus.
    pub(super) fn in_front(&self) -> bool {
        self.active() && !desktop::shows_beside(self.hwnd as isize, true)
    }

    pub(super) fn artwork(&mut self, source: HWND, size: (i32, i32)) -> Option<&[u32]> {
        if source != self.hwnd || !self.active() {
            return None;
        }
        let bitmap = self.surface.as_mut()?;
        if (bitmap.w, bitmap.h) != size {
            return None;
        }
        Some(bitmap.pixels())
    }

    fn stop_pad(&mut self) {
        unsafe { KillTimer(self.hwnd, PAD) };
        self.input.reset();
        self.guard = Guard::default();
        self.next_check = 0;
    }

    fn poll_pad(&mut self) -> Option<Action> {
        if !self.pad || !self.active() {
            self.stop_pad();
            return None;
        }
        if now() >= self.next_check {
            if !desktop::allowed() {
                self.stop_pad();
                return Some(Action::Close);
            }
            self.next_check = now() + 450;
            if !self.active() {
                self.stop_pad();
                return None;
            }
        }
        let previous = self.input.slot();
        let samples = read_pad(previous);
        let t = now();
        if !self.active() {
            self.stop_pad();
            return None;
        }
        let key = self.input.poll(t, samples);
        if self.input.slot().is_none() || previous.is_none() {
            let delay = if self.input.slot().is_some() { 24 } else { 600 };
            unsafe { SetTimer(self.hwnd, PAD, delay, None) };
        }
        let key = key?;
        self.guard.record_pad(key, t);
        self.navigate(key)
    }

    fn navigate(&mut self, key: Key) -> Option<Action> {
        // Without anything to go back to, Windows would give the keys to its
        // own desktop, out of sight.
        let back = key == Key::Back && desktop::shows_beside(self.hwnd as isize, false);
        if back && unsafe { SetWindowLongPtrW(self.hwnd, SUMMONED, 0) } != 0 {
            // Merely lowering the foreground window would leave keyboard and
            // controller input trapped behind the apps. SW_HIDE lets Windows
            // choose the next active window. Re-show at the bottom, inactive.
            self.stop_pad();
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.frame = None;
            self.sync(true, self.pad);
            return None;
        }
        let focus = self.focus();
        match key {
            Key::Context => return Some(Action::Open(Page::Tray)),
            Key::Help => return Some(Action::Open(Page::Help)),
            _ => (),
        }
        if key == Key::Confirm {
            return Some(self.targets.get(focus.unwrap_or(0))?.1);
        }
        let i = home::destination(key, focus, &self.targets)?;
        unsafe { SetFocus(self.buttons[i]) };
        None
    }

    pub fn handle(&mut self, msg: &MSG) -> Option<Action> {
        match msg.message {
            EXIT => return Some(Action::Close),
            LOWER => {
                // A second hotkey may have arrived before this posted message.
                if self.available && unsafe { GetWindowLongPtrW(self.hwnd, SUMMONED) } == 0 {
                    self.lower();
                }
            }
            // The focus can have gone somewhere else meanwhile.
            RAISE => {
                if self.active() && unsafe { GetWindowLongPtrW(self.hwnd, SUMMONED) } == 0 {
                    self.summon();
                }
            }
            COVERED if self.covered() => self.summon(),
            WM_TIMER if msg.hwnd == self.hwnd && msg.wParam == CHECK_SPACE => {
                unsafe {
                    KillTimer(self.hwnd, CHECK_SPACE);
                    // A topmost Space window may still obscure the desktop
                    // after accepting the asynchronous minimize request.
                    if self.active()
                        && GetWindowLongPtrW(self.hwnd, SUMMONED) != 0
                        && desktop::shows_beside(self.hwnd as isize, true)
                    {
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
            WM_TIMER if msg.hwnd == self.hwnd && msg.wParam == PAD => return self.poll_pad(),
            WM_TIMER if msg.hwnd == self.hwnd && msg.wParam == ICON => self.step_icon(),
            REFRESH | WM_TIMER if msg.hwnd == self.hwnd => {
                if self.available {
                    if msg.message == REFRESH
                        && matches!(msg.wParam as u32, WM_ACTIVATE | WM_DEVICECHANGE)
                    {
                        self.stop_pad();
                    }
                    self.sync(true, self.pad);
                }
            }
            INVOKE if self.active() => {
                let index = msg.wParam.checked_sub(self.first_id)?;
                if self.buttons.get(index) == Some(&(msg.lParam as HWND))
                    && !self.guard.is_echo(Key::Confirm, now())
                {
                    self.input.rearm();
                    return Some(self.targets.get(index)?.1);
                }
            }
            WM_KEYDOWN if self.active() => {
                self.input.rearm();
                let key = match msg.wParam as u16 {
                    VK_TAB if super::down(VK_SHIFT) => Some(Key::PrevTab),
                    VK_TAB => Some(Key::NextTab),
                    VK_HOME => {
                        if let Some(&first) = self.buttons.first() {
                            unsafe { SetFocus(first) };
                        }
                        return None;
                    }
                    VK_END => {
                        if let Some(&last) = self.buttons.last() {
                            unsafe { SetFocus(last) };
                        }
                        return None;
                    }
                    // Space already invokes a focused native button on release.
                    VK_SPACE if self.focus().is_some() => None,
                    v => super::key(v),
                };
                if let Some(key) = key {
                    if !self.guard.is_echo(key, now())
                        && (key != Key::Confirm || msg.lParam & (1 << 30) == 0)
                    {
                        return self.navigate(key);
                    }
                } else {
                    dispatch(msg);
                }
            }
            WM_LBUTTONDOWN => {
                self.input.rearm();
                dispatch(msg);
            }
            _ => dispatch(msg),
        }
        None
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        self.hide();
        HOME.set(null_mut());
        // SAFETY: both are ours, and end once on the thread that made them.
        unsafe {
            UnhookWinEvent(self.hook);
            RemovePropW(self.hwnd, w!("NonRudeHWND"));
            DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_area_respects_each_inset_and_tolerates_a_missing_monitor() {
        let screen = rect(Rect::new(0, 0, 2560, 1600));
        let work = Rect::new(50, 20, 2480, 1440);
        assert_eq!(clipped_area(screen, rect(work)), Some(work));
        let stale = rect(Rect::new(-200, -50, 3100, 2400));
        assert_eq!(
            clipped_area(screen, stale),
            Some(Rect::new(0, 0, 2560, 1600))
        );
        assert_eq!(clipped_area(screen, RECT::default()), None);
        assert_eq!(clipped_area(RECT::default(), screen), None);
    }

    #[test]
    fn folding_does_not_move_home_when_windows_returns_the_bottom_rows() {
        for (w, h) in [(2560, 1586), (2560, 1600), (1600, 2560), (1280, 800)] {
            let screen = Rect::new(0, 0, w, h);
            let dock = reserved_height(w, h);
            for taskbar in [0, 48] {
                let area = Rect::new(12, 16, w - 24, h - 16);
                let expected = (area, area.h - dock - taskbar);
                // While the AppBar changes, Windows can report either
                // endpoint, or an intermediate work area for one frame.
                for reserved in [dock, 48, 0, 48, dock] {
                    let work = Rect {
                        h: area.h - taskbar - reserved,
                        ..area
                    };
                    let work = clipped_area(rect(screen), rect(work)).unwrap();
                    assert_eq!(home_bounds(screen, work, taskbar), expected);
                }
            }
        }
    }

    #[test]
    fn a_missing_monitor_cannot_leave_a_responsive_but_blank_desktop() {
        let mut wait = DisplayWait::default();
        assert!(wait.retry(1500));
        assert!(wait.retry(11499));
        assert!(!wait.retry(11500));
        assert!(!wait.retry(12000));
        // A successful frame or a locked session cancels the previous wait.
        wait.reset();
        assert!(wait.retry(50000));
        assert!(!wait.retry(60000));
    }

    #[test]
    #[ignore = "Checks the native desktop controls without showing or activating the window"]
    fn hidden_desktop_surface() {
        let mut home = Home::create().unwrap();
        let hwnd = home.hwnd;
        let styles = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        let passed_over = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        assert_eq!(styles & passed_over, 0);
        // Ask the window procedure how it would handle a raise. No actual
        // SetWindowPos, foreground change or controller read in this test.
        for (requested, expected) in [(0, HWND_BOTTOM), (1, HWND_TOP)] {
            let mut pos = WINDOWPOS {
                hwnd,
                hwndInsertAfter: HWND_TOP,
                flags: SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                ..Default::default()
            };
            unsafe {
                SetWindowLongPtrW(hwnd, SUMMONED, requested);
                SendMessageW(hwnd, WM_WINDOWPOSCHANGING, 0, (&raw mut pos) as isize);
            }
            assert_eq!(pos.hwndInsertAfter, expected);
        }
        for (w, h) in [(1280, 720), (720, 1280)] {
            home.render(Frame {
                area: Rect::new(0, 0, w, h),
                room: h - h / 11,
                clock: Clock::default(),
                palette: None,
                focus: None,
            })
            .unwrap();
            assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
            assert_eq!(home.buttons.len(), 5);
            for (&button, &(_, action)) in home.buttons.iter().zip(&home.targets) {
                let mut text = [0u16; 64];
                let len = unsafe { GetWindowTextW(button, text.as_mut_ptr(), text.len() as i32) };
                assert_eq!(
                    String::from_utf16_lossy(&text[..len as usize]),
                    action.label(&home.pins)
                );
                assert_ne!(
                    unsafe { GetWindowLongW(button, GWL_STYLE) } as u32 & WS_TABSTOP,
                    0
                );
                assert!(home.owns(&MSG {
                    hwnd: button,
                    ..Default::default()
                }));
            }
        }
        let mut state = State {
            catalog: legion_panel::launch::catalog(Vec::new()),
            favorites: vec![0, 1, 2, 3],
            ..State::default()
        };
        let render = |home: &mut Home| {
            home.render(Frame {
                area: Rect::new(0, 0, 1280, 720),
                room: 660,
                clock: Clock::default(),
                palette: None,
                focus: Some(4),
            })
            .unwrap()
        };
        assert!(home.refresh_pins(&state));
        render(&mut home);
        assert_eq!(home.buttons.len(), 9);
        let first = home.first_id;
        let handles = home.buttons.clone();
        state.home_open[0] = true;
        assert!(home.refresh_pins(&state));
        render(&mut home);
        assert_eq!(home.buttons, handles);
        let mut label = [0u16; 128];
        let len = unsafe { GetWindowTextW(handles[4], label.as_mut_ptr(), label.len() as i32) };
        assert_eq!(
            String::from_utf16_lossy(&label[..len as usize]),
            format!("{}, en uso", state.catalog[0].name)
        );
        state.favorites.swap(0, 1);
        assert_eq!(home.favorite(0, &state), None);
        assert!(home.refresh_pins(&state));
        assert_eq!(home.last, Some(Action::Favorite(1)));
        render(&mut home);
        assert!(home.first_id > first + 8);
        assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
        let button = home.buttons[0];
        let mut click = MSG::default();
        unsafe {
            SendMessageW(hwnd, WM_COMMAND, home.first_id, button as isize);
            assert_ne!(PeekMessageW(&mut click, hwnd, INVOKE, INVOKE, PM_REMOVE), 0);
        }
        // Simulate a lock interrupting an icon. An already queued timer
        // message must neither touch the discarded DIB nor reopen the window.
        assert_ne!(unsafe { SetTimer(hwnd, ICON, 1000, None) }, 0);
        home.icon = Some((0, now()));
        home.sync(false, true);
        home.sync(false, true);
        assert!(home.icon.is_none());
        assert_eq!(unsafe { KillTimer(hwnd, ICON) }, 0);
        let tick = MSG {
            hwnd,
            message: WM_TIMER,
            wParam: ICON,
            ..Default::default()
        };
        assert_eq!(home.handle(&tick), None);
        assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
        assert_eq!(unsafe { GetWindowLongPtrW(hwnd, SUMMONED) }, 0);
        assert_eq!(home.handle(&click), None);
        assert_eq!(home.poll_pad(), None);
        assert!(home.buttons.is_empty() && home.surface.is_none());
        assert_eq!(unsafe { IsWindow(button) }, 0);
        let mut close = MSG::default();
        unsafe {
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            assert_ne!(PeekMessageW(&mut close, hwnd, EXIT, EXIT, PM_REMOVE), 0);
        }
        assert_eq!(home.handle(&close), Some(Action::Close));
        drop(home);
        assert_eq!(unsafe { IsWindow(hwnd) }, 0);
    }
}
