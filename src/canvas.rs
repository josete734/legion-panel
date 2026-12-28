//! Software drawing shared by the Windows panel, the tests and the preview
//! renders, so what is reviewed on the Mac is what the console shows.
//! Pixels are 0xAARRGGBB, the memory order of a 32-bit DIB.

use crate::layout::Rect;
use ab_glyph::{Font as _, FontRef, GlyphId, PxScale, ScaleFont as _, point};
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::OnceLock};

/// Premultiplied pixels, rows top to bottom.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Image {
    pub fn new(w: i32, h: i32, color: u32) -> Self {
        let (w, h) = (w.max(0) as usize, h.max(0) as usize);
        Self {
            w,
            h,
            px: vec![color; w * h],
        }
    }

    pub fn canvas(&mut self) -> Canvas<'_> {
        Canvas::new(&mut self.px, self.w as i32, self.h as i32)
    }

    /// Triangle filter: averages when shrinking, interpolates when growing.
    pub fn scaled(&self, w: usize, h: usize) -> Self {
        if (w, h) == (self.w, self.h) || self.px.is_empty() {
            return self.clone();
        }
        let across = weights(self.w, w);
        let down = weights(self.h, h);
        let mut rows = Vec::with_capacity(w * self.h);
        for line in self.px.chunks_exact(self.w) {
            for (first, taps) in &across {
                let mut sum = [0f32; 4];
                for (p, k) in line[*first..].iter().zip(taps) {
                    for (s, c) in sum.iter_mut().zip(p.to_le_bytes()) {
                        *s += f32::from(c) * k;
                    }
                }
                rows.push(sum);
            }
        }
        let mut px = Vec::with_capacity(w * h);
        for (first, taps) in &down {
            for x in 0..w {
                let mut sum = [0.5f32; 4];
                for (i, k) in taps.iter().enumerate() {
                    for (s, c) in sum.iter_mut().zip(rows[(first + i) * w + x]) {
                        *s += c * k;
                    }
                }
                px.push(u32::from_le_bytes(sum.map(|v| v as u8)));
            }
        }
        Self { w, h, px }
    }
}

fn weights(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let ratio = from as f32 / to as f32;
    let reach = ratio.max(1.);
    (0..to)
        .map(|i| {
            let center = (i as f32 + 0.5) * ratio;
            let first = (center - reach).max(0.) as usize;
            let last = ((center + reach).ceil() as usize).min(from);
            let mut taps: Vec<_> = (first..last)
                .map(|s| (1. - (s as f32 + 0.5 - center).abs() / reach).max(0.))
                .collect();
            let sum: f32 = taps.iter().sum();
            taps.iter_mut().for_each(|k| *k /= sum);
            (first, taps)
        })
        .collect()
}

/// A rounded rectangle. A circle is one whose radius is half its side.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

impl Shape {
    pub fn new(x: f32, y: f32, w: f32, h: f32, r: f32) -> Self {
        Self { x, y, w, h, r }
    }
    pub fn of(a: Rect, r: f32) -> Self {
        Self::new(a.x as f32, a.y as f32, a.w as f32, a.h as f32, r)
    }
    pub fn circle(cx: f32, cy: f32, r: f32) -> Self {
        Self::new(cx - r, cy - r, 2. * r, 2. * r, r)
    }
    pub fn grown(self, d: f32) -> Self {
        Self::new(
            self.x - d,
            self.y - d,
            self.w + 2. * d,
            self.h + 2. * d,
            (self.r + d).max(0.),
        )
    }
    pub fn moved(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }
    /// Pixel box with every edge at its nearest: neighbours never overlap.
    pub fn snapped(self) -> Rect {
        let (x, y) = (self.x.round() as i32, self.y.round() as i32);
        let (right, bottom) = (self.x + self.w, self.y + self.h);
        Rect::new(x, y, right.round() as i32 - x, bottom.round() as i32 - y)
    }
    /// Smallest pixel box that holds the shape.
    pub fn bounds(self) -> Rect {
        let (x, y) = (self.x.floor() as i32, self.y.floor() as i32);
        Rect::new(
            x,
            y,
            (self.x + self.w).ceil() as i32 - x,
            (self.y + self.h).ceil() as i32 - y,
        )
    }
    // Below half a pixel a corner cannot be told from a square one.
    fn radius(self) -> f32 {
        self.r.min(self.w / 2.).min(self.h / 2.).max(0.5)
    }
    /// Signed distance from a point to the outline, negative inside.
    fn distance(self, px: f32, py: f32) -> f32 {
        let r = self.radius();
        let qx = (self.x + r - px).max(px - (self.x + self.w - r));
        let qy = (self.y + r - py).max(py - (self.y + self.h - r));
        // `hypot` would be a call for every pixel, and no better here.
        let d = if qx <= 0. || qy <= 0. {
            qx.max(qy)
        } else {
            (qx * qx + qy * qy).sqrt()
        };
        d - r
    }
}

