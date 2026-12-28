//! The guide borrows the active panel window. The outer message pump still
//! owns the session, supervisor and notifications. It never runs a nested
//! loop, launches a second practice window or forwards private text.
use super::super::{
    AGAIN, CLICK, DEVICE, DISMISS, INVOKE, RESIZE, down, key, practice::touch_contact,
    view::generation,
};
use super::*;
use legion_panel::onboarding::{
    Command, Devices, Effect as Response, Equipment, Guide, windows as checks,
};

const SCAN_MS: u64 = 12_000;
const LINK_MS: u64 = 15_000;
const SAMPLE: &str = "La salida de sonido de Legion Panel está lista.";

#[derive(Default)]
pub(super) struct Assistant {
    pub(super) guide: Guide,
    scan: Option<Job<Option<Equipment>>>,
    auth: Option<Job<Result<(), Issue>>>,
    mic: Option<voice::Session>,
    board: Option<kb::Keyboard>,
    speech: Option<Job<bool>>,
    finger: Option<isize>,
    released: Option<isize>,
    scan_after: u64,
    paint_after: u64,
    dirty: bool,
    last_touch: Option<u64>,
}

fn completion<T: Send + 'static>(job: &mut Option<Job<T>>, ms: u64) -> Option<Option<T>> {
    let source = job.as_ref()?;
    let result = source.poll()?;
    let valid = source.deadline.within(&SESSION, now(), ms);
    *job = None;
    Some(if valid { result } else { None })
}

impl Assistant {
    fn cancel(&mut self) {
        self.scan = None;
        self.auth = None;
        self.mic = None;
        self.board = None;
        self.speech = None;
    }

    fn reset_contact(&mut self) {
        self.finger = None;
        self.released = None;
    }

    fn contact(&mut self, msg: &MSG) {
        let key = msg.hwnd as isize;
        match msg.message {
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                self.reset_contact();
                self.finger =
                    touch_contact(unsafe { GetMessageExtraInfo() } as usize).then_some(key);
            }
            WM_LBUTTONUP => {
                self.released = self.finger.take().filter(|h| {
                    *h == key && touch_contact(unsafe { GetMessageExtraInfo() } as usize)
                });
            }
            WM_CANCELMODE | WM_KEYDOWN | RESIZE | DEVICE => self.reset_contact(),
            _ => {}
        }
    }

    fn run(&mut self, response: Response, hwnd: HWND, session: usize) {
        use Response::*;
        match response {
            Scan => {
                self.scan = Job::start_for(hwnd, session, SCAN_MS, checks::scan);
                if self.scan.is_none() {
                    self.guide.scanned(Option::None);
                }
            }
            Listen => {
                let mut board = kb::Keyboard::new(kb::Field::Question, "");
                board.voice = kb::Voice::Starting;
                self.mic = voice::start(hwnd, &mut board);
                if self.mic.is_some() {
                    self.board = Some(board);
                } else {
                    let error = if let kb::Voice::Failed(e) = board.voice {
                        e
                    } else {
                        kb::Failure::Busy
                    };
                    self.guide.heard(Err(error));
                }
            }
            Speak => {
                self.speech = voice::speak(hwnd, SAMPLE);
                if self.speech.is_none() {
                    self.guide.spoken(false);
                }
            }
            Authenticate => {
                self.auth = Job::start_for(hwnd, session, LINK_MS, neo_link::verify_link);
                if self.auth.is_none() {
                    self.guide.linked(Err(Issue::Unavailable));
                }
            }
            Cancel => self.cancel(),
            _ => {}
        }
    }

    fn update(&mut self) -> Response {
        if let Some(result) = completion(&mut self.scan, SCAN_MS) {
            return self.guide.scanned(result.flatten());
        }
        if let Some(result) = completion(&mut self.auth, LINK_MS) {
            return self.guide.linked(result.unwrap_or(Err(Issue::Timeout)));
        }
        if let Some(result) = completion(&mut self.speech, neo::SPEAK_MS) {
            return self.guide.spoken(result == Some(true));
        }
        if voice::poll(&mut self.mic, self.board.as_mut())
            && let Some(board) = &mut self.board
        {
            self.guide.seconds = board.seconds_left;
            if board.voice.live() {
                return Response::Refresh;
            }
            let result = self
                .board
                .take()
                .and_then(|b| match b.voice {
                    kb::Voice::Review(text) => Some(Ok(text)),
                    kb::Voice::Failed(e) => Some(Err(e)),
                    _ => None,
                })
                .unwrap_or(Err(kb::Failure::Unclear));
            return self.guide.heard(result);
        }
        Response::None
    }

    fn tick(&mut self, time: u64, session: usize, hwnd: HWND) -> Response {
        let update = self.update();
        if update != Response::None {
            return update;
        }
        if time >= self.scan_after
            && (self.guide.practicing || !self.guide.devices.controller_disabled)
        {
            let pads = read_pad(self.guide.slot());
            if !SESSION.valid(session) || unsafe { GetForegroundWindow() != hwnd } {
                return Response::None;
            }
            let t = now();
            let practice = self.guide.practicing;
            let response = self.guide.poll(t, pads);
            self.scan_after = t + if self.guide.slot().is_some() { 1 } else { 550 };
            if !practice || !self.guide.practicing || response != Response::Refresh {
                return response;
            }
            self.dirty = true;
        }
        if self.dirty && time >= self.paint_after {
            self.dirty = false;
            self.paint_after = time + 40;
            return Response::Refresh;
        }
        Response::None
    }
}

