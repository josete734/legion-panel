//! Puts the finished picture on the window. Painting may run synchronously
//! inside a user32 call, so it only copies from a device context and never
//! reaches the controller.
use super::win::*;
use legion_panel::{
    canvas::{Canvas, Shape, forget_glyphs},
    input::{Release, Swipe},
    layout::Rect,
    stage::{Desk, Ground, Stage},
    ui::{Frame, LIMIT, Target},
};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

const SOLID: u32 = 0xff26_272c;
/// Seconds that the live windows take to appear.
const FADE: f64 = 0.12;
/// A press this old lost its end somewhere.
const HELD: f64 = 3.;

thread_local! {
    static SURFACE: Cell<HDC> = const { Cell::new(null_mut()) };
    static GENERATION: Cell<usize> = const { Cell::new(0) };
}
pub fn generation() -> usize {
    GENERATION.get()
}
fn advance_generation() {
    // The message loop reserves the low word of WPARAM for the control id.
    GENERATION.set(generation().wrapping_add(1) & (usize::MAX >> 16));
}

pub fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    unsafe {
        let dc = BeginPaint(hwnd, &mut ps);
        let r = ps.rcPaint;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        BitBlt(
            dc,
            r.left,
            r.top,
            w,
            h,
            SURFACE.get(),
            r.left,
            r.top,
            SRCCOPY,
        );
        EndPaint(hwnd, &ps);
    }
}

pub fn draw(item: &DRAWITEMSTRUCT) {
    let (mut at, r) = (POINT::default(), item.rcItem);
    unsafe {
        MapWindowPoints(item.hwndItem, GetParent(item.hwndItem), &mut at, 1);
        BitBlt(
            item.hDC,
            0,
            0,
            r.right,
            r.bottom,
            SURFACE.get(),
            at.x,
            at.y,
            SRCCOPY,
        );
    }
}

struct Thumbnail(isize);
impl Drop for Thumbnail {
    fn drop(&mut self) {
        unsafe { DwmUnregisterThumbnail(self.0) };
    }
}
impl Thumbnail {
    /// Still transparent. If it fails, the icon drawn below stays in sight.
    fn new(hwnd: HWND, source: isize, slot: Rect) -> Option<Self> {
        let source = source as HWND;
        let (mut id, mut size) = (0, SIZE::default());
        unsafe {
            // A minimized window has nothing current to show.
            if IsIconic(source) != 0 || DwmRegisterThumbnail(hwnd, source, &mut id) != 0 {
                return None;
            }
            let this = Self(id);
            if DwmQueryThumbnailSourceSize(id, &mut size) != 0 || size.cx < 1 || size.cy < 1 {
                return None;
            }
            // Fill the slot from the top of the window, centred if it is wider.
            let (cx, cy) = (i64::from(size.cx), i64::from(size.cy));
            let (w, h) = (i64::from(slot.w), i64::from(slot.h));
            let (cw, ch) = if cx * h > cy * w {
                (cy * w / h, cy)
            } else {
                (cx, cx * h / w)
            };
            let left = ((cx - cw) / 2) as i32;
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION
                    | DWM_TNP_RECTSOURCE
                    | DWM_TNP_VISIBLE
                    | DWM_TNP_OPACITY,
                rcDestination: rect(slot),
                rcSource: RECT {
                    left,
                    top: 0,
                    right: left + cw as i32,
                    bottom: ch as i32,
                },
                fVisible: 1,
                ..Default::default()
            };
            (DwmUpdateThumbnailProperties(id, &props) == 0).then_some(this)
        }
    }
    fn fade(&self, opacity: u8) {
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_OPACITY,
            opacity,
            ..Default::default()
        };
        unsafe { DwmUpdateThumbnailProperties(self.0, &props) };
    }
}

fn button(parent: HWND, id: usize) -> HWND {
    let style = WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32;
    unsafe {
        let instance = GetModuleHandleW(null());
        let id = id as HMENU;
        let h = CreateWindowExW(
            0,
            w!("BUTTON"),
            null(),
            style,
            0,
            0,
            0,
            0,
            parent,
            id,
            instance,
            null(),
        );
        no_gestures(h);
        h
    }
}

