//! Foreground-only XInput navigation. The host owns focus and device polling.

// A sampled release is only meaningful if the input stream stayed continuous.
// A long hold with fresh samples remains valid. A stall requires rearming.
const MAX_SAMPLE_GAP_MS: u64 = 400;
const NEUTRAL_MS: u64 = 120;
const INITIAL_REPEAT_MS: u64 = 350;
const REPEAT_MS: u64 = 90;
const STICK_ON: i32 = 16_000;
const STICK_OFF: i32 = 10_000;
const AXIS_MARGIN: i32 = 4_096;
const TRIGGER_REST: u8 = 30;
const TRIGGER_PRESS: u8 = 160;
const DPAD: u16 = 0x000f;
const LB: u16 = 0x0100;
const RB: u16 = 0x0200;
const A: u16 = 0x1000;
const B: u16 = 0x2000;
const X: u16 = 0x4000;
const Y: u16 = 0x8000;
const R3: u16 = 0x0080;
const VOICE_HOLD_MS: u64 = 650;
const VOICE_LIMIT_MS: u64 = 3_000;

/// Only independent, reversible pairs can be reassigned. Confirm, Back,
/// directions and the system buttons keep their meanings.
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub struct Profile {
    pub zone: Zone,
    pub pace: Pace,
    pub swap_xy: bool,
    pub swap_banks: bool,
}

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Zone {
    #[default]
    Normal,
    Wide,
    Precise,
}
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Pace {
    #[default]
    Normal,
    Slow,
    Fast,
    Single,
}

impl Profile {
    /// Scale both axes equally, including the hysteresis band. Keep raw
    /// values for diagnostics and never modify the device or another app.
    pub fn calibrated(self, mut pad: Sample) -> Sample {
        let (off, on) = match self.zone {
            Zone::Normal => return pad,
            Zone::Wide => (13_000, 20_000),
            Zone::Precise => (8_000, 13_000),
        };
        let peak = i32::from(pad.x).abs().max(i32::from(pad.y).abs());
        if peak > 0 {
            let scaled = if peak <= off {
                peak * STICK_OFF / off
            } else if peak < on {
                STICK_OFF + ((peak - off) * (STICK_ON - STICK_OFF) / (on - off)).max(1)
            } else {
                STICK_ON + (peak - on) * (32768 - STICK_ON) / (32768 - on)
            };
            let axis = |v| (i32::from(v) * scaled / peak).clamp(-32768, 32767) as i16;
            (pad.x, pad.y) = (axis(pad.x), axis(pad.y));
        }
        pad
    }

    pub fn mapped(self, action: Action) -> Action {
        use Action::*;
        match action {
            Context if self.swap_xy => Help,
            Help if self.swap_xy => Context,
            PrevTab if self.swap_banks => PrevPage,
            NextTab if self.swap_banks => NextPage,
            PrevPage if self.swap_banks => PrevTab,
            NextPage if self.swap_banks => NextTab,
            _ => action,
        }
    }

