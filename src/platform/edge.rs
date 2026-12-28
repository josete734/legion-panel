//! Non-activating touch handle for a folded bar and borderless applications.
//! No global hook, pointer polling or synthesized input.
use super::win::*;
use legion_panel::{desktop, input::EdgeSwipe, layout::Rect};
use std::cell::Cell;

pub(super) fn space() -> Option<desktop::Window> {
    desktop::foreground_target().filter(|w| w.exe.eq_ignore_ascii_case("LegionSpace.exe"))
}

thread_local! {
    static STROKE: Cell<Option<EdgeSwipe>> = const { Cell::new(None) };
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetPointerType(id: u32, kind: *mut i32) -> i32;
}

// Pointer messages include screen coordinates and Windows implicitly captures
// the contact until release. Synchronous capture loss must discard it too.
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE | WM_POINTERACTIVATE => MA_NOACTIVATE as isize,
            WM_POINTERCAPTURECHANGED | WM_CANCELMODE | WM_NCDESTROY => {
                STROKE.set(None);
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_POINTERDOWN | WM_POINTERUP | WM_POINTERUPDATE => {
                let (id, flags) = (w as u16, w >> 16);
                let x = l as i16 as i32;
                let y = (l >> 16) as i16 as i32;
                let t = GetMessageTime() as u32;
                // PRIMARY, not CANCELED. A second finger cancels the stroke.
                if flags & 0xa000 != 0x2000 {
                    STROKE.set(None);
                } else if msg == WM_POINTERDOWN {
                    let mut kind = 0;
                    let mut r = RECT::default();
                    STROKE.set(None);
                    if GetPointerType(id.into(), &mut kind) != 0
                        && kind == 2
                        && GetWindowRect(hwnd, &mut r) != 0
                    {
                        STROKE.set(Some(EdgeSwipe::new(id, x, y, t, 4 * (r.bottom - r.top))));
                    }
                } else if STROKE.get().is_some_and(|s| s.accepts(id, x, y, t)) {
                    // Trigger at the threshold. Windows keeps this contact
                    // captured, so the subsequent release cannot click a tile.
                    STROKE.set(None);
                    PostMessageW(
                        GetWindow(hwnd, GW_OWNER),
                        super::dock::REVEAL,
                        0,
                        hwnd as isize,
                    );
                } else if msg == WM_POINTERUP {
                    STROKE.set(None);
                }
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

#[derive(Default)]
pub(super) struct Edge {
    hwnd: HWND,
    rect: Option<Rect>,
}

impl Edge {
    pub fn owns(&self, hwnd: HWND) -> bool {
        self.rect.is_some() && self.hwnd == hwnd && !hwnd.is_null()
    }
    pub fn hide(&mut self) {
        if self.rect.take().is_some() {
            STROKE.set(None);
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
    pub fn show(&mut self, owner: HWND, screen: Rect) {
        let h = (screen.h.min(screen.w) / 72).clamp(10, 28);
        let width = (screen.w / 3).clamp(150, 720);
        let r = Rect::new(
            screen.x + (screen.w - width) / 2,
            screen.bottom() - h,
            width,
            h,
        );
        if self.rect == Some(r) {
            return;
        }
        self.hide();
        unsafe {
            if self.hwnd.is_null() {
                let class = WNDCLASSW {
                    hInstance: GetModuleHandleW(null()),
                    lpfnWndProc: Some(proc),
                    lpszClassName: w!("LegionPanel.Edge.v1"),
                    ..Default::default()
                };
                if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                    return;
                }
                self.hwnd = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                    class.lpszClassName,
                    null(),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    owner,
                    null_mut(),
                    class.hInstance,
                    null(),
                );
                if self.hwnd.is_null() {
                    return;
                }
                no_gestures(self.hwnd);
            }
            if let Some(mut bitmap) = Bitmap::new(r.w, r.h) {
                // A zero-alpha pixel would be hit-test transparent.
                let pixels = bitmap.pixels();
                pixels.fill(0x01000000);
                for y in h / 3..h * 2 / 3 {
                    let offset = (y * width) as usize;
                    pixels[offset + width as usize / 3..offset + width as usize * 2 / 3]
                        .fill(if y == h / 3 { 0x99000000 } else { 0xb8b8b8b8 });
                }
                if bitmap.present(self.hwnd, r.x, r.y, 255) {
                    ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    self.rect = Some(r);
                }
            }
        }
    }
}
impl Drop for Edge {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primary_pointer_is_consumed_once_and_cancel_discards_it() {
        // Call only the handler with a hidden test owner, never inject input.
        unsafe {
            let owner = CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!owner.is_null());
            let edge = CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                owner,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!edge.is_null());
            let posted = || {
                let mut m = MSG::default();
                let id = super::super::dock::REVEAL;
                PeekMessageW(&mut m, owner, id, id, PM_REMOVE) != 0 && m.lParam == edge as isize
            };
            let start = || {
                STROKE.set(Some(EdgeSwipe::new(
                    1,
                    240,
                    790,
                    GetMessageTime() as u32,
                    48,
                )))
            };
            let up = (700 << 16) | 242;
            let primary = 0x20000001;
            start();
            proc(edge, WM_POINTERUPDATE, primary, up);
            assert!(posted());
            proc(edge, WM_POINTERUP, primary, up);
            assert!(!posted());
            for (msg, w) in [
                (WM_CANCELMODE, 0),
                (WM_POINTERCAPTURECHANGED, 0),
                (WM_POINTERUPDATE, primary | 0x80000000),
                (WM_POINTERDOWN, 2),
            ] {
                start();
                proc(edge, msg, w, up);
                proc(edge, WM_POINTERUP, primary, up);
                assert!(!posted());
            }
            DestroyWindow(edge);
            DestroyWindow(owner);
        }
    }
}
