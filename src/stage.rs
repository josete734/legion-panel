//! Moves the islands over the desktop. Every position follows from the clock,
//! so a late frame lands where it should and an interrupted move keeps its speed.

use crate::{
    canvas::{Canvas, Image, Shape, mix},
    layout::Rect,
    ui::{Frame, Key, Palette, Scene},
};
use std::rc::Rc;

/// All the islands share one spring: the gaps between them never change.
const MOVE: (f32, f32) = (28., 0.92);
const FOCUS: (f32, f32) = (38., 0.93);
/// Short overlap so that flipping pages never flashes an empty sheet.
const LEAVE: f64 = 0.100;
const ENTER: (f64, f64) = (0.012, 0.144);
const DUSK: f64 = 0.14;
const RELEASE: f64 = 0.11;
/// How far from its control goes the ring on a coloured card, in units.
pub(crate) const OUTSIDE: f32 = 0.11;

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy)]
struct Spring {
    at: f64,
    from: [f32; 5],
    push: [f32; 5],
    to: [f32; 5],
    /// Angular frequency and damping, below 1 so that it overshoots a little.
    feel: (f32, f32),
}

impl Spring {
    fn new(from: [f32; 5], to: [f32; 5], at: f64, feel: (f32, f32)) -> Self {
        Self {
            at,
            from,
            push: [0.; 5],
            to,
            feel,
        }
    }
    /// Position, speed and whether the move is over.
    fn state(&self, now: f64) -> ([f32; 5], [f32; 5], bool) {
        // Any move is long over by then, and it keeps the sine finite.
        let t = (now - self.at).clamp(0., 9.) as f32;
        let (omega, zeta) = self.feel;
        let decay = (-zeta * omega * t).exp();
        let turn = omega * (1. - zeta * zeta).sqrt();
        let (sin, cos) = (turn * t).sin_cos();
        let (mut at, mut speed) = (self.to, [0.; 5]);
        let mut rest = true;
        for i in 0..5 {
            let far = self.from[i] - self.to[i];
            let b = (self.push[i] + zeta * omega * far) / turn;
            let x = (far * cos + b * sin) * decay;
            let v = (b * cos - far * sin) * turn * decay - zeta * omega * x;
            rest &= x.abs() < 0.25 && v.abs() < 8.;
            at[i] += x;
            speed[i] = v;
        }
        if rest {
            (self.to, [0.; 5], true)
        } else {
            (at, speed, false)
        }
    }
    fn aim(&mut self, to: [f32; 5], now: f64) {
        if to != self.to {
            (self.from, self.push, _) = self.state(now);
            (self.at, self.to) = (now, to);
        }
    }
}

/// Centre, bottom, size and corner: an island grows upwards from its place.
fn packed(s: Shape) -> [f32; 5] {
    [s.x + s.w / 2., s.y + s.h, s.w, s.h, s.r]
}
fn shape([cx, bottom, w, h, r]: [f32; 5]) -> Shape {
    let (w, h) = (w.max(1.), h.max(1.));
    Shape::new(cx - w / 2., bottom - h, w, h, r)
}

/// The full rows of an island: nothing under them shows. The outer pixels may
/// have been rounded to a bit less than opaque.
fn solid(s: Shape) -> Rect {
    let s = s.grown(-1.);
    let (x, y) = (s.x.ceil() as i32, (s.y + s.r).ceil() as i32);
    let (right, bottom) = (s.x + s.w, s.y + s.h - s.r);
    Rect::new(x, y, right.floor() as i32 - x, bottom.floor() as i32 - y)
}

struct Face {
    /// Never repeated, unlike the address of the image.
    id: usize,
    image: Rc<Image>,
    /// The colour it is drawn on.
    base: u32,
    /// Open cards hang from their top edge, closed pills sit on the bottom one.
    hangs: bool,
}

impl Face {
    fn origin(&self, s: Shape) -> (i32, i32) {
        let x = s.x + (s.w - self.image.w as f32) / 2.;
        let y = if self.hangs {
            s.y
        } else {
            s.y + s.h - self.image.h as f32
        };
        (x.round() as i32, y.round() as i32)
    }
}

/// Retain at most one departing face. Its weight and position start at the
/// last sample, including when a second page turn interrupts the first.
struct Outgoing {
    face: Face,
    weight: u32,
    x: i32,
}

struct Piece {
    key: Key,
    body: Spring,
    home: Shape,
    fill: (u32, u32),
    face: Face,
    before: Option<Outgoing>,
    /// Horizontal travel in pixels for a page turn within one open island.
    slide: f32,
    changed: f64,
    scene: Scene,
    wave: Option<(Rect, u32, bool)>,
    leaving: bool,
}

impl Piece {
    fn layer(&self) -> u8 {
        match self.key {
            Key::Tab(_) if !self.scene.2 => 0,
            Key::Left | Key::Right => 1,
            Key::Tab(_) | Key::Keyboard => 2,
            Key::Toast => 3,
        }
    }
    /// Opacity of the old and the new content.
    fn fade(&self, now: f64) -> (u32, u32) {
        let t = now - self.changed;
        let weight = self.before.as_ref().map_or(0, |f| f.weight);
        let old = weight as f64 * (1. - smooth(t / LEAVE));
        // A card that is still opening would cut the words at both sides. A
        // closed pill only gets wider, and what it says is already being read.
        let (body, _, still) = self.body.state(now);
        let open = f64::from(body[2]) / self.face.image.w as f64;
        let room = if still || self.layer() == 0 {
            1.
        } else {
            smooth((open - 0.8) / 0.2)
        };
        let new = 256. * smooth((t - ENTER.0) / ENTER.1).min(room);
        (old.round() as u32, new.round() as u32)
    }

    /// Images move by whole pixels so letters remain sharp. The body keeps
    /// its spring across navigation, the content moves only on page changes.
    fn offsets(&self, now: f64) -> (i32, i32) {
        let t = now - self.changed;
        // Keep travel in step with opacity. Half the slide is still visible
        // when the new folder's labels become readable.
        let enter = smooth((t - ENTER.0) / ENTER.1) as f32;
        let leave = smooth(t / LEAVE) as f32;
        let old = self.before.as_ref().map_or(0, |f| f.x);
        let dx = self.slide * (1. - enter);
        (
            old - (0.48 * self.slide * leave).round() as i32,
            dx.round() as i32,
        )
    }

    fn origin(&self, s: Shape, now: f64) -> (i32, i32) {
        let (x, y) = self.face.origin(s);
        (x + self.offsets(now).1, y)
    }
}

struct Ring {
    key: Key,
    scene: Scene,
    at: Spring,
    color: u32,
}

/// What was last put on the surface, to redraw only what is different.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    Body(Shape, u32, [(usize, u32, i32); 2]),
    Wave(Rect, u32, u32),
    Ring(Shape, u32, u32),
    Press(Shape, u32),
    Outline(Shape),
}

/// The desktop as it was when the panel opened.
pub struct Desk {
    image: Image,
    /// One colour for every island, with no spatial detail from the desktop.
    light: u32,
    /// Last rows to fade away at opening. The taskbar gives way to a blurred
    /// reflection. At Home all rows fade to the generated wallpaper.
    bar: Vec<u32>,
}

impl Desk {
    /// Home's controls are rendered by this app. Keep them for just the
    /// opening fade without reading any other window or a screen DC.
    pub fn home(wall: Image, opening: Option<&[u32]>) -> Self {
        let height = wall.h as i32;
        let mut desk = Self::new(wall, height);
        if let Some(pixels) = opening.filter(|px| px.len() == desk.image.px.len()) {
            desk.bar = pixels.to_vec();
        }
        desk
    }