    pub fn hint(self, key: &'static str) -> &'static str {
        match key {
            "X" if self.swap_xy => "Y",
            "Y" if self.swap_xy => "X",
            "LB RB" if self.swap_banks => "LT RT",
            "LT RT" if self.swap_banks => "LB RB",
            _ => key,
        }
    }

    /// Text entry, audio review and the exit path always retain their keys.
    pub fn reserved(self) -> Self {
        Self {
            swap_xy: false,
            swap_banks: false,
            ..self
        }
    }
}

/// Probe only when the owning window is in the foreground.
#[cfg(windows)]
pub fn read_pad(selected_pad: Option<usize>) -> [Option<Sample>; 4] {
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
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

#[derive(Default, Copy, Clone, Debug)]
pub struct Sample {
    pub buttons: u16,
    pub x: i16,
    pub y: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: u8,
    pub rt: u8,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Action {
    Left,
    Right,
    Up,
    Down,
    Confirm,
    Back,
    PrevTab,
    NextTab,
    PrevPage,
    NextPage,
    Context,
    Help,
}

impl Sample {
    fn sticks_idle(self) -> bool {
        self.x.unsigned_abs() <= STICK_OFF as u16
            && self.y.unsigned_abs() <= STICK_OFF as u16
            && self.rx.unsigned_abs() <= 9_000
            && self.ry.unsigned_abs() <= 9_000
    }

    fn analog_idle(self) -> bool {
        self.sticks_idle() && self.lt <= TRIGGER_REST && self.rt <= TRIGGER_REST
    }

    pub fn held_control(self) -> Option<&'static str> {
        if self.buttons != 0 {
            return Some(match self.buttons {
                A => "A",
                B => "B",
                X => "X",
                Y => "Y",
                LB => "LB",
                RB => "RB",
                1..=15 => "la cruceta",
                0x40 => "L3",
                0x80 => "R3",
                _ => "los botones",
            });
        }
        if self.lt > TRIGGER_REST {
            return Some("LT");
        }
        if self.rt > TRIGGER_REST {
            return Some("RT");
        }
        if self.x.unsigned_abs() > STICK_OFF as u16 || self.y.unsigned_abs() > STICK_OFF as u16 {
            return Some("el stick izq.");
        }
        (!self.sticks_idle()).then_some("el stick der.")
    }

    fn idle(self) -> bool {
        self.buttons == 0 && self.analog_idle()
    }

    fn button(self) -> Option<Action> {
        if !self.analog_idle() {
            return None;
        }
        // Match the whole mask. A chord must never be treated as an isolated A/B.
        match self.buttons {
            A => Some(Action::Confirm),
            B => Some(Action::Back),
            X => Some(Action::Context),
            Y => Some(Action::Help),
            LB => Some(Action::PrevTab),
            RB => Some(Action::NextTab),
            _ => None,
        }
    }

    fn direction(self, previous: Option<Action>) -> Option<Action> {
        use Action::{Down, Left, Right, Up};
        if self.buttons != 0 {
            return match self.buttons {
                1 => Some(Up),
                2 => Some(Down),
                4 => Some(Left),
                8 => Some(Right),
                _ => None,
            };
        }
        // Widen before taking the absolute value. Full left is -32768.
        let (x, y) = (i32::from(self.x), i32::from(self.y));
        let peak = x.abs().max(y.abs());
        let retained = match previous {
            Some(Left) => -x,
            Some(Right) => x,
            Some(Up) => y,
            Some(Down) => -y,
            _ => 0,
        };
        if retained > STICK_OFF && peak - retained <= AXIS_MARGIN {
            return previous;
        }
        if peak < STICK_ON {
            return None;
        }
        if x.abs() >= y.abs() {
            Some(if x < 0 { Left } else { Right })
        } else {
            Some(if y < 0 { Down } else { Up })
        }
    }
}

pub const CHECKS: [&str; 24] = [
    "A",
    "B",
    "X",
    "Y",
    "LB",
    "RB",
    "LT",
    "RT",
    "Cruceta ↑",
    "Cruceta ↓",
    "Cruceta ←",
    "Cruceta →",
    "Vista",
    "Menú",
    "L3",
    "R3",
    "Izq. ↑",
    "Izq. ↓",
    "Izq. ←",
    "Izq. →",
    "Der. ↑",
    "Der. ↓",
    "Der. ←",
    "Der. →",
];

/// One isolated excursion and a return to neutral, on the same slot and
/// without losing the input stream. No keyboard or pointer path records it.
#[derive(Default, Debug)]
pub struct Diagnostic {
    slot: Option<usize>,
    last: Option<u64>,
    idle_since: Option<u64>,
    armed: bool,
    pending: Option<usize>,
    seen: u32,
    back_since: Option<u64>,
    pub held: Option<&'static str>,
    pub recent: Option<usize>,
    pub peaks: [u8; 2],
}

impl Diagnostic {
    pub fn slot(&self) -> Option<usize> {
        self.slot
    }
    pub fn count(&self) -> u32 {
        self.seen.count_ones()
    }
    pub fn passed(&self, i: usize) -> bool {
        i < CHECKS.len() && self.seen & (1 << i) != 0
    }
    pub fn next(&self) -> Option<usize> {
        (0..CHECKS.len()).find(|&i| !self.passed(i))
    }
    pub fn long_back(&self, now: u64) -> bool {
        self.back_since
            .is_some_and(|t| now.saturating_sub(t) >= 1200)
    }

    /// Proof for every affected pair. Direction, cancellation and acceptance
    /// are never remapped. Resetting to defaults always remains available.
    pub fn required(&self, before: Profile, after: Profile) -> Option<usize> {
        // Rolling a single field back to its factory value must work even
        // with no controller connected. Every new mapping still needs proof.
        let changed_axis = (before.zone != after.zone && after.zone != Zone::default())
            || (before.pace != after.pace && after.pace != Pace::default());
        let changed_xy = before.swap_xy != after.swap_xy && after.swap_xy;
        let changed_banks = before.swap_banks != after.swap_banks && after.swap_banks;
        if !(changed_axis || changed_xy || changed_banks) {
            return None;
        }
        let mut needed = 1u32;
        if changed_axis {
            needed |= (1 << 16) | (1 << 17);
        }
        if changed_xy {
            needed |= 0b1100;
        }
        if changed_banks {
            needed |= 0b1111_0000;
        }
        (0..CHECKS.len()).find(|&i| needed & (1 << i) != 0 && !self.passed(i))
    }

    fn classify(pad: Sample) -> Result<Option<usize>, ()> {
        if pad.buttons != 0 {
            if !pad.analog_idle() {
                return Err(());
            }
            return [A, B, X, Y, LB, RB, 0, 0, 1, 2, 4, 8, 0x20, 0x10, 0x40, 0x80]
                .iter()
                .position(|&b| b == pad.buttons)
                .map(Some)
                .ok_or(());
        }
        if pad.lt > TRIGGER_REST || pad.rt > TRIGGER_REST {
            if !pad.sticks_idle() || pad.lt.min(pad.rt) > TRIGGER_REST {
                return Err(());
            }
            return Ok(
                (pad.lt.max(pad.rt) >= TRIGGER_PRESS).then_some(if pad.lt > pad.rt {
                    6
                } else {
                    7
                }),
            );
        }
        let peak = |x: i16, y: i16| x.unsigned_abs().max(y.unsigned_abs());
        let left = peak(pad.x, pad.y) > STICK_OFF as u16;
        let right = peak(pad.rx, pad.ry) > 9000;
        if left && right {
            return Err(());
        }
        let (x, y, base) = if left {
            (pad.x, pad.y, 16)
        } else {
            (pad.rx, pad.ry, 20)
        };
        let (x, y) = (i32::from(x), i32::from(y));
        if x.abs().max(y.abs()) < STICK_ON {
            return Ok(None);
        }
        if x.abs().min(y.abs()) > STICK_OFF {
            return Err(());
        }
        Ok(Some(
            base + if y.abs() > x.abs() {
                usize::from(y < 0)
            } else {
                2 + usize::from(x > 0)
            },
        ))
    }

    pub fn sample(&mut self, time: u64, slot: Option<usize>, raw: Sample, profile: Profile) {
        if slot != self.slot || slot.is_none() {
            *self = Self {
                slot,
                ..Self::default()
            };
        }
        if slot.is_none() {
            return;
        }
        if self
            .last
            .is_none_or(|t| time.checked_sub(t).is_none_or(|d| d >= MAX_SAMPLE_GAP_MS))
        {
            (self.pending, self.armed, self.idle_since, self.back_since) =
                (None, false, None, None);
        }
        self.last = Some(time);
        let pad = profile.calibrated(raw);
        self.held = pad.held_control();
        if pad.idle() {
            if self.armed
                && let Some(i) = self.pending.take()
            {
                self.seen |= 1 << i;
                self.recent = Some(i);
                self.armed = false;
            }
            self.back_since = None;
            self.armed |= time.saturating_sub(*self.idle_since.get_or_insert(time)) >= NEUTRAL_MS;
        } else {
            self.idle_since = None;
            if !self.armed {
                return;
            }
            let current = Self::classify(pad);
            match current {
                Ok(Some(i)) if self.pending.is_none_or(|p| p == i) => {
                    self.pending = Some(i);
                    if i == 1 {
                        self.back_since.get_or_insert(time);
                    }
                }
                Ok(None) => {}
                _ => {
                    self.pending = None;
                    self.armed = false;
                    self.back_since = None;
                }
            }
        }
        for (i, (x, y)) in [(raw.x, raw.y), (raw.rx, raw.ry)].into_iter().enumerate() {
            let value = x.unsigned_abs().max(y.unsigned_abs());
            self.peaks[i] = self.peaks[i].max((u32::from(value) * 100 / 32767).min(100) as u8);
        }
    }
}

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Waiting,
    NeutralSince(u64),
    Idle,
    PendingRelease(Action),
    VoiceSince(u64),
    Squeezing(Action),
    UntilIdle,
    Moving {
        action: Action,
        next_ms: u64,
    },
}

/// The microphone gesture is not a navigation action. It cannot be
/// synthesized by keyboard navigation, remapped buttons or a page command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Press {
    Navigate(Action),
    Speak,
}

