//! Non-activating palette for the control that had focus on explicit invocation.
//! Never activate it, read the field, install hooks, or use the clipboard.
use super::{SESSION, available_session, down, keyboard, voice, win::*};
use legion_panel::{
    desktop::{self, Window},
    keyboard::{self as kb, Destination, Effect, Failure, Field, Keyboard, Output, Voice},
    layout::Rect,
    ui::{
        Palette, State,
        keyboard_ui::{FloatingFace, floating, floating_size},
    },
};
use std::cell::Cell;

const CLASS: *const u16 = w!("LegionPanel.Typing");
const WATCH: usize = 1;
const MOTION: usize = 2;
thread_local! { static CANCELLED: Cell<bool> = const { Cell::new(false) }; }

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_DRAWITEM => 1,
        WM_CTLCOLORBTN => unsafe { GetStockObject(NULL_BRUSH) as isize },
        WM_COMMAND if w >> 16 == BN_CLICKED as usize && l != 0 => {
            unsafe {
                PostMessageW(hwnd, super::dock::INVOKE, w & 0xffff, l);
            }
            0
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            CANCELLED.set(true);
            0
        }
        WM_CLOSE => {
            unsafe {
                PostMessageW(hwnd, WM_APP, 0, 0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

fn destination() -> Option<Destination> {
    if !available_session() {
        return None;
    }
    // SAFETY: query just the foreground window, its owning thread and current
    // input control. Never retrieve text, selection, or contents of the field.
    unsafe {
        let window = GetForegroundWindow();
        let mut process = 0;
        let thread = GetWindowThreadProcessId(window, &mut process);
        if window.is_null()
            || thread == 0
            || process == 0
            || process == std::process::id()
            || IsIconic(window) != 0
        {
            return None;
        }
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if GetGUIThreadInfo(thread, &mut info) == 0
            || info.hwndActive != window
            || info.flags
                & (GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE)
                != 0
        {
            return None;
        }
        let focus = info.hwndFocus;
        let mut pid = 0;
        if focus.is_null()
            || GetAncestor(focus, GA_ROOT) != window
            || GetWindowThreadProcessId(focus, &mut pid) != thread
            || pid != process
            || IsWindowEnabled(focus) == 0
        {
            return None;
        }
        // Classic password edits can be identified without inspecting text.
        // Custom controls (notably web views) may not expose that information.
        let mut class = [0u16; 128];
        let n = GetClassNameW(focus, class.as_mut_ptr(), class.len() as i32);
        if n <= 0 {
            return None;
        }
        let name = String::from_utf16_lossy(&class[..n as usize]).to_ascii_lowercase();
        if (name == "edit" || name.starts_with("richedit"))
            && GetWindowLongW(focus, GWL_STYLE) & ES_PASSWORD != 0
        {
            return None;
        }
        Some(Destination {
            window: window as isize,
            process,
            thread,
            focus: focus as isize,
            session: SESSION.id(),
        })
    }
}

fn caret_rect(target: Destination) -> Option<Rect> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: only query the caret bounds, never the contents of the field.
    // Not all apps have a Win32 caret. Keep the lower edge when unavailable.
    unsafe {
        if GetGUIThreadInfo(target.thread, &mut info) == 0
            || info.hwndActive as isize != target.window
            || info.hwndFocus as isize != target.focus
            || info.hwndCaret.is_null()
            || GetAncestor(info.hwndCaret, GA_ROOT) as isize != target.window
        {
            return None;
        }
        let r = info.rcCaret;
        let mut origin = POINT {
            x: r.left,
            y: r.top,
        };
        let w = r.right.checked_sub(r.left)?.max(1);
        let h = r.bottom.checked_sub(r.top)?;
        if h <= 0 || ClientToScreen(info.hwndCaret, &mut origin) == 0 {
            return None;
        }
        origin.x.checked_add(w)?;
        origin.y.checked_add(h)?;
        Some(Rect::new(origin.x, origin.y, w, h))
    }
}

fn work_area(hwnd: HWND) -> Option<Rect> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL), &mut info) == 0 {
            return None;
        }
    }
    let r = info.rcWork;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    (w >= 320 && h >= 240).then(|| Rect::new(r.left, r.top, w, h))
}