// Opacity as 0..=256, so that full coverage is exact.
fn weight(byte: u32) -> u32 {
    byte + (byte >> 7)
}
fn portion(v: f32) -> u32 {
    (v.clamp(0., 1.) * 256.) as i32 as u32
}

/// `a` of 256 is all `src`.
pub fn mix(dst: u32, src: u32, a: u32) -> u32 {
    let keep = 256 - a;
    let rb = ((src & 0xff00ff) * a + (dst & 0xff00ff) * keep) >> 8;
    let ag = ((src >> 8) & 0xff00ff) * a + ((dst >> 8) & 0xff00ff) * keep;
    (rb & 0xff00ff) | (ag & 0xff00ff00)
}

fn over(dst: u32, src: u32, cover: u32) -> u32 {
    let src = if cover == 256 {
        src
    } else {
        mix(0, src, cover)
    };
    // The rounding loss would otherwise make the surface slightly translucent.
    mix(dst, 0, weight(src >> 24)).wrapping_add(src) | 0xff00_0000
}

/// Adds `a` of 128 of what sets `src` apart from `base`, eight pixels at a
/// time: the compiler turns each block into a few wide instructions.
fn lift(dst: &mut [u32], src: &[u32], base: u32, a: i16) {
    let bytes = |px: &[u32; 8]| {
        let mut out = [0; 32];
        for (to, p) in out.as_chunks_mut().0.iter_mut().zip(px) {
            *to = p.to_le_bytes();
        }
        out
    };
    let base = bytes(&[base; 8]).map(|b: u8| i16::from(b) * a);
    let block = |dst: &mut [u32; 8], src: &[u32; 8]| {
        let (mut d, s) = (bytes(dst), bytes(src));
        for i in 0..32 {
            let more = (i16::from(s[i]) * a - base[i]) >> 7;
            d[i] = (i16::from(d[i]) + more).clamp(0, 255) as u8;
        }
        for (p, b) in dst.iter_mut().zip(d.as_chunks().0) {
            *p = u32::from_le_bytes(*b);
        }
    };
    let ((dst, end), (src, last)) = (dst.as_chunks_mut(), src.as_chunks());
    dst.iter_mut().zip(src).for_each(|(d, s)| block(d, s));
    let (mut d, mut s) = ([0; 8], [0; 8]);
    d[..end.len()].copy_from_slice(end);
    s[..end.len()].copy_from_slice(last);
    block(&mut d, &s);
    end.copy_from_slice(&d[..end.len()]);
}

/// Runs of equal coverage, row by row: long solid ones plus the soft edge.
fn spans(clip: Rect, s: Shape, mut run: impl FnMut(i32, i32, i32, u32)) {
    if s.w <= 0. || s.h <= 0. {
        return;
    }
    let r = s.radius();
    let area = s.bounds().intersect(clip);
    let (x0, x1) = (area.x, area.right());
    for y in area.y..area.bottom() {
        let py = y as f32 + 0.5;
        let dy = (s.y + r - py).max(py - (s.y + s.h - r)).max(0.);
        let inner = r - 0.5;
        let (a, b) = if dy <= inner {
            let reach = (inner * inner - dy * dy).sqrt();
            let a = ((s.x + r - reach - 0.5).ceil() as i32).clamp(x0, x1);
            (
                a,
                ((s.x + s.w - r + reach + 0.5).floor() as i32).clamp(a, x1),
            )
        } else {
            (x1, x1)
        };
        for x in (x0..a).chain(b..x1) {
            let cover = portion(0.5 - s.distance(x as f32 + 0.5, py));
            if cover > 0 {
                run(y, x, x + 1, cover);
            }
        }
        if a < b {
            run(y, a, b, 256);
        }
    }
}

