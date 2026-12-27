use legion_panel::{
    canvas::Image,
    input::Sample,
    layout::Rect,
    ui::{Clock, Palette},
};
pub use std::ptr::{null, null_mut};
pub use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::GetModuleHandleW,
            Power::{
                GetSystemPowerStatus, POWERBROADCAST_SETTING, RegisterPowerSettingNotification,
                SYSTEM_POWER_STATUS, UnregisterPowerSettingNotification,
            },
            RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification},
            SystemInformation::{GetLocalTime, GetTickCount64},
            SystemServices::{GC_ALLGESTURES, GUID_SESSION_DISPLAY_STATUS},
            Threading::CreateMutexW,
        },
        UI::{
            Accessibility::HIGHCONTRASTW,
            Controls::DRAWITEMSTRUCT,
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::{
                KeyboardAndMouse::*,
                Touch::{GESTURECONFIG, SetGestureConfig},
                XboxController::{XINPUT_STATE, XInputGetState},
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// BUTTON treats '&' as a mnemonic prefix, even with owner-drawn pixels.
pub fn button_label(text: &str) -> Vec<u16> {
    wide(&text.replace('&', "&&"))
}
pub fn now() -> u64 {
    unsafe { GetTickCount64() }
}
pub fn rect(r: Rect) -> RECT {
    RECT {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

pub fn from_rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

pub fn read_pad(selected_pad: Option<usize>) -> [Option<Sample>; 4] {
    let mut pads = [None; 4];
    for (i, p) in pads.iter_mut().enumerate() {
        if selected_pad.is_some_and(|slot| slot != i) {
            continue;
        }
        let mut raw = XINPUT_STATE::default();
        if unsafe { XInputGetState(i as u32, &mut raw) } == 0 {
            let v = raw.Gamepad;
            *p = Some(Sample {
                buttons: v.wButtons,
                x: v.sThumbLX,
                y: v.sThumbLY,
                rx: v.sThumbRX,
                ry: v.sThumbRY,
                lt: v.bLeftTrigger,
                rt: v.bRightTrigger,
            });
            break;
        }
    }
    pads
}

pub fn clock() -> Clock {
    let mut t = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut t) };
    Clock {
        hour: t.wHour,
        minute: t.wMinute,
        weekday: t.wDayOfWeek,
        day: t.wDay,
        month: t.wMonth,
    }
}

/// Level and whether it is charging, or None without a battery.
pub fn battery() -> Option<(u8, bool)> {
    let mut p = SYSTEM_POWER_STATUS::default();
    let read = unsafe { GetSystemPowerStatus(&mut p) } != 0;
    (read && p.BatteryLifePercent <= 100 && p.BatteryFlag & 128 == 0)
        .then_some((p.BatteryLifePercent, p.BatteryFlag & 8 != 0))
}

/// Whether there is a route out. Only the local table is read.
pub fn online() -> bool {
    use windows_sys::Win32::NetworkManagement::IpHelper::GetBestInterface;
    unsafe { GetBestInterface(u32::from_ne_bytes([8, 8, 8, 8]), &mut 0) == 0 }
}

/// The user's own colours while high contrast is on.
pub fn system_palette() -> Option<Palette> {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let on = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&raw mut contrast).cast(),
            0,
        ) != 0
            && contrast.dwFlags & 1 != 0
    };
    let color = |index| {
        let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
        u32::from_le_bytes([b, g, r, 0xff])
    };
    on.then(|| {
        Palette::system(
            color(COLOR_WINDOW),
            color(COLOR_WINDOWTEXT),
            color(COLOR_HIGHLIGHT),
            color(COLOR_HIGHLIGHTTEXT),
        )
    })
}

/// Whether Windows is set to show no animations.
pub fn calm() -> bool {
    let mut on = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    on == 0
}

/// Switches an attribute of the compositor, if there is one.
pub fn dwm(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, on: bool) {
    let on = i32::from(on);
    unsafe { DwmSetWindowAttribute(hwnd, attribute as u32, (&raw const on).cast(), 4) };
}

/// Whether the last mouse message is the one Windows makes up from a touch.
pub fn from_touch() -> bool {
    unsafe { GetMessageExtraInfo() as u32 & 0xffff_ff00 == 0xff51_5700 }
}