#[derive(Default)]
pub struct Input {
    profile: Profile,
    slot: Option<usize>,
    state: State,
    sampled_at: Option<u64>,
}

impl Input {
    pub fn configure(&mut self, profile: Profile) {
        if self.profile != profile {
            self.profile = profile;
            self.rearm();
        }
    }

    /// Cancel pending releases and repeats on blur, hide, suspend or input handoff.
    pub fn reset(&mut self) {
        *self = Self {
            profile: self.profile,
            ..Self::default()
        };
    }

    /// Keep the current device pinned through touch and keyboard use.
    pub fn rearm(&mut self) {
        self.state = State::Waiting;
        self.sampled_at = None;
    }

    pub fn ready(&self) -> bool {
        !matches!(self.state, State::Waiting | State::NeutralSince(_))
    }

    pub(crate) fn holding_back(&self) -> bool {
        matches!(self.state, State::PendingRelease(Action::Back))
    }

    /// Zero-based XInput index, including while waiting for neutral.
    pub fn slot(&self) -> Option<usize> {
        self.slot
    }

    // A squeeze may take several frames. A chord or a switch to the
    // other trigger invalidates the entire gesture until both are released.
    fn trigger(&mut self, pad: Sample, previous: Option<Action>) -> Option<Action> {
        self.state = State::UntilIdle;
        if pad.buttons != 0 || !pad.sticks_idle() {
            return None;
        }
        let (action, pressure) = match (pad.lt > TRIGGER_REST, pad.rt > TRIGGER_REST) {
            (true, false) => (Action::PrevPage, pad.lt),
            (false, true) => (Action::NextPage, pad.rt),
            _ => return None,
        };
        if previous.is_some_and(|p| p != action) {
            return None;
        }
        if pressure < TRIGGER_PRESS {
            self.state = State::Squeezing(action);
            return None;
        }
        Some(action)
    }

    /// Use a monotonic clock. Start sampling only after the opening chord is up.
    pub fn poll(&mut self, now_ms: u64, pads: [Option<Sample>; 4]) -> Option<Action> {
        match self.poll_panel(now_ms, pads, false)? {
            Press::Navigate(action) => Some(action),
            Press::Speak => None,
        }
    }

