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
    Fold,
}

impl Shortcut {
    /// Keep a stable, spoken name for each action, including icon-only pins.
    pub fn label(self, pin: Option<&str>, folded: bool) -> String {
        match self {
            Self::Home => "Mostrar escritorio".into(),
            Self::Open(page) => page.title().into(),
            Self::Favorite(_) => pin.unwrap_or("Favorito").into(),
            Self::Fold if folded => "Desplegar barra".into(),
            Self::Fold => "Plegar barra".into(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Status {
    pub clock: Clock,
    pub battery: Option<(u8, bool)>,
    pub palette: Palette,
    pub folded: bool,
    pub width: i32,
    pub height: i32,
}

pub struct Strip {
    pub image: Image,
    pub targets: Vec<(Rect, Shortcut)>,
}

impl Strip {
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
        for &(r, _) in &self.targets {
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
        use Shortcut::*;
        let p = self.palette;
        let unit = unit(self.width, self.height)
            .min(self.width / if home { 10 } else { 9 })
            .max(1);
        let u = unit as f32;
        let gap = (0.12 * u).round() as i32;
        let h = (0.9 * u).round() as i32;
        let time = tabular(&format!("{:02}:{:02}", self.clock.hour, self.clock.minute));
        let level = self
            .battery
            .map(|(n, _)| format!("{n}%"))
            .unwrap_or_default();
        let short = self.width < unit * 13;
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
                Open(Page::Controls),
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
            if action == Open(Page::Controls) && !short {
                (u * 1.04 + measure(Semi, u * 0.28, "100%")).ceil() as i32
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
        let w = buttons.iter().map(|b| width(b.0, b.3)).sum::<i32>()
            + (buttons.len() as i32 - 1 - (pinned - 1).max(0)) * gap;
        let mut image = Image::new(w, h, 0);
        let mut targets = vec![];
        let mut c = image.canvas();
        let mut x = 0;
        let mut left = pinned;
        for (action, icon, color, label) in buttons {
            let r = Rect::new(x, 0, width(action, label), h);
            let shape = Shape::of(r, h as f32 / 2.);
            let held = Some(action) == pressed;
            let pin = matches!(action, Favorite(_));
            // Pinned apps share a single capsule. Each keeps its own square
            // touch area, with the same width as the standalone shortcuts.
            if !pin || left == pinned {
                let base = if pin {
                    Shape::of(Rect { w: h * pinned, ..r }, h as f32 / 2.)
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
            if pin {
                left -= 1;
            }
            let center = h as f32 / 2.;
            let cx = x as f32 + center;
            let scale = if held { 0.33 } else { 0.38 };
            if let Favorite(slot) = action
                && let Some((_, img)) = pins.iter().find(|p| p.0 == slot)
            {
                let d = u * if held { 0.45 } else { 0.54 };
                c.image(
                    img,
                    Shape::new(cx - d / 2., center - d / 2., d, d, d * 0.18),
                );
            } else {
                c.icon(icon, scale * u, cx, center, color);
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
            x = r.right() + if pin && left > 0 { 0 } else { gap };
        }
        Strip { image, targets }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::DARK;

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