/// An opaque surface. Colours carry straight alpha in the top byte.
pub struct Canvas<'a> {
    pub w: i32,
    pub h: i32,
    pub clip: Rect,
    px: &'a mut [u32],
}

impl<'a> Canvas<'a> {
    pub fn new(px: &'a mut [u32], w: i32, h: i32) -> Self {
        assert!(w >= 0 && h >= 0 && px.len() >= w as usize * h as usize);
        Self {
            w,
            h,
            clip: Rect::new(0, 0, w, h),
            px,
        }
    }

    /// Limits drawing to `area`. Everything else keeps its pixels.
    pub fn within(&mut self, area: Rect) {
        self.clip = area.intersect(Rect::new(0, 0, self.w, self.h));
    }

    pub fn row(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        let start = (y * self.w) as usize;
        &mut self.px[start + x0 as usize..start + x1 as usize]
    }

    pub fn fill(&mut self, s: Shape, color: u32) {
        let alpha = weight(color >> 24);
        let color = color | 0xff00_0000;
        spans(self.clip, s, |y, x0, x1, cover| {
            let a = (cover * alpha) >> 8;
            let row = self.row(y, x0, x1);
            if a == 256 {
                row.fill(color)
            } else {
                row.iter_mut().for_each(|p| *p = mix(*p, color, a))
            }
        });
    }

    /// Outline drawn inwards from the edge.
    pub fn stroke(&mut self, s: Shape, width: f32, color: u32) {
        let alpha = (color >> 24) as f32 / 255.;
        self.border(s, 0., width + 1., color, |d| {
            alpha * ((0.5 - d).clamp(0., 1.) - (0.5 - d - width).clamp(0., 1.))
        });
    }

    /// Soft dark halo around a shape. The inside is left for the shape itself.
    pub fn shadow(&mut self, s: Shape, reach: f32, strength: f32) {
        self.border(s, reach, 1., 0xff00_0000, |d| {
            if d <= -0.5 {
                return 0.;
            }
            let fall = (1. - d.max(0.) / reach).max(0.);
            strength * fall * fall
        });
    }

    // Visits the band from `out` pixels outside to `depth` pixels inside.
    fn border(&mut self, s: Shape, out: f32, depth: f32, color: u32, alpha: impl Fn(f32) -> f32) {
        if s.w <= 0. || s.h <= 0. {
            return;
        }
        let color = color | 0xff00_0000;
        let area = s.grown(out).bounds().intersect(self.clip);
        let (x0, x1) = (area.x, area.right());
        let bend = s.radius().max(depth);
        let (mut cover, mut same) = (vec![], false);
        for y in area.y..area.bottom() {
            let py = y as f32 + 0.5;
            let beside = py > s.y + bend && py < s.y + s.h - bend;
            let edge = if beside { depth } else { bend };
            let a = ((s.x + edge).ceil() as i32).clamp(x0, x1);
            let b = ((s.x + s.w - edge).floor() as i32).clamp(a, x1);
            if !beside {
                // From corner to corner the whole row is as far from the edge.
                let v = portion(alpha(s.distance(s.x + s.w / 2., py)));
                if v > 0 {
                    let row = self.row(y, a, b).iter_mut();
                    row.for_each(|p| *p = mix(*p, color, v));
                }
            }
            // Between the corners all the rows are alike.
            if !(beside && same) {
                let sides = (x0..a).chain(b..x1);
                cover.clear();
                cover.extend(sides.map(|x| portion(alpha(s.distance(x as f32 + 0.5, py)))));
                same = beside;
            }
            let (left, right) = cover.split_at((a - x0) as usize);
            for (from, to, cover) in [(x0, a, left), (b, x1, right)] {
                for (p, &v) in self.row(y, from, to).iter_mut().zip(cover) {
                    *p = mix(*p, color, v);
                }
            }
        }
    }

