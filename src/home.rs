//! The desktop behind the panel during a rehearsal. No OS, captures or files.
use crate::{
    canvas::{
        Canvas,
        Face::{Display, Medium, Semi},
        Image, Shape, measure, mix, tabular,
    },
    home_cards, icons,
    input::Action as Key,
    launch::App,
    layout::{Layout, Rect},
    panel::Page,
    ui::{Clock, DARK, Palette, State},
};
use std::{cell::RefCell, rc::Rc};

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
    Exit,
}

impl Action {
    pub fn label(self, pins: &[Pin]) -> &str {
        match self {
            Self::Open(page) => page.title(),
            Self::Favorite(slot) => pins.get(slot).map_or("Aplicación", |p| &p.app.name),
            Self::Exit => "Salir del ensayo",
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
            .map_or(Self::Open(Page::Apps), Self::Favorite)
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
    let exit = n.checked_sub(1)?;
    let focus = focus.filter(|&i| i < n);
    match key {
        Key::PrevTab => return Some(focus.map_or(exit, |i| (i + exit) % n)),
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
        let y = if i == exit { targets[0].0.y } else { r.y };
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

const LINKS: [(Page, char, u32); 4] = [
    (Page::Apps, icons::LAYOUT_GRID, 0xff8a_d8ff),
    (Page::Windows, icons::APP_WINDOW, 0xff88_e4c7),
    (Page::Files, icons::FOLDER, 0xffff_ca78),
    (Page::Controls, icons::SLIDERS_HORIZONTAL, 0xffc7_b5ff),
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
    let (page, glyph, _) = LINKS[index];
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
    let Some(&(page, _, _)) = LINKS.get(index) else {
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
    c.fill(Shape::of(inner, 0.), DARK.blue);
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

thread_local! {
    // Keep one still per window thread. Ordinary clock and focus changes
    // reuse the landscape, including the stars, with no background timer.
    static LANDSCAPE: RefCell<Option<(Light, Image)>> = const { RefCell::new(None) };
}

pub fn clear_cache() {
    LANDSCAPE.take();
}

fn background(w: i32, h: i32, palette: Palette, light: Light) -> Image {
    if palette.high || w < 32 || h < 32 {
        clear_cache();
        return Image::new(w, h, palette.island);
    }
    LANDSCAPE.with_borrow_mut(|cached| {
        if cached
            .as_ref()
            .is_some_and(|(key, im)| *key != light || (im.w, im.h) != (w as usize, h as usize))
        {
            *cached = None;
        }
        cached
            .get_or_insert_with(|| (light, lake(w, h, light)))
            .1
            .clone()
    })
}

fn blend(from: u32, to: u32, t: f32) -> u32 {
    mix(from, to, (256. * t.clamp(0., 1.)) as u32)
}

/// Draw the sky and mountains first so that the lake reflects the actual
/// skyline. Local time selects a palette, without location or weather data.
fn lake(w: i32, h: i32, light: Light) -> Image {
    let mut image = Image::new(w, h, 0);
    let (width, height) = (w as f32, h as f32);
    let (sky, glow_color, disc, ridges_color, water_color, altitude) = match light {
        Light::Dawn => (
            [0xff101e40, 0xff3c548c, 0xffbc99ba, 0xffffc592],
            0xffffce9e,
            0xffffefc9,
            [
                (0xff7c709d, 0xffcb98aa),
                (0xff545485, 0xff99779e),
                (0xff273e68, 0xff5d5988),
            ],
            0xffb585a2,
            0.342,
        ),
        Light::Day => (
            [0xff0a3052, 0xff11628c, 0xff7ecbe7, 0xffffedc6],
            0xffc7efff,
            0xfffff8dd,
            [
                (0xff5685a6, 0xffbcd8dd),
                (0xff235978, 0xff5a9da7),
                (0xff103754, 0xff2a6e83),
            ],
            0xff57acd0,
            0.279,
        ),
        Light::Dusk => (
            [0xff21173e, 0xff694680, 0xfffb8470, 0xffffbe60],
            0xffff954c,
            0xffffe19f,
            [
                (0xff944569, 0xffec9168),
                (0xff533563, 0xffab5575),
                (0xff2d234c, 0xff633962),
            ],
            0xffc15e6a,
            0.408,
        ),
        Light::Night => (
            [0xff060d27, 0xff18245b, 0xff414787, 0xff8993d0],
            0xff6a86d3,
            0xffe6f4ff,
            [
                (0xff303766, 0xff59639f),
                (0xff182756, 0xff394279),
                (0xff0e1838, 0xff282e60),
            ],
            0xff293a74,
            0.312,
        ),
    };
    let (sx, sy) = (width * 0.755, height * altitude);
    let radius =
        (height * 0.065).min(width * 0.096) * if light == Light::Night { 0.77 } else { 1. };
    let horizon = h * 59 / 100;
    let mut c = image.canvas();
    for y in 0..horizon {
        let v = y as f32 / height;
        let upper = blend(sky[0], sky[1], v / 0.24);
        let middle = blend(upper, sky[2], (v - 0.24) / 0.16);
        let horizon_color = blend(middle, sky[3], (v - 0.40) / 0.096);
        let dy = (y as f32 - sy) / (radius * 4.7);
        for (x, pixel) in c.row(y, 0, w).iter_mut().enumerate() {
            let dx = (x as f32 - sx) / (radius * 4.3);
            let glow = (1. - dx * dx - dy * dy).max(0.);
            *pixel = blend(horizon_color, glow_color, glow * glow * 0.96);
        }
    }
    if light == Light::Night {
        // A soft ribbon of light behind a fixed star field. Leave the clock
        // and date on a quiet background in both orientations.
        for x in 0..w {
            let u = x as f32 / width;
            let crest = 0.31 + 0.064 * (u * 9.).sin() + 0.014 * (u * 26.).cos();
            let strength = 0.24 + 0.10 * (u * 39.).sin() + 0.04 * (u * 154.).cos();
            let tint = blend(0xff34efce, 0xffab81ff, (u - 0.39) * 4.);
            for y in (h / 12)..(h * 45 / 100) {
                let dy = crest - y as f32 / height;
                let falloff = (1. - dy.abs() * if dy < 0. { 26. } else { 6. }).max(0.);
                let p = &mut c.row(y, x, x + 1)[0];
                *p = blend(*p, tint, strength * falloff * falloff);
            }
        }
        let mut seed = 1342_u32;
        let mut unit = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) as f32 / 65535.
        };
        for _ in 0..210 {
            let (x, y, bright) = (unit() * width, unit() * height * 0.43, unit());
            if (x < 0.5 * width && y < height * 0.27) || (x - sx).hypot(y - sy) < 1.5 * radius {
                continue;
            }
            let size = (radius * (0.008 + 0.028 * bright.powi(3))).max(0.52);
            c.fill(
                Shape::circle(x, y, size),
                ((70. + 165. * bright) as u32) << 24 | 0xdcf8ff,
            );
        }
    }
    c.fill(Shape::circle(sx, sy, radius), disc);
    if light == Light::Night {
        for (x, y, r) in [
            (-0.25, -0.44, 0.21),
            (0.32, 0.23, 0.27),
            (0.51, -0.16, 0.09),
            (-0.37, 0.47, 0.11),
        ] {
            c.fill(
                Shape::circle(sx + x * radius, sy + y * radius, r * radius),
                0x167196dd,
            );
        }
    }

    // A broad valley under the sun. The smaller ripples give only the distant
    // ridges a rocky edge. Precompute the profile once per column.
    let ridges: Vec<_> = (0..w)
        .map(|x| {
            let t = x as f32 / width;
            let crags =
                (t * 41.).sin() * 0.010 + (t * 83.).cos() * 0.004 + (t * 177.).sin() * 0.002;
            let valley = (t - 0.755).abs();
            [
                0.483 - valley * 0.108 + 0.022 * (t * 19.).sin() + crags,
                0.514 - valley * 0.072 + 0.032 * (t * 14. + 2.).cos() + crags * 0.46,
                0.553 - valley * 0.153 + 0.040 * (t * 10. + 1.).sin(),
            ]
            .map(|v| v * height)
        })
        .collect();
    for y in (h * 30 / 100)..horizon {
        let v = y as f32 / height;
        let colors = std::array::from_fn::<_, 3, _>(|i| {
            let (start, end) = ridges_color[i];
            blend(
                start,
                end,
                [(v - 0.39) * 6., (v - 0.43) * 6., (v - 0.48) * 8.][i],
            )
        });
        for (pixel, profile) in c.row(y, 0, w).iter_mut().zip(&ridges) {
            for (&top, color) in profile.iter().zip(colors) {
                if y as f32 > top {
                    *pixel = blend(*pixel, color, y as f32 - top);
                }
            }
        }
    }

    // Small horizontal ripples stretch the warm reflection towards the viewer.
    let mut seed = 43_u32;
    for y in horizon..h {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let ripple = (seed >> 16) as f32 / 65535.;
        let v = (y - horizon) as f32 / (h - horizon) as f32;
        let source = (horizon - 1 - (height * v * (0.32 + ripple * 0.05)) as i32).max(0);
        let (above, row) = image.px.split_at_mut((y * w) as usize);
        let sky = &above[(source * w) as usize..];
        let water = blend(water_color, 0xff1a_3759, v * 1.6);
        let depth = (120. + 136. * (v * 1.45).min(1.)) as u32;
        let span = radius * (0.12 + ripple * 1.24 + v * 1.4);
        for (x, pixel) in row[..w as usize].iter_mut().enumerate() {
            let shine = (1. - (x as f32 - sx).abs() / span).max(0.);
            let reflected = mix(sky[x], water, depth);
            *pixel = blend(
                reflected,
                blend(glow_color, disc, 0.18),
                shine * (0.50 + ripple) * (1. - v * 1.2),
            );
        }
    }
    // Two dark headlands frame the water and leave a quiet area for the dock.
    for x in 0..w {
        let t = x as f32 / width;
        let left = 0.54 + t * 0.52 + 0.027 * (t * 16.).cos();
        let right = 1.75 - t * 1.11 + 0.04 * (t * 22.).sin() + 0.011 * (t * 46.).cos();
        let bank = left.min(right);
        let front = 0.86 - 0.09 * (t * 5. + 0.34).cos() + 0.034 * (t * 12.).sin();
        for (top, color, bottom) in [
            (bank, 0xff24_3d63, 0xff13_2547),
            (front, 0xff10_2442, 0xff09_1429),
        ] {
            let top = top * height;
            for y in (top as i32)..h {
                let dy = y as f32 + 1. - top;
                let p = &mut image.px[(y * w + x) as usize];
                *p = blend(*p, blend(color, bottom, dy / height * 5.), dy);
            }
        }
    }
    image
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
    let palette = palette.unwrap_or(DARK);
    let mut image = background(w, h, palette, Light::at(clock.hour));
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
    let tile = ((u * if narrow { 2.55 } else { 2.68 }).round() as i32)
        .max(80)
        .min((room - 3 * gap) / 4)
        .max(1);
    let base = h * 82 / 100;
    let tile_height = if narrow || tile < 92 {
        (tile * 82 / 100).min(h / 5).max(1)
    } else {
        (tile * 37 / 100).min(h / 8).max(32)
    };
    let left = if narrow {
        (w - tile * 4 - gap * 3) / 2
    } else {
        margin
    };
    for (i, (page, _, _)) in LINKS.iter().enumerate() {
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
                left + col * (span + gap),
                base - tile_height - (rows - row) * (card_h + gap),
                span,
                card_h,
            );
            targets.push((r, Action::Favorite(slot)));
        }
    }
    let exit_h = (u.round() as i32).max(32).min(w / 9).min(h / 7);
    let exit_w = exit_h * 39 / 10;
    let exit = Rect::new(w - margin - exit_w, h / 18, exit_w, exit_h);
    targets.push((exit, Action::Exit));

    let clock_y = h as f32 * if narrow { 0.178 } else { 0.096 };
    let size = (u * if narrow { 1.70 } else { 1.56 })
        .max(36.)
        .min(w as f32 * 0.153)
        .min(h as f32 * 0.157);
    let time = tabular(&format!("{:02}:{:02}", clock.hour, clock.minute));
    let line = date(clock);
    let date_size = (u * 0.335)
        .max(10.)
        .min((w - 2 * margin) as f32 / measure(Medium, 1., &line))
        .min(h as f32 * 0.048);
    c.text(
        Display,
        size,
        margin as f32 - size * 0.03,
        clock_y,
        palette.text,
        &time,
    );
    c.text(
        Medium,
        date_size,
        margin as f32,
        clock_y + size * 0.54 + date_size * 0.55,
        palette.text,
        &line,
    );

    for (i, &(r, action)) in targets.iter().enumerate() {
        let active = focus == Some(i);
        if let Action::Favorite(slot) = action {
            if let Some(motion) = home_cards::draw(&mut c, r, slot, &pins[slot], palette, active) {
                lift = Some(motion);
            }
            continue;
        }
        let exit = action == Action::Exit;
        let (cx, cy) = ((r.x + r.w / 2) as f32, (r.y + r.h / 2) as f32);
        let h = r.h as f32;
        let shape = Shape::of(r, if exit { h / 2. } else { h * 0.24 });
        let (fill, ink, border) = if active {
            (palette.blue, palette.on_blue, palette.text)
        } else if palette.high {
            (palette.island, palette.text, palette.text)
        } else {
            (0xe70c_1425, palette.text, 0x45ff_ffff)
        };
        if !palette.high {
            c.shadow(shape, u * 0.13, 0.22);
        }
        c.fill(shape, fill);
        let stroke = if active {
            0.045
        } else if palette.high {
            0.025
        } else {
            0.012
        };
        c.stroke(
            shape,
            (u * stroke).max(if active { 2. } else { 1. }),
            border,
        );
        if exit {
            let size = h * 0.29;
            let start = cx - (h * 0.58 + measure(Semi, size, action.label(pins))) / 2.;
            c.icon(icons::LOG_OUT, h * 0.39, start + h * 0.19, cy, ink);
            c.text(Semi, size, start + h * 0.58, cy, ink, action.label(pins));
        } else {
            let (page, _, tint) = LINKS[i];
            shortcut_icon(
                &mut c,
                r,
                i,
                if palette.high || active { ink } else { tint },
                0.,
            );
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
            Action::Open(Page::Apps)
        );
        assert_eq!(
            Action::Open(Page::Files).moved(&old, &next),
            Action::Open(Page::Files)
        );
        assert_eq!(
            Action::Favorite(99).moved(&old, &next),
            Action::Open(Page::Apps)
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
            assert_eq!(view.targets[8].1, Action::Exit);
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
                let exit = t.len() - 1;
                let go = |key, i| destination(key, Some(i), t).unwrap();
                assert_eq!(destination(Key::Right, None, t), Some(0));
                assert_eq!(go(Key::Left, 0), 3);
                assert_eq!(go(Key::Right, 3), 0);
                assert_eq!(go(Key::PrevTab, 0), exit);
                assert_eq!(go(Key::NextTab, exit), 0);
                assert_eq!(
                    go(Key::Up, 0),
                    if n == 0 {
                        exit
                    } else if h > w && n > 2 {
                        6
                    } else {
                        4
                    }
                );
                for i in 0..exit {
                    let j = go(Key::Right, i);
                    assert_ne!(j, exit);
                    assert_eq!(go(Key::Left, j), i);
                    assert_eq!(t[i].0.y, t[j].0.y);
                    assert_eq!(go(Key::NextTab, i), i + 1);
                    assert_eq!(go(Key::PrevTab, i + 1), i);
                    assert_eq!(go(Key::Back, i), 0);
                    assert_eq!(go(Key::Up, go(Key::Up, go(Key::Up, i))), exit);
                }
                assert!(go(Key::Down, go(Key::Down, go(Key::Down, exit))) < 4);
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
            let render = |hour| background(480, 320, DARK, Light::at(hour));
            let first = render(hour);
            assert!(first == render(end));
            assert!(!skies.contains(&first.px[0]));
            skies.push(first.px[0]);
            assert!(first.px.iter().all(|p| p >> 24 == 255));
            assert!(
                background(480, 320, high(), light)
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
                let width = if action == Action::Exit {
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
            assert_eq!(view.targets[4].1, Action::Exit);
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
    fn exit_and_stale_indices_never_animate() {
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