    pub fn finish_opening(&mut self, stage: &Stage, now: f64) {
        if now - stage.born >= DUSK && !self.bar.is_empty() {
            self.bar = Vec::new();
        }
    }

    /// `top` is the first row of the taskbar, or the height without one.
    pub fn new(mut image: Image, top: i32) -> Self {
        let (w, h) = (image.w, image.h);
        let top = (top.max(0) as usize).min(h);
        let bar = image.px[top * w..].to_vec();
        for y in top..h.min(2 * top) {
            let from = (2 * top - 1 - y) * w;
            image.px.copy_within(from..from + w, y * w);
        }
        let below = &mut image.px[top * w..];
        let sharp = Image {
            w,
            h: h - top,
            px: below.to_vec(),
        };
        // Text would be read backwards: only its light is left.
        let grain = (sharp.h / 2).max(1);
        let light = sharp.scaled(w.div_ceil(grain), sharp.h.div_ceil(grain));
        below.copy_from_slice(&light.scaled(w, sharp.h).px);
        // Sample once per capture, never on a frame. An odd stride keeps
        // the samples from always falling in the same columns.
        let samples = image.px.iter().step_by((image.px.len() / 4096) | 1);
        let count = samples.len().max(1) as u32;
        let mut sum = [0u32; 3];
        for pixel in samples {
            for (s, byte) in sum.iter_mut().zip(pixel.to_le_bytes()) {
                *s += u32::from(byte);
            }
        }
        let [b, g, r] = sum.map(|v| v / count);
        let light = mix(0xffc8_e0ff, 0xff00_0000 | r << 16 | g << 8 | b, 128);
        Self { image, bar, light }
    }
}

pub enum Ground<'a> {
    Desktop(&'a Desk),
    Plain(u32),
}

pub struct Stage {
    size: (i32, i32),
    unit: f32,
    palette: Palette,
    born: f64,
    calm: bool,
    pieces: Vec<Piece>,
    faces: usize,
    focus: Option<Ring>,
    pressed: Option<Shape>,
    released: Option<(Shape, f64)>,
    outlined: Option<Shape>,
    drawn: Vec<(Look, Rect)>,
    fresh: bool,
}

impl Stage {
    /// `calm` follows the Windows setting that turns animations off.
    pub fn new(now: f64, calm: bool) -> Self {
        Self {
            size: (0, 0),
            unit: 1.,
            palette: crate::ui::DARK,
            born: if calm { f64::NEG_INFINITY } else { now },
            calm,
            pieces: vec![],
            faces: 0,
            focus: None,
            pressed: None,
            released: None,
            outlined: None,
            drawn: vec![],
            fresh: true,
        }
    }

    /// Sets where everything goes. Whatever is moving changes course from there.
    pub fn aim(&mut self, frame: &Frame, now: f64) -> bool {
        // Swap entire pages at a frame boundary. Collapsing the old tab before
        // its successor expands used to expose the desktop between both.
        let page = frame.islands.iter().find(|i| i.scene.2);
        let previous = self.pieces.iter().find(|p| p.scene.2 && !p.leaving);
        let replace = page
            .zip(previous)
            .is_some_and(|(next, old)| next.key != old.key || next.scene.0 != old.scene.0);
        let start = self.pieces.is_empty();
        // A release never belongs to the new screen that the tap just opened.
        if self.size != (frame.w, frame.h)
            || frame.islands.iter().any(|i| {
                i.scene.2
                    && !self.pieces.iter().any(|p| {
                        p.key == i.key && p.scene == i.scene && p.body.to == packed(i.shape)
                    })
            })
        {
            self.released = None;
            self.pressed = None;
        }
        if (frame.w, frame.h) != self.size || frame.palette != self.palette {
            self.size = (frame.w, frame.h);
            self.palette = frame.palette;
            self.unit = frame.unit as f32;
            self.pieces.clear();
            self.focus = None;
            self.fresh = true;
        }
        // Turning the screen or the theme is not a move worth following.
        let jump = self.calm || !start && self.pieces.is_empty();
        for p in &mut self.pieces {
            p.leaving = !frame.islands.iter().any(|i| i.key == p.key);
            if p.leaving {
                p.body.aim(packed(p.home), now);
            }
        }
        for i in &frame.islands {
            let to = packed(i.shape);
            self.faces += 1;
            let face = Face {
                id: self.faces,
                image: i.face.clone(),
                base: i.fill,
                hangs: i.scene.2,
            };
            if let Some(p) = self.pieces.iter_mut().find(|p| p.key == i.key) {
                p.body.aim(to, now);
                if p.scene != i.scene {
                    let (old, seen) = p.fade(now);
                    let (left, current) = p.offsets(now);
                    p.fill.0 = mix(p.fill.0, p.fill.1, seen);
                    let last = std::mem::replace(&mut p.face, face);
                    p.before = if old > seen {
                        p.before.take().map(|f| Outgoing {
                            face: f.face,
                            weight: old,
                            x: left,
                        })
                    } else {
                        (seen > 0).then_some(Outgoing {
                            face: last,
                            weight: seen,
                            x: current,
                        })
                    };
                    p.slide = if p.scene.2 && i.scene.2 {
                        let forward = if i.scene > p.scene { 1. } else { -1. };
                        forward * self.unit * 0.42
                    } else {
                        0.
                    };
                    p.changed = now;
                } else if *p.face.image != *i.face {
                    p.face = face;
                }
                p.fill.1 = i.fill;
                (p.scene, p.home, p.wave) = (i.scene, i.home, i.wave);
            } else {
                // The dock is readable from the first frame. A card has to grow first.
                let visible = !i.scene.2 && start;
                self.pieces.push(Piece {
                    key: i.key,
                    body: Spring::new(packed(i.home), to, now, MOVE),
                    home: i.home,
                    fill: (
                        if i.scene.2 {
                            self.palette.island
                        } else {
                            i.fill
                        },
                        i.fill,
                    ),
                    face,
                    before: None,
                    slide: 0.,
                    changed: if visible { f64::NEG_INFINITY } else { now },
                    scene: i.scene,
                    wave: i.wave,
                    leaving: false,
                });
            }
        }
        self.focus = frame.focus.as_ref().and_then(|f| {
            let scene = self.pieces.iter().find(|p| p.key == f.key)?.scene;
            let to = packed(f.shape);
            let at = match self.focus.take() {
                Some(mut old) if (old.key, old.scene) == (f.key, scene) => {
                    old.at.aim(to, now);
                    old.at
                }
                _ => Spring::new(to, to, now, FOCUS),
            };
            Some(Ring {
                key: f.key,
                scene,
                at,
                color: f.ring,
            })
        });
        if jump || replace {
            self.settle();
        }
        replace
    }

    fn settle(&mut self) {
        self.pieces.retain(|p| !p.leaving);
        for p in &mut self.pieces {
            p.body.at = f64::NEG_INFINITY;
            p.changed = f64::NEG_INFINITY;
        }
        if let Some(f) = &mut self.focus {
            f.at.at = f64::NEG_INFINITY;
        }
    }

    /// What a finger is on, and what the Tab key has reached.
    pub fn mark(&mut self, pressed: Option<Shape>, outlined: Option<Shape>, now: f64) {
        if pressed.is_some() || self.calm {
            self.released = None;
        } else if let Some(shape) = self.pressed {
            self.released = Some((shape, now));
        }
        (self.pressed, self.outlined) = (pressed, outlined);
    }

