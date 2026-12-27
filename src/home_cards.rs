//! Favorite tiles on the rehearsal desktop. This renderer never queries Windows.
use crate::{
    canvas::{Canvas, Face::Semi, Image, Shape, measure, wrap},
    home::{Pin, lift},
    layout::Rect,
    ui::Palette,
};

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
    if palette.high {
        c.fill(shape, if active { palette.blue } else { palette.island });
        c.stroke(shape, (h * 0.018).max(1.), palette.text);
    } else if active {
        c.fill(shape, 0x28ffffff);
        c.stroke(shape.grown(1.), 1., 0x82071024);
        c.stroke(shape, (h * 0.016).max(1.5), 0xd6ffffff);
    }
    if pin.open {
        let dot = Shape::circle(
            (r.x + r.w / 2) as f32,
            r.y as f32 + h * 0.939,
            (h * 0.022).max(1.),
        );
        c.fill(dot, ink);
    }
    let size = (h * 0.448).min(w * 0.50).round() as i32;
    let padding = (size as f32 * 0.12).ceil() as i32;
    let side = size + padding * 2;
    let a = Rect::new(
        r.x + (r.w - side) / 2,
        r.y + (r.h * 36 / 100) - side / 2,
        side,
        side,
    );
    let font = (h * 0.137).min(w * 0.138);
    let width = w - 0.16 * h;
    let x = (r.x + r.w / 2) as f32;
    let y = r.y as f32 + h * 0.74;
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
