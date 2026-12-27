//! Favorite tiles on the rehearsal desktop. This renderer never queries Windows.
use crate::{
    canvas::{Canvas, Face::Semi, Image, Shape, measure, mix, wrap},
    home::{Pin, lift},
    layout::Rect,
    ui::Palette,
};

const HUES: [u32; 4] = [0xffaf_97ff, 0xff5d_c7ff, 0xffff_a769, 0xff65_dec6];

/// Prefer the icon's chromatic pixels. Ignore transparency and white lettering.
fn hue(icon: Option<&Image>, slot: usize) -> u32 {
    let fallback = HUES[slot % HUES.len()];
    let Some(img) = icon else { return fallback };
    let mut total = [0u32; 3];
    let mut weight = 0;
    for &p in img.px.iter().step_by(img.px.len().div_ceil(512).max(1)) {
        if p >> 24 < 224 {
            continue;
        }
        let [r, g, b] = [16, 8, 0].map(|shift| (p >> shift) & 255);
        let chroma = r.max(g).max(b) - r.min(g).min(b);
        if chroma < 34 {
            continue;
        }
        weight += chroma;
        for (sum, channel) in total.iter_mut().zip([r, g, b]) {
            *sum += channel * chroma;
        }
    }
    if weight == 0 {
        return fallback;
    }
    let peak = *total.iter().max().unwrap();
    let [r, g, b] = total.map(|sum| (u64::from(sum) * 255 / u64::from(peak)) as u32);
    0xff00_0000 | r << 16 | g << 8 | b
}

/// Layers of light echo the ridges behind the tiles. The lower band is kept
/// dark for white names even when the source icon is a very light color.
fn tint(r: Rect, hue: u32, slot: usize, active: bool) -> Image {
    let mut img = Image::new(r.w, r.h, 0);
    let dark = mix(0xff09_1428, hue, if active { 64 } else { 23 });
    let light = mix(0xff14_2547, hue, if active { 188 } else { 148 });
    let mut c = img.canvas();
    for x in 0..r.w {
        let u = x as f32 / r.w as f32;
        let phase = slot as f32 * 1.2;
        let ridge = 0.62 - 0.43 * u + 0.083 * (u * 6. + phase).sin();
        let lower = 0.80 - 0.42 * u + 0.048 * (u * 9. - phase).cos();
        for y in 0..r.h {
            let v = y as f32 / r.h as f32;
            let at = |edge: f32| ((edge - v) * r.h as f32).clamp(0., 1.);
            let glow = (1. - v).powi(2) * (0.25 + 0.75 * u);
            let band = (0.15 * at(ridge) + 0.12 * at(lower)) * u;
            c.row(y, x, x + 1)[0] = mix(dark, light, ((glow * 0.72 + band) * 256.) as u32);
        }
    }
    img
}

/// Retain only the focused icon and its small clean backing. The absolute
/// timeline also restores all pixels after a dropped frame or interruption.
pub struct Lift {
    backing: Image,
    area: Rect,
    icon: Option<Image>,
    glyph: char,
    size: i32,
}

impl Lift {
    pub fn paint(&self, c: &mut Canvas<'_>, elapsed: u64) {
        let clip = c.clip;
        let a = self.area;
        let paint = a.intersect(clip);
        if paint.w == 0 {
            return;
        }
        c.within(paint);
        for y in paint.y..paint.bottom() {
            let from = ((y - a.y) * a.w + paint.x - a.x) as usize;
            c.row(y, paint.x, paint.right())
                .copy_from_slice(&self.backing.px[from..from + paint.w as usize]);
        }
        let s = self.size as f32;
        let x = a.x as f32 + (a.w - self.size) as f32 * 0.5;
        let y = a.y as f32 + (a.h - self.size) as f32 * 0.5 - (s * 0.085 * lift(elapsed)).round();
        if let Some(icon) = &self.icon {
            c.image(icon, Shape::new(x, y, s, s, 0.));
        } else {
            c.icon(self.glyph, s * 0.86, x + s / 2., y + s / 2., 0xffff_ffff);
        }
        c.within(clip);
    }
}

pub(super) fn draw(
    c: &mut Canvas<'_>,
    r: Rect,
    slot: usize,
    pin: &Pin,
    palette: Palette,
    active: bool,
) -> Option<Lift> {
    let (w, h) = (r.w as f32, r.h as f32);
    let shape = Shape::of(r, h.min(w) * 0.20);
    let ink = if active && palette.high {
        palette.on_blue
    } else {
        palette.text
    };
    let mark = pin.icon.as_deref().filter(|img| !img.px.is_empty());
    let accent = hue(mark, slot);
    if palette.high {
        c.fill(shape, if active { palette.blue } else { palette.island });
    } else {
        c.shadow(shape, h * 0.10, 0.25);
        c.image(&tint(r, accent, slot, active), shape);
    }
    let (stroke, border) = if active {
        ((h * 0.034).max(2.), palette.text)
    } else if palette.high {
        ((h * 0.018).max(1.), palette.text)
    } else {
        ((h * 0.012).max(1.), 0x60ff_ffff)
    };
    c.stroke(shape, stroke, border);
    if pin.open {
        let d = h.min(w) * 0.145;
        let dot = Shape::circle(r.right() as f32 - d, r.y as f32 + d, d * 0.29);
        if !palette.high {
            c.fill(dot.grown((h * 0.015).max(1.)), 0x8805_1120);
        }
        c.fill(dot, ink);
    }
    let size = (h * 0.46).min(w * 0.50).round() as i32;
    let padding = (size as f32 * 0.12).ceil() as i32;
    let side = size + padding * 2;
    let a = Rect::new(
        r.x + (r.w - side) / 2,
        r.y + (r.h * 39 / 100) - side / 2,
        side,
        side,
    );
    let font = (h * 0.152).min(w * 0.138);
    let width = w - 0.16 * h;
    let x = (r.x + r.w / 2) as f32;
    let y = r.y as f32 + h * 0.798;
    if measure(Semi, font, &pin.app.name) <= width {
        c.centered(Semi, font, x, y, ink, &pin.app.name);
    } else {
        let font = font * 0.82;
        let lines = wrap(Semi, font, &pin.app.name, width, 2);
        for (i, label) in lines.iter().enumerate() {
            let offset = i as f32 - (lines.len() as f32 - 1.) * 0.5;
            c.centered(Semi, font, x, y + offset * font * 1.15, ink, label);
        }
    }
    if active && !palette.high {
        let mut backing = Image::new(side, side, 0);
        for (y, row) in backing.px.chunks_exact_mut(side as usize).enumerate() {
            row.copy_from_slice(c.row(a.y + y as i32, a.x, a.right()));
        }
        let motion = Lift {
            backing,
            area: a,
            icon: mark.map(|img| img.scaled(size as usize, size as usize)),
            glyph: pin.app.glyph(),
            size,
        };
        motion.paint(c, super::home::ICON_MS);
        Some(motion)
    } else {
        let s = size as f32;
        let x = (a.x + padding) as f32;
        let y = (a.y + padding) as f32;
        if let Some(icon) = mark.filter(|_| !palette.high) {
            c.image(icon, Shape::new(x, y, s, s, 0.));
        } else {
            c.icon(pin.app.glyph(), s * 0.86, x + s / 2., y + s / 2., ink);
        }
        None
    }
}
