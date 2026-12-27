//! The desktop behind the panel during a rehearsal. No OS, captures or files.
use crate::{
    canvas::{
        Canvas,
        Face::{Display, Medium, Semi},
        Image, Shape, measure, mix, tabular,
    },
    icons,
    layout::{Layout, Rect},
    panel::Page,
    ui::{Clock, DARK, Palette},
};
use std::cell::RefCell;

pub struct Home {
    pub image: Image,
    pub targets: Vec<(Rect, Action)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open(Page),
    Exit,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Open(page) => page.title(),
            Self::Exit => "Salir del ensayo",
        }
    }
}

const LINKS: [(Page, char, u32); 4] = [
    (Page::Apps, icons::LAYOUT_GRID, 0xff8a_d8ff),
    (Page::Windows, icons::APP_WINDOW, 0xff88_e4c7),
    (Page::Files, icons::FOLDER, 0xffff_ca78),
    (Page::Controls, icons::SLIDERS_HORIZONTAL, 0xffc7_b5ff),
];

pub const ICON_MS: u64 = 165;

fn shortcut_icon(c: &mut Canvas<'_>, rect: Rect, glyph: char, ink: u32, lift: f32) {
    let h = rect.h as f32;
    let cx = (rect.x + rect.w / 2) as f32;
    let cy = (rect.y + rect.h / 2) as f32 - h * 0.125;
    // Two pixels at a time keep both edges on the same pixel grid and bound
    // the number of sizes in the glyph cache, even on a 144 Hz display.
    let size = h * 0.37 + 2. * (h * 0.022 * lift).round();
    c.icon(glyph, size, cx, cy - (h * 0.036 * lift).round(), ink);
}

/// Update only a focused DARK shortcut. The host skips this for high contrast
/// and reduced motion. Paint once more at ICON_MS to restore the exact still.
pub fn animate_icon(c: &mut Canvas<'_>, rect: Rect, index: usize, elapsed_ms: u64) {
    let Some(&(_, glyph, _)) = LINKS.get(index) else {
        return;
    };
    if rect.h < 32 || rect.w < rect.h {
        return;
    }
    let half = rect.h / 4;
    let inner = Rect::new(
        rect.x + rect.w / 2 - half,
        rect.y + rect.h / 10,
        2 * half,
        rect.h / 2,
    );
    let previous = c.clip;
    c.within(inner.intersect(previous));
    c.fill(Shape::of(inner, 0.), DARK.blue);
    // Start just below the resting position, crest at 67 ms, settle at zero
    // velocity. Absolute time makes skipped frames and interruptions harmless.
    let t = elapsed_ms.min(ICON_MS) as f32 / ICON_MS as f32;
    shortcut_icon(
        c,
        rect,
        glyph,
        DARK.on_blue,
        (9. * t - 1.) * (1. - t).powi(2),
    );
    c.within(previous);
}

thread_local! {
    // Keep at most one landscape on the window thread. The clock, palette and
    // focused button don't invalidate it. Home still owns an independent frame.
    static LANDSCAPE: RefCell<Option<Image>> = const { RefCell::new(None) };
}

pub fn clear_cache() {
    LANDSCAPE.take();
}

fn background(w: i32, h: i32, palette: Palette) -> Image {
    if palette.high || w < 32 || h < 32 {
        clear_cache();
        return Image::new(w, h, palette.island);
    }
    LANDSCAPE.with_borrow_mut(|cached| {
        if cached
            .as_ref()
            .is_some_and(|im| (im.w, im.h) != (w as usize, h as usize))
        {
            *cached = None;
        }
        cached.get_or_insert_with(|| sunrise(w, h)).clone()
    })
}

fn blend(from: u32, to: u32, t: f32) -> u32 {
    mix(from, to, (256. * t.clamp(0., 1.)) as u32)
}