impl Shell {
    /// A second launch addresses the existing instance. Preserve an explicit
    /// request through open_at()'s hide/reset sequence. Never interrupt a
    /// confirmation, editor or conversation in the foreground.
    pub fn invoke(&mut self, setup: bool) {
        if self.exit || !self.permitted() {
            return;
        }
        if self.prepare_invocation(setup, self.active()) {
            self.open();
        }
    }

    fn prepare_invocation(&mut self, setup: bool, active: bool) -> bool {
        if !active {
            self.welcome_requested = setup && !self.s.rehearsal;
            return true;
        }
        if setup
            && !self.s.rehearsal
            && self.assistant.is_none()
            && matches!(
                self.s.nav.page(),
                Page::Windows | Page::Apps | Page::Music | Page::Controls | Page::Settings
            )
        {
            self.start_assistant();
            self.render();
        }
        false
    }

    pub(super) fn start_assistant(&mut self) {
        if self.s.work.busy
            || self.copy.is_some()
            || self.change.is_some()
            || self.startup.as_ref().is_some_and(|s| s.changing)
            || self.s.board.is_some()
            || self.s.neo.phase() != Phase::Idle
        {
            self.tell("Termina la operación actual antes de abrir el asistente.");
            return;
        }
        self.reset_pad();
        self.view.invalidate_commands();
        self.s.notice.clear();
        let mut a = Assistant::default();
        a.guide.devices = Devices {
            panel_key: self.hotkey,
            keyboard_key: self.keyboard_key,
            controller_disabled: self.s.prefs.no_pad,
            rehearsal: self.s.rehearsal,
            pad: None,
            touch: checks::touch(),
        };
        self.assistant = Some(a);
    }

    fn close_assistant(&mut self, command: Command) {
        self.assistant = None;
        self.reset_pad();
        self.view.invalidate_commands();
        self.chord_held = true;
        self.guard = Guard::default();
        if command == Command::ClosePanel {
            self.quit();
            return;
        }
        if !self.active() || !self.permitted() {
            return;
        }
        if !self.s.rehearsal && !checks::dismiss(&|| self.may_write()) {
            self.tell("No se guardó el cierre del asistente. Podría volver a aparecer.");
        }
        if !self.active() {
            return;
        }
        match command {
            Command::Appearance => {
                if self.s.nav.page() != Page::Settings {
                    self.s.nav.tab(Page::Controls.tab());
                    self.s.nav.select(7);
                    self.s.nav.push(Page::Settings);
                }
                self.s.nav.select(0);
                self.s.settings_page(Page::Appearance);
            }
            Command::Files => {
                self.turn_to_files();
                return;
            }
            _ => {}
        }
        self.render();
    }

