//! Geometry, hit testing and rendering for the optional, non-activating strip.
//! No window titles, clipboard, captures or gamepad state while the panel sleeps.
use crate::{
    canvas::{
        Face::{Medium, Semi},
        Image, Shape, measure, tabular,
    },
    icons,
    layout::{Layout, Rect},
    panel::Page,
    ui::{Clock, Palette},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shortcut {
    Open(Page),
    Favorite(usize),
    Fold,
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
}

impl Status {
    pub fn draw(self, pressed: Option<Shortcut>, pins: &[(usize, std::rc::Rc<Image>)]) -> Strip {
        use Shortcut::*;
        let p = self.palette;
        let l = Layout::build(self.width, self.height, false);
        let unit = l.unit.min(self.width / 9).max(10);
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