    /// Stretches an image over the box of `s` and cuts it to its corners.
    pub fn image(&mut self, img: &Image, s: Shape) {
        let area = Rect::new(
            s.x.round() as i32,
            s.y.round() as i32,
            s.w.round() as i32,
            s.h.round() as i32,
        );
        if area.w <= 0 || area.h <= 0 || img.px.is_empty() {
            return;
        }
        // A moving icon can reuse the raster prepared at focus time.
        let resized;
        let img = if (img.w, img.h) == (area.w as usize, area.h as usize) {
            img
        } else {
            resized = img.scaled(area.w as usize, area.h as usize);
            &resized
        };
        spans(self.clip, Shape::of(area, s.r), |y, x0, x1, cover| {
            let from = (y - area.y) as usize * img.w + (x0 - area.x) as usize;
            for (p, &src) in self.row(y, x0, x1).iter_mut().zip(&img.px[from..]) {
                *p = over(*p, src, cover);
            }
        });
    }

    /// Copies an opaque picture with its corner at (x, y) onto the solid part
    /// of `s`. The caller has already filled `s`, soft edge included. Halfway,
    /// only what stands out from `base`, its background, is added: the box of a
    /// small picture must not show while the colour under it changes.
    pub fn paste(&mut self, img: &Image, x: i32, y: i32, s: Shape, a: u32, base: u32) {
        // lift uses half-opacity steps. At 0 and 1 the whole pass is
        // exactly the identity, even while the surface is expanding.
        if a < 2 {
            return;
        }
        let area = Rect::new(x, y, img.w as i32, img.h as i32);
        let clip = self.clip.intersect(area);
        spans(clip, s, |row, x0, x1, cover| {
            if cover < 256 {
                return;
            }
            let from = (row - y) as usize * img.w + (x0 - x) as usize;
            let src = &img.px[from..from + (x1 - x0) as usize];
            let dst = self.row(row, x0, x1);
            if a == 256 {
                dst.copy_from_slice(src)
            } else {
                lift(dst, src, base, (a / 2) as i16)
            }
        });
    }

    /// One line of text. `cy` is the middle of the capitals. Returns its end.
    pub fn text(&mut self, face: Face, size: f32, x: f32, cy: f32, color: u32, s: &str) -> f32 {
        let base = (cy + size * CAPS / 2.).round() as i32;
        layout(face, size, s, |id, at| {
            // A quarter of a pixel is finer than the eye and keeps few variants.
            let at = ((x + at) * 4.).round() as i32;
            self.glyph(face, size, id, at, base, color);
            true
        }) + x
    }

    pub fn centered(&mut self, face: Face, size: f32, cx: f32, cy: f32, color: u32, s: &str) {
        self.text(face, size, cx - measure(face, size, s) / 2., cy, color, s);
    }

    pub fn icon(&mut self, icon: char, size: f32, cx: f32, cy: f32, color: u32) {
        let id = font(Face::Icon).glyph_id(icon);
        let x = (cx - size / 2.).round() as i32;
        let base = (cy + size / 2.).round() as i32;
        self.glyph(Face::Icon, size, id, x * 4, base, color);
    }