    /// Only the active main panel can opt in. A long isolated click must
    /// begin after neutral and finish on the same controller. Never open
    /// the microphone while the button is still down or stuck.
    pub fn poll_panel(
        &mut self,
        now_ms: u64,
        pads: [Option<Sample>; 4],
        allow_voice: bool,
    ) -> Option<Press> {
        let profile = self.profile;
        let nav = |action| Press::Navigate(profile.mapped(action));
        if self.sampled_at.is_some_and(|last| {
            now_ms
                .checked_sub(last)
                .is_none_or(|elapsed| elapsed >= MAX_SAMPLE_GAP_MS)
        }) {
            self.rearm();
        }
        self.sampled_at = Some(now_ms);
        if self.slot.is_none_or(|i| pads[i].is_none()) {
            // A new connection must never complete the previous device's gesture.
            self.slot = pads.iter().position(Option::is_some);
            self.state = State::Waiting;
        }
        let pad = self.profile.calibrated(pads[self.slot?]?);
        if !self.ready() {
            self.state = match (self.state, pad.idle()) {
                (_, false) => State::Waiting,
                (State::NeutralSince(start), true)
                    if now_ms.saturating_sub(start) >= NEUTRAL_MS =>
                {
                    State::Idle
                }
                (State::NeutralSince(start), true) => State::NeutralSince(start),
                _ => State::NeutralSince(now_ms),
            };
            return None;
        }

        match self.state {
            State::VoiceSince(since) => {
                let elapsed = now_ms.saturating_sub(since);
                if pad.idle() {
                    self.state = State::Idle;
                    if allow_voice && (VOICE_HOLD_MS..=VOICE_LIMIT_MS).contains(&elapsed) {
                        self.rearm();
                        return Some(Press::Speak);
                    }
                } else if !allow_voice
                    || elapsed >= VOICE_LIMIT_MS
                    || pad.buttons != R3
                    || !pad.analog_idle()
                {
                    self.state = State::UntilIdle;
                }
                return None;
            }
            State::PendingRelease(action) => {
                if pad.idle() {
                    self.state = State::Idle;
                    return Some(nav(action));
                }
                if pad.button() != Some(action) {
                    self.state = State::UntilIdle;
                }
                return None;
            }
            State::Squeezing(side) => {
                if pad.idle() {
                    self.state = State::Idle;
                    return None;
                }
                return self.trigger(pad, Some(side)).map(nav);
            }
            State::UntilIdle => {
                if pad.idle() {
                    self.state = State::Idle;
                }
                return None;
            }
            _ => {}
        }

        if pad.lt > TRIGGER_REST || pad.rt > TRIGGER_REST {
            return self.trigger(pad, None).map(nav);
        }
        if pad.buttons & !DPAD != 0 {
            if allow_voice
                && matches!(self.state, State::Idle)
                && pad.buttons == R3
                && pad.analog_idle()
            {
                self.state = State::VoiceSince(now_ms);
                return None;
            }
            self.state = State::UntilIdle;
            // Do not turn a mixed direction + face-button chord into a later tap.
            let action = pad.button()?;
            if matches!(action, Action::Confirm | Action::Back) {
                self.state = State::PendingRelease(action);
                return None;
            }
            return Some(nav(action));
        }

        let previous = match self.state {
            State::Moving { action, .. } => Some(action),
            _ => None,
        };
        let Some(action) = pad.direction(previous) else {
            self.state = State::Idle;
            return None;
        };
        let delay = match self.state {
            State::Moving {
                action: held,
                next_ms,
            } if held == action => {
                if now_ms < next_ms {
                    return None;
                }
                match self.profile.pace {
                    Pace::Normal => REPEAT_MS,
                    Pace::Slow => 155,
                    Pace::Fast => 68,
                    Pace::Single => return None,
                }
            }
            _ => match self.profile.pace {
                Pace::Slow => 500,
                Pace::Fast => 275,
                _ => INITIAL_REPEAT_MS,
            },
        };
        // No backlog of missed repetitions after a slow frame.
        self.state = State::Moving {
            action,
            next_ms: now_ms.saturating_add(delay),
        };
        Some(nav(action))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    #[test]
    fn profiles_bijectively_map_only_the_unreserved_pairs() {
        let actions = [
            Left, Right, Up, Down, Confirm, Back, PrevTab, NextTab, PrevPage, NextPage, Help,
            Context,
        ];
        for swap_xy in [false, true] {
            for swap_banks in [false, true] {
                let p = Profile {
                    swap_xy,
                    swap_banks,
                    ..Default::default()
                };
                for a in actions {
                    let mapped = p.mapped(a);
                    assert_eq!(p.mapped(mapped), a);
                    assert_eq!(p.reserved().mapped(a), a);
                    if matches!(a, Left | Right | Up | Down | Confirm | Back) {
                        assert_eq!(mapped, a);
                    }
                }
                assert_eq!(p.hint("X"), if swap_xy { "Y" } else { "X" });
                assert_eq!(p.hint("LT RT"), if swap_banks { "LB RB" } else { "LT RT" });
            }
        }
    }

    #[test]
    fn zones_keep_their_edges_and_reconfiguration_discards_a_held_confirm() {
        for (zone, low, high) in [
            (Zone::Normal, 10_000, 16_000),
            (Zone::Wide, 13_000, 20_000),
            (Zone::Precise, 8_000, 13_000),
        ] {
            let p = Profile {
                zone,
                ..Default::default()
            };
            for x in [
                i16::MIN,
                -high,
                1 - high,
                -low,
                0,
                low,
                high - 1,
                high,
                i16::MAX,
            ] {
                let raw = Sample {
                    x,
                    ..Default::default()
                };
                let scaled = p.calibrated(raw);
                assert_eq!(scaled.idle(), x.unsigned_abs() <= low as u16);
                assert_eq!(
                    scaled.direction(None).is_some(),
                    x.unsigned_abs() >= high as u16
                );
            }
        }
        let mut input = Input::default();
        let pads = |buttons| {
            [
                Some(Sample {
                    buttons,
                    ..Default::default()
                }),
                None,
                None,
                None,
            ]
        };
        input.poll(0, pads(0));
        input.poll(120, pads(0));
        input.poll(150, pads(A));
        input.configure(Profile {
            pace: Pace::Single,
            ..Default::default()
        });
        assert_eq!(input.poll(200, pads(0)), None);
        input.poll(321, pads(0));
        assert_eq!(input.poll(350, pads(1)), Some(Up));
        for t in (400..2000).step_by(50) {
            assert_eq!(input.poll(t, pads(1)), None);
        }
    }

    #[test]
    fn diagnostic_requires_one_device_release_and_neutral_for_all_twenty_four() {
        let mut d = Diagnostic::default();
        let p = Profile::default();
        let rest = Sample::default();
        let mut t = 0;
        d.sample(t, Some(0), rest, p);
        for (i, key) in [
            A, B, X, Y, LB, RB, 0, 0, 1, 2, 4, 8, 0x20, 0x10, 0x40, 0x80, 0, 0, 0, 0, 0, 0, 0, 0,
        ]
        .into_iter()
        .enumerate()
        {
            let mut raw = Sample {
                buttons: key,
                ..rest
            };
            match i {
                6 => raw.lt = 255,
                7 => raw.rt = 255,
                16..=23 => {
                    let [x, y] = [[0, 25000], [0, -25000], [-25000, 0], [25000, 0]][i % 4];
                    if i < 20 {
                        (raw.x, raw.y) = (x, y);
                    } else {
                        (raw.rx, raw.ry) = (x, y);
                    }
                }
                _ => {}
            }
            t += 150;
            d.sample(t, Some(0), rest, p);
            d.sample(t + 20, Some(0), raw, p);
            assert!(!d.passed(i));
            d.sample(t + 40, Some(0), rest, p);
            assert!(d.passed(i), "{i}");
            t += 40;
        }
        assert_eq!(d.count(), 24);
        assert_eq!(d.next(), None);
        d.sample(t + 20, Some(1), rest, p);
        assert_eq!(d.count(), 0);
    }

    #[test]
    fn trigger_chords_stalls_and_held_start_do_not_verify_a_profile() {
        let mut d = Diagnostic::default();
        let mut t = 0;
        let p = Profile {
            swap_xy: true,
            ..Default::default()
        };
        for (delay, buttons) in [
            (0, A),
            (1, 0),
            (130, 0),
            (1, X | Y),
            (1, 0),
            (140, 0),
            (1, X),
            (500, 0),
        ] {
            t += delay;
            d.sample(
                t,
                Some(0),
                Sample {
                    buttons,
                    ..Default::default()
                },
                p,
            );
        }
        assert_eq!(d.count(), 0);
        assert_eq!(d.required(Profile::default(), p), Some(0));
        for buttons in [A, X, Y] {
            d.sample(t + 125, Some(0), Sample::default(), p);
            d.sample(
                t + 150,
                Some(0),
                Sample {
                    buttons,
                    ..Default::default()
                },
                p,
            );
            d.sample(t + 190, Some(0), Sample::default(), p);
            t += 190;
        }
        assert_eq!(d.required(Profile::default(), p), None);
        d.sample(t + 100, None, Sample::default(), p);
        assert_eq!(d.required(Profile::default(), p), Some(0));
        assert_eq!(d.required(p, Profile::default()), None);
    }

    fn key(buttons: u16) -> Sample {
        Sample {
            buttons,
            ..Sample::default()
        }
    }

    fn stick(x: i16, y: i16) -> Sample {
        Sample {
            x,
            y,
            ..Sample::default()
        }
    }

    fn pad(sample: Sample) -> [Option<Sample>; 4] {
        [Some(sample), None, None, None]
    }

    fn armed() -> Input {
        let mut input = Input::default();
        assert_eq!(input.poll(0, pad(key(0))), None);
        assert_eq!(input.poll(120, pad(key(0))), None);
        assert!(input.ready());
        input
    }

    #[test]
    fn only_a_deliberate_isolated_r3_hold_can_request_voice_on_release() {
        for mask in 0..=u16::MAX {
            let mut input = armed();
            for t in [250, 500, 750] {
                assert_ne!(
                    input.poll_panel(t, pad(key(mask)), true),
                    Some(Press::Speak)
                );
            }
            assert_eq!(
                input.poll_panel(900, pad(key(0)), true) == Some(Press::Speak),
                mask == R3,
                "mask {mask:#06x}",
            );
            assert_eq!(input.poll_panel(916, pad(key(0)), true), None);
        }
        for elapsed in [1, 200, 649, 650, 1000, 2999, 3000, 3001, 5000] {
            let mut input = armed();
            for t in (0..elapsed).step_by(100) {
                assert_eq!(input.poll_panel(200 + t, pad(key(R3)), true), None);
            }
            assert_eq!(
                input.poll_panel(200 + elapsed, pad(key(0)), true),
                (650..=3000).contains(&elapsed).then_some(Press::Speak)
            );
        }
    }

    #[test]
    fn a_voice_hold_never_crosses_focus_mode_slot_sample_or_chord_changes() {
        for interruption in 0..13 {
            let mut input = armed();
            assert_eq!(input.poll_panel(180, pad(key(R3)), true), None);
            match interruption {
                0 => input.rearm(),
                1 => input.reset(),
                2 => {
                    assert_eq!(input.poll_panel(360, pad(key(R3)), false), None);
                }
                3 => {
                    assert_eq!(input.poll_panel(360, [None; 4], true), None);
                }
                4 => {
                    assert_eq!(
                        input.poll_panel(360, [None, Some(key(R3)), None, None], true),
                        None
                    );
                }
                5 => {
                    assert_eq!(input.poll_panel(360, pad(key(R3 | A)), true), None);
                }
                6 => {
                    assert_eq!(
                        input.poll_panel(360, pad(Sample { rt: 31, ..key(R3) }), true),
                        None
                    );
                }
                7 => {
                    assert_eq!(
                        input.poll_panel(
                            360,
                            pad(Sample {
                                rx: -9700,
                                ..key(R3)
                            }),
                            true
                        ),
                        None
                    );
                }
                8 => {
                    assert_eq!(
                        input.poll_panel(
                            360,
                            pad(Sample {
                                y: i16::MIN,
                                ..key(R3)
                            }),
                            true
                        ),
                        None
                    );
                }
                9 => {
                    assert_eq!(input.poll_panel(179, pad(key(R3)), true), None);
                }
                10 => {
                    assert_eq!(input.poll(360, pad(key(R3))), None);
                }
                11 => input.configure(Profile {
                    swap_xy: true,
                    ..Default::default()
                }),
                _ => {} // A sample gap alone invalidates the release.
            }
            for t in [580, 820] {
                assert_eq!(input.poll_panel(t, pad(key(R3)), true), None);
            }
            assert_eq!(
                input.poll_panel(900, pad(key(0)), true),
                None,
                "case {interruption}"
            );
        }
        // Do not turn a held button at activation into a command.
        let mut input = armed();
        assert_eq!(input.poll(200, pad(key(R3))), None);
        for t in [400, 600, 800] {
            assert_eq!(input.poll_panel(t, pad(key(R3)), true), None);
        }
        assert_eq!(input.poll_panel(1000, pad(key(0)), true), None);
    }

    #[test]
    fn only_a_single_face_button_can_confirm_or_go_back() {
        for mask in 0..=u16::MAX {
            let mut input = armed();
            let pressed = input.poll(135, pad(key(mask)));
            assert!(!matches!(pressed, Some(Confirm | Back)), "mask {mask:#06x}");
            let released = input.poll(150, pad(key(0)));
            let expected = match mask {
                A => Some(Confirm),
                B => Some(Back),
                _ => None,
            };
            assert_eq!(released, expected, "mask {mask:#06x}");
            assert_eq!(input.poll(165, pad(key(0))), None);
        }
    }

    #[test]
    fn a_held_on_open_cannot_choose_a_window() {
        let mut input = Input::default();
        for (ms, buttons) in [
            (0, A),
            (300, A),
            (400, 0),
            (519, 0),
            (520, A),
            (600, 0),
            (719, 0),
        ] {
            assert_eq!(input.poll(ms, pad(key(buttons))), None);
            assert!(!input.ready());
        }
        assert_eq!(input.poll(720, pad(key(0))), None);
        assert!(input.ready());
        assert_eq!(input.poll(750, pad(key(A))), None);
        assert_eq!(input.poll(780, pad(key(0))), Some(Confirm));
    }

    #[test]
    fn both_sticks_triggers_and_unmapped_buttons_must_settle() {
        for sample in [
            stick(-14000, 0),
            stick(0, i16::MIN),
            Sample {
                rx: 18500,
                ..key(0)
            },
            Sample {
                ry: i16::MIN,
                ..key(0)
            },
            Sample { lt: 31, ..key(0) },
            Sample { rt: 255, ..key(0) },
            key(0x20),
        ] {
            let mut input = Input::default();
            input.poll(0, pad(key(0)));
            input.poll(120, pad(sample));
            assert!(!input.ready());
            let drift = Sample {
                rx: -8500,
                ry: 800,
                lt: 14,
                ..stick(1200, -6600)
            };
            input.poll(121, pad(drift));
            assert!(!input.ready());
            input.poll(241, pad(drift));
            assert!(input.ready());
        }
    }

    #[test]
    fn exit_buttons_only_fire_once_on_clean_release() {
        for (button, action) in [(A, Confirm), (B, Back)] {
            let mut input = armed();
            assert_eq!(input.poll(130, pad(key(button))), None);
            for t in (200..=5200).step_by(100) {
                assert_eq!(input.poll(t, pad(key(button))), None);
            }
            assert_eq!(input.poll(5220, pad(key(0))), Some(action));
            assert_eq!(input.poll(5240, pad(key(0))), None);
        }
    }

    #[test]
    fn chords_and_interrupted_releases_are_discarded() {
        for combo in [
            key(A | B),
            key(B),
            key(A | 8),
            key(0x40),
            stick(i16::MAX, 0),
            Sample { rt: 80, ..key(A) },
        ] {
            let mut input = armed();
            for (ms, sample) in [(130, key(A)), (150, combo), (160, key(B)), (180, key(0))] {
                assert_eq!(input.poll(ms, pad(sample)), None);
            }
        }
        let mut input = armed();
        for (ms, buttons) in [(130, LB | A), (150, A), (160, 0)] {
            assert_eq!(input.poll(ms, pad(key(buttons))), None);
        }
    }

    #[test]
    fn shoulders_and_face_shortcuts_fire_once_per_press() {
        for (button, action) in [(LB, PrevTab), (RB, NextTab), (X, Context), (Y, Help)] {
            let mut input = armed();
            assert_eq!(input.poll(130, pad(key(button))), Some(action));
            assert_eq!(input.poll(400, pad(key(button))), None);
            assert_eq!(input.poll(680, pad(key(button))), None);
            assert_eq!(input.poll(690, pad(key(0))), None);
            assert_eq!(input.poll(700, pad(key(button))), Some(action));
        }
    }

    #[test]
    fn directional_repeat_is_timed_and_does_not_catch_up_after_a_stall() {
        for (button, action) in [(1, Up), (2, Down), (4, Left), (8, Right)] {
            let mut input = armed();
            for (ms, fires) in [
                (130, true),
                (479, false),
                (480, true),
                (569, false),
                (570, true),
                (860, true),
                (861, false),
                (949, false),
                (950, true),
            ] {
                assert_eq!(input.poll(ms, pad(key(button))), fires.then_some(action));
            }
            assert_eq!(input.poll(960, pad(key(0))), None);
            assert_eq!(input.poll(970, pad(key(button))), Some(action));
        }
    }

    #[test]
    fn analog_direction_holds_through_small_diagonal_and_threshold_changes() {
        let mut input = armed();
        for (ms, x, y, expected) in [
            (130, 15800, 0, None),
            (140, 16000, 0, Some(Right)),
            (155, 15500, 0, None),
            (200, 15000, 17000, None),
            (490, 11000, 0, Some(Right)),
            (510, 10000, 0, None),
            (540, 11200, 0, None),
            (550, 17000, 0, Some(Right)),
            (560, 17000, 26000, Some(Up)),
            (590, i16::MIN, 0, Some(Left)),
            (620, 0, i16::MIN, Some(Down)),
        ] {
            assert_eq!(input.poll(ms, pad(stick(x, y))), expected, "{ms}");
        }
    }

    #[test]
    fn a_lower_index_does_not_steal_the_current_device() {
        let mut input = Input::default();
        let mut pads = [None, None, None, Some(key(0))];
        input.poll(0, pads);
        input.poll(120, pads);
        pads[0] = Some(key(X));
        assert_eq!(input.poll(150, pads), None);
        assert_eq!(input.slot(), Some(3));
        pads[3] = Some(key(B));
        assert_eq!(input.poll(170, pads), None);
        pads[3] = None;
        pads[0] = Some(key(0));
        assert_eq!(input.poll(190, pads), None);
        assert_eq!(input.slot(), Some(0));
        assert!(!input.ready());
        input.poll(310, pads);
        assert!(input.ready());
    }

    #[test]
    fn unplug_and_focus_loss_cancel_releases_and_repeat_timers() {
        for button in [A, B, 8] {
            for disconnect in [true, false] {
                let mut input = armed();
                input.poll(150, pad(key(button)));
                if disconnect {
                    assert_eq!(input.poll(160, [None; 4]), None);
                } else {
                    input.reset();
                }
                assert_eq!(input.slot(), None);
                assert!(!input.ready());
                assert_eq!(input.poll(500, pad(key(button))), None);
                assert_eq!(input.poll(550, pad(key(0))), None);
                assert!(!input.ready());
                assert_eq!(input.poll(670, pad(key(0))), None);
                assert!(input.ready());
            }
        }
    }

    #[test]
    fn sample_gap_discards_a_release_and_requires_continuous_neutral() {
        for button in [A, B, 8] {
            for gap in [400, 900, 600_000] {
                let mut input = armed();
                input.poll(130, pad(key(button)));
                let t = 130 + gap;
                assert_eq!(input.poll(t, pad(key(0))), None);
                assert!(!input.ready());
                assert_eq!(input.poll(t + 119, pad(key(0))), None);
                assert!(!input.ready());
                input.poll(t + 120, pad(key(0)));
                assert!(input.ready());
            }
        }
    }

    #[test]
    fn stale_direction_and_stale_neutral_do_not_count_as_fresh_samples() {
        let mut input = armed();
        assert_eq!(input.poll(150, pad(key(8))), Some(Right));
        assert_eq!(input.poll(2000, pad(key(8))), None);
        assert_eq!(input.poll(2010, pad(key(0))), None);
        input.poll(3200, pad(key(0)));
        assert!(!input.ready());
        input.poll(3320, pad(key(0)));
        assert!(input.ready());
        assert_eq!(input.poll(3400, pad(key(8))), Some(Right));
    }

    #[test]
    fn touch_does_not_hand_control_to_a_different_device() {
        let mut input = Input::default();
        let mut pads = [None, None, None, Some(key(0))];
        input.poll(0, pads);
        input.poll(120, pads);
        pads[3] = Some(key(A));
        input.poll(140, pads);
        input.rearm();
        pads[3] = Some(key(0));
        pads[0] = Some(key(0));
        assert_eq!(input.poll(150, pads), None);
        input.poll(270, pads);
        pads[0] = Some(key(Y));
        assert_eq!(input.poll(300, pads), None);
        assert_eq!(input.slot(), Some(3));
    }
}

/// Captured coordinates are physical pixels. Once a finger has left the tap
/// radius that press cannot become a click again, even if it comes back.
#[derive(Clone, Copy, Debug)]
pub struct Swipe {
    origin: (i32, i32),
    at: u32,
    unit: i32,
    moved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    Tap,
    Cancel,
    Page(Action),
}

impl Swipe {
    pub fn new(x: i32, y: i32, time: u32, unit: i32) -> Self {
        Self {
            origin: (x, y),
            at: time,
            unit: unit.max(1),
            moved: false,
        }
    }
    pub fn track(&mut self, x: i32, y: i32) -> bool {
        let (dx, dy) = (x - self.origin.0, y - self.origin.1);
        self.moved |= dx.abs().max(dy.abs()) > (self.unit / 5).max(5);
        self.moved
    }
    pub fn release(mut self, x: i32, y: i32, time: u32) -> Release {
        if !self.track(x, y) {
            return Release::Tap;
        }
        let (dx, dy) = (x - self.origin.0, y - self.origin.1);
        let (a, b) = if dx.abs() > dy.abs() {
            (dx, dy)
        } else {
            (dy, dx)
        };
        let ms = time.wrapping_sub(self.at);
        if ms > 1800 || a.abs() * 2 < b.abs() * 3 {
            return Release::Cancel;
        }
        let far = a.abs() * 10 >= self.unit * 7;
        let flick = ms <= 180 && a.abs() * 10 >= self.unit * 4;
        if far || flick {
            Release::Page(if a < 0 {
                Action::NextPage
            } else {
                Action::PrevPage
            })
        } else {
            Release::Cancel
        }
    }
}

#[cfg(test)]
mod swipe_tests {
    use super::*;
    #[test]
    fn tap_and_drag_do_not_share_a_release() {
        let mut s = Swipe::new(0, 0, 100, 100);
        assert_eq!(s.release(1, 9, 119), Release::Tap);
        assert!(s.track(2, -23));
        assert_eq!(s.release(1, 0, 150), Release::Cancel);
        assert_eq!(s.release(-68, -55, 190), Release::Cancel);
        assert_eq!(s.release(42, 0, 490), Release::Cancel);
        assert_eq!(s.release(-122, 0, 4000), Release::Cancel);
    }
    #[test]
    fn distance_and_flicks_scale_and_time_can_wrap() {
        for u in [40, 68, 101, 135] {
            let s = Swipe::new(0, 0, u32::MAX - 80, u);
            assert_eq!(s.release(0, -u / 2, 18), Release::Page(Action::NextPage));
            assert_eq!(s.release(u, u / 4, 420), Release::Page(Action::PrevPage));
        }
    }
}

/// A single, deliberate upward stroke from the desktop's bottom handle.
/// Coordinates are physical screen pixels. Event timestamps wrap every 49 days.
#[derive(Clone, Copy)]
pub struct EdgeSwipe {
    id: u16,
    x: i32,
    y: i32,
    start: u32,
    distance: i32,
}

impl EdgeSwipe {
    pub fn new(id: u16, x: i32, y: i32, start: u32, distance: i32) -> Self {
        Self {
            id,
            x,
            y,
            start,
            distance: distance.clamp(32, 128),
        }
    }
    pub fn accepts(self, id: u16, x: i32, y: i32, time: u32) -> bool {
        let elapsed = time.wrapping_sub(self.start);
        let rise = self.y - y;
        let fast = elapsed <= 140 && rise * 3 >= self.distance * 2;
        self.id == id
            && elapsed <= 850
            && rise > (x - self.x).abs() * 2
            && (rise >= self.distance || fast)
    }
}

#[cfg(test)]
mod bottom_edge_tests {
    use super::*;
    #[test]
    fn tap_sideways_other_contact_and_stale_release_never_reveal() {
        let s = EdgeSwipe::new(1, -400, 799, 100, 60);
        for (id, x, y, t) in [
            (1, -400, 798, 124),
            (1, -390, 820, 156),
            (1, -300, 680, 200),
            (2, -400, 499, 291),
            (1, -400, 699, 990),
            (1, -400, 750, 450),
        ] {
            assert!(!s.accepts(id, x, y, t));
        }
    }
    #[test]
    fn flick_or_measured_drag_work_across_scale_and_tick_wrap() {
        for d in [32, 48, 72, 100, 128] {
            let s = EdgeSwipe::new(9, 220, 500, u32::MAX - 49, d);
            assert!(s.accepts(9, 222, 500 - d, 420));
            assert!(s.accepts(9, 219, 500 - (d * 2 + 2) / 3, 40));
        }
    }
}
