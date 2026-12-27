//! Geometry, hit testing and rendering for the optional, non-activating strip.
//! No window titles, clipboard, captures or gamepad state while the panel sleeps.
use crate::{
    canvas::{
        Face::{Medium, Semi},
        Image, Shape, measure, mix, tabular,
    },
    icons,
    layout::{Layout, Rect},
    panel::Page,
    ui::{Clock, Palette},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shortcut {
    Home,
    Open(Page),
    Favorite(usize),
    Running(usize),
    Fold,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Running {
    pub icon: Option<std::rc::Rc<Image>>,
    pub active: bool,
}

impl Shortcut {
    /// Keep a stable, spoken name for each action, including icon-only pins.
    pub fn label(self, pin: Option<&str>, folded: bool) -> String {
        match self {
            Self::Home => "Mostrar escritorio".into(),
            Self::Open(page) => page.title().into(),
            Self::Favorite(_) => pin.unwrap_or("Favorito").into(),
            Self::Running(_) => match pin.filter(|name| !name.trim().is_empty()) {
                Some(name) => format!("Cambiar a {name}"),
                None => "Cambiar de ventana".into(),
            },
            Self::Fold if folded => "Desplegar barra".into(),
            Self::Fold => "Plegar barra".into(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Status {
    pub clock: Clock,
    pub battery: Option<(u8, bool)>,
    pub signals: crate::tray::Signals,
    pub palette: Palette,
    pub folded: bool,
    pub width: i32,
    pub height: i32,
}

pub struct Strip {
    pub image: Image,
    pub targets: Vec<(Rect, Shortcut)>,
}

pub const FOCUS_MS: u64 = 145;

impl Strip {
    /// Blend just the indicators on stable hit targets. No second rendering
    /// pass over glyphs or icons, and no sliding underneath the next tap.
    pub fn focus_frame(&self, before: &Strip, elapsed: u64) -> Image {
        let mut frame = self.image.clone();
        if elapsed >= FOCUS_MS
            || self.targets != before.targets
            || (frame.w, frame.h) != (before.image.w, before.image.h)
        {
            return frame;
        }
        let remaining = (1. - elapsed as f32 / FOCUS_MS as f32).powi(3);
        let alpha = (remaining * 256.).round() as u32;
        for (r, action) in &self.targets {
            if !matches!(action, Shortcut::Running(_)) {
                continue;
            }
            for y in frame.h * 7 / 10..frame.h {
                let row = y * frame.w;
                let span = row + r.x as usize..row + r.right() as usize;
                for (pixel, &previous) in frame.px[span.clone()]
                    .iter_mut()
                    .zip(&before.image.px[span])
                {
                    *pixel = mix(*pixel, previous, alpha);
                }
            }
        }
        frame
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Shortcut> {
        if x < 0
            || y < 0
            || x >= self.image.w as i32
            || y >= self.image.h as i32
            || self.image.px[y as usize * self.image.w + x as usize] >> 24 < 128
        {
            return None;
        }
        self.targets
            .iter()
            .find(|(r, _)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
            .map(|(_, a)| *a)
    }

    /// Endpoints stay rasterized. Move whole glyphs into place without
    /// stretching text or rebuilding the strip for every animation frame.
    /// Only the settled strip accepts input.
    pub fn folding(&self, compact: &Strip, openness: f32) -> Image {
        let (full, clock) = (&self.image, &compact.image);
        let p = openness.clamp(0., 1.);
        let mut frame = Image::new(full.w as i32, full.h as i32, 0);
        let mut layer = |src: &Image, left: usize, width: usize, x: usize, fade: f32| {
            let alpha = (fade.clamp(0., 1.) * 256.).round() as u32;
            if alpha == 0 {
                return;
            }
            for (to, row) in frame
                .px
                .chunks_exact_mut(full.w)
                .zip(src.px.chunks_exact(src.w))
            {
                for (dst, &px) in to[x..].iter_mut().zip(&row[left..left + width]) {
                    if px == 0 {
                        continue;
                    }
                    let fg = mix(0, px, alpha);
                    let coverage = fg >> 24;
                    *dst = mix(*dst, 0, coverage + (coverage >> 7)).wrapping_add(fg);
                }
            }
        };
        let mut targets = self.targets.iter().peekable();
        while let Some(&(mut r, action)) = targets.next() {
            // Move the open windows together. Fading the edges separately
            // would draw seams where adjacent hit areas slide over each other.
            if matches!(action, Shortcut::Running(_)) {
                while let Some(&(next, _)) =
                    targets.next_if(|(_, action)| matches!(action, Shortcut::Running(_)))
                {
                    r.w = next.right() - r.x;
                }
            }
            let center = (full.w as f32 - r.w as f32) * 0.5;
            let x = (r.x as f32 + (center - r.x as f32) * (1. - p) * 0.18).round();
            layer(
                full,
                r.x as usize,
                r.w as usize,
                x as usize,
                (p - 0.15) / 0.74,
            );
        }
        layer(
            clock,
            0,
            clock.w,
            full.w.saturating_sub(clock.w) / 2,
            1. - p / 0.65,
        );
        frame
    }
}

fn unit(width: i32, height: i32) -> i32 {
    Layout::build(width, height, false)
        .unit
        .min(width / 9)
        .max(10)
}

/// Independent of the work area, which already excludes registered appbars.
pub fn reserved_height(width: i32, height: i32) -> i32 {
    let pill = (unit(width, height) as f32 * 0.9).round() as i32;
    pill + 2 * (pill / 10)
}

impl Status {
    pub fn draw(self, pressed: Option<Shortcut>, pins: &[(usize, std::rc::Rc<Image>)]) -> Strip {
        self.draw_with_home(pressed, pins, false)
    }

    pub fn draw_with_home(
        self,
        pressed: Option<Shortcut>,
        pins: &[(usize, std::rc::Rc<Image>)],
        home: bool,
    ) -> Strip {
        self.render(pressed, pins, home, &[])
    }

    /// The rehearsal desktop can also switch to an open window directly.
    pub fn draw_with_running(
        self,
        pressed: Option<Shortcut>,
        pins: &[(usize, std::rc::Rc<Image>)],
        running: &[Running],
    ) -> Strip {
        self.render(pressed, pins, true, running)
    }

    fn render(
        self,
        pressed: Option<Shortcut>,
        pins: &[(usize, std::rc::Rc<Image>)],
        home: bool,
        running: &[Running],
    ) -> Strip {
        use Shortcut::*;
        let p = self.palette;
        let unit = unit(self.width, self.height)
            .min(self.width / if home { 10 } else { 9 })
            .max(1);
        let u = unit as f32;
        let mut gap = (0.12 * u).round() as i32;
        let h = (0.9 * u).round() as i32;
        let time = tabular(&format!("{:02}:{:02}", self.clock.hour, self.clock.minute));
        let level = self
            .battery
            .map(|(n, _)| format!("{n}%"))
            .unwrap_or_default();
        let short = self.width < unit * 13;
        let indicators = self.width >= unit * 18;
        let folder = if short { "" } else { "Archivos" };
        let power = if short { "" } else { &level };
        let blue = if p.high { p.text } else { p.blue };
        let gold = if p.high { p.text } else { 0xffff_c25b };
        let plug = self.battery.is_some_and(|(_, charging)| charging);
        let state = match self.battery {
            Some((_, true)) if !p.high => p.green,
            Some((0..=15, false)) if !p.high => 0xffff_8e80,
            _ => p.text,
        };
        let mut buttons = vec![
            (Open(Page::Windows), icons::APP_WINDOW, p.text, ""),
            (Open(Page::Apps), icons::LAYOUT_GRID, p.text, ""),
            (Open(Page::Files), icons::FOLDER, gold, folder),
            (Open(Page::Music), icons::AUDIO_LINES, blue, ""),
            (
                Open(Page::Tray),
                if plug && !short {
                    icons::BATTERY_CHARGING
                } else {
                    icons::SLIDERS_HORIZONTAL
                },
                state,
                power,
            ),
            (Open(Page::Help), icons::CLOCK, p.dim, &time),
            (Fold, icons::CHEVRON_DOWN, p.dim, ""),
        ];
        if self.folded {
            buttons = vec![(Fold, icons::CHEVRON_UP, blue, &time)]
        } else if self.width >= unit * 16 {
            for (slot, _) in pins.iter().take(3).rev() {
                buttons.insert(2, (Favorite(*slot), icons::STAR, p.text, ""));
            }
        }
        if home && !self.folded {
            let title = if self.width >= unit * 18 {
                "Inicio"
            } else {
                ""
            };
            buttons.insert(0, (Home, icons::MONITOR, blue, title));
        }
        // Never move the controls under a finger as the battery or clock changes.
        let width = |action: Shortcut, text: &str| {
            if action == Open(Page::Tray) && !short {
                (u * if indicators { 1.88 } else { 1.04 } + measure(Semi, u * 0.28, "100%")).ceil()
                    as i32
            } else if text.is_empty() {
                h
            } else {
                (u * 1.04 + measure(Semi, u * 0.28, text)).ceil() as i32
            }
        };
        let pinned = buttons
            .iter()
            .filter(|b| matches!(b.0, Favorite(_)))
            .count() as i32;
        let gaps = buttons.len() as i32 - 1 - (pinned - 1).max(0);
        let mut w = buttons.iter().map(|b| width(b.0, b.3)).sum::<i32>() + gaps * gap;
        // Keep the existing pins and full-sized touch areas. On intermediate
        // widths the folder can give up its caption before we drop a window.
        let mut visible = 0;
        if !self.folded && !running.is_empty() {
            let wanted = running.len().min(3) as i32;
            let at = buttons
                .iter()
                .position(|b| b.0 == Open(Page::Files))
                .unwrap();
            if w + gap + wanted * h > self.width {
                w -= width(buttons[at].0, buttons[at].3) - h;
                buttons[at].3 = "";
            }
            if w + gap + h > self.width {
                // Rounding can cost a slot on narrow portrait screens. Take
                // the few missing pixels from gaps, never from touch areas.
                let content = w - gaps * gap;
                gap = ((self.width - content - h) / (gaps + 1)).max(0);
                w = content + gaps * gap;
            }
            visible = ((self.width - w - gap) / h).clamp(0, wanted);
            if visible > 0 {
                w += gap + visible * h;
                let active = running.iter().position(|entry| entry.active);
                for position in 0..visible as usize {
                    // The slot still refers to the source list, even when the
                    // foreground window displaces the last visible one.
                    let index = if position + 1 == visible as usize {
                        active.unwrap_or(position).max(position)
                    } else {
                        position
                    };
                    buttons.insert(
                        at + position,
                        (Running(index), icons::APP_WINDOW, p.text, ""),
                    );
                }
            }
        }
        let mut image = Image::new(w, h, 0);
        let mut targets = vec![];
        let mut c = image.canvas();
        let mut x = 0;
        let mut left = 0;
        for (action, icon, color, label) in buttons {
            let r = Rect::new(x, 0, width(action, label), h);
            let shape = Shape::of(r, h as f32 / 2.);
            let held = Some(action) == pressed;
            // Pinned apps and open windows have separate capsules, with a
            // full square per button inside each one.
            if left == 0 {
                left = match action {
                    Favorite(_) => pinned,
                    Running(_) => visible,
                    _ => 1,
                };
                let base = if left > 1 {
                    Shape::of(Rect { w: h * left, ..r }, h as f32 / 2.)
                } else {
                    shape
                };
                c.fill(base, p.island);
                c.stroke(
                    base,
                    (u * if p.high { 0.028 } else { 0.012 }).max(1.),
                    if p.high { p.text } else { 0x36ff_ffff },
                );
            }
            if held {
                let inset = shape.grown(-0.035 * u);
                c.fill(inset, p.button);
                c.stroke(inset, (u * 0.022).max(1.), blue);
            }
            left -= 1;
            let center = h as f32 / 2.;
            let mut cx = x as f32 + center;
            if action == Open(Page::Tray) && indicators {
                let link = self.signals.link;
                let sound = self.signals.sound;
                c.icon(
                    link.glyph(),
                    0.34 * u,
                    cx,
                    center,
                    if link.connected() { p.text } else { p.dim },
                );
                c.icon(
                    crate::tray::speaker(sound),
                    0.34 * u,
                    cx + 0.42 * u,
                    center,
                    if sound.is_some_and(|(_, muted)| muted) && !p.high {
                        p.red
                    } else {
                        p.text
                    },
                );
                cx += 0.84 * u;
            }
            let scale = if held { 0.33 } else { 0.38 };
            let window = match action {
                Running(index) => Some(&running[index]),
                _ => None,
            };
            let artwork = match action {
                Favorite(slot) => pins.iter().find(|p| p.0 == slot).map(|p| &p.1),
                _ => window.and_then(|entry| entry.icon.as_ref()),
            };
            let cy = if window.is_some() {
                center - u * 0.06
            } else {
                center
            };
            if let Some(img) = artwork {
                let d = u * if held {
                    0.45
                } else if window.is_some() {
                    0.50
                } else {
                    0.54
                };
                c.image(img, Shape::new(cx - d / 2., cy - d / 2., d, d, d * 0.18));
            } else {
                c.icon(icon, scale * u, cx, cy, color);
            }
            if let Some(entry) = window {
                // Shape conveys activation even with a monochrome system theme.
                let thick = (0.064 * u).max(2.);
                let length = if entry.active { thick * 4. } else { thick };
                let mark = Shape::new(
                    cx - length * 0.5,
                    center + u * 0.285 - thick * 0.5,
                    length,
                    thick,
                    thick * 0.5,
                );
                if entry.active && !p.high {
                    c.fill(mark.grown(0.036 * u), 0x2600_0000 | (blue & 0xff_ffff));
                }
                c.fill(mark, if entry.active { blue } else { p.dim });
            }
            if !label.is_empty() {
                let face = if action == Open(Page::Files) {
                    Medium
                } else {
                    Semi
                };
                c.text(face, u * 0.28, cx + u * 0.30, center, p.text, label);
            }
            targets.push((r, action));
            x = r.right() + if left > 0 { 0 } else { gap };
        }
        Strip { image, targets }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::DARK;

    #[test]
    fn open_windows_use_full_touch_targets_and_fold_away_at_every_size() {
        let icon = std::rc::Rc::new(Image::new(8, 8, 0xff00_aa88));
        let pins = [7, 3, 1].map(|i| (i, icon.clone()));
        let windows = [0, 1, 2, 3, 4].map(|i| Running {
            icon: (i % 2 == 0).then(|| icon.clone()),
            active: i == 4,
        });
        for (width, height) in crate::layout::SCREENS.into_iter().chain([
            (320, 900),
            (600, 1440),
            (1050, 1280),
            (1080, 1280),
        ]) {
            let status = Status {
                width,
                height,
                palette: DARK,
                clock: Clock {
                    hour: 23,
                    minute: 59,
                    ..Clock::default()
                },
                battery: Some((100, true)),
                signals: Default::default(),
                folded: false,
            };
            let full = status.draw_with_running(None, &pins, &windows);
            let regular = status.draw_with_home(None, &pins, true);
            assert!(full.image.w as i32 <= width, "{width}x{height} overflow");
            assert_eq!(full.image.h, regular.image.h);
            assert_eq!(
                full.targets.last().unwrap().0.right() as usize,
                full.image.w
            );
            let mut shown = vec![];
            let mut previous = 0;
            for &(r, action) in &full.targets {
                assert!(r.x >= previous);
                previous = r.right();
                assert_eq!(full.hit(r.x + r.w / 2, r.h / 2), Some(action));
                if let Shortcut::Running(index) = action {
                    assert_eq!(r.w, r.h);
                    assert!(r.h * 10 >= Layout::build(width, height, false).unit * 7);
                    shown.push(index);
                }
            }
            assert!((1..=3).contains(&shown.len()), "{width}x{height} {shown:?}");
            assert_eq!(shown.last(), Some(&4));
            if width >= height {
                assert_eq!(shown, [0, 1, 4], "{width}x{height}");
            }
            // Existing controls, including every pin, keep their order and IDs.
            let others: Vec<_> = full
                .targets
                .iter()
                .filter_map(|&(_, a)| (!matches!(a, Shortcut::Running(_))).then_some(a))
                .collect();
            assert!(
                others
                    .into_iter()
                    .eq(regular.targets.iter().map(|&(_, a)| a))
            );
            let folded = Status {
                folded: true,
                ..status
            }
            .draw_with_running(None, &pins, &windows);
            assert_eq!(folded.targets.len(), 1);
            assert_eq!(folded.targets[0].1, Shortcut::Fold);
            assert_eq!(full.folding(&folded, 1.), full.image);
            let first = full.folding(&folded, 0.);
            let left = (first.w - folded.image.w) / 2;
            for (row, clock) in first
                .px
                .chunks_exact(first.w)
                .zip(folded.image.px.chunks_exact(folded.image.w))
            {
                assert_eq!(&row[left..left + clock.len()], clock);
                assert!(
                    row[..left]
                        .iter()
                        .chain(&row[left + clock.len()..])
                        .all(|&p| p == 0)
                );
            }
        }
    }

    #[test]
    fn signal_changes_preserve_the_tray_shortcut_across_screen_sizes() {
        for (width, height) in crate::layout::SCREENS {
            let status = Status {
                width,
                height,
                palette: DARK,
                clock: Clock::default(),
                battery: Some((45, false)),
                signals: Default::default(),
                folded: false,
            };
            let connected = Status {
                signals: crate::tray::Signals {
                    link: crate::network::Link::WiFi,
                    sound: Some((54, false)),
                },
                ..status
            };
            let before = status.draw(None, &[]);
            let after = connected.draw(None, &[]);
            assert_eq!(before.targets, after.targets);
            if width >= unit(width, height) * 18 {
                assert!(before.image != after.image);
            }
            let tray = Shortcut::Open(Page::Tray);
            let (r, _) = before.targets.iter().find(|(_, a)| *a == tray).unwrap();
            assert_eq!(after.hit(r.x + r.w / 2, r.y + r.h / 2), Some(tray));
        }
    }

    #[test]
    fn focus_and_charging_never_move_window_buttons() {
        let status = Status {
            width: 2560,
            height: 1600,
            palette: DARK,
            clock: Clock::default(),
            battery: Some((9, false)),
            signals: Default::default(),
            folded: false,
        };
        let powered = Status {
            battery: Some((100, true)),
            ..status
        };
        let pins = [(42, std::rc::Rc::new(Image::new(8, 8, 0xff55_77ff)))];
        let home = status.draw_with_home(None, &pins, true);
        let empty = status.draw_with_running(None, &pins, &[]);
        assert_eq!(home.targets, empty.targets);
        assert!(home.image == empty.image);
        for count in 1..=3 {
            let mut list = vec![Running::default(); count];
            let idle = status.draw_with_running(None, &pins, &list);
            assert_eq!(idle.targets.len(), home.targets.len() + count);
            list[count - 1].active = true;
            let action = Shortcut::Running(count - 1);
            let active = powered.draw_with_running(Some(action), &pins, &list);
            assert_eq!(idle.targets, active.targets);
            let (r, _) = active.targets.iter().find(|(_, a)| *a == action).unwrap();
            assert_eq!(active.hit(r.x + r.w / 2, r.h / 2), Some(action));
        }
    }

    #[test]
    fn focus_feedback_leaves_the_icons_and_hit_targets_still() {
        let status = Status {
            width: 1920,
            height: 1200,
            clock: Clock::default(),
            battery: None,
            signals: Default::default(),
            palette: DARK,
            folded: false,
        };
        let draw = |active| {
            let list = [0, 1, 2].map(|i| Running {
                icon: None,
                active: Some(i) == active,
            });
            status.draw_with_running(None, &[], &list)
        };
        let from = draw(Some(0));
        for to in [draw(Some(2)), draw(None)] {
            assert_eq!(to.targets, from.targets);
            assert_eq!(to.focus_frame(&from, 0), from.image);
            assert_eq!(to.focus_frame(&from, FOCUS_MS), to.image);
            assert_eq!(to.focus_frame(&from, u64::MAX), to.image);
            let mid = to.focus_frame(&from, 50);
            assert!(mid != from.image && mid != to.image);
            let top = mid.w * (mid.h * 7 / 10);
            assert_eq!(mid.px[..top], to.image.px[..top]);
            let rotated = Status {
                width: 600,
                height: 1440,
                ..status
            }
            .draw(None, &[]);
            assert!(to.focus_frame(&rotated, 50) == to.image);
        }
    }

    #[test]
    fn active_marker_and_generic_window_are_visible_without_color() {
        let palette = Palette::system(0xffff_ffff, 0xff00_0000, 0xff00_0000, 0xffff_ffff);
        let status = Status {
            width: 1280,
            height: 800,
            palette,
            folded: false,
            battery: None,
            signals: Default::default(),
            clock: Clock::default(),
        };
        let running = [false, true].map(|active| Running { icon: None, active });
        let strip = status.draw_with_running(None, &[], &running);
        let targets: Vec<_> = strip
            .targets
            .iter()
            .filter(|(_, a)| matches!(a, Shortcut::Running(_)))
            .collect();
        assert_eq!(targets.len(), 2);
        let ink = |r: Rect, top: i32, bottom: i32| {
            (top..bottom)
                .map(|y| {
                    let i = y as usize * strip.image.w + r.x as usize;
                    strip.image.px[i + 4..i + r.w as usize - 4]
                        .iter()
                        .filter(|&&p| p == palette.text)
                        .count()
                })
                .sum::<usize>()
        };
        let a = targets[0].0;
        let b = targets[1].0;
        assert!(ink(a, a.h / 4, a.h / 2) > 0);
        let indicator = |r: Rect| ink(r, r.h * 3 / 4, r.h * 9 / 10);
        assert!(indicator(a) > 0);
        assert!(indicator(b) > indicator(a) * 2);
        let held = status.draw_with_running(Some(Shortcut::Running(1)), &[], &running);
        assert_eq!(held.targets, strip.targets);
        assert_ne!(held.image.px, strip.image.px);
        assert_eq!(
            Shortcut::Running(1).label(Some("Galería"), false),
            "Cambiar a Galería"
        );
        assert_eq!(
            Shortcut::Running(1).label(None, false),
            "Cambiar de ventana"
        );
    }

    #[test]
    fn folding_keeps_glyphs_sharp_and_controls_within_the_reserved_band() {
        let pins = [(4, std::rc::Rc::new(Image::new(8, 8, 0xff20_76f0)))];
        for (width, height) in crate::layout::SCREENS {
            let status = Status {
                width,
                height,
                clock: Clock::default(),
                palette: DARK,
                folded: false,
                battery: Some((100, true)),
                signals: Default::default(),
            };
            let full = status.draw(None, &pins);
            let compact = Status {
                folded: true,
                ..status
            }
            .draw(None, &pins);
            let band = reserved_height(width, height);
            assert!(full.image.h < band as usize && band < height / 4);
            assert_eq!(full.image.h, compact.image.h);
            assert!(full.image.w <= width as usize);
            assert_eq!(full.folding(&compact, 1.), full.image);
            let first = full.folding(&compact, 0.);
            let x = (full.image.w - compact.image.w) / 2;
            for (p, clock) in first
                .px
                .chunks_exact(first.w)
                .zip(compact.image.px.chunks_exact(compact.image.w))
            {
                assert_eq!(&p[x..x + clock.len()], clock);
                assert!(p[..x].iter().all(|px| *px == 0));
                assert!(p[x + clock.len()..].iter().all(|px| *px == 0));
            }
            let mid = full.folding(&compact, 0.5);
            assert_ne!(mid, first);
            assert_ne!(mid, full.image);
            assert!(mid.px.iter().all(|p| {
                let [b, g, r, a] = p.to_le_bytes();
                r.max(g).max(b) <= a
            }));
        }
    }

    #[test]
    fn desktop_shortcut_does_not_push_the_clock_off_screen() {
        let pins = [1, 2, 3].map(|i| (i, std::rc::Rc::new(Image::new(8, 8, 0xff20_76f0))));
        for (width, height) in
            crate::layout::SCREENS
                .into_iter()
                .chain([(320, 900), (600, 1440), (1366, 768)])
        {
            let status = Status {
                width,
                height,
                clock: Clock::default(),
                palette: DARK,
                folded: false,
                battery: Some((100, true)),
                signals: Default::default(),
            };
            let full = status.draw_with_home(None, &pins, true);
            assert!(
                full.image.w as i32 <= width,
                "{width} {height} vs {}",
                full.image.w
            );
            assert!(full.image.h as i32 <= reserved_height(width, height));
            let (r, action) = full.targets[0];
            assert_eq!(action, Shortcut::Home);
            assert_eq!(full.hit(r.w / 2, r.h / 2), Some(Shortcut::Home));
            let mini = Status {
                folded: true,
                ..status
            }
            .draw_with_home(None, &pins, true);
            assert_eq!(full.folding(&mini, 1.), full.image);
        }
    }
    #[test]
    fn spoken_labels_distinguish_clock_actions_and_use_the_correct_pin() {
        assert_eq!(Shortcut::Fold.label(None, false), "Plegar barra");
        assert_eq!(Shortcut::Fold.label(None, true), "Desplegar barra");
        assert_eq!(
            Shortcut::Open(Page::Help).label(None, false),
            "Mandos y ayuda"
        );
        assert_eq!(Shortcut::Favorite(40).label(Some("T3"), false), "T3");
    }

    #[test]
    fn all_islands_fit_and_gaps_are_transparent() {
        for (width, height) in [
            (320, 240),
            (800, 1280),
            (1280, 800),
            (2560, 1600),
            (1600, 2560),
            (1920, 1080),
        ] {
            for folded in [true, false] {
                let status = Status {
                    width,
                    height,
                    clock: Clock {
                        hour: 23,
                        minute: 59,
                        ..Clock::default()
                    },
                    battery: Some((100, true)),
                    signals: Default::default(),
                    palette: DARK,
                    folded,
                };
                let strip = status.draw(None, &[]);
                assert!(strip.image.w <= width as usize);
                assert_eq!(strip.targets.len(), if folded { 1 } else { 7 });
                assert_eq!(strip.hit(0, 0), None);
                for &(r, action) in &strip.targets {
                    assert_eq!(strip.hit(r.x + r.w / 2, r.h / 2), Some(action));
                    assert_eq!(strip.hit(r.right(), r.h / 2), None);
                    assert!(r.h * 10 >= Layout::build(width, height, false).unit * 7);
                    let pressed = status.draw(Some(action), &[]);
                    assert_eq!(strip.targets, pressed.targets);
                    assert_ne!(strip.image.px, pressed.image.px);
                }
            }
        }
    }
}

#[cfg(test)]
mod pin_tests {
    use super::*;
    use std::rc::Rc;
    #[test]
    fn icon_targets_use_catalog_identity_and_stay_put_on_charge() {
        let pins: Vec<_> = [9, 2, 43, 5]
            .map(|i| (i, Rc::new(Image::new(8, 8, 0xffbb_3311))))
            .into();
        let start = Status {
            width: 2560,
            height: 1504,
            clock: Clock::default(),
            battery: Some((9, false)),
            signals: Default::default(),
            folded: false,
            palette: crate::ui::DARK,
        };
        let night = start.draw(None, &pins);
        let full = Status {
            battery: Some((100, true)),
            ..start
        }
        .draw(None, &pins);
        assert_eq!(night.targets, full.targets);
        assert_eq!(night.targets.len(), 10);
        assert!(night.image.w < start.width as usize);
        for (i, id) in [9, 2, 43].into_iter().enumerate() {
            let (r, action) = night.targets[2 + i];
            assert_eq!(action, Shortcut::Favorite(id));
            assert_eq!(night.hit(r.x + r.w / 2, r.h / 2), Some(action));
        }
        for width in [800, 1280, 1920, 2560] {
            let folded = Status {
                folded: true,
                width,
                ..start
            }
            .draw(None, &pins);
            assert_eq!(folded.targets.len(), 1);
            assert_eq!(folded.targets[0].1, Shortcut::Fold);
        }
    }
}
