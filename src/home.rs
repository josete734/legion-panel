//! The desktop behind the panel during a rehearsal. No OS, captures or files.
use crate::{
    canvas::{
        Canvas,
        Face::{Medium, Semi},
        Image, Shape, measure, mix, tabular,
    },
    home_cards, icons,
    input::Action as Key,
    launch::App,
    layout::{Layout, Rect},
    panel::Page,
    ui::{Clock, DARK, Palette, State},
};
use std::{cell::RefCell, ops::Range, rc::Rc};

pub use crate::home_cards::Lift;

pub struct Home {
    pub image: Image,
    pub targets: Vec<(Rect, Action)>,
    pub lift: Option<Lift>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open(Page),
    Favorite(usize),
    /// Something else ends it, without asking.
    Close,
}

impl Action {
    pub fn label(self, pins: &[Pin]) -> &str {
        match self {
            Self::Open(page) => page.title(),
            Self::Favorite(slot) => pins.get(slot).map_or("Aplicación", |p| &p.app.name),
            Self::Close => "Salir o apagar",
        }
    }

    pub fn button_name(self, pins: &[Pin]) -> String {
        let label = self.label(pins);
        if let Self::Favorite(i) = self
            && pins.get(i).is_some_and(|p| p.open)
        {
            format!("{label}, en uso")
        } else {
            label.into()
        }
    }

    pub fn moved(self, old: &[Pin], new: &[Pin]) -> Self {
        let Self::Favorite(slot) = self else {
            return self;
        };
        old.get(slot)
            .and_then(|pin| new.iter().position(|p| p.same_target(pin)))
            .map_or(Self::Open(Page::Library), Self::Favorite)
    }
}

/// Keep the entire launch target, including arguments. A reused catalog index
/// or a new program with the same display name must not inherit an old press.
pub struct Pin {
    pub(crate) app: App,
    pub(crate) icon: Option<Rc<Image>>,
    pub(crate) open: bool,
}

impl Pin {
    pub fn same_target(&self, other: &Self) -> bool {
        self.app == other.app
    }

    pub fn resolve(&self, slot: usize, state: &State) -> Option<usize> {
        let index = *state.favorites.get(slot)?;
        (state.catalog.get(index)? == &self.app).then_some(index)
    }
}

fn sources(state: &State) -> impl Iterator<Item = (&App, Option<&Rc<Image>>)> {
    state.favorites.iter().take(4).map_while(|&i| {
        Some((
            state.catalog.get(i)?,
            state.icons.get(i).and_then(Option::as_ref),
        ))
    })
}

/// Display-only hint. Opening a tile always queries the actual windows again.
pub fn usage(state: &State, windows: &[crate::desktop::Window]) -> [bool; 4] {
    let mut open = [false; 4];
    for (flag, (app, _)) in open.iter_mut().zip(sources(state)) {
        *flag = !app.game
            && !app.exe.is_empty()
            && windows.iter().any(|w| w.exe.eq_ignore_ascii_case(&app.exe));
    }
    open
}

pub fn pins(state: &State) -> Vec<Pin> {
    sources(state)
        .zip(state.home_open)
        .map(|((app, icon), open)| Pin {
            app: app.clone(),
            icon: icon.cloned(),
            open,
        })
        .collect()
}

/// The message pump can check for changes without allocating or comparing pixels.
pub fn current(pins: &[Pin], state: &State) -> bool {
    let mut previous = pins.iter();
    sources(state)
        .zip(state.home_open)
        .all(|((app, icon), open)| {
            previous.next().is_some_and(|pin| {
                pin.open == open
                    && pin.app == *app
                    && match (&pin.icon, icon) {
                        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                        (None, None) => true,
                        _ => false,
                    }
            })
        })
        && previous.next().is_none()
}

/// Horizontal movement wraps within the current row. A vertical step takes
/// the nearest centre on the next row, even across a 2-to-4 column change.
pub fn destination(key: Key, focus: Option<usize>, targets: &[(Rect, Action)]) -> Option<usize> {
    let n = targets.len();
    let voice = n.checked_sub(1)?;
    let focus = focus.filter(|&i| i < n);
    match key {
        Key::PrevTab => return Some(focus.map_or(voice, |i| (i + voice) % n)),
        Key::NextTab => return Some(focus.map_or(0, |i| (i + 1) % n)),
        Key::Back => return Some(0),
        Key::Left | Key::Right | Key::Up | Key::Down => (),
        _ => return None,
    }
    let Some(i) = focus else {
        return Some(0);
    };
    let r = targets[i].0;
    if matches!(key, Key::Left | Key::Right) {
        let y = if i == voice { targets[0].0.y } else { r.y };
        let mut row = targets
            .iter()
            .enumerate()
            .filter(|(_, (area, _))| area.y == y);
        let first = row.next()?.0;
        let last = row.next_back().map_or(first, |(j, _)| j);
        return Some(if key == Key::Left {
            if i <= first || i > last { last } else { i - 1 }
        } else if i >= last {
            first
        } else {
            i + 1
        });
    }
    let next = targets
        .iter()
        .enumerate()
        .filter(|(_, (area, _))| {
            if key == Key::Up {
                area.y < r.y
            } else {
                area.y > r.y
            }
        })
        .min_by_key(|(_, (area, _))| {
            (
                area.y.abs_diff(r.y),
                (area.x + area.w / 2).abs_diff(r.x + r.w / 2),
            )
        });
    Some(next.map_or(i, |(j, _)| j))
}