pub struct View {
    hwnd: HWND,
    children: [HWND; LIMIT],
    surface: Option<Bitmap>,
    back: Option<Desk>,
    solid: bool,
    frame: Option<Frame>,
    stage: Option<Stage>,
    /// The stage counts from the moment the window is seen.
    clock: Instant,
    thumbs: Vec<Thumbnail>,
    /// When they were put in place and how visible they are.
    placed: Option<f64>,
    opacity: u8,
    pressed: Option<(usize, f64)>,
    swipe: Option<(HWND, Swipe)>,
    tabbing: bool,
    dirty: bool,
    early: u8,
}

impl View {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            children: [null_mut(); LIMIT],
            surface: None,
            back: None,
            solid: false,
            frame: None,
            stage: None,
            clock: Instant::now(),
            thumbs: vec![],
            placed: None,
            opacity: 0,
            pressed: None,
            swipe: None,
            tabbing: false,
            dirty: false,
            early: 0,
        }
    }
    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    /// Covers the screen of `source` and returns its size. `desktop` asks for a
    /// copy of what is on it, which is only possible before the panel is.
    pub fn place(&mut self, source: HWND, desktop: bool) -> Option<(i32, i32)> {
        let at = size_to_monitor(self.hwnd, source)?;
        if self
            .surface
            .as_ref()
            .is_none_or(|s| (s.w, s.h) != (at.w, at.h))
        {
            let copy = (desktop && self.surface.is_none()).then(|| capture(at));
            self.back = copy.flatten().map(|image| Desk::new(image, at.bar));
            let surface = Bitmap::new(at.w, at.h)?;
            SURFACE.set(surface.dc);
            self.surface = Some(surface);
        }
        Some((at.w, at.h))
    }
    pub fn has_desktop(&self) -> bool {
        self.back.is_some()
    }

    /// Shows the window with its first picture already on it.
    pub fn reveal(&mut self, source: HWND, permitted: impl Fn() -> bool) {
        self.clock = Instant::now();
        self.draw();
        dwm(self.hwnd, DWMWA_CLOAK, true);
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            let all = RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN;
            RedrawWindow(self.hwnd, null(), null_mut(), all);
            GdiFlush();
            dwm(self.hwnd, DWMWA_CLOAK, false);
            if GetForegroundWindow() == source && permitted() {
                SetForegroundWindow(self.hwnd);
                // Windows does not give it if the first time was behind others.
                SetFocus(self.hwnd);
            }
        }
        // The animation starts when there is someone to see it.
        self.clock = Instant::now();
    }

    pub fn show(&mut self, frame: Frame, solid: bool) {
        if self.stage.is_none() {
            self.clock = Instant::now();
        }
        let now = self.now();
        let stage = self.stage.get_or_insert_with(|| Stage::new(now, calm()));
        if solid != self.solid {
            self.solid = solid;
            stage.refresh();
        }
        stage.aim(&frame, now);
        let old = self.frame.take();
        if old.as_ref().is_none_or(|old| old.thumbs != frame.thumbs) {
            self.forget_thumbs();
        }
        let before = old.map_or(vec![], |old| old.targets);
        if before != frame.targets {
            self.cancel_press();
            self.arrange(&before, &frame.targets);
            // Any click queued before this belongs to the previous picture.
            advance_generation();
        }
        self.frame = Some(frame);
        self.mark();
    }

    /// One native button per target: it takes the touch and has a name to read.
    fn arrange(&mut self, old: &[Target], new: &[Target]) {
        for t in old.iter().filter(|t| new.iter().all(|n| n.id != t.id)) {
            let h = self.children[t.id];
            unsafe {
                if GetFocus() == h && GetForegroundWindow() == self.hwnd {
                    SetFocus(self.hwnd);
                }
                ShowWindow(h, SW_HIDE);
                SetWindowTextW(h, w!(""));
            }
        }
        for t in new {
            let (before, r) = (old.iter().find(|o| o.id == t.id), t.area);
            if self.children[t.id].is_null() {
                self.children[t.id] = button(self.hwnd, t.id);
            }
            let h = self.children[t.id];
            unsafe {
                if before.is_none_or(|o| o.name != t.name) {
                    SetWindowTextW(h, wide(&t.name).as_ptr());
                }
                if before.is_none_or(|o| o.area != r) {
                    let how = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOCOPYBITS | SWP_SHOWWINDOW;
                    SetWindowPos(h, null_mut(), r.x, r.y, r.w, r.h, how);
                }
            }
        }
    }

    fn cancel_press(&mut self) {
        self.swipe = None;
        self.pressed = None;
        unsafe {
            let captured = GetCapture();
            if captured.is_null()
                || !self.children.contains(&captured)
                || IsChild(self.hwnd, captured) == 0
            {
                return;
            }
            // Cancel BUTTON's internal pressed state as well as capture. The
            // message is synchronous, so re-check ownership before releasing.
            SendMessageW(captured, WM_CANCELMODE, 0, 0);
            if GetCapture() == captured && IsChild(self.hwnd, captured) != 0 {
                ReleaseCapture();
            }
        }
    }

    fn forget_thumbs(&mut self) {
        self.thumbs.clear();
        (self.placed, self.opacity) = (None, 0);
    }

    pub fn clear(&mut self) {
        self.cancel_press();
        self.forget_thumbs();
        let targets = self.frame.take().map_or(vec![], |f| f.targets);
        self.arrange(&targets, &[]);
        advance_generation();
        SURFACE.set(null_mut());
        (self.surface, self.back, self.stage) = (None, None, None);
        (self.tabbing, self.dirty) = (false, false);
        forget_glyphs();
    }

    /// Whether there is something to draw before the next message.
    pub fn moving(&self) -> bool {
        let (Some(frame), Some(stage)) = (&self.frame, &self.stage) else {
            return false;
        };
        self.dirty || stage.busy(self.now()) || !frame.thumbs.is_empty() && self.opacity < 255
    }

    /// One picture, at the pace of the screen.
    pub fn step(&mut self) {
        let began = Instant::now();
        self.draw();
        self.show_thumbs();
        if !self.moving() {
            return;
        }
        // Without a compositor nothing sets the pace.
        let paced = unsafe { DwmFlush() } >= 0 && began.elapsed() > Duration::from_millis(3);
        self.early = if paced {
            0
        } else {
            self.early.saturating_add(1)
        };
        if self.early > 3 {
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn draw(&mut self) {
        self.dirty = false;
        let now = self.now();
        let (Some(surface), Some(stage), Some(frame)) =
            (&mut self.surface, &mut self.stage, &self.frame)
        else {
            return;
        };
        let ground = match &self.back {
            _ if frame.palette.high => Ground::Plain(frame.palette.island),
            Some(desk) if !self.solid => Ground::Desktop(desk),
            _ => Ground::Plain(SOLID),
        };
        let (from, w, h) = (surface.dc, surface.w, surface.h);
        let regions = stage.draw(&mut Canvas::new(surface.pixels(), w, h), &ground, now);
        unsafe {
            let dc = GetDC(self.hwnd);
            for r in regions {
                BitBlt(dc, r.x, r.y, r.w, r.h, from, r.x, r.y, SRCCOPY);
            }
            ReleaseDC(self.hwnd, dc);
        }
    }

    /// The compositor draws the live windows above everything, so they wait
    /// until the card is in place.
    fn show_thumbs(&mut self) {
        let now = self.now();
        let (Some(frame), Some(stage)) = (&self.frame, &self.stage) else {
            return;
        };
        if self.opacity == 255 || self.placed.is_none() && stage.busy(now) {
            return;
        }
        let since = *self.placed.get_or_insert_with(|| {
            let place = |&(source, slot): &_| Thumbnail::new(self.hwnd, source, slot);
            self.thumbs = frame.thumbs.iter().filter_map(place).collect();
            now
        });
        let part = if stage.calm() {
            1.
        } else {
            ((now - since) / FADE).min(1.)
        };
        self.opacity = (part * 255.) as u8;
        self.thumbs.iter().for_each(|t| t.fade(self.opacity));
    }

    /// Bars that follow the music, and presses whose end never came.
    pub fn tick(&mut self) {
        self.dirty |= self.stage.as_ref().is_some_and(Stage::lively);
        if self.pressed.is_some_and(|p| self.now() - p.1 > HELD) {
            self.press(None);
        }
    }

    /// Handle the mouse stream promoted by Windows for a single contact.
    /// A native BUTTON captures it. Cancel that control before it can emit a click.
    pub fn swipe(&mut self, msg: &MSG) -> Release {
        let (x, y) = (msg.pt.x, msg.pt.y);
        if matches!(msg.message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
            self.swipe = None;
            if from_touch()
                && let Some(f) = &self.frame
                && f.targets.iter().any(|t| {
                    (legion_panel::ui::CARD..legion_panel::ui::LESS).contains(&t.id)
                        && self.children[t.id] == msg.hwnd
                })
            {
                self.swipe = Some((msg.hwnd, Swipe::new(x, y, msg.time, f.unit)));
            }
        }
        let Some((h, drag)) = &mut self.swipe else {
            return Release::Tap;
        };
        if *h != msg.hwnd {
            return Release::Tap;
        }
        match msg.message {
            WM_MOUSEMOVE if drag.track(x, y) && self.pressed.is_some() => self.press(None),
            WM_LBUTTONUP => {
                let end = drag.release(x, y, msg.time);
                self.swipe = None;
                if end != Release::Tap {
                    self.cancel_press();
                    self.mark();
                    return end;
                }
            }
            WM_CANCELMODE | WM_CAPTURECHANGED => self.swipe = None,
            _ => (),
        }
        Release::Tap
    }

    /// Lights the button under a finger or the mouse until it goes up.
    pub fn follow(&mut self, msg: &MSG) {
        match msg.message {
            WM_POINTERDOWN | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => self.press(Some(msg.hwnd)),
            WM_POINTERUP | WM_POINTERLEAVE | WM_POINTERCAPTURECHANGED | WM_LBUTTONUP => {
                self.press(None)
            }
            _ => {}
        }
    }

    fn press(&mut self, on: Option<HWND>) {
        let id = on.and_then(|h| self.children.iter().position(|&c| c == h));
        self.tabbing &= on.is_none();
        self.pressed = id.map(|id| (id, self.now()));
        self.mark();
    }

    fn mark(&mut self) {
        let now = self.now();
        let focused = self.focused();
        if let (Some(frame), Some(stage)) = (&self.frame, &mut self.stage) {
            let shape = |id| frame.target(id).map(|t| Shape::of(t.area, t.radius));
            stage.mark(
                self.pressed.and_then(|p| shape(p.0)),
                focused.and_then(shape),
                now,
            );
            self.dirty = true;
        }
    }

    pub fn tab(&mut self, reverse: bool) {
        let Some(frame) = &self.frame else { return };
        let focus = unsafe { GetFocus() };
        let ids: Vec<_> = frame.targets.iter().map(|t| t.id).collect();
        let n = ids.len();
        if n == 0 {
            return;
        }
        let at = ids.iter().position(|&id| self.children[id] == focus);
        let next = match (at, reverse) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        unsafe { SetFocus(self.children[ids[next]]) };
        self.tabbing = true;
        self.mark();
    }

    /// The button that the Tab key reached.
    pub fn focused(&self) -> Option<usize> {
        let focus = unsafe { GetFocus() };
        if !self.tabbing || focus.is_null() {
            return None;
        }
        let id = self.children.iter().position(|&h| h == focus)?;
        self.frame.as_ref()?.target(id).map(|t| t.id)
    }

    pub fn owns(&self, id: usize, handle: isize) -> bool {
        handle != 0
            && self.children.get(id).is_some_and(|&h| h as isize == handle)
            && self.frame.as_ref().is_some_and(|f| f.target(id).is_some())
            && unsafe { IsWindowVisible(handle as HWND) != 0 }
    }

    /// Whether the point of a mouse message is on the desktop behind.
    pub fn outside(&self, point: isize) -> bool {
        let (x, y) = (point as i16, (point >> 16) as i16);
        self.frame
            .as_ref()
            .is_some_and(|f| f.outside(x.into(), y.into()))
    }
}