/// A clear morning above a lake. Draw the sky and mountains first so that the
/// water can reflect the actual skyline, including the sun in portrait mode.
fn sunrise(w: i32, h: i32) -> Image {
    let mut image = Image::new(w, h, 0);
    let (width, height) = (w as f32, h as f32);
    let (sx, sy) = (width * 0.755, height * 0.342);
    let radius = (height * 0.065).min(width * 0.096);
    let horizon = h * 59 / 100;
    let mut c = image.canvas();
    for y in 0..horizon {
        let v = y as f32 / height;
        let night = blend(0xff10_1e40, 0xff3c_548c, v / 0.24);
        let sky = blend(night, 0xffbc_99ba, (v - 0.24) / 0.16);
        let light = blend(sky, 0xffff_c592, (v - 0.40) / 0.096);
        let dy = (y as f32 - sy) / (radius * 4.7);
        for (x, pixel) in c.row(y, 0, w).iter_mut().enumerate() {
            let dx = (x as f32 - sx) / (radius * 4.3);
            let glow = (1. - dx * dx - dy * dy).max(0.);
            *pixel = blend(light, 0xffff_ce9e, glow * glow * 0.96);
        }
    }
    c.fill(Shape::circle(sx, sy, radius), 0xffff_efc9);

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
        let colors = [
            blend(0xff7c_709d, 0xffcb_98aa, (v - 0.39) * 6.),
            blend(0xff54_5485, 0xff99_779e, (v - 0.43) * 6.),
            blend(0xff27_3e68, 0xff5d_5988, (v - 0.48) * 8.),
        ];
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
        let water = blend(0xffb5_85a2, 0xff1a_3759, v * 1.6);
        let depth = (120. + 136. * (v * 1.45).min(1.)) as u32;
        let span = radius * (0.12 + ripple * 1.24 + v * 1.4);
        for (x, pixel) in row[..w as usize].iter_mut().enumerate() {
            let shine = (1. - (x as f32 - sx).abs() / span).max(0.);
            let reflected = mix(sky[x], water, depth);
            *pixel = blend(
                reflected,
                0xffff_d1a2,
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
pub fn draw(w: i32, h: i32, clock: Clock, palette: Option<Palette>, focus: Option<usize>) -> Home {
    let palette = palette.unwrap_or(DARK);
    let mut image = background(w, h, palette);
    let mut targets = Vec::with_capacity(5);
    if w < 32 || h < 32 {
        return Home { image, targets };
    }
    let mut c = image.canvas();
    let u = Layout::build(w, h, false).unit as f32;
    let narrow = h > w;
    let margin = w.min(h * 2) / 17;
    let gap = ((u * 0.17).round() as i32).max(1);
    let tile = ((u * if narrow { 2.15 } else { 1.63 }).round() as i32)
        .max(76)
        .min((w - 2 * margin - 3 * gap) / 4)
        .min(h / 3);
    let base = h * 79 / 100;
    let tile_height = (tile * 82 / 100).max(1);
    let left = if w < h {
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
            let start = cx - (h * 0.58 + measure(Semi, size, action.label())) / 2.;
            c.icon(icons::LOG_OUT, h * 0.39, start + h * 0.19, cy, ink);
            c.text(Semi, size, start + h * 0.58, cy, ink, action.label());
        } else {
            let (_, icon, tint) = LINKS[i];
            shortcut_icon(
                &mut c,
                r,
                icon,
                if palette.high || active { ink } else { tint },
                0.,
            );
            c.centered(
                Semi,
                r.w as f32 * 0.141,
                cx,
                cy + h * 0.233,
                ink,
                action.label(),
            );
        }
    }
    Home { image, targets }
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

    #[test]
    fn buttons_fit_both_orientations_above_the_bar() {
        for (w, h) in crate::layout::SCREENS {
            let view = draw(w, h, clock(), Some(high()), None);
            assert_eq!(view.targets.len(), 5);
            let screen = Rect::new(0, 0, w, h * 85 / 100);
            for (i, &(r, action)) in view.targets.iter().enumerate() {
                assert_eq!(r.intersect(screen), r, "{w}x{h}");
                assert!(r.h >= 32 && r.w >= 44, "{w}x{h} {r:?}");
                let width = if action == Action::Exit {
                    r.h as f32 * 0.58 + measure(Semi, r.h as f32 * 0.29, action.label())
                } else {
                    measure(Semi, r.w as f32 * 0.141, action.label())
                };
                assert!(width < r.w as f32 * 0.92, "{w}x{h} {}", action.label());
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
        let render = |i| draw(640, 480, clock(), Some(palette), i);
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
        let a = draw(640, 480, clock(), None, None);
        let address = || LANDSCAPE.with_borrow(|im| im.as_ref().map(|img| img.px.as_ptr()));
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
        );
        assert_eq!(address(), Some(cache));
        assert_ne!(a.image, b.image);
        assert_eq!(a.targets, b.targets);
        assert_eq!(a.image, draw(640, 480, clock(), None, None).image);
        assert!(a.image.px.iter().all(|p| p >> 24 == 255));
        let rotated = draw(480, 640, clock(), None, None);
        assert_eq!((rotated.image.w, rotated.image.h), (480, 640));
        clear_cache();
        assert!(address().is_none());
    }

    #[test]
    fn icon_motion_is_local_and_restores_the_original_frame_even_after_skips() {
        for (w, h) in [(320, 240), (480, 800), (1280, 800)] {
            for index in 0..LINKS.len() {
                let home = draw(w, h, clock(), None, Some(index));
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
                                assert!((r.w / 4..3 * r.w / 4).contains(&x));
                                assert!((r.h / 10..r.h * 3 / 5).contains(&y));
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
        let home = draw(640, 480, clock(), None, Some(4));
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
            let time = |focus| {
                let start = Instant::now();
                let home = black_box(draw(w, h, clock(), None, focus));
                let ms = start.elapsed().as_secs_f64() * 1000.;
                drop(home);
                ms
            };
            let first = time(None);
            let mut samples: Vec<_> = (0..100).map(|i| time(Some(i % 5))).collect();
            samples.sort_by(f64::total_cmp);
            let mut active = draw(w, h, clock(), None, Some(0));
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