    /// Hit boxes and their highlights travel with the same pixels as the text.
    /// A target is inert until its face is readable and most of the target is
    /// inside the growing card. This matters when search leaves the keyboard.
    pub fn control_area(&self, target: Rect, now: f64) -> Rect {
        let Some(p) = self.pieces.iter().find(|p| {
            !p.leaving
                && p.key != Key::Toast
                && shape(p.body.to).snapped().intersect(target) == target
        }) else {
            return Rect::default();
        };
        let (old, new) = p.fade(now);
        if new < 120 || old > new {
            return Rect::default();
        }
        let body = shape(p.body.state(now).0);
        let (x, y) = p.origin(body, now);
        let end = shape(p.body.to).snapped();
        let moved = Rect::new(
            x + target.x - end.x,
            y + target.y - end.y,
            target.w,
            target.h,
        );
        let area = moved.intersect(body.snapped());
        if area.w * 3 < target.w * 2 || area.h * 3 < target.h * 2 || self.covered(area, now) {
            return Rect::default();
        }
        area
    }

    /// A spring can briefly cross a button even when both end layouts are
    /// disjoint. Guard the whole button, including a press already in flight.
    pub fn covered(&self, area: Rect, now: f64) -> bool {
        self.pieces.iter().any(|p| {
            p.key == Key::Toast && shape(p.body.state(now).0).bounds().intersect(area).w > 0
        })
    }

    /// A tap on an arriving or departing card is not a tap on the desktop.
    pub fn outside(&self, x: i32, y: i32, now: f64) -> bool {
        let slack = self.unit as i32 / 5;
        let finger = Rect::new(x - slack, y - slack, 2 * slack, 2 * slack);
        self.pieces
            .iter()
            .all(|p| shape(p.body.state(now).0).bounds().intersect(finger).w == 0)
    }

    fn highlight(&self, s: Shape, now: f64) -> Option<Shape> {
        let area = self.control_area(s.snapped(), now);
        (area.w > 0).then(|| Shape::of(area, s.r))
    }

    fn touch(&self, now: f64) -> Option<(Shape, u32)> {
        if let Some(s) = self.pressed {
            return Some((self.highlight(s, now)?, 46));
        }
        let (s, at) = self.released?;
        let fraction = (1. - (now - at) / RELEASE).clamp(0., 1.);
        let alpha = (46. * fraction * fraction).round() as u32;
        if alpha == 0 {
            return None;
        }
        Some((self.highlight(s, now)?, alpha))
    }

    /// Repaints everything next time, for a different ground.
    pub fn refresh(&mut self) {
        self.fresh = true;
    }

    /// Whether the next frame will differ on its own.
    pub fn busy(&self, now: f64) -> bool {
        self.released.is_some_and(|(_, at)| now - at < RELEASE)
            || now - self.born < DUSK
            || self.focus.as_ref().is_some_and(|f| !f.at.state(now).2)
            || self
                .pieces
                .iter()
                .any(|p| p.leaving || !p.body.state(now).2 || now - p.changed < ENTER.0 + ENTER.1)
    }

    /// DWM thumbnails can fade in once the card has landed. Repeated focus
    /// moves, press feedback or a departing toast must not delay them.
    pub fn card_ready(&self, now: f64) -> bool {
        self.pieces.iter().any(|p| {
            p.scene.2 && !p.leaving && p.body.state(now).2 && now - p.changed >= ENTER.0 + ENTER.1
        })
    }

    pub fn calm(&self) -> bool {
        self.calm
    }

    /// Settings can change while a scene is in flight. Enabling motion again
    /// animates the next interaction, never the end of the interrupted one.
    pub fn set_calm(&mut self, calm: bool) {
        if self.calm != calm {
            self.calm = calm;
            self.born = f64::NEG_INFINITY;
            self.released = None;
            self.settle();
            self.refresh();
        }
    }

    /// Whether there are bars following the music.
    pub fn lively(&self) -> bool {
        !self.calm && self.pieces.iter().any(|p| p.wave.is_some_and(|w| w.2))
    }

    /// Repaints what changed and returns those areas, which never overlap.
    pub fn draw(&mut self, c: &mut Canvas, back: &Ground, now: f64) -> Vec<Rect> {
        self.pieces.retain(|p| !(p.leaving && p.body.state(now).2));
        for p in &mut self.pieces {
            if now - p.changed >= LEAVE {
                p.before = None;
            }
        }
        self.pieces.sort_by_key(Piece::layer);
        let full = Rect::new(0, 0, self.size.0, self.size.1);
        let looks = self.looks(now);
        let dusk = smooth((now - self.born) / DUSK) as f32;
        let regions = if std::mem::take(&mut self.fresh) || dusk < 1. {
            // One more after the last step of the fade.
            self.fresh = dusk < 1.;
            vec![full]
        } else {
            let gone = self.drawn.iter().filter(|l| !looks.contains(l));
            let new = looks.iter().filter(|l| !self.drawn.contains(l));
            disjoint(gone.chain(new).map(|l| l.1.intersect(full)).collect())
        };
        let mut cards: Vec<_> = self
            .pieces
            .iter()
            .map(|p| solid(shape(p.body.state(now).0)))
            .collect();
        cards.sort_unstable_by_key(|r| r.x);
        for &area in &regions {
            c.within(area);
            self.ground(c, back, dusk, &cards);
            for p in &self.pieces {
                self.piece(c, p, back, now);
            }
            if let Some((s, alpha)) = self.touch(now) {
                c.fill(s, (alpha << 24) | self.palette.text & 0xff_ffff);
                c.stroke(
                    s,
                    (self.unit * 0.022).max(1.),
                    ((alpha * 3) << 24) | self.palette.text & 0xff_ffff,
                );
            }
            if let Some(s) = self.outlined.and_then(|s| self.highlight(s, now)) {
                c.stroke(self.rim(s), (self.unit * 0.04).max(2.), self.palette.blue);
            }
        }
        self.drawn = looks;
        regions
    }

    fn halo(&self) -> f32 {
        (self.unit * 0.3).round()
    }
    fn rim(&self, s: Shape) -> Shape {
        s.grown((self.unit * 0.05).round())
    }

    fn looks(&self, now: f64) -> Vec<(Look, Rect)> {
        let mut out = vec![];
        for p in &self.pieces {
            let s = shape(p.body.state(now).0);
            let (old, new) = p.fade(now);
            let left = p.before.as_ref().filter(|_| old > 0);
            let (dx, x) = p.offsets(now);
            let faces = [
                (
                    left.map_or(0, |f| f.face.id),
                    old,
                    if left.is_some() { dx } else { 0 },
                ),
                (p.face.id, new, x),
            ];
            let fill = mix(p.fill.0, p.fill.1, new);
            out.push((Look::Body(s, fill, faces), s.grown(self.halo()).bounds()));
            if let Some((area, color, _)) = p.wave {
                let (x, y) = p.origin(s, now);
                let at = Rect::new(area.x + x, area.y + y, area.w, area.h);
                out.push((Look::Wave(at, self.beat(p, now), color), at));
            }
            if let Some((ring, alpha)) = self.ring(p, s, now) {
                let color = self.focus.as_ref().map_or(0, |f| f.color);
                out.push((Look::Ring(ring, alpha, color), ring.grown(1.).bounds()));
            }
        }
        out.extend(
            self.touch(now)
                .map(|(s, a)| (Look::Press(s, a), s.bounds())),
        );
        out.extend(
            self.outlined
                .and_then(|s| self.highlight(s, now))
                .map(|s| (Look::Outline(s), self.rim(s).bounds())),
        );
        out
    }