/// Waits for a message or, while something moves, only looks for one.
/// Some(false) if there was none and None at the end.
pub fn next(msg: &mut MSG, moving: bool) -> Option<bool> {
    unsafe {
        if !moving {
            return (GetMessageW(msg, null_mut(), 0, 0) > 0).then_some(true);
        }
        let found = PeekMessageW(msg, null_mut(), 0, 0, PM_REMOVE) != 0;
        (!found || msg.message != WM_QUIT).then_some(found)
    }
}
pub fn dispatch(msg: &MSG) {
    unsafe {
        TranslateMessage(msg);
        DispatchMessageW(msg);
    }
}

/// Takes plain taps only: no waiting to see whether they become a gesture.
pub fn no_gestures(hwnd: HWND) {
    let block = GESTURECONFIG {
        dwBlock: GC_ALLGESTURES,
        ..Default::default()
    };
    unsafe { SetGestureConfig(hwnd, 0, 1, &block, size_of::<GESTURECONFIG>() as u32) };
}

/// A screen in desktop coordinates.
#[derive(Clone, Copy)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// First row of the taskbar, or the height if it is not in sight.
    pub bar: i32,
}

/// Covers the whole screen that `source` is on.
pub fn size_to_monitor(hwnd: HWND, source: HWND) -> Option<Place> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let m = MonitorFromWindow(source, MONITOR_DEFAULTTOPRIMARY);
        if GetMonitorInfoW(m, &mut info) == 0 {
            info.rcMonitor = RECT {
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
                ..Default::default()
            };
            info.rcWork = info.rcMonitor;
        }
        let (area, work) = (info.rcMonitor, info.rcWork);
        let (x, y) = (area.left, area.top);
        let (w, h) = (area.right - x, area.bottom - y);
        if w < 320
            || h < 240
            || SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER) == 0
        {
            return None;
        }
        let bar = if work.bottom < area.bottom && taskbar_at(x + w / 2, work.bottom + 1) {
            work.bottom - y
        } else {
            h
        };
        Some(Place { x, y, w, h, bar })
    }
}

/// A full screen window can be covering it.
fn taskbar_at(x: i32, y: i32) -> bool {
    let mut class = [0u16; 32];
    let n = unsafe {
        let top = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
        GetClassNameW(top, class.as_mut_ptr(), class.len() as i32)
    };
    let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
    matches!(&*class, "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// Pixels that both GDI and the drawing code reach, top row first.
pub struct Bitmap {
    pub dc: HDC,
    pub w: i32,
    pub h: i32,
    handle: HBITMAP,
    previous: HGDIOBJ,
    px: *mut u32,
}

impl Bitmap {
    pub fn new(w: i32, h: i32) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = null_mut();
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let handle = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut px, null_mut(), 0);
            if handle.is_null() || px.is_null() {
                DeleteDC(dc);
                return None;
            }
            Some(Self {
                dc,
                w,
                h,
                handle,
                previous: SelectObject(dc, handle),
                px: px.cast(),
            })
        }
    }
    pub fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the section holds w * h aligned pixels for as long as self,
        // and GDI has finished with them after the flush.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.px, (self.w * self.h) as usize)
        }
    }
    /// Gives a layered window these pixels and this place, without a paint
    /// message or a request for the focus.
    pub fn present(&self, hwnd: HWND, x: i32, y: i32, alpha: u8) -> bool {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: the bitmap, its size and the origin outlive the copy.
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                null_mut(),
                &POINT { x, y },
                &SIZE {
                    cx: self.w,
                    cy: self.h,
                },
                self.dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.handle);
            DeleteDC(self.dc);
        }
    }
}

/// The screen as it is now. It stays in memory and only while the panel is open.
pub fn capture(at: Place) -> Option<Image> {
    let mut copy = Bitmap::new(at.w, at.h)?;
    let copied = unsafe {
        let screen = GetDC(null_mut());
        let mode = SRCCOPY | CAPTUREBLT;
        let copied = BitBlt(copy.dc, 0, 0, at.w, at.h, screen, at.x, at.y, mode);
        ReleaseDC(null_mut(), screen);
        copied != 0 && GdiFlush() != 0
    };
    copied.then(|| Image {
        w: at.w as usize,
        h: at.h as usize,
        px: copy.pixels().iter().map(|p| p | 0xff00_0000).collect(),
    })
}
