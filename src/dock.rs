//! Geometry, hit testing and rendering for the optional, non-activating strip.
//! No window titles, clipboard, captures or gamepad state while the panel sleeps.
use crate::{
    canvas::{
        Canvas,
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
    Search,
    Keyboard,
    Open(Page),
    Favorite(usize),
    Running(usize),
    Fold,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Running {
    pub icon: Option<std::rc::Rc<Image>>,
    pub active: bool,
    /// The catalog entry that would already reach this window if drawn.
    pub favorite: Option<usize>,
}

impl Shortcut {
    /// Keep a stable, spoken name for each action, including icon-only pins.
    pub fn label(self, pin: Option<&str>, folded: bool) -> String {
        match self {
            Self::Home => "Mostrar escritorio".into(),
            Self::Search => "Buscar aplicaciones".into(),
            Self::Keyboard => "Teclado flotante".into(),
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

/// Only optional entries are configurable. The panel, tray and collapse
/// control always remain reachable, even with an empty set of modules.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Modules(u8);
impl Modules {
    pub const SEARCH: usize = 0;
    pub const KEYBOARD: usize = 1;
    pub const FAVORITES: usize = 2;
    pub const FILES: usize = 3;
    pub const MUSIC: usize = 4;
    pub const CLOCK: usize = 5;
    pub const COUNT: usize = 6;
    const ALL: u8 = (1 << Self::COUNT) - 1;

    pub fn from_code(value: u8) -> Option<Self> {
        (value <= Self::ALL).then_some(Self(value))
    }
    pub fn code(self) -> u8 {
        self.0
    }
    pub fn visible(self, slot: usize) -> bool {
        slot < Self::COUNT && self.0 & (1 << slot) != 0
    }
    pub fn toggle(&mut self, slot: usize) {
        if slot < Self::COUNT {
            self.0 ^= 1 << slot;
        }
    }
}

impl Default for Modules {
    fn default() -> Self {
        Self(Self::ALL)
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
    /// Percent of the copy at work, drawn round the Files shortcut.
    pub copy: Option<u8>,
}

pub struct Strip {
    pub image: Image,
    pub targets: Vec<(Rect, Shortcut)>,
    /// The favorites with a place in the open bar, also while Home or the fold
    /// keep them out of it. Their windows need no shortcut of their own.
    pub pins: Vec<usize>,
    palette: Palette,
}

pub const FOCUS_MS: u64 = 145;

fn surface(c: &mut Canvas<'_>, left: i32, width: i32, p: Palette) -> Shape {
    let h = c.h as f32;
    // Integer radii keep the same edge coverage at every animated offset.
    let shell = Shape::new(left as f32, 0., width as f32, h, (h * 0.20).round());
    let rim = (h * if p.high { 0.032 } else { 0.012 }).max(1.);
    c.fill(shell, p.island);
    c.stroke(shell, rim, if p.high { p.text } else { 0x30ff_ffff });
    // The animation copies only ink inside the rim, never a second outline.
    shell.grown(-rim - 1.)
}

fn marker(r: Rect, active: bool) -> Shape {
    let h = r.h as f32;
    let thick = (0.07 * h).max(2.);
    let length = if active { thick * 4. } else { thick };
    Shape::new(
        r.x as f32 + (r.w as f32 - length) * 0.5,
        h * 0.85 - thick * 0.5,
        length,
        thick,
        thick * 0.5,
    )
}

/// A thin arc clockwise from the top. In high contrast it has no track,
/// so its length alone tells how far it has gone.
fn progress_ring(c: &mut Canvas<'_>, cx: f32, cy: f32, u: f32, percent: u8, p: Palette) {
    let (radius, half) = (u * 0.255, (u * 0.022).max(1.));
    if !p.high {
        let track = Shape::circle(cx, cy, radius + half);
        c.stroke(track, half * 2., p.tick);
    }
    let ink = if p.high { p.text } else { p.blue };
    // Something shows from the first moment.
    for step in 0..=u32::from(percent.clamp(3, 100)) {
        let (sin, cos) = (step as f32 / 100. * std::f32::consts::TAU).sin_cos();
        c.fill(
            Shape::circle(cx + radius * sin, cy - radius * cos, half),
            ink,
        );
    }
}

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
            let area = marker(*r, true).bounds().intersect(*r);
            for y in area.y..area.bottom() {
                let row = y as usize * frame.w;
                let span = row + area.x as usize..row + area.right() as usize;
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

    /// One expanding rim. Reveal each rasterized control at its final position
    /// once the whole target fits. Only the settled strip accepts input.
    pub fn folding(&self, compact: &Strip, openness: f32) -> Image {
        let (full, clock) = (&self.image, &compact.image);
        let progress = openness.clamp(0., 1.);
        if progress >= 1. || full.w <= clock.w || full.h != clock.h {
            return full.clone();
        }
        let mut frame = Image::new(full.w as i32, full.h as i32, 0);
        let offset = (full.w - clock.w) / 2;
        if progress <= 0. {
            // Preserve even the subpixel coverage of the settled corners.
            for (dst, src) in frame
                .px
                .chunks_exact_mut(full.w)
                .zip(clock.px.chunks_exact(clock.w))
            {
                dst[offset..offset + clock.w].copy_from_slice(src);
            }
            return frame;
        }
        let mut c = frame.canvas();
        let travel = (full.w - clock.w) as f32;
        // Leave the final part of the motion for the two outer controls.
        const EXPAND: f32 = 0.78;
        let width = clock.w as i32 + (travel * (progress / EXPAND).min(1.)).round() as i32;
        let left = (c.w - width) / 2;
        let inside = surface(&mut c, left, width, self.palette);
        let alpha = |v: f32| (v.clamp(0., 1.) * 256.).round() as u32;
        const CLOCK_END: f32 = 0.28;
        if progress < CLOCK_END {
            let x = offset as i32;
            let clip = Shape {
                x: x as f32 + inside.y,
                w: clock.w as f32 - 2. * inside.y,
                ..inside
            };
            c.paste(
                clock,
                x,
                0,
                clip,
                alpha(1. - progress / CLOCK_END),
                self.palette.island,
            );
        } else {
            // Include the gap before each target so the two hairlines fade
            // with their groups. No moving slices or overlapping backgrounds.
            let mut start = 0;
            for &(r, _) in &self.targets {
                let outside = r.x.min(c.w - r.right()) as f32;
                let ready = EXPAND * (1. - 2. * outside / travel);
                let fade = alpha((progress - ready.max(CLOCK_END)) / (1. - EXPAND));
                if fade > 0 {
                    c.within(Rect::new(start, 0, r.right() - start, c.h));
                    c.paste(full, 0, 0, inside, fade, self.palette.island);
                }
                start = r.right();
            }
        }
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
        self.render(pressed, pins, home, &[], false, Modules::default())
    }

    /// The rehearsal desktop can also switch to an open window directly.
    pub fn draw_with_running(
        self,
        pressed: Option<Shortcut>,
        pins: &[(usize, std::rc::Rc<Image>)],
        running: &[Running],
    ) -> Strip {
        self.render(pressed, pins, true, running, false, Modules::default())
    }

    /// Home already supplies the clock, favorites and the primary navigation.
    pub fn draw_on_desktop(self, pressed: Option<Shortcut>) -> Strip {
        self.render(pressed, &[], false, &[], true, Modules::default())
    }

    pub fn render(
        self,
        pressed: Option<Shortcut>,
        pins: &[(usize, std::rc::Rc<Image>)],
        home: bool,
        running: &[Running],
        desktop: bool,
        modules: Modules,
    ) -> Strip {
        use Shortcut::*;
        let p = self.palette;
        let unit = unit(self.width, self.height).min(self.width / 10).max(1);
        let u = unit as f32;
        let mut gap = (0.12 * u).round() as i32;
        let h = ((0.9 * u).round() as i32)
            .min(self.width / if home { 11 } else { 10 })
            .max(1);
        let time = tabular(&format!("{:02}:{:02}", self.clock.hour, self.clock.minute));
        let level = self
            .battery
            .map(|(n, _)| tabular(&format!("{n} %")))
            .unwrap_or_default();
        let short = self.width < unit * 15;
        let indicators = self.width >= unit * 18;
        let compact = self.width < unit * 12;
        let folder = if short || home && !pins.is_empty() {
            ""
        } else {
            "Archivos"
        };
        let power = if short { "" } else { &level };
        let blue = if p.high { p.text } else { p.blue };
        let plug = self.battery.is_some_and(|(_, charging)| charging);
        let state = match self.battery {
            Some((_, true)) if !p.high => p.green,
            Some((0..=15, false)) if !p.high => 0xffff_8e80,
            _ => p.text,
        };
        let show = |slot| modules.visible(slot);
        let room = show(Modules::FAVORITES) && self.width >= unit * 17;
        let kept: Vec<_> = pins.iter().take(if room { 3 } else { 0 }).collect();
        let mut buttons = vec![];
        if self.folded {
            buttons.push((
                Fold,
                icons::CHEVRON_UP,
                blue,
                if desktop || !show(Modules::CLOCK) {
                    ""
                } else {
                    time.as_str()
                },
            ));
        } else {
            if desktop || home {
                buttons.push((Open(Page::Controls), icons::SLIDERS_HORIZONTAL, p.text, ""));
            }
            if home {
                buttons.push((
                    Home,
                    icons::MONITOR,
                    blue,
                    if self.width >= unit * 21 {
                        "Inicio"
                    } else {
                        ""
                    },
                ));
            }
            if !desktop {
                buttons.push((Open(Page::Windows), icons::APP_WINDOW, p.text, ""));
                buttons.push((Open(Page::Apps), icons::LAYOUT_GRID, p.text, ""));
                for (slot, _) in &kept {
                    buttons.push((Favorite(*slot), icons::STAR, p.text, ""));
                }
            }
            if show(Modules::SEARCH) {
                buttons.push((Search, icons::SEARCH, p.text, ""));
            }
            // Home has its own way in, but does not tell how a copy goes.
            if show(Modules::FILES) && (!desktop || self.copy.is_some()) {
                buttons.push((Open(Page::Files), icons::FOLDER, p.text, folder));
            }
            if !desktop && show(Modules::KEYBOARD) {
                buttons.push((Keyboard, icons::KEYBOARD, p.text, ""));
            }
            if show(Modules::MUSIC) {
                buttons.push((Open(Page::Music), icons::MUSIC, p.text, ""));
            }
            buttons.push((
                Open(Page::Tray),
                if plug && !short {
                    icons::BATTERY_CHARGING
                } else {
                    icons::PANEL_BOTTOM
                },
                state,
                power,
            ));
            if !desktop && show(Modules::CLOCK) {
                buttons.push((
                    Open(Page::Help),
                    icons::CLOCK,
                    p.dim,
                    if compact { "" } else { time.as_str() },
                ));
            }
            buttons.push((Fold, icons::CHEVRON_DOWN, p.dim, ""));
        }
        // Never move the controls under a finger as the battery or clock changes.
        let width = |action: Shortcut, text: &str| {
            if action == Open(Page::Tray) && !short {
                (u * if indicators { 1.88 } else { 1.04 }
                    + measure(Semi, u * 0.28, &tabular("100 %")))
                .ceil() as i32
            } else if home && !self.folded && compact && !matches!(action, Running(_)) {
                // Eleven icon-only buttons plus the foreground window, even
                // on a narrow portrait display. Preserve the running square.
                h.min((self.width - h) / 11)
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
        if w > self.width && gaps > 0 {
            let content = w - gaps * gap;
            gap = ((self.width - content) / gaps).max(0);
            w = content + gaps * gap;
        }
        // A pin can arrive between two window snapshots. Filter against
        // this frame's pins, preserving the original index for every tap.
        let windows = running.iter().enumerate().filter_map(|(index, window)| {
            (!kept.iter().any(|pin| Some(pin.0) == window.favorite)).then_some(index)
        });
        let wanted = windows.clone().take(3).count() as i32;
        // Keep the existing pins and full-sized touch areas. On intermediate
        // widths the folder can give up its caption before we drop a window.
        let mut visible = 0;
        if !self.folded && !desktop && wanted > 0 {
            let at = buttons
                .iter()
                .position(|b| {
                    !matches!(
                        b.0,
                        Home | Favorite(_) | Open(Page::Controls | Page::Windows | Page::Apps)
                    )
                })
                .unwrap_or(buttons.len() - 1);
            if w + gap + wanted * h > self.width && buttons[at].0 == Open(Page::Files) {
                w -= width(buttons[at].0, buttons[at].3) - h;
                buttons[at].3 = "";
            }
            if w + gap + wanted * h > self.width {
                // Reduce gaps before giving up a full-sized window target.
                let content = w - gaps * gap;
                gap = ((self.width - content - wanted * h) / (gaps + 1)).max(0);
                w = content + gaps * gap;
            }
            visible = ((self.width - w - gap) / h).clamp(0, wanted);
            if visible > 0 {
                w += gap + visible * h;
                let active = windows.clone().find(|&index| running[index].active);
                for (position, index) in windows.take(visible as usize).enumerate() {
                    // The slot still refers to the source list, even when the
                    // foreground window displaces the last visible one.
                    let index = if position + 1 == visible as usize {
                        active.unwrap_or(index).max(index)
                    } else {
                        index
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
        surface(&mut c, 0, w, p);
        let mut x = 0;
        let mut left = 0;
        for (action, icon, color, label) in buttons {
            let r = Rect::new(x, 0, width(action, label), h);
            if left == 0 {
                left = match action {
                    Favorite(_) => pinned,
                    Running(_) => visible,
                    _ => 1,
                };
            }
            left -= 1;
            // Group navigation, apps and system status with two short rules.
            if action == Open(Page::Apps) || action == Open(Page::Music) {
                let line = (u * 0.016).round().max(1.);
                let x = r.right() as f32 + (gap as f32 - line) * 0.5;
                let rule = Shape::new(x.round(), h as f32 * 0.3, line, h as f32 * 0.4, line * 0.5);
                c.fill(rule, if p.high { p.text } else { 0x38ff_ffff });
            }
            let held = Some(action) == pressed;
            if held {
                let inset = Shape::of(r, h as f32 * 0.16).grown(-0.06 * u);
                c.fill(inset, if p.high { p.button } else { 0x24ff_ffff });
                if p.high {
                    c.stroke(inset, (u * 0.022).max(1.), p.text);
                }
            }
            let center = h as f32 / 2.;
            let mut cx = x as f32 + if r.w < h { r.w as f32 / 2. } else { center };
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
            // Keep pins and windows aligned even as the first window opens.
            let cy = if window.is_some() || artwork.is_some() {
                center - u * 0.025
            } else {
                center
            };
            let time_only = action == Open(Page::Help) && !p.high && !label.is_empty();
            if action == Open(Page::Files)
                && let Some(percent) = self.copy
            {
                progress_ring(&mut c, cx, cy, u, percent, p);
            }
            if let Some(img) = artwork {
                let d = u * if held { 0.45 } else { 0.50 };
                c.image(img, Shape::new(cx - d / 2., cy - d / 2., d, d, d * 0.18));
            } else if !time_only {
                c.icon(icon, scale * u, cx, cy, color);
            }
            if let Some(entry) = window {
                // Shape conveys activation even with a monochrome system theme.
                c.fill(
                    marker(r, entry.active),
                    if entry.active { blue } else { p.dim },
                );
            }
            if time_only {
                // Keep the extra clock cue only in the system contrast theme.
                c.centered(
                    Semi,
                    u * 0.28,
                    x as f32 + r.w as f32 * 0.5,
                    center,
                    p.text,
                    label,
                );
            } else if !label.is_empty() {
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
        Strip {
            image,
            targets,
            pins: kept.iter().map(|pin| pin.0).collect(),
            palette: p,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::DARK;

    #[test]
    fn all_module_combinations_preserve_hit_boxes_and_recovery() {
        use Shortcut::*;
        assert_eq!(Modules::from_code(64), None);
        let pins = [0, 1, 2].map(|i| (i, std::rc::Rc::new(Image::new(8, 8, 0xff55_aa66))));
        let tasks = vec![super::Running::default(); 3];
        for (width, height) in [
            (320, 900),
            (600, 1440),
            (800, 1280),
            (1200, 1920),
            (1150, 1440),
            (1280, 800),
            (2560, 1600),
        ] {
            let status = Status {
                width,
                height,
                palette: DARK,
                clock: Clock::default(),
                battery: Some((100, true)),
                signals: Default::default(),
                folded: false,
                copy: None,
            };
            for code in 0..=Modules::ALL {
                let modules = Modules::from_code(code).unwrap();
                for home in [true, false] {
                    let running: &[_] = if home { &tasks } else { &[] };
                    let strip = status.render(None, &pins, home, running, false, modules);
                    assert!(
                        strip.image.w <= width as usize,
                        "{width}x{height} {code} {home} got {}",
                        strip.image.w
                    );
                    let shown = |key| strip.targets.iter().any(|(_, a)| *a == key);
                    for key in [
                        Open(Page::Apps),
                        Open(Page::Tray),
                        Open(Page::Windows),
                        Fold,
                    ] {
                        assert!(shown(key));
                    }
                    for (n, key) in [
                        (Modules::SEARCH, Search),
                        (Modules::KEYBOARD, Keyboard),
                        (Modules::FILES, Open(Page::Files)),
                        (Modules::MUSIC, Open(Page::Music)),
                        (Modules::CLOCK, Open(Page::Help)),
                    ] {
                        assert_eq!(shown(key), modules.visible(n));
                    }
                    if !modules.visible(Modules::FAVORITES) {
                        assert!(!shown(Favorite(0)));
                    }
                    for (r, action) in &strip.targets {
                        assert_eq!(strip.hit(r.x + r.w / 2, r.h / 2), Some(*action));
                        assert!(r.right() <= width);
                    }
                }
            }
        }
    }

    #[test]
    fn a_late_pin_replaces_its_running_icon_without_retargeting_the_next_one() {
        let icon = std::rc::Rc::new(Image::new(8, 8, 0xff55_aa66));
        let status = Status {
            width: 2560,
            height: 1600,
            palette: DARK,
            clock: Clock::default(),
            battery: None,
            signals: Default::default(),
            folded: false,
            copy: None,
        };
        let running = [
            Running {
                favorite: Some(7),
                ..Running::default()
            },
            Running {
                active: true,
                ..Running::default()
            },
            Running::default(),
        ];
        let pins = [(7, icon)];
        let ready = status.draw_with_running(None, &pins, &running);
        let pinned = Shortcut::Favorite(7);
        let actions = |bar: &Strip| {
            bar.targets
                .iter()
                .map(|(_, action)| *action)
                .collect::<Vec<_>>()
        };
        assert!(actions(&ready).contains(&pinned));
        assert!(!actions(&ready).contains(&Shortcut::Running(0)));
        for i in [1, 2] {
            let action = Shortcut::Running(i);
            let (r, _) = ready.targets.iter().find(|(_, a)| *a == action).unwrap();
            assert_eq!(ready.hit(r.x + r.w / 2, r.h / 2), Some(action));
        }
        let fresh = status.draw_with_running(None, &pins, &running[1..]);
        assert_eq!(ready.image, fresh.image);
        // As long as the icon is missing, or favorites are disabled, the
        // running window must remain reachable.
        let mut hidden = Modules::default();
        hidden.toggle(Modules::FAVORITES);
        for strip in [
            status.draw_with_running(None, &[], &running),
            status.render(None, &pins, true, &running, false, hidden),
        ] {
            assert!(actions(&strip).contains(&Shortcut::Running(0)));
            assert!(!actions(&strip).contains(&pinned));
        }
    }

    #[test]
    fn favorites_out_of_sight_still_count_as_pinned() {
        let icon = std::rc::Rc::new(Image::new(8, 8, 0xff55_aa66));
        let pins = [7, 3, 1, 5].map(|i| (i, icon.clone()));
        let mut hidden = Modules::default();
        hidden.toggle(Modules::FAVORITES);
        for (width, height, modules, expected) in [
            (2560, 1600, Modules::default(), &[7, 3, 1][..]),
            (2560, 1600, hidden, &[]),
            (600, 1440, Modules::default(), &[]),
        ] {
            let status = Status {
                width,
                height,
                palette: DARK,
                clock: Clock::default(),
                battery: None,
                signals: Default::default(),
                folded: false,
                copy: None,
            };
            for (desktop, folded) in [(false, false), (true, false), (false, true), (true, true)] {
                let status = Status { folded, ..status };
                let strip = status.render(None, &pins, !desktop, &[], desktop, modules);
                assert_eq!(strip.pins, expected, "{width} {desktop} {folded}");
                let drawn = strip.targets.iter().filter_map(|(_, a)| match a {
                    Shortcut::Favorite(slot) => Some(*slot),
                    _ => None,
                });
                let open = !desktop && !folded;
                assert!(drawn.eq(expected.iter().copied().filter(|_| open)));
            }
        }
    }

    #[test]
    fn home_shows_only_complementary_actions_and_preserves_folding() {
        for (width, height) in [(800, 1280), (1280, 800), (1920, 1200), (2560, 1600)] {
            let status = Status {
                width,
                height,
                clock: Default::default(),
                battery: Some((76, false)),
                signals: Default::default(),
                palette: crate::ui::DARK,
                folded: false,
                copy: None,
            };
            let bar = status.draw_on_desktop(None);
            let compact = Status {
                folded: true,
                ..status
            }
            .draw_on_desktop(None);
            assert_eq!(compact.targets.len(), 1);
            let actions = bar.targets.iter().map(|(_, a)| *a).collect::<Vec<_>>();
            assert_eq!(
                actions,
                [
                    Shortcut::Open(Page::Controls),
                    Shortcut::Search,
                    Shortcut::Open(Page::Music),
                    Shortcut::Open(Page::Tray),
                    Shortcut::Fold
                ]
            );
            for (r, action) in &bar.targets {
                assert!(r.w >= r.h);
                assert_eq!(bar.hit(r.x + r.w / 2, r.y + r.h / 2), Some(*action));
            }
            assert_eq!(bar.folding(&compact, 1.).px, bar.image.px);
            assert!(bar.image.w < status.draw_with_running(None, &[], &[]).image.w);
        }
    }

    #[test]
    fn open_windows_use_full_touch_targets_and_fold_away_at_every_size() {
        let icon = std::rc::Rc::new(Image::new(8, 8, 0xff00_aa88));
        let pins = [7, 3, 1].map(|i| (i, icon.clone()));
        let windows = [0, 1, 2, 3, 4].map(|i| Running {
            icon: (i % 2 == 0).then(|| icon.clone()),
            active: i == 4,
            favorite: None,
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
                copy: None,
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
                copy: None,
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
            copy: None,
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
            copy: None,
        };
        let draw = |active| {
            let list = [0, 1, 2].map(|i| Running {
                icon: None,
                active: Some(i) == active,
                favorite: None,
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
            copy: None,
        };
        let running = [false, true].map(|active| Running {
            active,
            ..Running::default()
        });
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
                copy: None,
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
    fn folding_has_one_centered_surface_throughout_the_motion() {
        let pins = [2, 4, 6].map(|i| (i, std::rc::Rc::new(Image::new(8, 8, 0xff20_76f0))));
        let running = vec![Running::default(); 3];
        for (width, height) in [(320, 900), (1050, 656), (2560, 1600)] {
            let status = Status {
                width,
                height,
                clock: Clock::default(),
                palette: DARK,
                folded: false,
                battery: Some((87, false)),
                signals: Default::default(),
                copy: None,
            };
            let full = status.draw_with_running(None, &pins, &running);
            let folded = Status {
                folded: true,
                ..status
            }
            .draw_with_running(None, &pins, &running);
            let mut previous_width = folded.image.w;
            for step in 0..=20 {
                let frame = full.folding(&folded, step as f32 / 20.);
                let row = &frame.px[frame.w * (frame.h / 2)..][..frame.w];
                let left = row.iter().position(|&px| px != 0).unwrap();
                let end = row.iter().rposition(|&px| px != 0).unwrap() + 1;
                assert!(left.abs_diff(frame.w - end) <= 1);
                assert!(row[left..end].iter().all(|px| px >> 24 == 255));
                assert!(end - left >= previous_width);
                previous_width = end - left;
            }
            assert_eq!(previous_width, full.image.w);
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
                copy: None,
            };
            let full = status.draw_with_home(None, &pins, true);
            assert!(
                full.image.w as i32 <= width,
                "{width} {height} vs {}",
                full.image.w
            );
            assert!(full.image.h as i32 <= reserved_height(width, height));
            let (r, action) = full.targets[0];
            assert_eq!(action, Shortcut::Open(Page::Controls));
            assert_eq!(full.hit(r.w / 2, r.h / 2), Some(action));
            assert_eq!(full.targets[1].1, Shortcut::Home);
            let mini = Status {
                folded: true,
                ..status
            }
            .draw_with_home(None, &pins, true);
            assert_eq!(full.folding(&mini, 1.), full.image);
        }
    }
    #[test]
    fn a_copy_rings_only_the_files_shortcut_without_moving_or_renaming_it() {
        let high = Palette::system(0xff00_0000, 0xffff_ffff, 0xff1a_ebff, 0xff00_0000);
        for palette in [DARK, high] {
            let idle = Status {
                width: 2560,
                height: 1600,
                palette,
                clock: Clock::default(),
                battery: None,
                signals: Default::default(),
                folded: false,
                copy: None,
            };
            let before = idle.draw(None, &[]);
            let mut previous = before.image.clone();
            for percent in [0, 40, 99] {
                let copy = Status {
                    copy: Some(percent),
                    ..idle
                }
                .draw(None, &[]);
                assert_eq!(copy.targets, before.targets);
                assert!(copy.image != previous);
                previous = copy.image.clone();
                let files = Shortcut::Open(Page::Files);
                let (r, _) = copy.targets.iter().find(|(_, a)| *a == files).unwrap();
                for (i, (a, b)) in copy.image.px.iter().zip(&before.image.px).enumerate() {
                    let x = (i % copy.image.w) as i32;
                    assert!(a == b || (r.x..r.right()).contains(&x));
                }
            }
            // Without the shortcut there is nowhere to show it.
            let mut modules = Modules::default();
            modules.toggle(Modules::FILES);
            let draw = |copy| Status { copy, ..idle }.render(None, &[], false, &[], false, modules);
            assert!(draw(Some(40)).image == draw(None).image);
            // Home has no shortcut to the files, except while they are copied.
            let actions = |copy| -> Vec<_> {
                let strip = Status { copy, ..idle }.draw_on_desktop(None);
                strip
                    .targets
                    .into_iter()
                    .map(|(_, action)| action)
                    .collect()
            };
            let files = Shortcut::Open(Page::Files);
            let (idle, mut copying) = (actions(None), actions(Some(40)));
            assert!(!idle.contains(&files) && copying.contains(&files));
            copying.retain(|action| *action != files);
            assert_eq!(copying, idle);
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
    fn continuous_strip_fits_and_separators_are_inert() {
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
                    copy: None,
                };
                let strip = status.draw(None, &[]);
                assert!(strip.image.w <= width as usize);
                assert_eq!(strip.targets.len(), if folded { 1 } else { 9 });
                assert_eq!(strip.hit(0, 0), None);
                let row = &strip.image.px[strip.image.w * (strip.image.h / 2)..][..strip.image.w];
                assert!(row.iter().all(|px| px >> 24 == 255));
                let dividers = strip
                    .targets
                    .windows(2)
                    .filter(|pair| {
                        let start = pair[0].0.right() as usize;
                        let end = pair[1].0.x as usize;
                        row[start..end].iter().any(|&px| px != DARK.island)
                    })
                    .count();
                assert_eq!(dividers, if folded { 0 } else { 2 });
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
            copy: None,
        };
        let night = start.draw(None, &pins);
        let full = Status {
            battery: Some((100, true)),
            ..start
        }
        .draw(None, &pins);
        assert_eq!(night.targets, full.targets);
        assert_eq!(night.targets.len(), 12);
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