    fn beat(&self, p: &Piece, now: f64) -> u32 {
        match p.wave {
            Some((_, _, true)) if !self.calm => ((now * 48.) as u32).saturating_add(1),
            Some((_, _, true)) => 7,
            _ => 0,
        }
    }

    fn ring(&self, p: &Piece, s: Shape, now: f64) -> Option<(Shape, u32)> {
        let f = self.focus.as_ref().filter(|f| f.key == p.key)?;
        let (x, y) = p.origin(s, now);
        let ring = shape(f.at.state(now).0).moved(x as f32, y as f32);
        // Round controls on a colour get their ring outside, clear of the edge.
        let out = if f.color == self.palette.island {
            self.unit * OUTSIDE
        } else {
            0.
        };
        Some((ring.grown(out), p.fade(now).1))
    }

    /// The desktop, dimmed and a little more under the dock. `cards` hide it.
    fn ground(&self, c: &mut Canvas, back: &Ground, dusk: f32, cards: &[Rect]) {
        let area = c.clip;
        let (h, u) = (self.size.1 as f32, self.unit);
        for y in area.y..area.bottom() {
            let near = ((y as f32 - (h - 2.4 * u)) / (1.6 * u)).clamp(0., 1.);
            let dark = 0.20 + 0.30 * near * near * (3. - 2. * near);
            let a = (dark * dusk * 256.) as u32;
            let end = Rect::new(area.right(), y, 0, 1);
            let hidden = cards.iter().filter(|r| r.y <= y && y < r.bottom());
            let mut x = area.x;
            for next in hidden.chain([&end]) {
                if x < next.x.min(end.x) {
                    self.strip(c.row(y, x, next.x.min(end.x)), back, (x, y), a, dusk);
                }
                x = x.max(next.right());
            }
        }
    }
    fn strip(&self, row: &mut [u32], back: &Ground, at: (i32, i32), a: u32, dusk: f32) {
        match back {
            Ground::Plain(color) => row.fill(*color),
            Ground::Desktop(Desk { image, bar, .. }) => {
                let from = at.1 as usize * image.w + at.0 as usize;
                let under_bar = from.checked_sub(image.px.len() - bar.len());
                if dusk == 0.
                    && let Some(i) = under_bar
                {
                    row.copy_from_slice(&bar[i..i + row.len()]);
                    return;
                }
                // At the start of the fade most scanlines still have zero
                // opacity. Avoid multiplying a whole desktop by one.
                let source = &image.px[from..from + row.len()];
                if a == 0 {
                    row.copy_from_slice(source);
                } else {
                    for (p, &q) in row.iter_mut().zip(source) {
                        *p = mix(q, 0xff00_0000, a);
                    }
                }
                if dusk < 1.
                    && let Some(i) = under_bar
                {
                    for (p, &q) in row.iter_mut().zip(&bar[i..]) {
                        *p = mix(q, *p, (dusk * 256.) as u32);
                    }
                }
            }
        }
    }

    /// A reflection from above, on an already opaque surface. Each band is
    /// one alpha step. Anchor them to the body, even on a partial repaint.
    fn reflection(&self, c: &mut Canvas, s: Shape, light: u32, weight: u32, hair: f32) {
        let clip = c.clip;
        let depth = (self.unit * 3.2).min(s.h);
        let mut top = s.bounds().y;
        for i in 1..=20 {
            let end = (s.y + depth * i as f32 / 20.).round() as i32;
            let alpha = (21 - i) * weight / 256;
            if top >= clip.bottom() || alpha == 0 {
                break;
            }
            if end > clip.y && end > top {
                c.within(clip.intersect(Rect::new(clip.x, top, clip.w, end - top)));
                c.fill(s, (alpha << 24) | (light & 0xff_ffff));
            }
            top = end;
        }
        // A faint catchlight along the crown, inside the existing hairline.
        let crown = (s.r * 0.22).ceil() as i32;
        let edge = clip.intersect(Rect::new(clip.x, s.bounds().y, clip.w, crown));
        if edge.w > 0 {
            c.within(edge);
            c.stroke(s, hair, ((28 * weight / 256) << 24) | 0xec_f5ff);
        }
        c.within(clip);
    }

    fn piece(&self, c: &mut Canvas, p: &Piece, back: &Ground, now: f64) {
        let pal = &self.palette;
        let s = shape(p.body.state(now).0);
        if s.grown(self.halo()).bounds().intersect(c.clip).w == 0 {
            return;
        }
        let (old, new) = p.fade(now);
        if !pal.high {
            c.shadow(s, self.halo(), 0.34);
        }
        c.fill(s, mix(p.fill.0, p.fill.1, new));
        if let Some(before) = p.before.as_ref().filter(|_| old > 0) {
            let (x, y) = before.face.origin(s);
            c.paste(
                &before.face.image,
                x + p.offsets(now).0,
                y,
                s,
                old,
                before.face.base,
            );
        }
        let (x, y) = p.origin(s, now);
        c.paste(&p.face.image, x, y, s, new, p.face.base);
        let hair = (self.unit / 90.).max(1.).round();
        if pal.high {
            c.stroke(s, 2. * hair, pal.text);
        } else if let Ground::Desktop(desk) = back {
            // Coloured music cards keep the cover's own palette.
            let weight = u32::from(p.fill.0 == pal.island) * (256 - new)
                + u32::from(p.fill.1 == pal.island) * new;
            if weight > 0 {
                self.reflection(c, s, desk.light, weight, hair);
            }
            c.stroke(s, hair, ((24 - 6 * weight / 256) << 24) | 0xff_ffff);
        } else {
            c.stroke(s, hair, 0x18ff_ffff);
        }
        if let Some((area, color, _)) = p.wave {
            let at = Rect::new(area.x + x, area.y + y, area.w, area.h);
            let prior = c.clip;
            c.within(prior.intersect(s.bounds()));
            bars(
                c,
                at,
                self.beat(p, now),
                color & 0xff_ffff | (new * 255 / 256) << 24,
            );
            c.within(prior);
        }
        if let Some((ring, alpha)) = self.ring(p, s, now) {
            let color = self.focus.as_ref().map_or(0, |f| f.color) & 0xff_ffff;
            // It must not stick out of a card that is still growing.
            let area = c.clip;
            c.within(area.intersect(s.bounds()));
            let tone = |strength: u32| (strength * alpha / 256) << 24 | color;
            if !pal.high && color == pal.text & 0xff_ffff {
                c.fill(ring, tone(0x16));
            }
            // Dark on a colour needs more body than light on black.
            let width = if color == pal.island & 0xff_ffff {
                0.05
            } else {
                0.026
            };
            c.stroke(ring, (self.unit * width).max(2.).round(), tone(0xf4));
            c.within(area);
        }
    }
}

/// Five bars. The step is the only thing that changes them, 0 means at rest.
fn bars(c: &mut Canvas, area: Rect, step: u32, color: u32) {
    let pitch = area.w as f32 / 5.;
    let w = (pitch * 0.46).max(1.);
    let middle = area.y as f32 + area.h as f32 / 2.;
    for i in 0..5 {
        let (t, n) = (step as f32 * 0.125, i as f32);
        let swing = (t * (1. + 0.31 * n) + 1.9 * n).sin() * 0.6 + (t * 0.63 + 2.7 * n).sin() * 0.4;
        let tall = if step == 0 {
            [0.3, 0.55, 0.42, 0.6, 0.3][i]
        } else {
            0.58 + 0.42 * swing
        };
        let h = (area.h as f32 * tall).max(w);
        let x = area.x as f32 + n * pitch + (pitch - w) / 2.;
        c.fill(Shape::new(x, middle - h / 2., w, h, w / 2.), color);
    }
}