    fn glyph(&mut self, face: Face, size: f32, id: GlyphId, at: i32, base: i32, color: u32) {
        let Some(g) = glyph(face, size, id, at.rem_euclid(4) as u8) else {
            return;
        };
        let alpha = weight(color >> 24);
        let color = color | 0xff00_0000;
        let area = Rect::new(at.div_euclid(4) + g.x, base + g.y, g.w, g.h);
        let seen = area.intersect(self.clip);
        for y in seen.y..seen.bottom() {
            let from = ((y - area.y) * g.w + seen.x - area.x) as usize;
            let row = self.row(y, seen.x, seen.right());
            for (p, &c) in row.iter_mut().zip(&g.cover[from..]) {
                if c > 0 {
                    *p = mix(*p, color, (weight(u32::from(c)) * alpha) >> 8);
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Medium,
    Semi,
    Display,
    Icon,
}

// Height of Inter's capitals and of its line, in ems.
const CAPS: f32 = 1490. / 2048.;
const LINE: f32 = 2478. / 2048.;

fn font(face: Face) -> &'static FontRef<'static> {
    static FONTS: OnceLock<[FontRef<'static>; 4]> = OnceLock::new();
    let load = |data| FontRef::try_from_slice(data).expect("embedded font");
    &FONTS.get_or_init(|| {
        [
            load(include_bytes!("../assets/Inter-Medium.ttf")),
            load(include_bytes!("../assets/Inter-SemiBold.ttf")),
            load(include_bytes!("../assets/InterDisplay-Bold.ttf")),
            load(include_bytes!("../assets/icons.ttf")),
        ]
    })[face as usize]
}

// ab_glyph measures a font by its line height, a design by its em.
fn scale(face: Face, size: f32) -> PxScale {
    PxScale::from(if face == Face::Icon {
        size
    } else {
        size * LINE
    })
}

/// Walks the glyphs of a line until `visit` declines one. Returns the width.
fn layout(face: Face, size: f32, s: &str, mut visit: impl FnMut(GlyphId, f32) -> bool) -> f32 {
    let font = font(face).as_scaled(scale(face, size));
    let mut x = 0.;
    let mut last = None;
    let mut next = |id| {
        if let Some(last) = last {
            x += font.kern(last, id);
        }
        if !visit(id, x) {
            return false;
        }
        x += font.h_advance(id);
        last = Some(id);
        true
    };
    s.chars().all(|c| glyphs(face, c, &mut next));
    x
}

/// '<' and '>' cannot occur in a Win32 path component. A visible escape
/// therefore cannot be confused with a literal part of another file name.
fn codepoint(c: char) -> String {
    format!("<U+{:04X}>", c as u32)
}

/// Also disambiguate look-alike letters, combining marks, non-ASCII spaces
/// and private-use characters in the expanded file review.
pub(crate) fn exact_label(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c != ' ' && (c.is_whitespace() || c.is_control())
            || matches!(c, '\u{ad}' | '\u{300}'..='\u{36f}' | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{e000}'..='\u{f8ff}'
                | '\u{fe00}'..='\u{fe0f}' | '\u{feff}')
            || font(Face::Medium).glyph_id(c).0 == 0
        {
            out.push_str(&codepoint(c));
        } else {
            out.push(c);
            if c > '\u{ff}' {
                out.push_str(&codepoint(c));
            }
        }
    }
    out
}

/// A glyph's advance and its paint must agree, including for unsupported
/// scripts. Keep the original text everywhere outside the renderer.
fn glyphs(face: Face, c: char, mut emit: impl FnMut(GlyphId) -> bool) -> bool {
    let f = font(face);
    let id = f.glyph_id(c);
    if face == Face::Icon
        || (id.0 != 0
            && !matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}'
        | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'))
    {
        return emit(id);
    }
    codepoint(c).chars().all(|c| emit(f.glyph_id(c)))
}

pub fn measure(face: Face, size: f32, s: &str) -> f32 {
    layout(face, size, s, |_, _| true)
}

/// A speech confirmation must be able to display every character that
/// will be inserted. Never silently omit a missing glyph in a review.
pub(crate) fn can_review(s: &str) -> bool {
    let font = font(Face::Medium);
    s.chars().all(|c| c == ' ' || font.glyph_id(c).0 != 0)
}

/// Whether anything of `s` can be drawn.
pub fn legible(s: &str) -> bool {
    let font = font(Face::Medium);
    s.chars()
        .any(|c| !c.is_whitespace() && font.glyph_id(c).0 != 0)
}

/// Cuts a line to fit `max` pixels, with an ellipsis only when needed.
pub fn fit(face: Face, size: f32, s: &str, max: f32) -> String {
    if measure(face, size, s) <= max {
        return s.into();
    }
    let room = max - measure(face, size, "…");
    let mut end = 0;
    let mut kept = String::new();
    for (i, c) in s.char_indices() {
        kept.push(c);
        if measure(face, size, &kept) > room {
            break;
        }
        end = i + c.len_utf8();
    }
    format!("{}…", s[..end].trim_end())
}

/// Greedy paragraph layout, unlike balanced captions. Preserve explicit
/// line breaks, bound work by the visible rows, and split long unbroken words.
pub(crate) fn excerpt_lines(size: f32, text: &str, width: f32, rows: usize) -> Vec<String> {
    let face = Face::Medium;
    let font = font(face).as_scaled(scale(face, size));
    let mut out = Vec::new();
    let mut remaining = text;
    while !remaining.is_empty() && out.len() < rows {
        let mut x = 0.;
        let mut prev = None;
        let mut space = None;
        let mut count = remaining.len();
        for (i, c) in remaining.char_indices() {
            if c == '\n' {
                count = i + 1;
                break;
            }
            glyphs(face, c, |id| {
                x += prev.map_or(0., |p| font.kern(p, id)) + font.h_advance(id);
                prev = Some(id);
                true
            });
            if c == ' ' && i > 0 {
                space = Some(i + 1);
            }
            if x > width {
                count = space.unwrap_or(if i == 0 { c.len_utf8() } else { i });
                break;
            }
        }
        let (part, rest) = remaining.split_at(count);
        remaining = rest;
        let mut line = part.trim_end().to_owned();
        if out.len() + 1 == rows && !rest.trim().is_empty() {
            line.push('…');
        }
        out.push(fit(face, size, &line, width));
    }
    out
}

#[test]
fn notes_use_the_width_keep_breaks_and_bound_unbroken_words() {
    let width = measure(Face::Medium, 22., "Salida hacia el faro") + 1.;
    let text = "Salida hacia el faro antes de las ocho.\n\nMañana";
    let lines = excerpt_lines(22., text, width, 10);
    assert_eq!(lines[0], "Salida hacia el faro");
    assert_eq!(&lines[lines.len() - 2..], ["", "Mañana"]);
    let lines = excerpt_lines(22., &"é".repeat(4096), width, 3);
    assert_eq!(lines.len(), 3);
    assert!(lines[2].ends_with('…'));
    assert!(lines.iter().all(|l| measure(Face::Medium, 22., l) <= width));
    assert_eq!(excerpt_lines(22., "éé", 0., 1).len(), 1);
}

/// Breaks text into at most `lines` of similar length. The last one is cut to
/// fit. A no-break space holds two words together.
pub fn wrap(face: Face, size: f32, s: &str, max: f32, lines: usize) -> Vec<String> {
    let split = |max: f32| {
        let mut out: Vec<String> = vec![];
        for word in s.split(' ').filter(|word| !word.is_empty()) {
            let full = out.len() == lines;
            match out.last_mut() {
                Some(line) if full || measure(face, size, &format!("{line} {word}")) <= max => {
                    line.push(' ');
                    line.push_str(word);
                }
                _ => out.push(word.into()),
            }
        }
        out
    };
    let mut out = split(max);
    // The narrowest box that needs no more lines leaves no lonely word.
    let (mut low, mut high) = (0., max);
    while out.len() > 1 && high - low > size / 2. {
        let middle = (low + high) / 2.;
        let tried = split(middle);
        if tried.iter().all(|line| measure(face, size, line) <= middle) {
            (out, high) = (tried, middle);
        } else {
            low = middle;
        }
    }
    out.iter_mut()
        .for_each(|line| *line = fit(face, size, line, max));
    out
}

/// Figures of equal width, for values that change in place.
pub fn tabular(s: &str) -> String {
    s.chars()
        .map(|c| match c.to_digit(10) {
            Some(d) => char::from_u32(0xf630 + d).expect("private use figure"),
            None => c,
        })
        .collect()
}

struct Glyph {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    cover: Vec<u8>,
}
type Cached = Option<Rc<Glyph>>;
type Key = (Face, u32, GlyphId, u8);

thread_local! {
    static GLYPHS: RefCell<HashMap<Key, Cached>> = RefCell::default();
}

/// Frees the drawn glyphs while the panel is hidden.
pub fn forget_glyphs() {
    GLYPHS.take();
}

fn glyph(face: Face, size: f32, id: GlyphId, quarter: u8) -> Cached {
    GLYPHS.with_borrow_mut(|cache| {
        cache
            .entry((face, size.to_bits(), id, quarter))
            .or_insert_with(|| {
                let at = point(f32::from(quarter) / 4., 0.);
                let outline =
                    font(face).outline_glyph(id.with_scale_and_position(scale(face, size), at))?;
                let area = outline.px_bounds();
                let (w, h) = (area.width() as i32, area.height() as i32);
                let mut cover = vec![0; (w * h) as usize];
                outline.draw(|x, y, c| {
                    if let Some(p) = cover.get_mut((y as i32 * w + x as i32) as usize) {
                        *p = (c * 255. + 0.5) as u8;
                    }
                });
                Some(Rc::new(Glyph {
                    x: area.min.x as i32,
                    y: area.min.y as i32,
                    w,
                    h,
                    cover,
                }))
            })
            .clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons;

    const WHITE: u32 = 0xffff_ffff;
    const BLACK: u32 = 0xff00_0000;

    fn paper(w: i32, h: i32) -> Image {
        Image::new(w, h, BLACK)
    }
    fn light(img: &Image) -> f32 {
        img.px.iter().map(|p| (p & 255) as f32 / 255.).sum()
    }

    #[test]
    fn mixing_is_exact_at_both_ends_and_keeps_opacity() {
        for (a, b) in [(WHITE, BLACK), (0xff12_3456, 0xfffe_dcba)] {
            assert_eq!(mix(a, b, 0), a);
            assert_eq!(mix(a, b, 256), b);
            for k in 0..=256 {
                assert_eq!(mix(a, b, k) >> 24, 255);
            }
        }
        for a in 0..=255u32 {
            // The brightest premultiplied pixel of each opacity never overflows.
            let src = a << 24 | a << 16 | a << 8 | a;
            assert!(
                over(WHITE, src, 256)
                    .to_le_bytes()
                    .iter()
                    .all(|&c| c >= 254)
            );
        }
    }

    #[test]
    fn shapes_cover_their_exact_area_wherever_they_land() {
        for (x, y) in [(10., 10.), (10.3, 9.7), (10.5, 10.5)] {
            for (w, h, r) in [
                (60., 40., 12.),
                (40., 40., 20.),
                (5., 23., 2.5),
                (30., 9., 0.),
            ] {
                let mut img = paper(90, 70);
                img.canvas().fill(Shape::new(x, y, w, h, r), WHITE);
                let area = w * h - (4. - std::f32::consts::PI) * r * r;
                assert!(
                    (light(&img) - area).abs() < 2.5,
                    "{x} {w}x{h} {}",
                    light(&img)
                );
            }
        }
    }

    #[test]
    fn strokes_stay_inside_and_shadows_stay_outside() {
        let s = Shape::new(20., 20., 60., 40., 14.);
        let mut ring = paper(100, 80);
        ring.canvas().stroke(s, 3., WHITE);
        let perimeter = 2. * (60. + 40.) - 8. * 14. + std::f32::consts::TAU * 14.;
        assert!((light(&ring) - 3. * (perimeter - 3. * std::f32::consts::PI)).abs() < 12.);
        assert_eq!(ring.px[40 * 100 + 50], BLACK);
        assert_eq!(ring.px[19 * 100 + 50], BLACK);
        let mut halo = Image::new(100, 80, WHITE);
        halo.canvas().shadow(s, 10., 0.5);
        assert_eq!(halo.px[40 * 100 + 50], WHITE);
        assert_eq!(halo.px[5 * 100 + 50], WHITE);
        assert!((150..175).contains(&(halo.px[18 * 100 + 50] & 255)));
    }

    #[test]
    fn drawing_never_leaves_the_clip_or_the_surface() {
        let img = Image::new(30, 30, 0x8080_8080);
        let far = [-1000., -20., -3.5, 0., 12.25, 61., 5000.];
        for x in far {
            for y in far {
                for area in [Rect::new(8, 6, 20, 10), Rect::new(-50, 40, 400, 400)] {
                    let mut page = paper(64, 48);
                    let mut c = page.canvas();
                    c.within(area);
                    let s = Shape::new(x, y, 70., 33., 9.);
                    c.fill(s, WHITE);
                    c.stroke(s, 2., WHITE);
                    c.shadow(s, 12., 0.8);
                    c.image(&img, s);
                    c.paste(&img, x as i32, y as i32, s, 200, BLACK);
                    c.text(Face::Medium, 20., x, y, WHITE, "Ventanas gÁ");
                    c.icon(icons::WIFI, 24., x, y, WHITE);
                    for (i, &p) in page.px.iter().enumerate() {
                        let (px, py) = (i as i32 % 64, i as i32 / 64);
                        if area.intersect(Rect::new(px, py, 1, 1)).w == 0 {
                            assert_eq!(p, BLACK, "{px} {py}");
                        }
                    }
                }
            }
        }
        for (w, h) in [(0., 0.), (-4., 9.), (0.2, 0.2)] {
            paper(8, 8)
                .canvas()
                .fill(Shape::new(1., 1., w, h, 3.), WHITE);
        }
    }

    #[test]
    fn resampling_keeps_flat_colour_and_average() {
        let flat = Image::new(256, 256, 0xff40_80c0);
        for n in [1, 62, 255, 256, 300] {
            assert!(flat.scaled(n, n).px.iter().all(|&p| p == 0xff40_80c0));
        }
        let mut half = Image::new(200, 200, 0);
        half.px[..200 * 100].fill(WHITE);
        let small = half.scaled(50, 50);
        let mean = small.px.iter().map(|p| p >> 24).sum::<u32>() / 2500;
        assert!((126..=129).contains(&mean));
    }

    #[test]
    fn text_is_kerned_cut_and_wrapped_to_its_box() {
        let em = 100.;
        let pair = measure(Face::Medium, em, "Te");
        let apart = measure(Face::Medium, em, "T") + measure(Face::Medium, em, "e");
        // Inter Medium moves this pair 160 of 2048 units closer.
        assert!((apart - pair - 160. / 20.48).abs() < 0.01);
        let digits = |s: &str| measure(Face::Semi, em, &tabular(s));
        assert_eq!(digits("11:11"), digits("08:40"));
        let long = "Configuración de la ventana principal";
        for max in [0., 10., 90., 333.3, 5000.] {
            let cut = fit(Face::Semi, 30., long, max);
            assert!(cut == "…" || measure(Face::Semi, 30., &cut) <= max);
            assert_eq!(cut == long, max == 5000.);
            let lines = wrap(Face::Semi, 30., long, max, 2);
            assert!(!lines.is_empty() && lines.len() <= 2);
        }
        let even = wrap(Face::Semi, 30., long, 460., 2);
        assert_eq!(even, ["Configuración de la", "ventana principal"]);
        assert!(wrap(Face::Semi, 30., "  ", 100., 2).is_empty());
        assert!(legible("Año"));
        assert!(!legible(" 夜に 🔥"));
        assert_eq!(
            measure(Face::Medium, em, "🔥"),
            measure(Face::Medium, em, "<U+1F525>")
        );
        assert!(measure(Face::Medium, em, "🔥") > 0.);
        assert!(!can_review("A🔥"));
        assert_eq!(exact_label("Viaje📷.jpg"), "Viaje<U+1F4F7>.jpg");
        assert_ne!(exact_label("Café"), exact_label("Cafe\u{301}"));
        assert_ne!(exact_label("a b"), exact_label("a\u{a0}b"));
        assert_ne!(exact_label("a"), exact_label("а"));
    }

    #[test]
    fn capitals_and_icons_are_centred_on_the_line() {
        let ink = |img: &Image| {
            let rows: Vec<_> = (0..200)
                .filter(|&y| img.px[y * 200..][..200].iter().any(|&p| p != BLACK))
                .collect();
            (rows[0] + rows[rows.len() - 1]) as f32 / 2.
        };
        for (size, letter) in [(40., "H"), (81., "E"), (120., "I")] {
            let mut img = paper(200, 200);
            img.canvas()
                .text(Face::Semi, size, 20., 100., WHITE, letter);
            assert!((ink(&img) - 99.5).abs() <= 1., "{letter} {}", ink(&img));
        }
        let mut img = paper(200, 200);
        img.canvas().icon(icons::SQUARE, 96., 100., 100., WHITE);
        assert!((ink(&img) - 99.5).abs() <= 1.);
    }
}