const LINKS: [(Page, char); 4] = [
    (Page::Library, icons::LAYOUT_GRID),
    (Page::Windows, icons::APP_WINDOW),
    (Page::Files, icons::FOLDER),
    (Page::Apps, icons::STAR),
];

pub const ICON_MS: u64 = 165;

pub(crate) fn lift(elapsed_ms: u64) -> f32 {
    let t = elapsed_ms.min(ICON_MS) as f32 / ICON_MS as f32;
    (9. * t - 1.) * (1. - t).powi(2)
}

fn inline(r: Rect) -> bool {
    r.w >= 2 * r.h
}

fn shortcut_center(rect: Rect, page: Page) -> (f32, f32) {
    let h = rect.h as f32;
    let cx = (rect.x + rect.w / 2) as f32;
    let cy = (rect.y + rect.h / 2) as f32;
    if inline(rect) {
        let label = measure(Semi, h * 0.265, page.title());
        ((cx - (h * 0.15 + label) * 0.5).round(), cy)
    } else {
        (cx, cy - h * 0.125)
    }
}

fn shortcut_icon(c: &mut Canvas<'_>, rect: Rect, index: usize, ink: u32, lift: f32) {
    let (page, glyph) = LINKS[index];
    let h = rect.h as f32;
    let (cx, cy) = shortcut_center(rect, page);
    // Two pixels at a time keep both edges on the same pixel grid and bound
    // the number of sizes in the glyph cache, even on a 144 Hz display.
    let size = h * 0.37 + 2. * (h * 0.022 * lift).round();
    c.icon(glyph, size, cx, cy - (h * 0.036 * lift).round(), ink);
}

