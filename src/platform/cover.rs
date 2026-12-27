//! Keeps the Windows taskbar out of sight behind the landscape of Home. No
//! setting changes: the window goes with its process, and the taskbar is there.
use super::win::*;
use legion_panel::{
    home::{self, Theme},
    layout::Rect,
    ui::Palette,
};

/// The main taskbar and how tall it is, if it takes the whole foot of `screen`.
/// Hidden, floating or on another edge it is left alone.
pub(super) fn taskbar(screen: Rect) -> Option<(HWND, i32)> {
    let mut r = RECT::default();
    // SAFETY: only asks where a window is, and it can go at any moment.
    let tray = unsafe {
        // A replacement also has a window of this class, but no desktop.
        if GetShellWindow().is_null() {
            return None;
        }
        let tray = FindWindowW(w!("Shell_TrayWnd"), null());
        if tray.is_null() || IsWindowVisible(tray) == 0 || GetWindowRect(tray, &mut r) == 0 {
            return None;
        }
        tray
    };
    let bar = from_rect(r);
    (bar.x == screen.x
        && bar.w == screen.w
        && bar.bottom() == screen.bottom()
        && (1..=screen.h / 6).contains(&bar.h))
    .then_some((tray, bar.h))
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Look {
    pub area: Rect,
    pub screen: Rect,
    pub hour: u16,
    pub theme: Theme,
    pub palette: Palette,
}

#[derive(Default)]
pub(super) struct Cover {
    hwnd: HWND,
    shown: Option<Look>,
}

impl Cover {
    /// Right below the strip.
    pub fn show(&mut self, strip: HWND, tray: HWND, look: Look) {
        if self.hwnd.is_null() {
            self.hwnd = super::dock::surface(null());
        }
        let new = self.shown != Some(look);
        if new && !self.paint(&look) {
            return self.hide();
        }
        if new || self.below(tray) {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            // SAFETY: both windows belong to this thread. The strip goes
            // first so that it is never seen behind the cover.
            unsafe {
                SetWindowPos(strip, HWND_TOPMOST, 0, 0, 0, 0, flags);
                SetWindowPos(self.hwnd, strip, 0, 0, 0, 0, flags | SWP_SHOWWINDOW);
            }
        }
        self.shown = Some(look);
    }

    fn paint(&self, look: &Look) -> bool {
        let Look { area, screen, .. } = *look;
        let Some(mut bitmap) = Bitmap::new(area.w, area.h) else {
            return false;
        };
        let foot = home::foot(
            screen.w,
            screen.h,
            area.y - screen.y,
            look.hour,
            look.theme,
            look.palette,
        );
        bitmap.pixels().copy_from_slice(&foot.px);
        // Windows keeps its own copy.
        bitmap.present(self.hwnd, area.x, area.y, 255)
    }

    /// Explorer can raise the taskbar again. Anything else that is over the
    /// strip, such as a menu, has its reasons and stays.
    fn below(&self, tray: HWND) -> bool {
        let mut above = self.hwnd;
        // Windows that move meanwhile could make this go round for ever.
        for _ in 0..256 {
            above = unsafe { GetWindow(above, GW_HWNDPREV) };
            if above.is_null() || above == tray {
                break;
            }
        }
        above == tray
    }

    pub fn hide(&mut self) {
        if self.shown.take().is_some() {
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            unsafe { DestroyWindow(self.hwnd) };
        }
    }
}
