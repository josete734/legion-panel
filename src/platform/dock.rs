//! Optional floating shortcuts. An unowned layered window lets transparent
//! pixels pass through to the desktop without changing the Windows work area.
use super::{keyboard, win::*};
use legion_panel::{
    canvas::Image,
    desktop,
    dock::{Shortcut, Status, Strip},
    input::Swipe,
};
use windows_sys::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    SHQueryUserNotificationState,
};

const TIMER: usize = 35;
const CLASS: *const u16 = w!("LegionPanel.Strip.v1");
const INTERVAL: u32 = 500;

// Capture can be lost synchronously, even while the message loop is in Win32.
// The procedure must not borrow Dock, which owns the current press.
thread_local! {
    static CANCELLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            CANCELLED.set(true);
            unsafe { DefWindowProcW(hwnd, msg, w, l) }
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_CLOSE => 0,
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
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

#[derive(Default)]
pub(super) struct Dock {
    hwnd: HWND,
    shown: Option<(Status, RECT, Strip)>,
    pressed: Option<Press>,
    folded: bool,
    timer: bool,
    last_release: u64,
    next_check: u64,
    pins: Vec<(usize, std::rc::Rc<Image>)>,
}

impl Dock {
    fn create(&mut self) -> bool {
        if !self.hwnd.is_null() {
            return true;
        }
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: CLASS,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return false;
            }
            self.hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                CLASS,
                w!("Legion Panel · Barra"),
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
            if !self.hwnd.is_null() {
                no_gestures(self.hwnd);
            }
        }
        !self.hwnd.is_null()
    }
    fn hide(&mut self) {
        if self.shown.take().is_some() {
            self.cancel();
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
    pub fn before_capture(&mut self) {
        let visible = self.shown.is_some();
        self.pause();
        if visible {
            unsafe {
                DwmFlush();
            }
        }
    }
    pub fn pause(&mut self) {
        if self.timer {
            unsafe {
                KillTimer(self.hwnd, TIMER);
            }
            self.timer = false;
            self.pins.clear();
        }
        self.hide();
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
    pub fn enable(&mut self, shell: &super::Shell) -> bool {
        if self.timer {
            return true;
        }
        self.pins = shell.pins();
        if !self.create() {
            return false;
        }
        self.timer = unsafe { SetTimer(self.hwnd, TIMER, INTERVAL, None) != 0 };
        if self.timer {
            self.refresh();
        }
        self.timer
    }
    fn refresh(&mut self) {
        let Some(work) = available() else {
            return self.hide();
        };
        let status = Status {
            clock: clock(),
            battery: battery(),
            palette: system_palette().unwrap_or(legion_panel::ui::DARK),
            folded: self.folded,
            width: work.right - work.left,
            height: work.bottom - work.top,
        };
        if let Some((old, r, _)) = &self.shown
            && *old == status
            && r.left == work.left
            && r.top == work.top
        {
            if self.pressed.is_some_and(|p| p.cancelled(now())) {
                self.cancel();
                self.paint(status, work);
            }
            return;
        }
        self.cancel();
        self.paint(status, work);
    }
    fn paint(&mut self, status: Status, work: RECT) {
        let strip = status.draw(self.pressed.map(|p| p.action), &self.pins);
        if !self.upload(&strip, status, work) {
            return self.hide();
        }
        unsafe {
            if self.shown.is_none() {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        self.shown = Some((status, work, strip));
    }
    fn upload(&self, strip: &Strip, status: Status, work: RECT) -> bool {
        let (w, h) = (strip.image.w as i32, strip.image.h as i32);
        let Some(mut surface) = Bitmap::new(w, h) else {
            return false;
        };
        surface.pixels().copy_from_slice(&strip.image.px);
        let pos = POINT {
            x: work.left + (status.width - w) / 2,
            y: work.bottom - h - h / 6,
        };
        let alpha = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: bitmap, dimensions, origin and alpha all outlive the copy.
        // Neither the paint nor the initial reveal asks Windows for focus.
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                null_mut(),
                &pos,
                &SIZE { cx: w, cy: h },
                surface.dc,
                &POINT::default(),
                0,
                &alpha,
                ULW_ALPHA,
            ) != 0
        }
    }
    pub fn owns(&self, msg: &MSG) -> bool {
        !self.hwnd.is_null() && msg.hwnd == self.hwnd
    }
    /// Returns Err when the flight exclusion check fails. No XInput or screen
    /// capture while hidden. Input is accepted only on release in the same pill.
    pub fn handle(&mut self, msg: &MSG) -> Result<Option<Shortcut>, ()> {
        if msg.message == WM_TIMER && msg.wParam == TIMER {
            if self.timer {
                if now() >= self.next_check {
                    if !desktop::allowed() {
                        return Err(());
                    }
                    self.next_check = now() + 2000;
                }
                self.refresh();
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
        let Some((status, work, strip)) = &self.shown else {
            return Ok(None);
        };
        let (status, work) = (*status, *work);
        let x = msg.lParam as i16 as i32;
        let y = (msg.lParam >> 16) as i16 as i32;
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
            self.last_release = now();
            match action {
                Shortcut::Fold => {
                    self.folded = !self.folded;
                    self.refresh();
                    return Ok(None);
                }
                Shortcut::Open(_) | Shortcut::Favorite(_) => {
                    self.before_capture();
                    return Ok(Some(action));
                }
            }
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

fn available() -> Option<RECT> {
    unsafe {
        let mut state = 0;
        if SHQueryUserNotificationState(&mut state) >= 0 && occupied(state) {
            return None;
        }
        let front = GetForegroundWindow();
        if front.is_null() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(
            MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY),
            &mut info,
        ) == 0
        {
            return None;
        }
        let (area, work) = (info.rcMonitor, info.rcWork);
        if work.right - work.left < 320 || work.bottom - work.top < 240 {
            return None;
        }
        let mut bounds = RECT::default();
        let mut class = [0u16; 64];
        let n = GetClassNameW(front, class.as_mut_ptr(), class.len() as i32);
        let name = String::from_utf16_lossy(&class[..n.max(0) as usize]);
        if !matches!(name.as_str(), "Progman" | "WorkerW") {
            // The invisible resize border on maximized windows can extend
            // beyond the work area. Prefer the actual frame seen by the user.
            let framed = DwmGetWindowAttribute(
                front,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&raw mut bounds).cast(),
                size_of::<RECT>() as u32,
            ) >= 0;
            if !framed && GetWindowRect(front, &mut bounds) == 0 {
                return None;
            }
            if bounds.left <= area.left
                && bounds.top <= area.top
                && bounds.right >= area.right
                && bounds.bottom >= area.bottom
                && (framed || IsZoomed(front) == 0)
            {
                return None;
            }
        }
        if keyboard::shown() {
            return None;
        }
        Some(work)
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
            clock: Default::default(),
        };
        let work = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1504,
        };
        for folded in [false, true, false] {
            let frame = Status { folded, ..status };
            assert!(dock.upload(&frame.draw(None, &[]), frame, work));
            assert_eq!(unsafe { IsWindowVisible(dock.hwnd) }, 0);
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
