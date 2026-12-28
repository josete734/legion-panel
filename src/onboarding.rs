//! First run and on-demand diagnostics. Detection, a user's recollection
//! and a measured gesture are separate. No result or phrase is persisted.
use crate::{
    input::{Action, CHECKS, Input, Sample},
    keyboard::Failure,
    neo::Issue,
    practice::Practice,
    startup::Startup,
    ui::CARD,
};

#[cfg(windows)]
#[path = "onboarding_windows.rs"]
pub mod windows;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Step {
    #[default]
    Welcome,
    Equipment,
    Controls,
    Sound,
    Summary,
}

impl Step {
    pub const ALL: [Self; 5] = [
        Self::Welcome,
        Self::Equipment,
        Self::Controls,
        Self::Sound,
        Self::Summary,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Welcome => "Bienvenida",
            Self::Equipment => "Equipo",
            Self::Controls => "Controles",
            Self::Sound => "Voz y sonido",
            Self::Summary => "Resumen",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Endpoint {
    #[default]
    Unknown,
    Found,
    Missing,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Equipment {
    pub build: Option<u32>,
    pub package: bool,
    pub explorer: bool,
    pub startup: Startup,
    pub local_copy: bool,
    pub free: Option<u64>,
    pub microphone: Endpoint,
    pub speaker: Endpoint,
    pub paired: bool,
    pub runtime: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Devices {
    pub pad: Option<usize>,
    pub touch: Option<u32>,
    pub panel_key: bool,
    pub keyboard_key: bool,
    pub controller_disabled: bool,
    pub rehearsal: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Scan {
    #[default]
    Idle,
    Running,
    Ready(Equipment),
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Check {
    #[default]
    Pending,
    Detected,
    Reported,
    Passed,
    Attention,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Sound {
    #[default]
    Idle,
    Listening,
    Speaking,
    Linking,
    Heard,
    Review,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    ClosePanel,
    Check,
    Retry,
    Back,
    Later,
    Next,
    TryControls,
    Remember,
    Listen,
    Play,
    Link,
    Stop,
    Yes,
    No,
    Finish,
    Appearance,
    Files,
}

impl Command {
    pub fn label(self) -> &'static str {
        use Command::*;
        match self {
            ClosePanel => "Cerrar panel",
            Check => "Comprobar equipo",
            Retry => "Repetir",
            Back => "Volver",
            Later => "Ahora no",
            Next => "Continuar",
            TryControls => "Abrir Práctica",
            Remember => "Ya hice Práctica",
            Listen => "Probar micrófono",
            Play => "Oír una muestra",
            Link => "Probar enlace",
            Stop => "Cancelar prueba",
            Yes => "Sí",
            No => "No",
            Finish => "Terminar",
            Appearance => "Personalizar",
            Files => "Abrir Archivos",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    None,
    Refresh,
    Scan,
    Listen,
    Speak,
    Authenticate,
    Cancel,
    Leave(Command),
}

#[derive(Default)]
pub struct Guide {
    pub step: Step,
    pub devices: Devices,
    pub scan: Scan,
    invalid_copy: bool,
    pub practice: Practice,
    pub practicing: bool,
    pub reported: bool,
    pub sound: Sound,
    pub microphone: Check,
    pub speaker: Check,
    pub link: Option<Result<(), Issue>>,
    pub mic_error: Option<Failure>,
    pub phrase: String,
    pub seconds: u8,
    pub selected: usize,
    navigation: Input,
}

impl Guide {
    pub fn equipment(&self) -> Option<Equipment> {
        if let Scan::Ready(d) = self.scan {
            Some(d)
        } else {
            None
        }
    }

    pub fn pad(&self) -> Check {
        if self.practice.diagnostic.count() as usize == CHECKS.len() {
            Check::Passed
        } else if self.reported {
            Check::Reported
        } else if self.devices.pad.is_some() {
            Check::Detected
        } else {
            Check::Pending
        }
    }

    pub fn touch(&self) -> Check {
        if self.practice.contacts.count_ones() as usize == Practice::TARGETS {
            Check::Passed
        } else if self.reported {
            Check::Reported
        } else if self.devices.touch.is_some_and(|n| n > 0) {
            Check::Detected
        } else {
            Check::Pending
        }
    }

    pub fn checks(&self) -> [bool; 6] {
        let d = self.equipment().unwrap_or_default();
        [
            d.build.is_some(),
            d.package,
            d.explorer,
            matches!(d.startup, Startup::Off | Startup::On),
            self.devices.panel_key && self.devices.keyboard_key,
            d.local_copy && d.free.is_some(),
        ]
    }

    pub fn automatic_count(&self) -> usize {
        if !matches!(self.scan, Scan::Ready(_)) {
            return 0;
        }
        self.checks().into_iter().filter(|v| *v).count()
    }

    /// The order is the navigation order, independent of pixel positions.
    /// The first choice is never a microphone, speaker or network request.
    pub fn commands(&self) -> &'static [Command] {
        use Command::*;
        if self.practicing {
            return &[];
        }
        match self.step {
            Step::Welcome => &[Check, Later],
            Step::Equipment if self.bad_package() && self.scan == Scan::Running => &[ClosePanel],
            Step::Equipment if self.scan == Scan::Running => &[Back, Later],
            Step::Equipment if self.bad_package() => &[Retry, ClosePanel],
            Step::Equipment => &[Next, Retry, Back, Later],
            Step::Controls => &[Next, TryControls, Remember, Back, Later],
            Step::Sound => match self.sound {
                Sound::Idle => &[Next, Listen, Play, Link, Back, Later],
                Sound::Review | Sound::Heard => &[No, Yes, Stop],
                _ => &[Stop],
            },
            Step::Summary => &[Finish, Appearance, Files, Back],
        }
    }

    pub fn selected(&self) -> Option<Command> {
        self.commands().get(self.selected).copied()
    }

    pub fn bad_package(&self) -> bool {
        self.invalid_copy || self.equipment().is_some_and(|d| !d.package)
    }

    pub fn rearm(&mut self) {
        self.navigation.reset();
        self.practice.rearm();
    }

    pub fn reset_device(&mut self) {
        self.rearm();
        self.practice.reset_device();
        self.devices.pad = None;
    }

    pub fn slot(&self) -> Option<usize> {
        if self.practicing {
            self.practice.readout.slot
        } else {
            self.navigation.slot()
        }
    }

    pub fn slot_changed(&mut self, slot: Option<usize>) {
        if slot != self.devices.pad {
            self.devices.pad = slot;
            if self
                .practice
                .diagnostic
                .slot()
                .is_some_and(|i| Some(i) != slot)
            {
                self.practice.reset_device();
            }
        }
    }

    fn show(&mut self, step: Step) -> Effect {
        self.step = step;
        self.selected = 0;
        self.rearm();
        Effect::Refresh
    }

    pub fn scanned(&mut self, report: Option<Equipment>) -> Effect {
        if self.step != Step::Equipment || self.scan != Scan::Running {
            return Effect::None;
        }
        if let Some(d) = report {
            self.invalid_copy = !d.package;
        }
        self.scan = report.map(Scan::Ready).unwrap_or(Scan::Failed);
        self.show(Step::Equipment)
    }

    fn audio(&mut self, sound: Sound) -> Effect {
        self.selected = 0;
        self.rearm();
        self.sound = sound;
        self.phrase.clear();
        self.seconds = 0;
        Effect::Refresh
    }

    pub fn heard(&mut self, phrase: Result<String, Failure>) -> Effect {
        if self.sound != Sound::Listening {
            return Effect::None;
        }
        match phrase {
            Ok(text)
                if !text.trim().is_empty()
                    && text.chars().count() <= crate::keyboard::MAX_PHRASE
                    && !text.chars().any(crate::keyboard::unsafe_input)
                    && crate::canvas::can_review(&text) =>
            {
                self.audio(Sound::Review);
                self.phrase = text;
                Effect::Refresh
            }
            res => {
                self.microphone = Check::Attention;
                self.mic_error = Some(res.err().unwrap_or(Failure::Unclear));
                self.audio(Sound::Idle)
            }
        }
    }

    pub fn spoken(&mut self, ok: bool) -> Effect {
        if self.sound != Sound::Speaking {
            return Effect::None;
        }
        if ok {
            self.audio(Sound::Heard)
        } else {
            self.speaker = Check::Attention;
            self.audio(Sound::Idle)
        }
    }

    pub fn linked(&mut self, status: Result<(), Issue>) -> Effect {
        if self.sound != Sound::Linking {
            return Effect::None;
        }
        self.link = Some(status);
        self.audio(Sound::Idle)
    }

    pub fn back(&mut self) -> Effect {
        if self.step == Step::Equipment && self.bad_package() {
            return Effect::Leave(Command::ClosePanel);
        }
        if self.practicing {
            self.practicing = false;
            return self.show(Step::Controls);
        }
        if self.sound != Sound::Idle {
            return self.command(Command::Stop);
        }
        if self.scan == Scan::Running {
            self.scan = Scan::Idle;
            self.show(Step::Welcome);
            return Effect::Cancel;
        }
        match self.step {
            Step::Welcome => Effect::Leave(Command::Later),
            Step::Equipment => self.show(Step::Welcome),
            Step::Controls => self.show(Step::Equipment),
            Step::Sound => self.show(Step::Controls),
            Step::Summary => self.show(Step::Sound),
        }
    }

    pub fn command(&mut self, c: Command) -> Effect {
        if !self.commands().contains(&c) {
            return Effect::None;
        }
        match c {
            Command::Check | Command::Retry => {
                self.scan = Scan::Running;
                self.show(Step::Equipment);
                Effect::Scan
            }
            Command::Next => self.show(match self.step {
                Step::Equipment => Step::Controls,
                Step::Controls => Step::Sound,
                Step::Sound => Step::Summary,
                _ => return Effect::None,
            }),
            Command::Back => self.back(),
            Command::TryControls => {
                self.practicing = true;
                self.reported = false;
                self.rearm();
                Effect::Refresh
            }
            Command::Remember => {
                self.reported = true;
                self.show(Step::Sound)
            }
            Command::Listen => {
                self.microphone = Check::Pending;
                self.mic_error = None;
                self.audio(Sound::Listening);
                Effect::Listen
            }
            Command::Play => {
                self.speaker = Check::Pending;
                self.audio(Sound::Speaking);
                Effect::Speak
            }
            Command::Link => {
                self.link = None;
                self.audio(Sound::Linking);
                Effect::Authenticate
            }
            Command::Stop => {
                self.audio(Sound::Idle);
                Effect::Cancel
            }
            Command::Yes | Command::No => {
                let result = if c == Command::Yes {
                    Check::Passed
                } else {
                    Check::Attention
                };
                if self.sound == Sound::Review {
                    self.microphone = result;
                } else {
                    self.speaker = result;
                }
                self.audio(Sound::Idle)
            }
            Command::Finish
            | Command::Appearance
            | Command::Files
            | Command::Later
            | Command::ClosePanel => Effect::Leave(c),
        }
    }

    /// Tab moves the same selection as the D-pad. It cannot run a command
    /// or provide evidence that a physical input was tried.
    pub fn focus(&mut self, id: usize) -> bool {
        if let Some(i) = id.checked_sub(CARD).filter(|&i| i < self.commands().len()) {
            self.selected = i;
            return true;
        }
        false
    }

    pub fn pointer(&mut self, id: usize, touch: bool) -> Effect {
        if self.practicing {
            if self.practice.press_from(id, touch) {
                return self.back();
            }
            return Effect::Refresh;
        }
        let Some(&command) = id.checked_sub(CARD).and_then(|i| self.commands().get(i)) else {
            return Effect::None;
        };
        self.command(command)
    }

    pub fn act(&mut self, action: Action) -> Effect {
        if self.practicing {
            self.practice.act(action);
            return Effect::Refresh;
        }
        use Action::*;
        let n = self.commands().len();
        match action {
            Left | Up => self.selected = (self.selected + n - 1) % n,
            Down | Right => self.selected = (self.selected + 1) % n,
            Back | PrevTab => return self.back(),
            NextTab => return self.command(Command::Next),
            Confirm => return self.selected().map_or(Effect::None, |c| self.command(c)),
            _ => return Effect::None,
        }
        Effect::Refresh
    }

    pub fn poll(&mut self, time: u64, pads: [Option<Sample>; 4]) -> Effect {
        if self.practicing {
            let p = &mut self.practice;
            let before = (
                p.readout.clone(),
                p.tab,
                p.selected,
                p.last,
                p.diagnostic.count(),
            );
            if p.poll(time, pads) {
                return self.back();
            }
            self.devices.pad = p.readout.slot;
            return if before
                != (
                    p.readout.clone(),
                    p.tab,
                    p.selected,
                    p.last,
                    p.diagnostic.count(),
                ) {
                Effect::Refresh
            } else {
                Effect::None
            };
        }
        if self.devices.controller_disabled {
            return Effect::None;
        }
        let action = self.navigation.poll(time, pads);
        let last = self.devices.pad;
        self.slot_changed(self.navigation.slot());
        match action {
            Some(action) => self.act(action),
            None if last != self.devices.pad => Effect::Refresh,
            None => Effect::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{input::Action, practice::Tab};

    fn started() -> Guide {
        let mut g = Guide::default();
        assert_eq!(g.command(Command::Check), Effect::Scan);
        assert_eq!(g.command(Command::Next), Effect::None);
        g.scanned(Some(Equipment {
            build: Some(26300),
            package: true,
            explorer: true,
            startup: Startup::Off,
            local_copy: true,
            free: Some(300 << 30),
            ..Default::default()
        }));
        g
    }

    #[test]
    fn a_bad_package_never_offers_to_continue_or_open_adjacent_tools() {
        let mut g = Guide::default();
        g.command(Command::Check);
        g.scanned(Some(Equipment::default()));
        assert_eq!(g.commands(), [Command::Retry, Command::ClosePanel]);
        assert_eq!(g.act(Action::NextTab), Effect::None);
        assert_eq!(g.command(Command::Later), Effect::None);
        assert_eq!(g.back(), Effect::Leave(Command::ClosePanel));
        assert_eq!(g.command(Command::Retry), Effect::Scan);
        assert_eq!(g.commands(), [Command::ClosePanel]);
        assert_eq!(g.back(), Effect::Leave(Command::ClosePanel));
        g.scanned(None);
        assert_eq!(g.command(Command::Next), Effect::None);
        assert_eq!(g.command(Command::Retry), Effect::Scan);
        g.scanned(Some(Equipment {
            package: true,
            ..Default::default()
        }));
        assert!(g.commands().contains(&Command::Next));
    }

    #[test]
    fn only_explicit_actions_can_listen_speak_or_start_a_session() {
        let mut g = Guide::default();
        assert_eq!(g.act(Action::Confirm), Effect::Scan);
        g.scanned(None);
        assert_eq!(g.automatic_count(), 0);
        for step in [Step::Controls, Step::Sound, Step::Summary] {
            assert_eq!(g.act(Action::Confirm), Effect::Refresh);
            assert_eq!(g.step, step);
        }
        assert_eq!(g.act(Action::Confirm), Effect::Leave(Command::Finish));
        assert_eq!(g.link, None);
        assert_eq!(g.microphone, Check::Pending);
        assert_eq!(g.speaker, Check::Pending);
        for c in [
            Command::Remember,
            Command::Listen,
            Command::Play,
            Command::Link,
            Command::Yes,
        ] {
            assert_eq!(g.command(c), Effect::None);
        }
    }

    #[test]
    fn detecting_reporting_and_testing_are_distinct() {
        let mut g = started();
        assert_eq!(g.automatic_count(), 5);
        g.devices.panel_key = true;
        g.devices.keyboard_key = true;
        assert_eq!(g.automatic_count(), 6);
        assert_eq!((g.pad(), g.touch()), (Check::Pending, Check::Pending));
        g.slot_changed(Some(0));
        g.devices.touch = Some(10);
        assert_eq!((g.pad(), g.touch()), (Check::Detected, Check::Detected));
        g.command(Command::Next);
        g.command(Command::Remember);
        assert_eq!(g.step, Step::Sound);
        assert_eq!((g.pad(), g.touch()), (Check::Reported, Check::Reported));
        assert_eq!((g.practice.diagnostic.count(), g.practice.contacts), (0, 0));
        g.back();
        g.command(Command::TryControls);
        assert!(!g.reported);
        g.practice.tab = Tab::Reach;
        let ids = (CARD..CARD + 6).chain([
            crate::ui::PREV,
            crate::ui::NEXT,
            crate::ui::BACK,
            crate::ui::ACCEPT,
        ]);
        for id in ids.clone() {
            g.pointer(id, false);
        }
        assert_eq!(g.touch(), Check::Detected);
        for id in ids {
            g.pointer(id, true);
        }
        assert_eq!(g.touch(), Check::Passed);
        g.back();
        assert_eq!(g.step, Step::Controls);
        assert_eq!(g.touch(), Check::Passed);
        assert_eq!(g.pad(), Check::Detected);
    }

    #[test]
    fn cancelled_checks_drop_late_responses_and_transient_phrases() {
        let mut g = Guide::default();
        g.command(Command::Check);
        assert_eq!(g.back(), Effect::Cancel);
        assert_eq!(g.scanned(Some(Equipment::default())), Effect::None);
        assert_eq!(g.step, Step::Welcome);
        g.step = Step::Sound;
        for c in [Command::Listen, Command::Play, Command::Link] {
            g.command(c);
            assert_eq!(g.commands(), [Command::Stop]);
            assert_eq!(g.back(), Effect::Cancel);
            assert_eq!(g.linked(Ok(())), Effect::None);
            assert_eq!(g.spoken(true), Effect::None);
            assert_eq!(g.heard(Ok("ejemplo".into())), Effect::None);
            assert_eq!((g.sound, g.link), (Sound::Idle, None));
        }
        g.command(Command::Listen);
        g.heard(Ok("Hola".into()));
        assert_eq!(g.phrase, "Hola");
        assert_eq!(g.selected(), Some(Command::No));
        assert_eq!(g.microphone, Check::Pending);
        g.command(Command::Yes);
        assert_eq!(g.microphone, Check::Passed);
        assert!(g.phrase.is_empty());
        g.command(Command::Play);
        g.spoken(true);
        assert_eq!(g.speaker, Check::Pending);
        g.command(Command::No);
        assert_eq!(g.speaker, Check::Attention);
        g.command(Command::Listen);
        g.heard(Ok("invisible\u{202e}".into()));
        assert_eq!(g.microphone, Check::Attention);
        assert!(g.phrase.is_empty());
    }

    #[test]
    fn complete_guide_keeps_real_gesture_counts_until_the_controller_changes() {
        let mut g = started();
        g.command(Command::Next);
        g.command(Command::TryControls);
        g.practice.tab = Tab::Reach;
        for id in (CARD..CARD + 6).chain([
            crate::ui::PREV,
            crate::ui::NEXT,
            crate::ui::BACK,
            crate::ui::ACCEPT,
        ]) {
            g.pointer(id, true);
        }
        g.practice.tab = Tab::Pad;
        let neutral = Sample::default();
        let mut samples: Vec<_> = [
            0x1000, 0x2000, 0x4000, 0x8000, 0x100, 0x200, 1, 2, 4, 8, 0x20, 0x10, 0x40, 0x80,
        ]
        .into_iter()
        .map(|buttons| Sample { buttons, ..neutral })
        .collect();
        samples.extend([Sample { lt: 255, ..neutral }, Sample { rt: 255, ..neutral }]);
        for axis in [-30_000, 30_000] {
            samples.extend([
                Sample { x: axis, ..neutral },
                Sample { y: axis, ..neutral },
                Sample {
                    rx: axis,
                    ..neutral
                },
                Sample {
                    ry: axis,
                    ..neutral
                },
            ]);
        }
        let mut t = 0;
        for s in samples {
            // Some real controls switch tabs. Return to Pad by touch, never
            // by editing the diagnostic counters.
            if g.practice.tab != Tab::Pad {
                g.pointer(crate::ui::TAB, true);
            }
            for item in [neutral, neutral, s, neutral] {
                g.poll(t, [Some(item), None, None, None]);
                t += 130;
            }
        }
        assert_eq!(g.practice.diagnostic.count(), 24);
        assert_eq!((g.pad(), g.touch()), (Check::Passed, Check::Passed));
        g.back();
        g.poll(t, [Some(neutral), None, None, None]);
        assert_eq!(g.pad(), Check::Passed);
        g.command(Command::Next);
        g.command(Command::Next);
        assert_eq!(g.step, Step::Summary);
        assert_eq!(g.touch(), Check::Passed);
        g.poll(t + 10, [None, Some(neutral), None, None]);
        assert_ne!(g.pad(), Check::Passed);
        assert_eq!(g.practice.diagnostic.count(), 0);
        assert_eq!(g.touch(), Check::Passed);
    }

    #[test]
    fn unplug_blur_and_held_confirm_do_not_trigger_a_voice_test() {
        for scenario in 0..4 {
            let mut g = started();
            g.command(Command::Next);
            g.command(Command::Next);
            g.act(Action::Down);
            assert_eq!(g.selected(), Some(Command::Listen));
            let idle = Sample::default();
            let pressed = Sample {
                buttons: 0x1000,
                ..idle
            };
            let pads = |s| [Some(s), None, None, None];
            g.poll(0, pads(idle));
            g.poll(130, pads(idle));
            g.poll(160, pads(pressed));
            match scenario {
                0 => g.rearm(),
                1 => g.reset_device(),
                2 => {
                    g.poll(190, [None; 4]);
                }
                _ => {
                    g.poll(190, [None, Some(pressed), None, None]);
                }
            }
            assert_ne!(g.poll(210, pads(idle)), Effect::Listen);
            assert_eq!(g.sound, Sound::Idle);
            g.poll(350, pads(idle));
            g.poll(490, pads(idle));
            g.poll(510, pads(pressed));
            assert_eq!(g.poll(560, pads(idle)), Effect::Listen);
            assert_eq!(g.back(), Effect::Cancel);
            g.poll(580, pads(pressed));
            g.poll(605, pads(idle));
            assert_eq!(g.step, Step::Sound);
            assert_eq!(g.sound, Sound::Idle);
        }
    }

    #[test]
    fn reporting_previous_practice_never_selects_the_reused_audio_button() {
        for touch in [false, true] {
            let mut guide = started();
            guide.command(Command::Next);
            let button = CARD + 2;
            assert!(guide.focus(button));
            assert_eq!(guide.selected(), Some(Command::Remember));
            assert_eq!(guide.pointer(button, touch), Effect::Refresh);
            assert_eq!(guide.step, Step::Sound);
            assert_eq!(guide.commands()[button - CARD], Command::Play);
            assert_eq!(guide.selected(), Some(Command::Next));
            assert_eq!(guide.act(Action::Confirm), Effect::Refresh);
            assert_eq!(guide.step, Step::Summary);
            assert_eq!(guide.sound, Sound::Idle);
            assert_eq!(guide.speaker, Check::Pending);
            assert_eq!(guide.microphone, Check::Pending);
            assert_eq!(guide.pad(), Check::Reported);
            assert_eq!(guide.touch(), Check::Reported);
            assert!(guide.link.is_none());
        }
    }

    #[test]
    fn tab_then_arrow_or_pad_move_one_selection_and_leave_voice_explicit() {
        let mut g = started();
        g.command(Command::Next);
        g.command(Command::Next);
        assert_eq!(g.step, Step::Sound);
        assert!(g.focus(CARD + 1));
        assert_eq!(g.selected(), Some(Command::Listen));
        assert_eq!(g.sound, Sound::Idle);
        for id in [0, CARD - 1, CARD + g.commands().len(), usize::MAX] {
            assert!(!g.focus(id));
        }
        assert_eq!(g.act(Action::Left), Effect::Refresh);
        assert_eq!(g.selected(), Some(Command::Next));
        assert_eq!(g.act(Action::Confirm), Effect::Refresh);
        assert_eq!(g.step, Step::Summary);
        assert_eq!(g.selected(), Some(Command::Finish));
        assert!(g.link.is_none());
        assert_eq!(g.microphone, Check::Pending);
        assert_eq!(g.speaker, Check::Pending);
    }

    #[test]
    fn every_screen_escapes_and_guided_navigation_never_credits_the_pad() {
        for step in Step::ALL {
            let mut g = Guide {
                step,
                ..Default::default()
            };
            for i in 0..g.commands().len() {
                assert_eq!(g.selected(), Some(g.commands()[i]));
                g.act(Action::Down);
            }
            assert_eq!(g.selected, 0);
            g.act(Action::Up);
            g.act(Action::Right);
            assert_eq!(g.selected, 0);
            assert_eq!(g.pointer(usize::MAX, true), Effect::None);
            assert_eq!(g.practice.diagnostic.count(), 0);
            for _ in 0..5 {
                if g.back() == Effect::Leave(Command::Later) {
                    break;
                }
            }
            assert_eq!(g.step, Step::Welcome);
        }
    }
}