fn inputs(effect: &Effect) -> Option<Vec<INPUT>> {
    let mut batch = Vec::new();
    for key in kb::outgoing(effect)? {
        let (vk, code, flags) = match key {
            Output::Unicode(unit) => (0, unit, KEYEVENTF_UNICODE),
            Output::Backspace => (VK_BACK, 0, 0),
            Output::Left => (VK_LEFT, 0, KEYEVENTF_EXTENDEDKEY),
            Output::Right => (VK_RIGHT, 0, KEYEVENTF_EXTENDEDKEY),
            Output::Enter => (VK_RETURN, 0, 0),
        };
        for up in [0, KEYEVENTF_KEYUP] {
            batch.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: code,
                        dwFlags: flags | up,
                        ..Default::default()
                    },
                },
            });
        }
    }
    Some(batch)
}

pub(super) struct Floating {
    hwnd: HWND,
    target: Destination,
    owner: Window,
    work: Rect,
    colors: Palette,
    top: bool,
    board: Keyboard,
    dictation: Option<voice::Session>,
    face: FloatingFace,
    controls: Vec<(usize, HWND)>,
    bitmap: Bitmap,
    pressed: Option<(usize, u64)>,
    blocked_until: u64,
    reveal: Option<u64>,
    next_check: u64,
}