    /// Claim only panel events while the guide owns the card. Other windows
    /// on the COM thread, the dock and session broadcasts keep their pump.
    pub fn assistant_message(&mut self, msg: &MSG) -> bool {
        if self.assistant.is_none() {
            return false;
        }
        if !self.active() {
            if self
                .assistant
                .as_ref()
                .is_some_and(|a| a.guide.bad_package())
            {
                self.exit = true;
            }
            self.hide();
            return msg.hwnd == self.hwnd && matches!(msg.message, CLICK | WM_HOTKEY | DISMISS);
        }
        let parent = msg.hwnd == self.hwnd;
        if !parent && unsafe { IsChild(self.hwnd, msg.hwnd) == 0 } {
            return false;
        }
        if parent && msg.message == WM_HOTKEY {
            // Only the panel toggle may hide the guide. Never redirect a
            // keyboard or desktop shortcut while the guide owns the card.
            if msg.wParam != super::super::HOTKEY as usize {
                return true;
            }
            if self
                .assistant
                .as_ref()
                .is_some_and(|a| a.guide.bad_package())
            {
                self.quit();
            } else {
                self.back_to_origin();
            }
            return true;
        }
        let t = now();
        if t >= self.next_check {
            if !self.permitted() {
                return true;
            }
            self.next_check = t + 400;
        }
        let (w, l) = (msg.wParam, msg.lParam);
        let Some(a) = self.assistant.as_mut() else {
            return true;
        };
        a.contact(msg);
        let selection = a.guide.selected;
        let screen = (
            a.guide.step,
            a.guide.practicing,
            a.guide.sound,
            a.guide.scan,
        );
        let response = match msg.message {
            RESIZE | DEVICE if parent => {
                a.scan_after = 0;
                a.guide.devices.touch = checks::touch();
                if msg.message == DEVICE {
                    a.guide.reset_device();
                } else {
                    a.guide.rearm();
                    self.view.invalidate_commands();
                    self.relayout();
                    return true;
                }
                Response::Refresh
            }
            INVOKE | DISMISS if parent => Response::None,
            NEWS if parent => {
                self.news = true;
                Response::None
            }
            CLICK if parent => {
                let id = w & (AGAIN - 1);
                let touch = a.released.take() == Some(l);
                if w >> 16 != generation()
                    || !self.view.owns(id, l)
                    || !self.view.card_ready()
                    || (!a.guide.practicing
                        && (w & AGAIN != 0
                            || a.last_touch
                                .is_some_and(|last| t.saturating_sub(last) < 235)))
                {
                    return true;
                }
                a.last_touch = Some(t);
                a.guide.rearm();
                a.guide.pointer(id, touch)
            }
            WM_TIMER if parent && w == INPUT_TIMER => {
                let response = a.tick(t, self.session, self.hwnd);
                self.view.tick();
                response
            }
            WM_TIMER if parent && w == VERIFY_TIMER => Response::None,
            WM_KEYDOWN => {
                let v = w as u16;
                if l & (1 << 30) != 0
                    || down(VK_CONTROL)
                    || down(VK_MENU)
                    || down(VK_LWIN)
                    || down(VK_RWIN)
                {
                    return true;
                }
                a.guide.rearm();
                if v == VK_TAB {
                    self.view.tab(down(VK_SHIFT));
                    if let Some(id) = self.view.focused()
                        && a.guide.focus(id)
                    {
                        self.render();
                    }
                    return true;
                }
                if v == VK_ESCAPE {
                    a.guide.back()
                } else if let Some(action) = key(v) {
                    if action == Action::Confirm
                        && let Some(id) = self.view.focused()
                    {
                        a.guide.pointer(id, false)
                    } else {
                        a.guide.act(action)
                    }
                } else {
                    Response::None
                }
            }
            WM_MOUSEWHEEL | WM_CHAR => Response::None,
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK if parent => Response::None,
            _ => {
                self.view.follow(msg);
                super::super::win::dispatch(msg);
                return true;
            }
        };
        if response == Response::None {
            return true;
        }
        if let Response::Leave(destination) = response {
            self.close_assistant(destination);
            return true;
        }
        if !self.active() {
            self.hide();
            return true;
        }
        if matches!(
            response,
            Response::Listen | Response::Speak | Response::Authenticate | Response::Scan
        ) && !self.permitted()
        {
            return true;
        }
        let Some(a) = &mut self.assistant else {
            return true;
        };
        a.run(response, self.hwnd, self.session);
        if screen
            != (
                a.guide.step,
                a.guide.practicing,
                a.guide.sound,
                a.guide.scan,
            )
        {
            a.reset_contact();
            a.scan_after = 0;
            a.dirty = false;
            self.view.invalidate_commands();
        } else if selection != a.guide.selected {
            self.view.clear_tab();
        }
        self.render();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use legion_panel::onboarding::{Scan, Sound, Step};

    #[test]
    fn a_second_setup_launch_opens_the_guide_in_the_hidden_or_idle_instance_only() {
        let mut shell = Shell::new(null_mut(), true);
        assert!(shell.prepare_invocation(true, false));
        shell.hide();
        assert!(shell.welcome_requested);
        assert!(shell.prepare_invocation(false, false));
        assert!(!shell.welcome_requested);
        assert!(!shell.prepare_invocation(false, true));
        assert!(shell.assistant.is_none());
        assert!(!shell.prepare_invocation(true, true));
        let a = shell.assistant.as_mut().unwrap();
        a.guide.reported = true;
        assert!(!shell.prepare_invocation(true, true));
        assert!(shell.assistant.as_ref().unwrap().guide.reported);
        shell.hide();
        shell.s.nav.push(Page::Confirm);
        assert!(!shell.prepare_invocation(true, true));
        assert!(shell.assistant.is_none());
        shell.s.rehearsal = true;
        assert!(shell.prepare_invocation(true, false));
        assert!(!shell.welcome_requested);
    }

    #[test]
    fn settings_can_reopen_a_clean_guide_without_an_automatic_job() {
        let mut shell = Shell::new(null_mut(), true);
        shell.s.nav.tab(Page::Controls.tab());
        shell.s.nav.select(7);
        shell.s.nav.push(Page::Settings);
        shell.s.prefs.no_pad = true;
        shell.keyboard_key = false;
        let item = legion_panel::settings::HUB.len();
        assert_eq!(shell.s.items(), item + 1);
        shell.choose(item);
        let assistant = shell.assistant.as_mut().unwrap();
        assert!(assistant.guide.devices.panel_key);
        assert!(assistant.guide.devices.controller_disabled);
        assert!(!assistant.guide.devices.keyboard_key);
        assert!(assistant.scan.is_none() && assistant.auth.is_none());
        assert!(assistant.mic.is_none() && assistant.speech.is_none());
        assert_eq!(assistant.guide.step, Step::Welcome);
        assert_eq!(assistant.guide.scan, Scan::Idle);
        assistant.guide.phrase = "only this visit".into();
        assistant.guide.reported = true;
        assistant.guide.sound = Sound::Review;
        shell.hide();
        assert!(shell.assistant.is_none());
        shell.start_assistant();
        let guide = &shell.assistant.as_ref().unwrap().guide;
        assert!(guide.phrase.is_empty() && !guide.reported);
        assert_eq!(guide.sound, Sound::Idle);
        assert!(!shell.exit);
    }

    #[test]
    fn first_run_waits_for_existing_work_or_a_text_review() {
        let mut shell = Shell::new(null_mut(), true);
        shell.s.work.busy = true;
        shell.start_assistant();
        assert!(shell.assistant.is_none());
        shell.s.work.busy = false;
        shell.s.board = Some(kb::Keyboard::new(kb::Field::Question, "untouched"));
        shell.start_assistant();
        assert!(shell.assistant.is_none() && shell.s.board.is_some());
        shell.s.board = None;
        shell.start_assistant();
        assert!(shell.assistant.is_some());
    }
}
