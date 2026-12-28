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
const FADE: f64 = 0.1;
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

/// One transaction for a moving card, without a second paint by each BUTTON.
/// The parent copies the composited pixels for this sample immediately after.
fn place_buttons(moves: &[(HWND, Rect)]) {
    if moves.is_empty() {
        return;
    }
    let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOCOPYBITS | SWP_NOREDRAW | SWP_SHOWWINDOW;
    // SAFETY: all handles are live children of the same view. A failed
    // DeferWindowPos invalidates the batch, so never end it after failure.
    unsafe {
        let mut batch = BeginDeferWindowPos(moves.len() as i32);
        for &(h, r) in moves {
            if batch.is_null() {
                break;
            }
            batch = DeferWindowPos(batch, h, null_mut(), r.x, r.y, r.w, r.h, flags);
        }
        if batch.is_null() || EndDeferWindowPos(batch) == 0 {
            for &(h, r) in moves {
                SetWindowPos(h, null_mut(), r.x, r.y, r.w, r.h, flags);
            }
        }
    }
}

pub struct View {
    pub reduced: bool,
    hwnd: HWND,
    status: HWND,
    children: [HWND; LIMIT],
    areas: [Option<Rect>; LIMIT],
    surface: Option<Bitmap>,
    back: Option<Desk>,
    solid: bool,
    frame: Option<Frame>,
    stage: Option<Stage>,
    /// The stage counts from the moment the window is seen.
    clock: Instant,
    presented: f64,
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
            reduced: false,
            hwnd,
            status: null_mut(),
            children: [null_mut(); LIMIT],
            areas: [None; LIMIT],
            surface: None,
            back: None,
            solid: false,
            frame: None,
            stage: None,
            clock: Instant::now(),
            presented: 0.,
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
        if let Some(stage) = &mut self.stage {
            stage.set_calm(calm());
        }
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
    pub fn home_background(&mut self, theme: legion_panel::home::Theme, opening: Option<&[u32]>) {
        if let Some(bitmap) = &self.surface {
            let wall = legion_panel::home::wallpaper(bitmap.w, bitmap.h, clock(), theme);
            self.back = Some(Desk::home(wall, opening));
            if let Some(stage) = &mut self.stage {
                stage.refresh();
            }
        }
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
            // Being in front of the rest does not put it over the bar of the
            // desktop, which goes up again each time that it is shown.
            if GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
            }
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
        let reduced = self.reduced || frame.palette.high || calm();
        let stage = self.stage.get_or_insert_with(|| Stage::new(now, reduced));
        stage.set_calm(reduced);
        if solid != self.solid {
            self.solid = solid;
            stage.refresh();
        }
        let replaced = stage.aim(&frame, now);
        let old = self.frame.take();
        if old.as_ref().and_then(|f| f.announcement.as_ref()) != frame.announcement.as_ref() {
            self.announce(frame.announcement.as_ref());
        }
        if old.as_ref().is_none_or(|old| old.thumbs != frame.thumbs) {
            self.forget_thumbs();
        }
        let before = old.map_or(vec![], |old| old.targets);
        if before != frame.targets {
            let same = frame.same_commands(&before);
            if !same {
                self.cancel_press();
            }
            self.arrange(&before, &frame.targets);
            if !same {
                // Any click queued before this belongs to the previous picture.
                advance_generation();
            }
        }
        self.frame = Some(frame);
        self.mark();
        if replaced {
            // Publish before the message pump can dispatch another paint.
            self.draw();
            self.show_thumbs();
        }
    }

    /// Keep a toast readable without adding a command, tab stop or hit target.
    /// Like the buttons the STATIC copies pixels from the composited surface.
    fn announce(&mut self, message: Option<&(Rect, String)>) {
        use windows_sys::Win32::{
            System::SystemServices::{SS_NOPREFIX, SS_OWNERDRAW},
            UI::Accessibility::NotifyWinEvent,
        };
        // SAFETY: this window is a child of the view and shares its lifetime.
        // Clear its contents whenever the visible notice goes away.
        unsafe {
            let Some((area, text)) = message else {
                if !self.status.is_null() {
                    ShowWindow(self.status, SW_HIDE);
                    SetWindowTextW(self.status, w!(""));
                }
                return;
            };
            if self.status.is_null() {
                self.status = CreateWindowExW(
                    WS_EX_TRANSPARENT,
                    w!("STATIC"),
                    null(),
                    WS_CHILD | WS_DISABLED | SS_OWNERDRAW | SS_NOPREFIX,
                    0,
                    0,
                    0,
                    0,
                    self.hwnd,
                    LIMIT as HMENU,
                    GetModuleHandleW(null()),
                    null(),
                );
            }
            if !self.status.is_null() {
                SetWindowTextW(self.status, wide(text).as_ptr());
                place_buttons(&[(self.status, *area)]);
                NotifyWinEvent(EVENT_OBJECT_LIVEREGIONCHANGED, self.status, OBJID_CLIENT, 0);
            }
        }
    }

    /// One native button per target: it takes the touch and has a name to read.
    fn arrange(&mut self, old: &[Target], new: &[Target]) {
        // Windows also gives BUTTON focus after a pointer press. Release it
        // before a reused HWND is renamed, not only when it disappears.
        let focus = unsafe { GetFocus() };
        if !focus.is_null()
            && let Some(previous) = old.iter().find(|t| self.children[t.id] == focus)
            && !new.iter().any(|t| previous.same_command(t))
        {
            self.clear_tab();
        }
        for t in old.iter().filter(|t| new.iter().all(|n| n.id != t.id)) {
            let h = self.children[t.id];
            self.areas[t.id] = None;
            unsafe {
                ShowWindow(h, SW_HIDE);
                SetWindowTextW(h, w!(""));
            }
        }
        for t in new {
            let before = old.iter().find(|o| o.id == t.id);
            if before.is_none_or(|o| !o.same_command(t)) {
                // Until the first paint, the reused HWND still occupies the
                // last command's rectangle. It cannot accept a new press yet.
                self.areas[t.id] = None;
            }
            if self.children[t.id].is_null() {
                self.children[t.id] = button(self.hwnd, t.id);
            }
            let h = self.children[t.id];
            unsafe {
                let label = t.label();
                if before.is_none_or(|o| o.label() != label) {
                    SetWindowTextW(h, button_label(&label).as_ptr());
                }
            }
        }
    }

    /// Two file snapshots can have the same pixels and labels. Commands
    /// already queued for the first must not reach the second.
    pub(super) fn invalidate_commands(&mut self) {
        self.clear_tab();
        self.cancel_press();
        advance_generation();
    }

    /// The Tab ring and Win32 keyboard focus have different lifetimes.
    /// A mouse or touch press clears the ring but can still focus a child.
    pub(super) fn clear_tab(&mut self) {
        // SAFETY: all handles are borrowed, on the window's own UI thread.
        unsafe {
            if let Some(owner) = self.focus_owner(GetForegroundWindow(), GetFocus()) {
                SetFocus(owner);
            }
        }
        if std::mem::take(&mut self.tabbing) {
            self.mark();
        }
    }

    fn focus_owner(&self, foreground: HWND, focus: HWND) -> Option<HWND> {
        (!focus.is_null()
            && !self.hwnd.is_null()
            && foreground == self.hwnd
            && self.children.contains(&focus)
            && unsafe { IsChild(self.hwnd, focus) != 0 })
        .then_some(self.hwnd)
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
        self.announce(None);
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

    /// The last presented card has settled. A button release always queues
    /// paint, even with animation disabled. Its feedback must never consume
    /// the very click that triggered it.
    pub fn card_ready(&self) -> bool {
        self.stage
            .as_ref()
            .is_some_and(|s| s.card_ready(self.presented))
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
        let captured = unsafe { GetCapture() };
        if !captured.is_null()
            && let Some(id) = self.children.iter().position(|&h| h == captured)
            && let (Some(area), Some(stage)) = (self.areas[id], &self.stage)
            && stage.covered(area, now)
        {
            self.invalidate_commands();
        }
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
        if let Some(back) = self.back.as_mut() {
            back.finish_opening(stage, now);
        }
        self.presented = now;
        // A compositor wait can skip the last few milliseconds of a move.
        // Always render one settled sample before the event loop goes idle.
        self.dirty = stage.busy(now);
        let capture = unsafe { GetCapture() };
        let mut moves = Vec::new();
        for target in &frame.targets {
            let id = target.id;
            let h = self.children[id];
            // A valid down stays on the same button through release, even if
            // the sheet finishes moving under the finger in the meantime.
            if h.is_null() || capture == h {
                continue;
            }
            let area = stage.control_area(target.area, now);
            if self.areas[id] != Some(area) {
                moves.push((h, area));
                self.areas[id] = Some(area);
            }
        }
        place_buttons(&moves);
        unsafe {
            let dc = GetDC(self.hwnd);
            if let Some(r) = regions.into_iter().reduce(|a, b| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                Rect::new(
                    x,
                    y,
                    a.right().max(b.right()) - x,
                    a.bottom().max(b.bottom()) - y,
                )
            }) {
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
        if frame.thumbs.is_empty()
            || self.opacity == 255
            || self.placed.is_none() && !stage.card_ready(self.presented)
        {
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
        self.opacity = (part * part * (3. - 2. * part) * 255.).round() as u8;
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
            if let Some(id) = self.children.iter().position(|&h| h == msg.hwnd)
                && self.areas[id].is_none_or(|r| r.w == 0)
            {
                return Release::Cancel;
            }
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
            && self.areas[id].is_some_and(|r| r.w > 0)
            && self.frame.as_ref().is_some_and(|f| f.target(id).is_some())
            && unsafe { IsWindowVisible(handle as HWND) != 0 }
    }

    /// Whether the point of a mouse message is on the desktop behind.
    pub fn outside(&self, point: isize) -> bool {
        let (x, y) = (point as i16, (point >> 16) as i16);
        self.frame
            .as_ref()
            .is_some_and(|f| f.outside(x.into(), y.into()))
            && self
                .stage
                .as_ref()
                .is_some_and(|s| s.outside(x.into(), y.into(), self.presented))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_repaints_without_blocking_a_command_on_the_presented_card() {
        use legion_panel::{
            panel::Page,
            ui::{self, State},
        };
        for calm in [false, true] {
            let mut view = View::new(null_mut());
            let mut s = State::default();
            s.nav.push(Page::Files);
            let frame = ui::frame(&s, 1280, 800);
            let shape = frame.target(ui::FILE_TAB).unwrap();
            let mut stage = Stage::new(0., calm);
            stage.aim(&frame, 0.);
            stage.mark(Some(Shape::of(shape.area, shape.radius)), None, 1.);
            view.stage = Some(stage);
            view.frame = Some(frame);
            view.presented = 1.;
            view.press(None);
            assert!(view.moving());
            assert!(view.card_ready());
            s.nav.push(Page::Preview);
            let preview = ui::frame(&s, 1280, 800);
            let stage = view.stage.as_mut().unwrap();
            assert!(stage.aim(&preview, 1.01));
            // View::show presents the replacement synchronously, including
            // when the user has enabled motion on the desktop.
            view.presented = 1.01;
            assert!(view.card_ready());
            for target in &preview.targets {
                assert_eq!(
                    view.stage
                        .as_ref()
                        .unwrap()
                        .control_area(target.area, view.presented),
                    target.area
                );
            }
            view.presented = 1.8;
            assert!(view.card_ready());
        }
    }

    #[test]
    #[ignore = "Checks pointer focus with real BUTTON handles under a hidden parent"]
    fn a_reused_control_drops_pointer_focus_without_stealing_it_from_another_window() {
        use legion_panel::{
            onboarding::{Command, Guide, Step},
            ui::{CARD, DARK},
        };
        // SAFETY: only create controls under a private, unshown parent.
        // Supply the foreground handles to the decision without activating it.
        unsafe {
            let parent = CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                640,
                480,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!parent.is_null());
            let mut view = View::new(parent);
            let mut guide = Guide::default();
            guide.step = Step::Controls;
            view.show(guide.frame(DARK, 1280, 800), false);
            let id = CARD + 2;
            let button = view.children[id];
            assert!(!button.is_null());
            assert_eq!(
                view.frame.as_ref().unwrap().target(id).unwrap().name,
                Command::Remember.label()
            );
            view.tabbing = true;
            view.press(Some(button));
            view.press(None);
            assert!(!view.tabbing);
            assert_eq!(view.focus_owner(parent, button), Some(parent));
            assert_eq!(view.focus_owner(null_mut(), button), None);
            assert_eq!(view.focus_owner(parent, parent), None);
            assert_eq!(view.focus_owner(parent, null_mut()), None);
            assert_eq!(view.focus_owner(parent, view.status), None);
            let queued = generation();
            guide.pointer(id, false);
            view.show(guide.frame(DARK, 1280, 800), false);
            assert_eq!(view.children[id], button);
            assert_ne!(generation(), queued);
            assert_eq!(
                view.frame.as_ref().unwrap().target(id).unwrap().name,
                Command::Play.label()
            );
            assert_eq!(guide.selected(), Some(Command::Next));
            assert_eq!(view.areas[id], None);
            assert_eq!(IsWindowVisible(parent), 0);
            DestroyWindow(parent);
        }
    }

    #[test]
    #[ignore = "Checks a pressed BUTTON under a hidden parent"]
    fn a_reading_that_changes_by_itself_keeps_the_press() {
        use legion_panel::{
            panel::Page,
            ui::{self, State},
        };
        let mut s = State::default();
        s.nav.push(Page::Files);
        // SAFETY: private unshown window; the creating thread owns and
        // destroys the parent and every control below it.
        unsafe {
            let parent = CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                640,
                480,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!parent.is_null());
            let mut view = View::new(parent);
            view.show(ui::frame(&s, 1280, 800), false);
            let pressed = view.children[ui::FILE_TAB];
            view.areas[ui::FILE_TAB] = Some(Rect::new(0, 0, 80, 80));
            let queued = generation();
            SendMessageW(pressed, WM_LBUTTONDOWN, 1, 0);
            assert_eq!(GetCapture(), pressed);
            s.clock.minute += 1;
            view.show(ui::frame(&s, 1280, 800), false);
            assert_eq!(GetCapture(), pressed, "the clock took the press away");
            assert_eq!(generation(), queued, "the clock dropped the click");
            assert!(view.areas[ui::FILE_TAB].is_some());
            view.invalidate_commands();
            assert!(GetCapture().is_null());
            assert_ne!(generation(), queued);
            let queued = generation();
            SendMessageW(pressed, WM_LBUTTONDOWN, 1, 0);
            assert_eq!(GetCapture(), pressed);
            s.nav.push(Page::Preview);
            view.show(ui::frame(&s, 1280, 800), false);
            assert!(GetCapture().is_null());
            assert_ne!(generation(), queued);
            DestroyWindow(parent);
        }
    }

    #[test]
    #[ignore = "Checks Windows hit rectangles under a hidden parent"]
    fn buttons_move_in_one_batch_and_can_be_inert() {
        // SAFETY: private unshown window; the creating thread owns and
        // destroys the parent and both of its child controls.
        unsafe {
            let parent = CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                640,
                480,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!parent.is_null());
            let (a, b) = (button(parent, 10), button(parent, 11));
            let mut label = [0; 32];
            let mut view = View::new(parent);
            view.announce(Some(&(
                Rect::new(0, 4, 130, 32),
                "Copia completada.".into(),
            )));
            assert!(!view.status.is_null());
            let len = GetWindowTextW(view.status, label.as_mut_ptr(), label.len() as i32);
            assert_eq!(
                String::from_utf16_lossy(&label[..len as usize]),
                "Copia completada."
            );
            assert_eq!(
                GetWindowLongW(view.status, GWL_STYLE) as u32 & WS_TABSTOP,
                0
            );
            assert_eq!(IsWindowEnabled(view.status), 0);
            view.announce(None);
            assert_eq!(GetWindowTextLengthW(view.status), 0);
            assert_ne!(SetWindowTextW(a, button_label("R&D · &").as_ptr()), 0);
            let len = GetWindowTextW(a, label.as_mut_ptr(), label.len() as i32);
            assert_eq!(
                String::from_utf16_lossy(&label[..len as usize]),
                "R&&D · &&"
            );
            let bounds = |hwnd| {
                let mut r = RECT::default();
                assert_ne!(GetWindowRect(hwnd, &mut r), 0);
                MapWindowPoints(null_mut(), parent, (&raw mut r).cast(), 2);
                Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
            };
            for y in [0, 16, 48, 96, 144, 176, 192, 0] {
                let first = Rect::new(60, y, 80, 80);
                let second = if y > 48 {
                    Rect::new(190, y, 80, 80)
                } else {
                    Rect::default()
                };
                place_buttons(&[(a, first), (b, second)]);
                assert_eq!(bounds(a), first);
                assert_eq!(bounds(b), second);
                assert_eq!(IsWindowVisible(parent), 0);
            }
            DestroyWindow(parent);
        }
    }
}
