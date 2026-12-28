//! Takes the landscape of Home to the foot of the screen, behind the bar and
//! over the Windows taskbar. No setting changes: the window goes with its
//! process, and the taskbar is there.
use super::{dock::LIFT, win::*};
use legion_panel::{
    home::{self, Theme},
    layout::Rect,
    ui::Palette,
};
use std::cell::Cell;
use windows_sys::Win32::UI::{
    Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
    Shell::{ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage},
};

thread_local! {
    /// The strip that goes over the taskbar again. Asked once each time.
    pub(super) static WAKE: Cell<HWND> = const { Cell::new(null_mut()) };
    /// A taskbar known to stay in its place, while it is seen there.
    static FIXED: Cell<HWND> = const { Cell::new(null_mut()) };
}

/// Explorer moved its taskbar up or down. Waiting for the next tick would let
/// it be seen for almost half a second.
unsafe extern "system" fn moved(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    let strip = WAKE.replace(null_mut());
    if !strip.is_null() {
        // SAFETY: posting to a window that is gone only fails.
        unsafe { PostMessageW(strip, LIFT, 0, 0) };
    }
}

/// One that hides on its own can be in sight for a moment.
fn comes_and_goes() -> bool {
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        ..Default::default()
    };
    // SAFETY: Explorer answers about its own taskbar and changes nothing.
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) as u32 & ABS_AUTOHIDE != 0 }
}

/// The main taskbar and how tall it is, if it takes the whole foot of `screen`.
/// Hidden, floating or on another edge it is left alone.
pub(super) fn taskbar(screen: Rect) -> Option<(HWND, i32)> {
    let known = FIXED.replace(null_mut());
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
    let foot = bar.x == screen.x
        && bar.w == screen.w
        && bar.bottom() == screen.bottom()
        && (1..=screen.h / 6).contains(&bar.h);
    // Explorer is asked once, and not twice a second: it can be hung.
    if !foot || (tray != known && comes_and_goes()) {
        return None;
    }
    FIXED.set(tray);
    Some((tray, bar.h))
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
    /// Listens to the thread of the taskbar.
    hook: Option<(HWINEVENTHOOK, u32)>,
}

impl Cover {
    /// Right below the strip, and over the taskbar if there is one to cover.
    pub fn show(&mut self, strip: HWND, tray: Option<HWND>, look: Look) {
        if self.hwnd.is_null() {
            self.hwnd = super::dock::surface(super::dock::Layer::Cover);
            if self.hwnd.is_null() {
                return;
            }
        }
        if let Some(tray) = tray {
            self.listen(tray);
        }
        let first = self.shown.is_none();
        if self.shown != Some(look) && !self.paint(&look) {
            return self.hide();
        }
        self.shown = Some(look);
        let place = if first {
            Some(HWND_TOPMOST)
        } else {
            tray.and_then(|tray| self.behind(tray))
        };
        if let Some(after) = place {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            // SAFETY: both windows belong to this thread. The strip goes
            // first so that it is never seen behind the cover.
            unsafe {
                if after != strip {
                    SetWindowPos(strip, after, 0, 0, 0, 0, flags);
                }
                SetWindowPos(self.hwnd, strip, 0, 0, 0, 0, flags | SWP_SHOWWINDOW);
            }
        }
    }

    /// Explorer can restart, and its taskbar is then of another thread.
    fn listen(&mut self, tray: HWND) {
        let mut pid = 0;
        // SAFETY: only asks about a window, which can go at any moment.
        let thread = unsafe { GetWindowThreadProcessId(tray, &mut pid) };
        if thread == 0 || self.hook.is_some_and(|(_, old)| old == thread) {
            return;
        }
        self.deafen();
        let event = EVENT_OBJECT_REORDER;
        // SAFETY: called on this thread, between messages, until it is removed.
        let hook = unsafe {
            SetWinEventHook(
                event,
                event,
                null_mut(),
                Some(moved),
                pid,
                thread,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        self.hook = (!hook.is_null()).then_some((hook, thread));
    }

    fn deafen(&mut self) {
        if let Some((hook, _)) = self.hook.take() {
            // SAFETY: ours, and removed once from the thread that set it.
            unsafe { UnhookWinEvent(hook) };
        }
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
        let pixels = bitmap.pixels();
        pixels.copy_from_slice(&foot.px[..pixels.len()]);
        // Windows keeps its own copy.
        bitmap.present(self.hwnd, area.x, area.y, 255)
    }

    /// Explorer can raise the taskbar again, or the Start button, which can be
    /// a window of its own. Says what to go behind to be right over them. Only
    /// that far: a menu that is open over the strip has its reasons and stays.
    fn behind(&self, tray: HWND) -> Option<HWND> {
        let place = |w| {
            let (mut pid, mut r) = (0, RECT::default());
            // SAFETY: only asks about a window, which can go at any moment.
            unsafe {
                GetWindowThreadProcessId(w, &mut pid);
                GetWindowRect(w, &mut r);
            }
            (pid, from_rect(r))
        };
        let (explorer, bar) = place(tray);
        let (mut above, mut after) = (self.hwnd, None);
        // Windows that move meanwhile could make this go round for ever.
        for _ in 0..256 {
            above = unsafe { GetWindow(above, GW_HWNDPREV) };
            if above.is_null() {
                break;
            }
            let (pid, r) = place(above);
            let inside = r.w > 0 && r.h > 0 && r.intersect(bar) == r;
            if pid == explorer && inside && unsafe { IsWindowVisible(above) } != 0 {
                after = Some(unsafe { GetWindow(above, GW_HWNDPREV) });
            }
        }
        after.map(|w| if w.is_null() { HWND_TOPMOST } else { w })
    }

    pub fn hide(&mut self) {
        if self.shown.take().is_some() {
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        self.deafen();
        if !self.hwnd.is_null() {
            unsafe { DestroyWindow(self.hwnd) };
        }
    }
}