/// Update only a focused DARK shortcut. The host skips this for high contrast
/// and reduced motion. Paint once more at ICON_MS to restore the exact still.
pub fn animate_icon(c: &mut Canvas<'_>, rect: Rect, index: usize, elapsed_ms: u64) {
    let Some(&(page, _)) = LINKS.get(index) else {
        return;
    };
    if rect.h < 32 || rect.w < rect.h {
        return;
    }
    let half = rect.h / 4;
    let inner = if inline(rect) {
        let (cx, cy) = shortcut_center(rect, page);
        Rect::new(
            cx as i32 - half,
            cy as i32 - half - 1,
            2 * half,
            2 * half + 2,
        )
    } else {
        Rect::new(
            rect.x + rect.w / 2 - half,
            rect.y + rect.h / 10,
            2 * half,
            rect.h / 2,
        )
    };
    let previous = c.clip;
    c.within(inner.intersect(previous));
    c.fill(Shape::of(inner, 0.), 0xfff1f4fa);
    // Start just below the resting position, crest at 67 ms, settle at zero
    // velocity. Absolute time makes skipped frames and interruptions harmless.
    shortcut_icon(c, rect, index, DARK.on_blue, lift(elapsed_ms));
    c.within(previous);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Light {
    Dawn,
    Day,
    Dusk,
    Night,
}

impl Light {
    fn at(hour: u16) -> Self {
        match hour {
            6..=9 => Self::Dawn,
            10..=17 => Self::Day,
            18..=20 => Self::Dusk,
            _ => Self::Night,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Theme {
    #[default]
    Auto,
    Blue,
    Jade,
    Ember,
    Graphite,
}

impl Theme {
    /// Keep a small, separate set of thumbnails. Using the full wallpaper
    /// cache here would invalidate the desktop on every preview.
    pub fn swatch(self, hour: u16) -> &'static Image {
        static SAMPLES: std::sync::OnceLock<[Image; 4]> = std::sync::OnceLock::new();
        let samples = SAMPLES.get_or_init(|| {
            [Light::Dawn, Light::Day, Light::Dusk, Light::Night]
                .map(|light| fabric(160, 100, light))
        });
        &samples[self.light(hour) as usize]
    }

    pub fn light_accent(self, hour: u16) -> u32 {
        match self.light(hour) {
            Light::Dawn => 0xff13_54a7,
            Light::Day => 0xff00_6355,
            Light::Dusk => 0xff8c_4200,
            Light::Night => 0xff48_506a,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Automático",
            Self::Blue => "Cobalto",
            Self::Jade => "Jade",
            Self::Ember => "Ámbar",
            Self::Graphite => "Grafito",
        }
    }
    pub fn from_code(value: u8) -> Self {
        match value {
            1 => Self::Blue,
            2 => Self::Jade,
            3 => Self::Ember,
            4 => Self::Graphite,
            _ => Self::Auto,
        }
    }
    pub fn next(self) -> Self {
        Self::from_code(self as u8 + 1)
    }
    /// Reuse the wallpaper accent on controls. System colors take priority.
    pub fn palette(self, hour: u16) -> Palette {
        let blue = match self.light(hour) {
            Light::Dawn => DARK.blue,
            Light::Day => 0xff81_e4ce,
            Light::Dusk => 0xffff_bc87,
            Light::Night => 0xffc7_cfee,
        };
        Palette { blue, ..DARK }
    }

    fn light(self, hour: u16) -> Light {
        match self {
            Self::Auto => Light::at(hour),
            Self::Blue => Light::Dawn,
            Self::Jade => Light::Day,
            Self::Ember => Light::Dusk,
            Self::Graphite => Light::Night,
        }
    }
}

thread_local! {
    // Keep one still per window thread. Ordinary clock and focus changes
    // reuse the fabric with no background timer.
    static LANDSCAPE: RefCell<Option<(Light, Image)>> = const { RefCell::new(None) };
}

pub fn clear_cache() {
    LANDSCAPE.take();
}

/// Some rows of the landscape of a whole screen. Home and the cover over the
/// taskbar each paint their own, and the fold goes on from one to the other.
fn background(w: i32, h: i32, rows: Range<i32>, palette: Palette, light: Light) -> Image {
    if palette.high || w < 32 || h < 32 {
        clear_cache();
        return Image::new(w, rows.end - rows.start, palette.island);
    }
    LANDSCAPE.with_borrow_mut(|cached| {
        if cached
            .as_ref()
            .is_some_and(|(key, im)| *key != light || (im.w, im.h) != (w as usize, h as usize))
        {
            *cached = None;
        }
        let (_, all) = cached.get_or_insert_with(|| (light, fabric(w, h, light)));
        let rows = rows.start as usize..rows.end as usize;
        Image {
            w: all.w,
            h: rows.len(),
            px: all.px[rows.start * all.w..rows.end * all.w].to_vec(),
        }
    })
}

fn blend(from: u32, to: u32, t: f32) -> u32 {
    mix(from, to, (256. * t.clamp(0., 1.)) as u32)
}

/// One palette per pigment, from the deepest shadow to the thin lit edge.
fn fabric(w: i32, h: i32, light: Light) -> Image {
    let colors = match light {
        Light::Dawn => [
            0xff040819, 0xff0a1746, 0xff173aaa, 0xff496dee, 0xffa4dcff, 0xffffeeff,
        ],
        Light::Day => [
            0xff031317, 0xff062c35, 0xff07585c, 0xff17a597, 0xff83ead1, 0xfffff8dd,
        ],
        Light::Dusk => [
            0xff15081b, 0xff340f36, 0xff902450, 0xffe25153, 0xffffae70, 0xffffedd6,
        ],
        Light::Night => [
            0xff070810, 0xff171a29, 0xff333955, 0xff646f90, 0xffb9c9eb, 0xfffffaff,
        ],
    };
    let mut ramp = [0u32; 1024];
    for (i, pixel) in ramp.iter_mut().enumerate() {
        let v = i as f32 * 5. / 1024.;
        // Roll off the brightest part of the fold at night.
        let v = if light == Light::Night {
            v - (v - 3.).max(0.) * 0.32
        } else {
            v
        };
        let j = v as usize;
        *pixel = blend(colors[j], colors[j + 1], v - j as f32);
    }
    // Draw the edge of each sheet in section. The soft lit side is wider
    // than the contact shadow. Varying both profiles gives the fold a twist.
    let mut img = Image::new(w, h, 0);
    let mut noise = 8071u32;
    let section: Vec<_> = (0..w)
        .map(|x| {
            let t = x as f32 / w as f32;
            let ridge = 0.53 - 0.29 * t + 0.113 * (t * 5.25 - 0.7).sin();
            let lower = 0.33 + 0.35 * t + 0.080 * (t * 5.3 + 0.9).sin();
            let twist = (0.50 + 0.5 * (t * 4.3 - 1.6).sin()).powi(2);
            let edge = 0.80 - 0.18 * t + 0.09 * (t * 4.7 + 0.15).sin();
            (t, ridge, lower, twist, edge)
        })
        .collect();
    for (y, row) in img.px.chunks_exact_mut(w as usize).enumerate() {
        let v = y as f32 / h as f32;
        let shade = 1. - 0.76 * ((v - 0.42) * 2.5).clamp(0., 1.);
        for (p, &(t, ridge, lower, twist, edge)) in row.iter_mut().zip(&section) {
            let d = v - ridge;
            let bell = |x: f32| 1. / (1. + x * x);
            let mut l = 0.022 + 0.16 * t + 0.16 * bell((d + 0.15) * 4.5);
            l += (0.26 + 0.23 * twist) * bell(d * (6. + twist * 5.));
            l += (0.05 + 0.21 * twist) * bell(d * (27. + 19. * twist));
            if d >= 0. {
                l = (0.05 + 0.22 * t)
                    + (0.11 + 0.49 * twist) * bell(d * (13. + twist * 24.))
                    + (0.02 + 0.13 * twist) * bell(d * 430.);
            }
            let f = v - lower;
            if f >= 0. {
                let left = (1. - t).powi(2);
                l = 0.048
                    + (0.16 + 0.58 * left) * bell(f * (5. + t * 7.))
                    + 0.13 * left * bell(f * 190.)
                    + 0.13 * bell((f - 0.25) * 4.);
            }
            let g = v - edge;
            if g >= 0. {
                l = 0.02
                    + (0.13 + 0.37 * t * t) * bell(g * (12. - 7. * t))
                    + 0.16 * t * bell(g * 93.);
            }
            // Stable fine grain suppresses banding at low brightness.
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let grain = ((noise >> 24) as f32 - 127.) * 0.043;
            *p = ramp[((l * shade * 1024. + grain) as usize).min(1023)];
        }
    }
    img
}

fn date(clock: Clock) -> String {
    const DAYS: [&str; 7] = [
        "Domingo",
        "Lunes",
        "Martes",
        "Miércoles",
        "Jueves",
        "Viernes",
        "Sábado",
    ];
    const MONTHS: [&str; 12] = [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ];
    let day = DAYS[clock.weekday as usize % 7];
    let month = MONTHS[clock.month.saturating_sub(1) as usize % 12];
    format!("{day}, {} de {month}", clock.day)
}

/// Coordinates and keyboard order are independent of date, palette and focus.
pub fn draw(
    w: i32,
    h: i32,
    clock: Clock,
    palette: Option<Palette>,
    focus: Option<usize>,
    pins: &[Pin],
) -> Home {
    themed(w, h, h, clock, palette, focus, pins, Theme::Auto)
}

/// When a sheet opens over Home, keep its wallpaper without the clock,
/// shortcuts or app names. No desktop capture is needed.
pub fn wallpaper(w: i32, h: i32, clock: Clock, theme: Theme) -> Image {
    background(w, h, 0..h, DARK, theme.light(clock.hour))
}

/// The rows of the same landscape that the bar and the taskbar would cover.
pub fn foot(w: i32, h: i32, top: i32, hour: u16, theme: Theme, palette: Palette) -> Image {
    background(w, h, top..h, palette, theme.light(hour))
}

/// Everything but the landscape stays in the first `h` rows of `floor`.
#[allow(clippy::too_many_arguments)]
pub fn themed(
    w: i32,
    h: i32,
    floor: i32,
    clock: Clock,
    palette: Option<Palette>,
    focus: Option<usize>,
    pins: &[Pin],
    theme: Theme,
) -> Home {
    let palette = palette.unwrap_or_else(|| theme.palette(clock.hour));
    let mut image = background(w, floor, 0..floor, palette, theme.light(clock.hour));
    let mut targets = Vec::with_capacity(9);
    let mut lift = None;
    if w < 32 || h < 32 {
        return Home {
            image,
            targets,
            lift,
        };
    }
    let mut c = image.canvas();
    let u = Layout::build(w, h, false).unit as f32;
    let narrow = h > w;
    let margin = w.min(h * 2) / 17;
    let gap = ((u * 0.17).round() as i32).max(1);
    let room = w - 2 * margin;
    let tile = ((u * if narrow { 2.55 } else { 2.49 }).round() as i32)
        .max(80)
        .min((room - 3 * gap) / 4)
        .max(1);
    let base = h * 80 / 100;
    let tile_height = if narrow || tile < 92 {
        (tile * 82 / 100).min(h / 5).max(1)
    } else {
        (tile * 37 / 100).min(h / 8).max(32)
    };
    let left = (w - tile * 4 - gap * 3) / 2;
    for (i, (page, _)) in LINKS.iter().enumerate() {
        let area = Rect::new(
            left + i as i32 * (tile + gap),
            base - tile_height,
            tile,
            tile_height,
        );
        targets.push((area, Action::Open(*page)));
    }
    let columns = if narrow { 2 } else { 4 };
    let span = (tile + gap) * (4 / columns) - gap;
    let rows = if narrow && pins.len() > 2 { 2 } else { 1 };
    let card_h = (span * 80 / 100)
        .min((u * 2.16).round() as i32)
        .max(48)
        .min((base - tile_height - h * 37 / 100) / rows - gap);
    if card_h >= 40 && span >= 52 {
        for slot in 0..pins.len().min(4) {
            let col = slot as i32 % columns;
            let row = slot as i32 / columns;
            let r = Rect::new(
                left + col * (span + gap)
                    + (columns - (pins.len() as i32 - row * columns).min(columns)) * (span + gap)
                        / 2,
                base - tile_height - (rows - row) * (card_h + gap) - gap,
                span,
                card_h,
            );
            targets.push((r, Action::Favorite(slot)));
        }
    }
    let voice_h = ((u * 0.87).round() as i32).max(32).min(w / 9).min(h / 7);
    let voice_w = voice_h * 36 / 10;
    let voice = if narrow || w < 520 {
        Rect::new(w - margin - voice_w, h / 22, voice_w, voice_h)
    } else {
        Rect::new(w - left - voice_w, h / 5 - voice_h / 2, voice_w, voice_h)
    };
    targets.push((voice, Action::Open(Page::Neo)));

    let clock_y = h as f32 * if narrow { 0.213 } else { 0.202 };
    let size = (u * 1.12)
        .max(36.)
        .min(w as f32 * 0.153)
        .min(h as f32 * 0.157);
    let time = tabular(&format!("{:02}:{:02}", clock.hour, clock.minute));
    let line = date(clock);
    let date_size = (u * 0.30)
        .max(10.)
        .min((w - 2 * margin) as f32 / measure(Medium, 1., &line))
        .min(h as f32 * 0.048);
    let center = if narrow {
        w as f32 * 0.5
    } else {
        left as f32 + measure(Medium, size, &time) * 0.5
    };
    let clock_y = if narrow || w < 520 {
        clock_y.max(voice.bottom() as f32 + 0.51 * size)
    } else {
        clock_y
    };
    c.centered(Medium, size, center, clock_y, palette.text, &time);
    c.centered(
        Medium,
        date_size,
        if narrow {
            center
        } else {
            left as f32 + measure(Medium, date_size, &line) * 0.5
        },
        clock_y + size * 0.54 + date_size * 0.5,
        palette.text,
        &line,
    );
    if !palette.high {
        let first = targets[0].0;
        let last = targets[3].0;
        let pad = (u * 0.075).round().max(1.);
        let bar = Shape::new(
            first.x as f32 - pad,
            first.y as f32 - pad,
            (last.right() - first.x) as f32 + 2. * pad,
            first.h as f32 + 2. * pad,
            first.h as f32 * 0.14 + pad,
        );
        c.shadow(bar, u * 0.12, 0.22);
        c.fill(bar, 0xbf121820);
        c.stroke(bar, (u * 0.013).max(1.), 0x28ffffff);
    }

    for (i, &(r, action)) in targets.iter().enumerate() {
        let active = focus == Some(i);
        if let Action::Favorite(slot) = action {
            if let Some(motion) = home_cards::draw(&mut c, r, &pins[slot], palette, active) {
                lift = Some(motion);
            }
            continue;
        }
        let voice = action == Action::Open(Page::Neo);
        let (cx, cy) = ((r.x + r.w / 2) as f32, (r.y + r.h / 2) as f32);
        let h = r.h as f32;
        let shape = Shape::of(r, h * 0.14);
        let ink = if active && !palette.high {
            c.fill(shape, 0xfff1f4fa);
            DARK.on_blue
        } else if palette.high {
            c.fill(shape, if active { palette.blue } else { palette.island });
            c.stroke(shape, (u * 0.025).max(1.), palette.text);
            if active {
                palette.on_blue
            } else {
                palette.text
            }
        } else {
            if voice {
                c.fill(shape, 0x98131923);
                c.stroke(shape, (u * 0.012).max(1.), 0x31ffffff);
            }
            palette.text
        };
        if voice {
            let size = h * 0.29;
            let start = cx - (h * 0.58 + measure(Semi, size, action.label(pins))) / 2.;
            c.icon(icons::AUDIO_LINES, h * 0.39, start + h * 0.19, cy, ink);
            c.text(Semi, size, start + h * 0.58, cy, ink, action.label(pins));
        } else {
            let (page, _) = LINKS[i];
            shortcut_icon(&mut c, r, i, ink, 0.);
            if inline(r) {
                let (x, _) = shortcut_center(r, page);
                c.text(Semi, h * 0.265, x + h * 0.345, cy, ink, page.title());
            } else {
                c.centered(
                    Semi,
                    r.w as f32 * 0.141,
                    cx,
                    cy + h * 0.233,
                    ink,
                    action.label(pins),
                );
            }
        }
    }
    Home {
        image,
        targets,
        lift,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock() -> Clock {
        Clock {
            hour: 23,
            minute: 59,
            day: 30,
            weekday: 3,
            month: 9,
        }
    }

    fn high() -> Palette {
        Palette::system(0xffff_ffff, 0xff00_0000, 0xff00_376b, 0xffff_ffff)
    }

    fn sample() -> State {
        State {
            catalog: crate::launch::sample(),
            favorites: vec![3, 0, 2, 1, 4, 5],
            ..State::default()
        }
    }

    #[test]
    fn favorite_identity_survives_reindexing_but_never_transfers_to_another_target() {
        let mut s = sample();
        let before = pins(&s);
        assert_eq!(before.len(), 4);
        assert!(current(&before, &s));
        assert_eq!(before[0].resolve(0, &s), Some(3));
        s.catalog.swap(3, 0);
        assert_eq!(before[0].resolve(0, &s), None);
        assert!(!current(&before, &s));
        s.favorites.swap(0, 1);
        assert_eq!(before[0].resolve(0, &s), Some(0));
        assert!(current(&before, &s));
        // Even a new target with the same name and ID must not inherit a press.
        let old = s.catalog[0].clone();
        s.catalog[0] = s.catalog[1].clone();
        s.catalog[0].name = old.name;
        s.catalog[0].id = old.id;
        assert_eq!(before[0].resolve(0, &s), None);
        assert!(!current(&before, &s));
        s.favorites[0] = usize::MAX;
        assert!(pins(&s).is_empty());
        assert_eq!(before[0].resolve(usize::MAX, &s), None);
    }

    #[test]
    fn focus_follows_a_favorite_and_returns_to_the_menu_when_removed() {
        let mut state = sample();
        let old = pins(&state);
        state.favorites.swap(0, 3);
        let next = pins(&state);
        assert_eq!(Action::Favorite(0).moved(&old, &next), Action::Favorite(3));
        assert_eq!(
            Action::Favorite(0).moved(&old, &[]),
            Action::Open(Page::Library)
        );
        assert_eq!(
            Action::Open(Page::Files).moved(&old, &next),
            Action::Open(Page::Files)
        );
        assert_eq!(
            Action::Favorite(99).moved(&old, &next),
            Action::Open(Page::Library)
        );
    }

    #[test]
    fn running_hint_uses_no_captions_and_never_reroutes_a_press() {
        let mut s = sample();
        for &i in &s.favorites {
            s.catalog[i].exe.clear();
        }
        s.catalog[3].exe = "notes.exe".into();
        s.catalog[3].game = false;
        s.catalog[0].exe = "game.exe".into();
        s.catalog[0].game = true;
        let windows =
            ["NOTES.exe", "game.exe", "", "notes.exe"].map(|exe| crate::desktop::Window {
                hwnd: 1,
                pid: 3,
                exe: exe.into(),
                title: "Hidden title".into(),
            });
        let before = pins(&s);
        s.home_open = usage(&s, &windows);
        assert_eq!(s.home_open, [true, false, false, false]);
        assert!(!current(&before, &s));
        let after = pins(&s);
        assert!(current(&after, &s));
        assert!(before[0].same_target(&after[0]));
        assert_eq!(before[0].resolve(0, &s), Some(3));
        assert_eq!(
            Action::Favorite(0).button_name(&after),
            format!("{}, en uso", s.catalog[3].name)
        );
        let old = draw(800, 600, clock(), None, None, &before);
        let new = draw(800, 600, clock(), None, None, &after);
        assert_eq!(old.targets, new.targets);
        assert!(old.image != new.image);
        assert_eq!(usage(&s, &[]), [false; 4]);
    }

    #[test]
    fn a_late_icon_repaints_its_own_slot_and_keeps_the_accessible_name() {
        let mut s = sample();
        s.catalog[0].name = "Aplicación de prueba con un nombre muy largo".into();
        let before = pins(&s);
        s.icons = vec![Some(Rc::new(Image::new(32, 32, 0xffff_5000)))];
        let after = pins(&s);
        assert!(!current(&before, &s));
        assert!(current(&after, &s));
        assert!(after.iter().zip(&before).all(|(a, b)| a.same_target(b)));
        let first = draw(800, 600, clock(), None, None, &before);
        let second = draw(800, 600, clock(), None, None, &after);
        assert_eq!(first.targets, second.targets);
        let (r, action) = second.targets[5];
        assert_eq!(action.label(&after), s.catalog[0].name);
        assert_ne!(first.image, second.image);
        for (i, (a, b)) in first.image.px.iter().zip(&second.image.px).enumerate() {
            if a != b {
                assert!((r.x..r.right()).contains(&(i as i32 % 800)));
                assert!((r.y..r.bottom()).contains(&(i as i32 / 800)));
            }
        }
    }

    #[test]
    fn favorites_fit_above_the_actions_on_every_screen() {
        let pins = pins(&sample());
        for (w, h) in crate::layout::SCREENS {
            let view = draw(w, h, clock(), Some(high()), Some(4), &pins);
            assert_eq!(view.targets.len(), 9, "{w}x{h}");
            assert_eq!(view.targets[8].1, Action::Open(Page::Neo));
            assert!(view.lift.is_none());
            for (i, &(r, action)) in view.targets.iter().enumerate() {
                assert!(r.x >= 0 && r.y >= 0 && r.right() <= w && r.bottom() <= h * 85 / 100);
                assert!(r.h >= 32 && r.w >= 44, "{w}x{h} {r:?}");
                if let Action::Favorite(slot) = action {
                    assert_eq!(slot + 4, i);
                    assert!(r.bottom() < view.targets[0].0.y);
                    assert!(r.y > view.targets[8].0.bottom());
                    assert_eq!(action.label(&pins), pins[slot].app.name);
                }
                for &(other, _) in &view.targets[..i] {
                    assert_eq!(other.intersect(r), Rect::default());
                }
            }
        }
    }

    #[test]
    fn directions_wrap_in_each_row_and_tab_visits_every_action_exactly_once() {
        let pins = pins(&sample());
        for (w, h) in [(640, 480), (480, 640)] {
            for n in 0..=4 {
                let view = draw(w, h, clock(), Some(high()), None, &pins[..n]);
                let t = &view.targets;
                let voice = t.len() - 1;
                let go = |key, i| destination(key, Some(i), t).unwrap();
                assert_eq!(destination(Key::Right, None, t), Some(0));
                assert_eq!(go(Key::Left, 0), 3);
                assert_eq!(go(Key::Right, 3), 0);
                assert_eq!(go(Key::PrevTab, 0), voice);
                assert_eq!(go(Key::NextTab, voice), 0);
                assert_eq!(
                    go(Key::Up, 0),
                    if n == 0 {
                        voice
                    } else if h > w && n > 2 {
                        6
                    } else {
                        4
                    }
                );
                for i in 0..voice {
                    let j = go(Key::Right, i);
                    assert_ne!(j, voice);
                    assert_eq!(go(Key::Left, j), i);
                    assert_eq!(t[i].0.y, t[j].0.y);
                    assert_eq!(go(Key::NextTab, i), i + 1);
                    assert_eq!(go(Key::PrevTab, i + 1), i);
                    assert_eq!(go(Key::Back, i), 0);
                    assert_eq!(go(Key::Up, go(Key::Up, go(Key::Up, i))), voice);
                }
                assert!(go(Key::Down, go(Key::Down, go(Key::Down, voice))) < 4);
            }
        }
        assert_eq!(destination(Key::Left, None, &[]), None);
    }

    #[test]
    fn app_lift_is_local_reversible_and_independent_of_frame_rate() {
        let mut state = sample();
        state.icons = vec![Some(Rc::new(Image::new(48, 48, 0xbb20_60b0)))];
        let pins = pins(&state);
        for (w, h) in [(320, 240), (480, 800), (1280, 800)] {
            for i in [4, 5] {
                let view = draw(w, h, clock(), None, Some(i), &pins);
                let r = view.targets[i].0;
                let motion = view.lift.unwrap();
                let mut animated = view.image.clone();
                for ms in [0, 67, 97, 40, ICON_MS, u64::MAX] {
                    let mut canvas = animated.canvas();
                    canvas.within(r);
                    motion.paint(&mut canvas, ms);
                    assert_eq!(canvas.clip, r);
                    if ms >= ICON_MS {
                        assert!(animated == view.image);
                    } else if ms == 67 {
                        assert!(animated != view.image);
                        for (j, (a, b)) in animated.px.iter().zip(&view.image.px).enumerate() {
                            if a != b {
                                assert!((r.x..r.right()).contains(&(j as i32 % w)));
                                assert!((r.y..r.y + 7 * r.h / 10).contains(&(j as i32 / w)));
                            }
                        }
                    } else if ms == 40 {
                        let mut fresh = view.image.clone();
                        motion.paint(&mut fresh.canvas(), ms);
                        assert!(fresh == animated);
                    }
                }
            }
        }
    }

    #[test]
    fn the_four_light_changes_preserve_controls_and_skip_high_contrast() {
        let mut skies = Vec::new();
        for (hour, end, light) in [
            (6, 9, Light::Dawn),
            (10, 17, Light::Day),
            (18, 20, Light::Dusk),
            (21, 5, Light::Night),
        ] {
            assert_eq!(Light::at(hour), light);
            assert_eq!(Light::at(end), light);
            let render = |hour| background(480, 320, 0..320, DARK, Light::at(hour));
            let first = render(hour);
            assert!(first == render(end));
            assert!(!skies.contains(&first.px[0]));
            skies.push(first.px[0]);
            assert!(first.px.iter().all(|p| p >> 24 == 255));
            assert!(
                background(480, 320, 0..320, high(), light)
                    .px
                    .iter()
                    .all(|&p| p == high().island)
            );
            assert!(LANDSCAPE.with_borrow(Option::is_none));
            assert!(first == render(hour));
        }
    }

    #[test]
    fn buttons_fit_both_orientations_above_the_bar() {
        for (w, h) in crate::layout::SCREENS {
            let view = draw(w, h, clock(), Some(high()), None, &[]);
            assert_eq!(view.targets.len(), 5);
            let screen = Rect::new(0, 0, w, h * 85 / 100);
            for (i, &(r, action)) in view.targets.iter().enumerate() {
                assert_eq!(r.intersect(screen), r, "{w}x{h}");
                assert!(r.h >= 32 && r.w >= 44, "{w}x{h} {r:?}");
                let width = if action == Action::Open(Page::Neo) {
                    r.h as f32 * 0.58 + measure(Semi, r.h as f32 * 0.29, action.label(&[]))
                } else if inline(r) {
                    r.h as f32 * 0.54 + measure(Semi, r.h as f32 * 0.265, action.label(&[]))
                } else {
                    measure(Semi, r.w as f32 * 0.141, action.label(&[]))
                };
                assert!(width < r.w as f32 * 0.92, "{w}x{h} {}", action.label(&[]));
                for &(other, _) in &view.targets[..i] {
                    assert_eq!(r.intersect(other), Rect::default());
                }
            }
            assert_eq!(view.targets[4].1, Action::Open(Page::Neo));
        }
    }

    #[test]
    fn focus_highlights_just_its_own_control_in_system_colors() {
        let palette = high();
        let render = |i| draw(640, 480, clock(), Some(palette), i, &[]);
        let initial = render(None);
        assert_eq!(initial.image.px[0], palette.island);
        for (i, &(area, _)) in initial.targets.iter().enumerate() {
            let focused = render(Some(i));
            assert_eq!(initial.targets, focused.targets);
            let mut selected = 0;
            for (n, (&a, &b)) in initial.image.px.iter().zip(&focused.image.px).enumerate() {
                if a != b {
                    let (x, y) = (n as i32 % 640, n as i32 / 640);
                    assert!(x >= area.x && x < area.right() && y >= area.y && y < area.bottom());
                    selected += i32::from(b == palette.blue);
                }
            }
            assert!(selected > area.w * area.h / 2);
        }
    }

    #[test]
    fn themes_cycle_and_a_sheet_gets_the_same_clean_fabric() {
        let c = clock();
        let mut theme = Theme::Auto;
        let mut backgrounds = Vec::new();
        for (i, t) in [Theme::Blue, Theme::Jade, Theme::Ember, Theme::Graphite]
            .into_iter()
            .enumerate()
        {
            theme = theme.next();
            assert_eq!(t, theme);
            assert_eq!(Theme::from_code((i + 1) as u8), theme);
            let wall = wallpaper(800, 500, c, theme);
            assert_eq!(
                wall.px,
                wallpaper(800, 500, Clock { hour: 21, ..c }, theme).px
            );
            assert!(!backgrounds.contains(&wall.px[144]));
            backgrounds.push(wall.px[144]);
            let home = themed(800, 500, 500, c, None, None, &[], theme);
            assert_ne!(wall.px, home.image.px);
            assert_eq!(wall.px[144], home.image.px[144]);
        }
        assert_eq!(theme.next(), Theme::Auto);
        assert_eq!(Theme::from_code(255), Theme::Auto);
    }

    #[test]
    fn the_landscape_goes_on_behind_the_bar() {
        let (c, theme) = (clock(), Theme::Ember);
        let wall = wallpaper(640, 480, c, theme);
        let home = themed(640, 400, 480, c, None, None, &[], theme);
        let foot = |palette| foot(640, 480, 400, c.hour, theme, palette);
        assert_eq!((home.image.h, foot(DARK).h), (480, 80));
        // Nothing of its own near the bar: what covers it leaves no seam.
        assert_eq!(home.image.px[390 * 640..], wall.px[390 * 640..]);
        assert_eq!(foot(DARK).px, wall.px[400 * 640..]);
        assert_eq!(home.targets, draw(640, 400, c, None, None, &[]).targets);
        assert!(foot(high()).px.iter().all(|&p| p == high().island));
    }

    #[test]
    fn clock_and_focus_keep_the_landscape_but_never_leave_old_text() {
        let a = draw(640, 480, clock(), None, None, &[]);
        let address = || LANDSCAPE.with_borrow(|im| im.as_ref().map(|(_, img)| img.px.as_ptr()));
        let cache = address().unwrap();
        let b = draw(
            640,
            480,
            Clock {
                minute: 0,
                hour: 0,
                ..clock()
            },
            None,
            Some(3),
            &[],
        );
        assert_eq!(address(), Some(cache));
        assert_ne!(a.image, b.image);
        assert_eq!(a.targets, b.targets);
        assert_eq!(a.image, draw(640, 480, clock(), None, None, &[]).image);
        assert!(a.image.px.iter().all(|p| p >> 24 == 255));
        let rotated = draw(480, 640, clock(), None, None, &[]);
        assert_eq!((rotated.image.w, rotated.image.h), (480, 640));
        clear_cache();
        assert!(address().is_none());
    }

    #[test]
    fn icon_motion_is_local_and_restores_the_original_frame_even_after_skips() {
        for (w, h) in [(320, 240), (480, 800), (1280, 800)] {
            for index in 0..LINKS.len() {
                let home = draw(w, h, clock(), None, Some(index), &[]);
                let r = home.targets[index].0;
                let mut animated = home.image.clone();
                for elapsed in [0, 7, 67, 84, 156, 22, ICON_MS, u64::MAX] {
                    let mut canvas = animated.canvas();
                    canvas.within(r);
                    animate_icon(&mut canvas, r, index, elapsed);
                    assert_eq!(canvas.clip, r);
                    if elapsed >= ICON_MS {
                        assert!(animated == home.image, "{w}x{h} icon {index}");
                    } else if elapsed == 67 {
                        assert!(animated != home.image);
                        // The border, label and neighbouring controls are stable.
                        for (n, (&a, &b)) in animated.px.iter().zip(&home.image.px).enumerate() {
                            if a != b {
                                let (x, y) = (n as i32 % w - r.x, n as i32 / w - r.y);
                                if inline(r) {
                                    let (cx, cy) = shortcut_center(r, LINKS[index].0);
                                    assert!((x + r.x - cx as i32).abs() <= r.h / 4);
                                    assert!((y + r.y - cy as i32).abs() <= r.h / 4 + 1);
                                } else {
                                    assert!((r.w / 4..3 * r.w / 4).contains(&x));
                                    assert!((r.h / 10..r.h * 3 / 5).contains(&y));
                                }
                            }
                        }
                    } else if elapsed == 22 {
                        let mut fresh = home.image.clone();
                        animate_icon(&mut fresh.canvas(), r, index, elapsed);
                        assert!(animated == fresh);
                    }
                }
            }
        }
    }

    #[test]
    fn voice_and_stale_indices_never_animate() {
        let home = draw(640, 480, clock(), None, Some(4), &[]);
        let mut frame = home.image.clone();
        for index in [4, usize::MAX] {
            animate_icon(&mut frame.canvas(), home.targets[4].0, index, 60);
        }
        assert!(frame == home.image);
    }

    #[test]
    #[ignore = "measurement: cargo test --release --lib home::tests::cost -- --ignored --nocapture"]
    fn cost() {
        use std::{hint::black_box, time::Instant};
        for (w, h) in [(2560, 1600), (1600, 2560)] {
            clear_cache();
            let pins = pins(&sample());
            let time = |focus| {
                let start = Instant::now();
                let home = black_box(draw(w, h, clock(), None, focus, &pins));
                let ms = start.elapsed().as_secs_f64() * 1000.;
                drop(home);
                ms
            };
            let first = time(None);
            let mut samples: Vec<_> = (0..100).map(|i| time(Some(i % 5))).collect();
            samples.sort_by(f64::total_cmp);
            let mut active = draw(w, h, clock(), None, Some(0), &[]);
            let rect = active.targets[0].0;
            let mut canvas = active.image.canvas();
            let mut updates: Vec<_> = (0..1000)
                .map(|i| {
                    let start = Instant::now();
                    animate_icon(black_box(&mut canvas), rect, 0, (i * 7) % (ICON_MS + 1));
                    start.elapsed().as_secs_f64() * 1e6
                })
                .collect();
            updates.sort_by(f64::total_cmp);
            println!(
                "{w}x{h}: first {first:.2} ms, focus median {:.2} ms, p95 {:.2} ms, icon median {:.2} µs, p95 {:.2} µs",
                samples[49], samples[94], updates[499], updates[949]
            );
        }
    }
}
