//! A normal, unowned window at the bottom of the Z order. It needs neither
//! Explorer's desktop window nor an AppBar registration to host the rehearsal.
use super::win::*;
use legion_panel::{
    canvas::Canvas,
    desktop,
    home::{self, Action},
    input::{Action as Key, Input},
    layout::Rect,
    panel::Guard,
    ui::{Clock, Palette},
};

const CLASS: *const u16 = w!("LegionPanel.Home.v1");
const INVOKE: u32 = WM_APP + 51;
const REFRESH: u32 = WM_APP + 52;
const EXIT: u32 = WM_APP + 53;
const LOWER: u32 = WM_APP + 54;
/// The class reserves a single word for the explicit Show Desktop request.
const SUMMONED: i32 = 0;
const MINUTE: usize = 1;
const PAD: usize = 2;
const ICON: usize = 3;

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
                if msg == WM_ACTIVATE
                    && w & 0xffff == WA_INACTIVE as usize
                    && SetWindowLongPtrW(hwnd, SUMMONED, 0) != 0
                {
                    // Finish deactivation before changing the Z order again.
                    PostMessageW(hwnd, LOWER, 0, 0);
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

fn work_area() -> Option<Rect> {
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
    clipped_area(info.rcMonitor, info.rcWork)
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
    surface: Option<Bitmap>,
    frame: Option<Frame>,
    icon: Option<(usize, u64)>,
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
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS,
                w!("Legion Panel · Escritorio de ensayo"),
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
            Some(Self {
                hwnd,
                surface: None,
                frame: None,
                icon: None,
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
        self.targets.clear();
        for hwnd in self.buttons.drain(..) {
            unsafe { DestroyWindow(hwnd) };
        }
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
        home::animate_icon(&mut canvas, self.targets[index].0, index, elapsed);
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
            index < 4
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
        let output = home::draw(w, h, frame.clock, frame.palette, frame.focus);
        self.surface
            .as_mut()?
            .pixels()
            .copy_from_slice(&output.image.px);
        if self.targets != output.targets {
            self.clear_buttons();
            for (i, &(r, action)) in output.targets.iter().enumerate() {
                let hwnd = unsafe {
                    CreateWindowExW(
                        0,
                        w!("BUTTON"),
                        wide(action.label()).as_ptr(),
                        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32 | BS_NOTIFY as u32,
                        r.x,
                        r.y,
                        r.w,
                        r.h,
                        self.hwnd,
                        (i + 1) as HMENU,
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
        }
        self.frame = Some(frame);
        if let Some(index) = entered
            && self.active()
            && self.focus() == Some(index)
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
        self.frame = None;
        self.surface = None;
        home::clear_cache();
    }

    fn update(&mut self, area: Rect) -> Option<()> {
        let frame = Frame {
            area,
            clock: clock(),
            palette: system_palette(),
            focus: if self.active() { self.focus() } else { None },
        };
        let moved = self.frame.as_ref().is_none_or(|f| f.area != area);
        let changed = self.frame.as_ref() != Some(&frame);
        if changed {
            self.render(frame)?;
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
                RedrawWindow(
                    self.hwnd,
                    null(),
                    null_mut(),
                    RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_NOERASE,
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
        let Some(area) = work_area() else {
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

    /// Only the explicit Home command may raise the desktop. An ordinary refresh
    /// or resume must not activate it or change the current foreground app.
    pub fn summon(&mut self) {
        if !self.available || self.frame.is_none() || !super::available_session() {
            return;
        }
        self.stop_pad();
        unsafe {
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
            if GetForegroundWindow() != self.hwnd || !super::available_session() {
                SetWindowLongPtrW(self.hwnd, SUMMONED, 0);
                self.lower();
                return;
            }
            if let Some(&first) = self.buttons.first() {
                SetFocus(first);
            }
        }
        self.sync(true, self.pad);
    }

    fn focus(&self) -> Option<usize> {
        let hwnd = unsafe { GetFocus() };
        self.buttons.iter().position(|&b| b == hwnd)
    }

    fn active(&self) -> bool {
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
                return Some(Action::Exit);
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
        if key == Key::Back && unsafe { SetWindowLongPtrW(self.hwnd, SUMMONED, 0) } != 0 {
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
        if key == Key::Confirm {
            return Some(self.targets.get(focus.unwrap_or(0))?.1);
        }
        let i = destination(key, focus, self.buttons.len())?;
        unsafe { SetFocus(self.buttons[i]) };
        None
    }

    pub fn handle(&mut self, msg: &MSG) -> Option<Action> {
        match msg.message {
            EXIT => return Some(Action::Exit),
            LOWER => {
                // A second hotkey may have arrived before this posted message.
                if self.available && unsafe { GetWindowLongPtrW(self.hwnd, SUMMONED) } == 0 {
                    self.lower();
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
            INVOKE if self.available && super::available_session() => {
                let index = msg.wParam.checked_sub(1)?;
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
                    VK_TAB if unsafe { GetKeyState(VK_SHIFT as i32) } < 0 => Some(Key::PrevTab),
                    VK_TAB => Some(Key::NextTab),
                    VK_HOME => {
                        if let Some(&first) = self.buttons.first() {
                            unsafe { SetFocus(first) };
                        }
                        return None;
                    }
                    VK_END => Some(Key::Up),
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

/// Left and right stay within the row of launchers. Repeating a direction
/// should never move through Exit on the way to an app.
fn destination(key: Key, focus: Option<usize>, n: usize) -> Option<usize> {
    let exit = n.checked_sub(1)?;
    let row = focus.filter(|&i| i < exit);
    Some(match key {
        Key::PrevTab => focus.map_or(exit, |i| (i + exit) % n),
        Key::NextTab => focus.map_or(0, |i| (i + 1) % n),
        Key::Left if exit > 0 => row.map_or(exit - 1, |i| (i + exit - 1) % exit),
        Key::Right if exit > 0 => row.map_or(0, |i| (i + 1) % exit),
        Key::Up => exit,
        Key::Down => row.unwrap_or(0),
        Key::Back => 0,
        _ => return None,
    })
}

impl Drop for Home {
    fn drop(&mut self) {
        self.hide();
        unsafe { DestroyWindow(self.hwnd) };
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
    fn arrows_wrap_around_launchers_and_tab_visits_exit() {
        assert_eq!(destination(Key::Right, None, 5), Some(0));
        assert_eq!(destination(Key::Left, Some(0), 5), Some(3));
        assert_eq!(destination(Key::Right, Some(3), 5), Some(0));
        assert_eq!(destination(Key::NextTab, Some(3), 5), Some(4));
        assert_eq!(destination(Key::PrevTab, Some(0), 5), Some(4));
        assert_eq!(destination(Key::Up, Some(2), 5), Some(4));
        assert_eq!(destination(Key::Down, Some(4), 5), Some(0));
        assert_eq!(destination(Key::Left, None, 0), None);
    }

    #[test]
    #[ignore = "Checks the native desktop controls without showing or activating the window"]
    fn hidden_desktop_surface() {
        let mut home = Home::create().unwrap();
        let hwnd = home.hwnd;
        let styles = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(styles & WS_EX_TOOLWINDOW, 0);
        assert_eq!(styles & (WS_EX_NOACTIVATE | WS_EX_TOPMOST), 0);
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
                    action.label()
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
        let button = home.buttons[0];
        let mut click = MSG::default();
        unsafe {
            SendMessageW(hwnd, WM_COMMAND, 1, button as isize);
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
        assert_eq!(home.handle(&close), Some(Action::Exit));
        drop(home);
        assert_eq!(unsafe { IsWindow(hwnd) }, 0);
    }
}