impl Floating {
    pub fn open(state: &State) -> Option<Self> {
        if !available_session() || !desktop::allowed() {
            return None;
        }
        let target = destination()?;
        let owner = desktop::foreground_target()?;
        if owner.hwnd != target.window || owner.pid != target.process {
            return None;
        }
        let work = work_area(owner.hwnd as HWND)?;
        let colors = system_palette().unwrap_or_else(|| state.prefs.theme.palette(clock().hour));
        let board = Keyboard::new(Field::External, "");
        let (_, w, h) = floating_size(work.w, work.h);
        let top = kb::prefer_top(work, w, h, caret_rect(target));
        let face = floating(&board, work.w, work.h, &colors, top);
        let bitmap = Bitmap::new(face.image.w as i32, face.image.h as i32)?;
        // SAFETY: no retained pointers to Rust state. All input is serviced
        // by the main message loop, while the top-level window stays inactive.
        let hwnd = unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: CLASS,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return None;
            }
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                CLASS,
                w!("Legion Panel · Teclado"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if hwnd.is_null() {
            return None;
        }
        let mut this = Self {
            hwnd,
            target,
            owner,
            work,
            colors,
            top,
            board,
            dictation: None,
            face,
            controls: vec![],
            bitmap,
            pressed: None,
            blocked_until: 0,
            reveal: None,
            next_check: 0,
        };
        no_gestures(hwnd);
        this.arrange();
        this.begin_reveal();
        if !this.current() || !this.paint() || unsafe { SetTimer(hwnd, WATCH, 70, None) } == 0 {
            return None;
        }
        unsafe {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        this.current().then_some(this)
    }

    pub fn owns(&self, msg: &MSG) -> bool {
        msg.hwnd == self.hwnd
    }

    fn current(&self) -> bool {
        self.target.accepts(destination(), false)
    }

    fn send(&self, effect: &Effect) -> bool {
        let Some(batch) = inputs(effect) else {
            return false;
        };
        let count = batch.len() as u32;
        if count == 0 || !desktop::allowed() || !desktop::is_foreground(&self.owner) {
            return false;
        }
        let modifiers = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
            .into_iter()
            .any(down);
        if !self.target.accepts(destination(), modifiers) {
            return false;
        }
        // SAFETY: a single, bounded interleaved press/release array lives
        // until SendInput returns. Never retry a blocked or partial write.
        unsafe { SendInput(count, batch.as_ptr(), size_of::<INPUT>() as i32) == count }
    }

    fn paint(&mut self) -> bool {
        let image = self
            .face
            .surface(self.pressed.map(|(id, _)| id), &self.colors);
        let (w, h) = (self.bitmap.w, self.bitmap.h);
        if image.w != w as usize || image.h != h as usize {
            return false;
        }
        self.bitmap.pixels().copy_from_slice(&image.px);
        self.present()
    }

    fn begin_reveal(&mut self) {
        if !self.colors.high && !calm() && unsafe { SetTimer(self.hwnd, MOTION, 12, None) } != 0 {
            self.reveal = Some(now());
        }
    }

    fn present(&mut self) -> bool {
        let (w, h) = (self.bitmap.w, self.bitmap.h);
        let (dy, alpha) = if let Some(start) = self.reveal {
            let elapsed = now().saturating_sub(start);
            if elapsed >= kb::REVEAL_MS {
                unsafe {
                    KillTimer(self.hwnd, MOTION);
                }
                self.reveal = None;
            }
            kb::reveal(elapsed, h, self.top)
        } else {
            (0, 255)
        };
        let bounds = kb::bounds(self.work, w, h, self.top);
        let pos = POINT {
            x: bounds.x,
            y: bounds.y + dy,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                null_mut(),
                &pos,
                &SIZE { cx: w, cy: h },
                self.bitmap.dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        }
    }

    fn arrange(&mut self) {
        for (_, child) in self.controls.drain(..) {
            unsafe {
                DestroyWindow(child);
            }
        }
        for t in &self.face.targets {
            if let Some(hwnd) = super::dock::named_button(self.hwnd, t.id, &t.name, t.area) {
                self.controls.push((t.id, hwnd));
            }
        }
    }

    fn redraw(&mut self) -> bool {
        let face = floating(
            &self.board,
            self.work.w,
            self.work.h,
            &self.colors,
            self.top,
        );
        let changed = face.targets != self.face.targets;
        self.face = face;
        if changed {
            self.arrange();
        }
        self.paint()
    }

    fn cancel(&mut self) {
        self.pressed = None;
        unsafe {
            if GetCapture() == self.hwnd {
                ReleaseCapture();
            }
        }
    }

    fn activate(&mut self, id: usize) -> bool {
        if !self.current() || !desktop::allowed() {
            return false;
        }
        let plain = self.board.voice == Voice::Idle && !self.board.shifted && !self.board.accent;
        let effect = self.board.press(id);
        match effect {
            Effect::Close => return false,
            Effect::Position => {
                self.top = !self.top;
                self.begin_reveal();
            }
            Effect::System if keyboard::ask(true, false) => return false,
            Effect::System => self.board.voice = Voice::Failed(Failure::SystemKeyboard),
            Effect::StartVoice => {
                self.dictation = voice::start(self.owner.hwnd as HWND, &mut self.board)
            }
            Effect::StopVoice => self.dictation = None,
            Effect::Write(_) | Effect::Stroke(_) if !self.send(&effect) => {
                self.board.voice = Voice::Failed(Failure::Blocked);
            }
            // External typing has no echo, preview text or selection to
            // update. Reuse the key faces unless a one-shot layer changed.
            Effect::Write(_) | Effect::Stroke(_) if plain => return self.current() && self.paint(),
            _ => {}
        }
        if matches!(id, kb::POSITION | kb::ACCEPT | kb::DISCARD) || self.board.voice.modal() {
            self.blocked_until = now() + 220;
        }
        self.current() && self.redraw()
    }

    /// False drops the window and cancels any in-flight recognition.
    pub fn handle(&mut self, msg: &MSG) -> bool {
        let t = now();
        if !self.current() {
            return false;
        }
        if msg.message == WM_TIMER && msg.wParam == MOTION {
            return self.reveal.is_none() || self.present();
        }
        if msg.message == WM_TIMER && msg.wParam == WATCH {
            if t >= self.next_check {
                self.next_check = t + 400;
                if !desktop::allowed()
                    || !desktop::is_foreground(&self.owner)
                    || work_area(self.owner.hwnd as HWND) != Some(self.work)
                {
                    return false;
                }
            }
            if voice::poll(&mut self.dictation, Some(&mut self.board)) {
                // A tick in the countdown cannot interrupt a press on Cancel.
                if !self.board.voice.live() {
                    self.cancel();
                    self.blocked_until = t + 220;
                }
                return self.redraw();
            }
            if self
                .pressed
                .is_some_and(|(_, start)| CANCELLED.get() || t.saturating_sub(start) > 2500)
            {
                self.cancel();
                return self.paint();
            }
            return true;
        }
        if self.reveal.is_some()
            && matches!(
                msg.message,
                WM_LBUTTONDOWN | WM_LBUTTONUP | super::dock::INVOKE
            )
        {
            return true;
        }
        if msg.message == super::dock::INVOKE {
            if self.pressed.is_none()
                && t >= self.blocked_until
                && self.controls.contains(&(msg.wParam, msg.lParam as HWND))
            {
                return self.activate(msg.wParam);
            }
            return true;
        }
        if msg.message == WM_APP {
            return false;
        }
        if !matches!(
            msg.message,
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE
        ) {
            dispatch(msg);
            return true;
        }
        let hit = self
            .face
            .hit(msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
        if msg.message == WM_LBUTTONDOWN {
            self.cancel();
            if let Some(id) = hit
                && t >= self.blocked_until
            {
                CANCELLED.set(false);
                self.pressed = Some((id, t));
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            return self.paint();
        }
        let Some((id, start)) = self.pressed else {
            return true;
        };
        let valid = !CANCELLED.get() && hit == Some(id) && t.saturating_sub(start) < 2500;
        if msg.message == WM_MOUSEMOVE && valid {
            return true;
        }
        self.cancel();
        if msg.message == WM_LBUTTONUP && valid {
            self.activate(id)
        } else {
            self.paint()
        }
    }
}
impl Drop for Floating {
    fn drop(&mut self) {
        self.dictation = None;
        self.cancel();
        unsafe {
            KillTimer(self.hwnd, MOTION);
            KillTimer(self.hwnd, WATCH);
            DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Validate the native representation without actually delivering input.
    fn keys(effect: Effect) -> Vec<(u16, u16, u32)> {
        let batch = inputs(&effect).expect("permitted key");
        batch
            .into_iter()
            .map(|event| {
                assert_eq!(event.r#type, INPUT_KEYBOARD);
                // SAFETY: the builder sets the KEYBDINPUT union member.
                let key = unsafe { event.Anonymous.ki };
                (key.wVk, key.wScan, key.dwFlags)
            })
            .collect()
    }

    #[test]
    fn unicode_is_a_single_batch_of_balanced_utf16_units() {
        let phrase = "Año 📷";
        let events = keys(Effect::Write(phrase.to_owned()));
        assert_eq!(events.len(), phrase.encode_utf16().count() * 2);
        for (pair, code) in events.as_chunks::<2>().0.iter().zip(phrase.encode_utf16()) {
            assert_eq!(pair[0], (0, code, KEYEVENTF_UNICODE));
            assert_eq!(pair[1], (0, code, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
        assert!(inputs(&Effect::Write("otra\nlínea".into())).is_none());
    }

    #[test]
    fn special_keys_get_the_right_extended_key_flags() {
        for (cap, vk, flags) in [
            (kb::Cap::Left, VK_LEFT, KEYEVENTF_EXTENDEDKEY),
            (kb::Cap::Right, VK_RIGHT, KEYEVENTF_EXTENDEDKEY),
            (kb::Cap::Erase, VK_BACK, 0),
            (kb::Cap::Done, VK_RETURN, 0),
        ] {
            assert_eq!(
                keys(Effect::Stroke(cap)),
                [(vk, 0, flags), (vk, 0, flags | KEYEVENTF_KEYUP)]
            );
        }
        assert!(inputs(&Effect::Done).is_none());
        assert!(inputs(&Effect::StartVoice).is_none());
    }
}