/// The same area as horizontal bands without overlaps.
fn disjoint(rects: Vec<Rect>) -> Vec<Rect> {
    let mut edges: Vec<_> = rects.iter().flat_map(|r| [r.y, r.bottom()]).collect();
    edges.sort_unstable();
    edges.dedup();
    let mut out: Vec<Rect> = vec![];
    for band in edges.windows(2) {
        let (y, h) = (band[0], band[1] - band[0]);
        let crossing = rects
            .iter()
            .filter(|r| r.w > 0 && r.y <= y && r.bottom() > y);
        let mut spans: Vec<_> = crossing.map(|r| (r.x, r.right())).collect();
        spans.sort_unstable();
        let first = out.len();
        for (a, b) in spans {
            match out[first..].last_mut() {
                Some(last) if a <= last.right() => last.w = b.max(last.right()) - last.x,
                _ => out.push(Rect::new(a, y, b - a, h)),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        input::Action,
        panel::Page,
        ui::{self, Pad, tests::state},
    };

    /// The same numbers every time, and no crate for it.
    struct Dice(u32);
    impl Dice {
        fn roll(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 16) % n
        }
    }

    fn noise(w: i32, h: i32) -> Image {
        let mut dice = Dice(5);
        let mut img = Image::new(w, h, 0);
        img.px
            .iter_mut()
            .for_each(|p| *p = 0xff00_0000 | dice.roll(1 << 15) << 8 | dice.roll(256));
        img
    }

    #[test]
    fn glass_reflects_colour_without_revealing_the_desktop_pattern() {
        let (w, h) = (72, 52);
        let mut stripes = Image::new(w, h, 0xff00_0000);
        stripes
            .px
            .iter_mut()
            .step_by(2)
            .for_each(|p| *p = 0xfffe_fefe);
        let stripes = Desk::new(stripes, h);
        let grey = Desk::new(Image::new(w, h, 0xff7f_7f7f), h);
        let blue = Desk::new(Image::new(w, h, 0xff00_00ff), h);
        let render = |back: &Ground, palette: Palette| {
            let mut frame = Frame::new(w, h, 10, palette);
            let shape = Shape::new(4., 2., 64., 48., 8.);
            frame.islands.push(ui::Island {
                key: Key::Tab(0),
                shape,
                home: shape,
                fill: palette.island,
                face: Rc::new(Image::new(64, 48, palette.island)),
                scene: (0, 0, true),
                wave: None,
            });
            let mut stage = Stage::new(0., true);
            let mut image = Image::new(w, h, 0);
            stage.aim(&frame, 0.);
            stage.draw(&mut image.canvas(), back, 0.);
            image
        };
        let flat = render(&Ground::Desktop(&grey), ui::DARK);
        let patterned = render(&Ground::Desktop(&stripes), ui::DARK);
        for y in 3..49 {
            let row = y * 72 + 12..y * 72 + 60;
            assert_eq!(flat.px[row.clone()], patterned.px[row]);
        }
        let top = 4 * 72 + 36;
        let tint = render(&Ground::Desktop(&blue), ui::DARK).px[top];
        assert!((tint & 255) > (flat.px[top] & 255));
        assert!((tint & 255) < 32);
        assert_eq!(flat.px[46 * 72 + 36], ui::DARK.island);
        let high = Palette {
            high: true,
            ..ui::DARK
        };
        assert_eq!(render(&Ground::Desktop(&blue), high).px[top], high.island);
        assert_eq!(
            render(&Ground::Plain(0xff00_00ff), ui::DARK).px[top],
            ui::DARK.island
        );
    }

    #[test]
    fn home_artwork_survives_the_first_frame_only_until_the_wallpaper_takes_over() {
        let artwork = noise(64, 48);
        let wall = Image::new(64, 48, 0xff123456);
        let mut desk = Desk::home(wall.clone(), Some(&artwork.px));
        let stage = Stage::new(0., false);
        let mut row = [0; 64];
        for y in 0..48 {
            stage.strip(&mut row, &Ground::Desktop(&desk), (0, y), 0, 0.);
            assert_eq!(row, artwork.px[y as usize * 64..(y as usize + 1) * 64]);
        }
        desk.finish_opening(&stage, DUSK / 2.);
        assert!(!desk.bar.is_empty());
        desk.finish_opening(&stage, DUSK);
        assert!(desk.bar.is_empty());
        stage.strip(&mut row, &Ground::Desktop(&desk), (0, 0), 0, 1.);
        assert_eq!(row, [0xff123456; 64]);
        assert!(Desk::home(wall, Some(&row)).bar.is_empty());
    }

    #[test]
    fn redrawing_only_what_changed_shows_the_same() {
        const ACTIONS: [Action; 10] = [
            Action::Left,
            Action::Right,
            Action::Up,
            Action::Down,
            Action::NextTab,
            Action::PrevTab,
            Action::NextPage,
            Action::Help,
            Action::Back,
            Action::NextTab,
        ];
        let (w, h) = (800, 500);
        let desk = Desk::new(noise(w, h), 470);
        let ground = Ground::Desktop(&desk);
        let (mut part, mut whole) = (Stage::new(0., false), Stage::new(0., false));
        let (mut a, mut b) = (Image::new(w, h, 0), Image::new(w, h, 0));
        let (mut dice, mut now, mut spared) = (Dice(1), 0., 0);
        let mut s = state(Page::Windows, 7);
        for n in 0..500 {
            if dice.roll(6) == 0 {
                s.nav.act(ACTIONS[dice.roll(10) as usize], s.items());
                match dice.roll(8) {
                    0 => s.notice = "Hecho".into(),
                    1 => s.notice.clear(),
                    2 => s.pad = Pad::Missing,
                    3 => s.pad = Pad::Ready,
                    4 => s.volume = Some((dice.roll(101) as u8, false)),
                    _ => {}
                }
                let f = ui::frame(&s, w, h);
                let t = &f.targets[dice.roll(f.targets.len() as u32) as usize];
                let spot = (dice.roll(3) == 0).then(|| Shape::of(t.area, t.radius));
                for stage in [&mut part, &mut whole] {
                    stage.aim(&f, now);
                    stage.mark(spot, spot.filter(|_| n % 2 == 0), now);
                }
            }
            let areas = part.draw(&mut a.canvas(), &ground, now);
            whole.refresh();
            whole.draw(&mut b.canvas(), &ground, now);
            assert!(a == b, "frame {n} at {now}");
            let drawn: i32 = areas.iter().map(|r| r.w * r.h).sum();
            spared += w * h - drawn;
            if !part.busy(now) && !part.lively() {
                assert!(part.draw(&mut a.canvas(), &ground, now + 1.).is_empty());
            }
            now += f64::from(1 + dice.roll(40)) / 1000.;
        }
        assert!(spared > 250 * w * h, "{spared}");
    }

    #[test]
    fn a_growing_card_draws_nothing_beyond_its_halo() {
        let (w, h) = (960, 600);
        for page in [Page::Windows, Page::Apps, Page::Music, Page::Help] {
            let mut stage = Stage::new(0., false);
            let mut img = Image::new(w, h, 0);
            for (at, page) in [(0., Page::Controls), (0.5, page)] {
                stage.aim(&ui::frame(&state(page, 4), w, h), at);
                for n in 0..30 {
                    let now = at + f64::from(n) * 0.016;
                    stage.refresh();
                    stage.draw(&mut img.canvas(), &Ground::Plain(0xff12_3456), now);
                    let near: Vec<_> = stage
                        .pieces
                        .iter()
                        .map(|p| shape(p.body.state(now).0).grown(stage.halo()).bounds())
                        .collect();
                    for (i, &p) in img.px.iter().enumerate() {
                        let (x, y) = (i as i32 % w, i as i32 / w);
                        let inside =
                            |r: &Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
                        assert!(p == 0xff12_3456 || near.iter().any(inside), "{x} {y} {now}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_words_of_a_card_wait_until_they_fit_in_it() {
        let mut stage = Stage::new(0., false);
        stage.aim(&ui::frame(&state(Page::Windows, 4), 1280, 800), 0.);
        let card = stage.pieces.iter().find(|p| p.scene.2).unwrap();
        for ms in 0..400 {
            let now = f64::from(ms) / 1000.;
            let open = card.body.state(now).0[2] / card.face.image.w as f32;
            let (_, seen) = card.fade(now);
            assert!(seen == 0 || open > 0.8, "{ms} {open}");
            assert!(seen < 128 || open > 0.9, "{ms} {open}");
        }
        // And still they are there at once.
        assert!(card.fade(0.2).1 > 230, "{:?}", card.fade(0.2));
        assert_eq!(card.fade(0.4).1, 256);
    }

    #[test]
    fn a_closed_pill_is_readable_while_it_gets_wider() {
        let mut stage = Stage::new(0., false);
        stage.aim(&ui::frame(&state(Page::Controls, 0), 1280, 800), 0.);
        stage.aim(&ui::frame(&state(Page::Controls, 4), 1280, 800), 1.);
        let pill = stage.pieces.iter().find(|p| p.key == Key::Tab(0)).unwrap();
        let open = pill.body.state(1.).0[2] / pill.face.image.w as f32;
        assert!(open < 0.8, "{open}");
        for ms in 0..400 {
            assert_eq!(pill.fade(1. + f64::from(ms) / 1000.).1, 256, "{ms}");
        }
    }

    #[test]
    fn islands_arrive_stop_and_never_touch_each_other() {
        for (w, h) in [(2560, 1600), (1600, 2560), (640, 480)] {
            let mut stage = Stage::new(0., false);
            let mut img = Image::new(w, h, 0);
            let mut now = 0.;
            for page in [
                Page::Windows,
                Page::Help,
                Page::Music,
                Page::Library,
                Page::Apps,
            ] {
                let f = ui::frame(&state(page, 4), w, h);
                stage.aim(&f, now);
                // The next page interrupts this one before it is over.
                for _ in 0..25 {
                    now += 0.007;
                    let mut dock: Vec<_> = stage.pieces.iter().filter(|p| p.layer() != 3).collect();
                    dock.sort_by(|a, b| a.home.x.total_cmp(&b.home.x));
                    for pair in dock.windows(2) {
                        let [a, b] = [pair[0], pair[1]].map(|p| shape(p.body.state(now).0));
                        let beside = a.x + a.w <= b.x + 0.01;
                        assert!(beside || h > w, "{w}x{h} {page:?} {now} {a:?} {b:?}");
                    }
                }
            }
            let f = ui::frame(&state(Page::Controls, 4), w, h);
            stage.aim(&f, now);
            assert!(stage.card_ready(now) && !stage.busy(now));
            assert!(!stage.busy(now + 0.7), "{w}x{h}");
            stage.draw(&mut img.canvas(), &Ground::Plain(0xff00_0000), now + 0.7);
            assert_eq!(stage.pieces.len(), f.islands.len());
            for i in &f.islands {
                let p = stage.pieces.iter().find(|p| p.key == i.key).unwrap();
                assert_eq!(shape(p.body.state(now + 0.7).0), i.shape);
            }
        }
    }

    #[test]
    fn releasing_a_button_fades_only_on_its_own_page() {
        let frame = ui::frame(&state(Page::Apps, 4), 1280, 800);
        let t = &frame.targets[0];
        let button = Shape::of(t.area, t.radius);
        for calm in [false, true] {
            let mut stage = Stage::new(0., calm);
            stage.aim(&frame, 0.);
            stage.mark(Some(button), None, 1.);
            assert!(stage.touch(1.).is_some());
            stage.mark(None, None, 1.1);
            assert_eq!(stage.touch(1.14).is_some(), !calm);
            assert!(stage.touch(1.22).is_none());
            stage.aim(&ui::frame(&state(Page::Windows, 4), 1280, 800), 1.15);
            assert!(stage.touch(1.15).is_none());
        }
    }

    #[test]
    fn settings_and_press_follow_the_list_as_the_keyboard_closes() {
        let mut s = state(Page::Library, 4);
        s.library.list = true;
        for (w, h) in [(1280, 800), (2560, 1600), (1600, 2560)] {
            s.write(true);
            let mut stage = Stage::new(0., false);
            stage.aim(&ui::frame(&s, w, h), 0.);
            s.write(false);
            let frame = ui::frame(&s, w, h);
            let pencil = frame.target(ui::EXTRA).unwrap();
            let area = pencil.area;
            stage.aim(&frame, 1.);
            stage.mark(Some(Shape::of(area, pencil.radius)), None, 1.);
            let first = stage.control_area(area, 1.);
            assert!(first.y < area.y && first.w == area.w);
            for tick in 0..65 {
                let t = 1. + f64::from(tick) / 144.;
                let hit = stage.control_area(area, t);
                let card = stage.pieces.iter().find(|p| p.scene.2).unwrap();
                let body = shape(card.body.state(t).0);
                let header_y = area.y - frame.islands[0].shape.snapped().y;
                assert_eq!(hit.y, body.y.round() as i32 + header_y);
                assert_eq!(hit, stage.touch(t).unwrap().0.snapped());
                assert!(!stage.outside(hit.x + hit.w / 2, hit.y + hit.h / 2, t));
            }
            assert_eq!(stage.control_area(area, 1.45), area);
        }
    }

    #[test]
    fn grid_waits_for_the_keyboard_and_respects_reduced_motion() {
        let mut s = state(Page::Library, 1);
        s.write(true);
        let input = ui::frame(&s, 1280, 800);
        s.write(false);
        let grid = ui::frame(&s, 1280, 800);
        let cell = grid.target(ui::CARD + 8).unwrap().area;
        for calm in [false, true] {
            let mut stage = Stage::new(0., calm);
            stage.aim(&input, 0.);
            stage.aim(&grid, 1.);
            assert_eq!(
                stage.control_area(cell, 1.025),
                if calm { cell } else { Rect::default() }
            );
            assert_eq!(stage.control_area(cell, 1.6), cell);
        }
    }

    #[test]
    fn keyboard_cannot_reuse_a_tap_across_a_recording_or_a_review() {
        use crate::keyboard as kb;
        let mut s = state(Page::Library, 0);
        let list = ui::frame(&s, 1280, 800);
        s.show_keyboard();
        let keys = ui::frame(&s, 1280, 800);
        let mic = keys.target(kb::FIRST + kb::MICROPHONE).unwrap().area;
        s.board.as_mut().unwrap().apply(kb::Cap::Voice);
        let recording = ui::frame(&s, 1280, 800);
        let cancel = recording.target(kb::DISCARD).unwrap().area;
        s.board.as_mut().unwrap().recognized(Ok("Música".into()));
        let review = ui::frame(&s, 1280, 800);
        let use_it = review.target(kb::ACCEPT).unwrap().area;
        for calm in [false, true] {
            let mut stage = Stage::new(0., calm);
            stage.aim(&list, 0.);
            for (frame, key, now) in [
                (&keys, mic, 1.),
                (&recording, cancel, 2.),
                (&review, use_it, 3.),
                (&keys, mic, 4.),
            ] {
                stage.aim(frame, now);
                if calm {
                    assert_eq!(stage.control_area(key, now), key);
                    assert!(!stage.busy(now));
                } else {
                    assert_eq!(stage.control_area(key, now + 0.020), Rect::default());
                }
                assert_eq!(stage.control_area(key, now + 0.6), key);
                stage.mark(Some(Shape::of(key, 5.)), None, now + 0.6);
            }
            stage.aim(&list, 4.7);
            assert!(stage.pressed.is_none());
            assert!(stage.released.is_none());
        }
    }

    #[test]
    fn incoming_tray_icons_wait_for_their_labels_and_respect_reduced_motion() {
        let mut s = state(Page::TrayIcons, 0);
        let loaded = ui::frame(&s, 1280, 800);
        s.area = crate::area::Listing::Loading;
        let loading = ui::frame(&s, 1280, 800);
        assert!(loading.target(ui::CARD).is_none());
        let button = loaded.target(ui::CARD).unwrap().area;
        for calm in [false, true] {
            let mut stage = Stage::new(0., calm);
            stage.aim(&loading, 0.);
            stage.aim(&loaded, 1.);
            if calm {
                assert_eq!(stage.control_area(button, 1.), button);
                assert!(!stage.busy(1.));
            } else {
                assert_eq!(stage.control_area(button, 1.025), Rect::default());
            }
            assert_eq!(stage.control_area(button, 1.6), button);
            // A fast refresh may finish before the outgoing list has faded.
            stage.aim(&loading, 2.);
            stage.aim(&loaded, 2.035);
            if !calm {
                assert_eq!(stage.control_area(button, 2.045), Rect::default());
            }
            assert_eq!(stage.control_area(button, 2.7), button);
        }
    }

    #[test]
    fn menu_changes_never_present_a_collapsed_or_faded_page() {
        let mut stage = Stage::new(0., false);
        for (i, page) in [
            Page::Apps,
            Page::Windows,
            Page::Controls,
            Page::Help,
            Page::Controls,
            Page::Neo,
            Page::Files,
        ]
        .into_iter()
        .enumerate()
        {
            let frame = ui::frame(&state(page, 4), 1280, 800);
            let now = i as f64 * 0.016;
            assert_eq!(stage.aim(&frame, now), i > 0);
            if i > 0 {
                let active = stage
                    .pieces
                    .iter()
                    .filter(|p| p.scene.2)
                    .collect::<Vec<_>>();
                assert_eq!(active.len(), 1);
                assert_eq!(active[0].fade(now), (0, 256));
                assert!(stage.card_ready(now));
                for target in &frame.targets {
                    assert_eq!(stage.control_area(target.area, now), target.area);
                }
            }
        }
    }

    #[test]
    fn pages_move_with_direction_and_rapid_reversal_keeps_the_visible_face() {
        let mut s = state(Page::Help, 4);
        let first = ui::frame(&s, 1280, 800);
        s.nav.select(Page::Help.per_page());
        let next = ui::frame(&s, 1280, 800);
        let mut stage = Stage::new(0., false);
        stage.aim(&first, 0.);
        stage.aim(&next, 1.);
        let card = &stage.pieces[0];
        assert!(card.slide > 0.);
        let id = card.before.as_ref().unwrap().face.id;
        let weight = card.fade(1.025).0;
        let shift = card.offsets(1.025).0;
        assert_eq!(
            stage.control_area(next.targets[0].area, 1.025),
            Rect::default()
        );
        stage.aim(&first, 1.025);
        let card = &stage.pieces[0];
        assert!(card.slide < 0.);
        assert_eq!(id, card.before.as_ref().unwrap().face.id);
        assert_eq!(weight, card.fade(1.025).0);
        assert_eq!(shift, card.offsets(1.025).0);
        assert_eq!(card.offsets(1.2).1, 0);
        assert_eq!(card.fade(1.2), (0, 256));
        for t in &first.targets {
            assert_eq!(stage.control_area(t.area, 1.5), t.area);
        }
    }

    #[test]
    fn folder_buttons_follow_the_labels_in_both_directions() {
        let mut s = state(Page::Files, 4);
        let home = ui::frame(&s, 1280, 800);
        assert!(s.files.enter(0));
        let child = ui::frame(&s, 1280, 800);
        let mut stage = Stage::new(0., false);
        stage.aim(&home, 0.);
        for (now, frame, direction) in [(1., &child, 1), (2., &home, -1)] {
            stage.aim(frame, now);
            let button = frame.targets[0].area;
            assert_eq!(stage.control_area(button, now), Rect::default());
            let half = now + ENTER.0 + ENTER.1 / 2.;
            let shift = (stage.unit * 0.21).round() as i32;
            assert_eq!(
                stage.control_area(button, half).x,
                button.x + direction * shift
            );
            assert_eq!(stage.control_area(button, now + 0.5), button);
        }
    }

    #[test]
    fn reordered_files_wait_until_the_incoming_labels_are_legible() {
        let mut s = state(Page::Files, 4);
        assert!(s.files.enter(1));
        s.files
            .finish(Some(crate::files::Listing::sample_documents()), None);
        let mut stage = Stage::new(0., false);
        stage.aim(&ui::frame(&s, 1280, 800), 0.);
        for n in 1..=3 {
            let at = s.files.cycle_sort(s.nav.selected());
            s.nav.select(at);
            let f = ui::frame(&s, 1280, 800);
            let t = n as f64;
            stage.aim(&f, t);
            let target = f.target(ui::CARD).unwrap().area;
            assert_eq!(stage.control_area(target, t), Rect::default());
            assert_eq!(stage.control_area(target, t + 0.3), target);
        }
    }

    #[test]
    fn changing_windows_motion_policy_settles_without_replaying() {
        let mut stage = Stage::new(0., false);
        let frame = ui::frame(&state(Page::Music, 4), 960, 600);
        stage.aim(&frame, 0.);
        assert!(stage.busy(0.03));
        stage.set_calm(true);
        assert!(!stage.busy(0.03) && !stage.lively());
        for t in &frame.targets {
            assert_eq!(stage.control_area(t.area, 0.03), t.area);
        }
        stage.set_calm(false);
        assert!(!stage.busy(0.04));
        stage.aim(&ui::frame(&state(Page::Apps, 4), 960, 600), 0.05);
        assert!(stage.card_ready(0.06));
        let mut next = state(Page::Apps, 4);
        next.nav.select(1);
        stage.aim(&ui::frame(&next, 960, 600), 0.07);
        assert!(stage.busy(0.09));
    }

    #[test]
    fn focus_motion_does_not_hold_back_live_thumbnails() {
        let mut stage = Stage::new(0., false);
        let mut s = state(Page::Windows, 9);
        stage.aim(&ui::frame(&s, 1280, 800), 0.);
        assert!(!stage.card_ready(0.01));
        s.nav.select(1);
        stage.aim(&ui::frame(&s, 1280, 800), 0.5);
        assert!(stage.busy(0.53) && stage.card_ready(0.53));
        s.nav.select(Page::Windows.per_page());
        stage.aim(&ui::frame(&s, 1280, 800), 0.55);
        assert!(!stage.card_ready(0.58));
        assert!(stage.card_ready(1.));
    }

    #[test]
    fn changing_course_keeps_place_and_speed() {
        for feel in [MOVE, FOCUS] {
            let mut s = Spring::new([0.; 5], [800., 400., 5., -90., 0.], 1., feel);
            for (now, to) in [(1.05, 300.), (1.09, 900.), (1.2, -40.)] {
                let before = s.state(now);
                s.aim([to; 5], now);
                let after = s.state(now);
                for i in 0..5 {
                    assert!((before.0[i] - after.0[i]).abs() < 0.01);
                    assert!((before.1[i] - after.1[i]).abs() < 1.);
                }
                // And from there on it moves without jumps.
                let mut last = after.0[0];
                for n in 1..400 {
                    let at = s.state(now + f64::from(n) / 1000.).0[0];
                    assert!((at - last).abs() < 16., "{last} {at}");
                    last = at;
                }
            }
            for late in [3., 1e9, f64::INFINITY] {
                assert_eq!(s.state(late), ([-40.; 5], [0.; 5], true));
            }
            s.at = f64::NEG_INFINITY;
            assert!(s.state(0.).2);
        }
    }

    #[test]
    fn without_animations_everything_is_in_place_at_once() {
        let (w, h) = (960, 600);
        let mut stage = Stage::new(0., true);
        let mut img = Image::new(w, h, 0);
        for page in [Page::Windows, Page::Music, Page::Help] {
            let mut s = state(page, 4);
            s.notice = "Hecho".into();
            stage.aim(&ui::frame(&s, w, h), 1.);
            assert!(!stage.busy(1.) && !stage.lively());
            stage.draw(&mut img.canvas(), &Ground::Plain(0), 1.);
            let shown = img.clone();
            stage.refresh();
            stage.draw(&mut img.canvas(), &Ground::Plain(0), 5.);
            assert!(img == shown, "{page:?}");
        }
    }

    /// Several keys can arrive before there is time to draw.
    #[test]
    fn two_changes_between_pictures_are_not_taken_for_none() {
        let (w, h) = (800, 500);
        let ground = Ground::Plain(0xff20_2020);
        let mut stage = Stage::new(0., true);
        let mut img = Image::new(w, h, 0);
        let mut s = state(Page::Controls, 4);
        let mut last = ui::frame(&s, w, h);
        for level in 0..=100 {
            s.volume = Some((level, false));
            // The old one goes away once the new one is there, as in the view.
            let frame = ui::frame(&s, w, h);
            stage.aim(&frame, 1.);
            drop(std::mem::replace(&mut last, frame));
            if level % 2 == 0 {
                stage.draw(&mut img.canvas(), &ground, 1.);
                let shown = img.clone();
                stage.refresh();
                stage.draw(&mut img.canvas(), &ground, 1.);
                assert!(img == shown, "{level} %");
            }
        }
    }

    #[test]
    fn the_taskbar_becomes_a_reflection() {
        let (w, top) = (400, 300);
        let row = |img: &Image, y: usize| img.px[y * 400..][..400].to_vec();
        // A window with a line of text right above the taskbar.
        let mut img = Image::new(w, 348, 0xff20_2020);
        img.px[..top * 400].fill(0xfff0_f0f0);
        for y in top - 30..top - 10 {
            for x in (20..200).filter(|x| x % 6 < 3) {
                img.px[y * 400 + x] = 0xff00_0000;
            }
        }
        let desk = Desk::new(img.clone(), top as i32);
        assert_eq!(desk.image.px[..top * 400], img.px[..top * 400]);
        assert_eq!(desk.bar, img.px[top * 400..]);
        for y in top..348 {
            // The light of the window is there, and its text cannot be made out.
            let light = row(&desk.image, y).into_iter().map(|p| p & 0xff);
            let light: Vec<_> = light.collect();
            assert!(light[399] > 0xe8, "{y}: {light:?}");
            assert!(light.windows(2).all(|l| l[0].abs_diff(l[1]) < 8), "{y}");
        }
        // Without a taskbar, and with one that cannot be right.
        let img = noise(9, 40);
        for top in [40, 41, 900] {
            assert!(Desk::new(img.clone(), top).image == img);
        }
        for top in [0, -5, 1, 3] {
            Desk::new(img.clone(), top);
        }
    }

    #[test]
    fn the_first_repaint_keeps_the_exact_original_taskbar_and_desktop_pixels() {
        let stage = Stage::new(0., false);
        for top in [0, 9, 14] {
            let desk = Desk::new(noise(39, 14), top);
            for y in 0..14 {
                for step in 0..=256u32 {
                    let mut row = [0; 31];
                    let a = step / 5;
                    stage.strip(
                        &mut row,
                        &Ground::Desktop(&desk),
                        (3, y),
                        a,
                        step as f32 / 256.,
                    );
                    for (x, pixel) in row.into_iter().enumerate() {
                        let at = y as usize * 39 + 3 + x;
                        let dark = mix(desk.image.px[at], 0xff00_0000, a);
                        let expected = if y >= top {
                            mix(desk.bar[at - top as usize * 39], dark, step)
                        } else {
                            dark
                        };
                        assert_eq!(pixel, expected);
                    }
                }
            }
        }
    }

    /// What each move costs on the console's own screen, in milliseconds. The
    /// best of several rounds, so that other programs do not count.
    #[test]
    #[ignore = "a measurement: cargo test --release --lib -- --ignored --nocapture"]
    fn time_to_draw() {
        use std::time::Instant;
        let (w, h) = (2560, 1600);
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.;
        let desk = Desk::new(noise(w, h), 1500);
        let mut img = Image::new(w, h, 0);
        let mut round = || {
            let (mut s, mut stage) = (state(Page::Windows, 4), Stage::new(0., false));
            let mut now = 0.;
            let mut out = vec![];
            for (name, action) in [
                ("open", Action::Left),
                ("move", Action::Right),
                ("apps", Action::NextTab),
                ("music", Action::NextTab),
                ("controls", Action::NextTab),
                ("help", Action::NextTab),
                ("windows", Action::NextTab),
            ] {
                s.nav.act(action, s.items());
                let start = Instant::now();
                let frame = ui::frame(&s, w, h);
                let built = ms(start);
                stage.aim(&frame, now);
                let mut spent = vec![];
                while spent.is_empty() || stage.busy(now) {
                    let start = Instant::now();
                    stage.draw(&mut img.canvas(), &Ground::Desktop(&desk), now);
                    spent.push(ms(start));
                    now += 1. / 144.;
                }
                out.push((name, built, spent));
            }
            out
        };
        let mut best = round();
        for _ in 0..4 {
            for (a, b) in best.iter_mut().zip(round()) {
                a.1 = a.1.min(b.1);
                a.2.iter_mut().zip(b.2).for_each(|(a, b)| *a = a.min(b));
            }
        }
        println!("{:<10}{:>8}{:>8}{:>8}", "", "frame", "mean", "worst");
        for (name, built, spent) in best {
            let mean = spent.iter().sum::<f64>() / spent.len() as f64;
            let worst = spent.iter().copied().fold(0., f64::max);
            println!("{name:<10}{built:>8.1}{mean:>8.1}{worst:>8.1}");
        }
    }

    #[test]
    fn bands_cover_the_same_area_once() {
        let mut dice = Dice(3);
        for _ in 0..300 {
            let mut side = || dice.roll(24) as i32;
            let rects: Vec<_> = (0..6)
                .map(|_| Rect::new(side(), side(), side(), side()))
                .collect();
            let bands = disjoint(rects.clone());
            for y in 0..50 {
                for x in 0..50 {
                    let point = Rect::new(x, y, 1, 1);
                    let hits =
                        |list: &[Rect]| list.iter().filter(|r| r.intersect(point).w > 0).count();
                    assert_eq!(hits(&bands), hits(&rects).min(1), "{rects:?}");
                }
            }
        }
    }
}
