//! Same key faces and hit boxes in search, file operations and other apps.
use super::*;
use crate::keyboard::{self as kb, Cap, Field, Keyboard, Slot, Voice};

pub struct FloatingFace {
    pub image: Image,
    pub targets: Vec<Target>,
    pub radius: f32,
}

impl FloatingFace {
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.targets
            .iter()
            .find(|t| {
                let r = t.area;
                x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
            })
            .map(|t| t.id)
    }

    pub fn surface(&self, pressed: Option<usize>, p: &Palette) -> Image {
        let (w, h) = (self.image.w as i32, self.image.h as i32);
        let mut image = Image::new(w, h, 0);
        let shell = Shape::of(Rect::new(0, 0, w, h), self.radius);
        let mut c = image.canvas();
        c.fill(shell, p.island);
        c.paste(&self.image, 0, 0, shell, 256, p.island);
        c.stroke(
            shell,
            (self.radius * 0.035).max(1.),
            if p.high { p.text } else { 0x30ff_ffff },
        );
        if let Some(target) = self.targets.iter().find(|t| Some(t.id) == pressed) {
            let shape = Shape::of(target.area, target.radius);
            let tint = mix(p.text, p.blue, 120);
            c.fill(shape, (tint & 0x00ff_ffff) | 0x3800_0000);
            c.stroke(shape, (self.radius * 0.07).max(1.), p.blue);
        }
        image
    }
}

fn face(p: &Palette, u: i32, w: i32, h: i32, draw: impl FnOnce(&mut Pen)) -> Sheet {
    let mut image = Image::new(w, h, p.island);
    let mut pen = Pen::new(&mut image, p, u as f32);
    draw(&mut pen);
    let Pen { targets, focus, .. } = pen;
    Sheet {
        face: image,
        fill: p.island,
        targets,
        focus: focus.map(|s| (s, ring(p))),
        ..Default::default()
    }
}

fn dimensions(l: &Layout) -> (i32, i32) {
    let u = l.unit.min(l.h / 11).min(l.w / 10).max(1);
    let w = (l.w - 2 * l.margin).min(u * 14).max(1);
    (u, w)
}

pub fn floating_size(w: i32, h: i32) -> (i32, i32, i32) {
    let (u, w) = dimensions(&Layout::build(w, h, false));
    (u, w, u * 55 / 10)
}

pub fn floating(board: &Keyboard, w: i32, h: i32, p: &Palette, top: bool) -> FloatingFace {
    let (u, w, height) = floating_size(w, h);
    let sheet = face(p, u, w, height, |pen| {
        if board.voice.modal() {
            pen.voice(board, false);
        } else {
            let cy = pen.px(0.54);
            let x = pen.px(0.55);
            let status = match board.voice {
                Voice::Failed(problem) => problem.label(),
                _ => "Español",
            };
            pen.text(Semi, 0.27, x, cy, pen.w - pen.px(3.75), p.text, status);
            pen.round_button(
                kb::POSITION,
                icons::MOVE_VERTICAL,
                pen.w - pen.px(2.48),
                cy,
                if top { "Mover abajo" } else { "Mover arriba" },
            );
            pen.round_button(
                kb::SYSTEM,
                icons::KEYBOARD,
                pen.w - pen.px(1.54),
                cy,
                "Usar teclado de Windows",
            );
            pen.round_button(
                kb::CLOSE,
                icons::X,
                pen.w - pen.px(0.60),
                cy,
                "Cerrar teclado",
            );
            pen.keycaps(board, u, false);
        }
    });
    FloatingFace {
        image: sheet.face,
        targets: sheet.targets,
        radius: u as f32 * 0.41,
    }
}

pub(super) fn panel(s: &State, board: &Keyboard, l: &Layout, notice: &str) -> Frame {
    let (u, w) = dimensions(l);
    let p = s.colors();
    let mut out = Frame::new(l.w, l.h, u, p);
    let pad = !s.touch();
    let kh = if pad { u * 52 / 10 } else { u * 45 / 10 };
    let keys = Rect::new((l.w - w) / 2, l.h - l.margin - kh, w, kh);
    let jobs = !matches!(board.field, Field::Question | Field::Name);
    let bh = if jobs { u * 40 / 10 } else { u * 15 / 10 };
    let width = w.min(u * 11);
    let input = Rect::new((l.w - width) / 2, keys.y - bh - l.gap, width, bh);
    let radius = u as f32 * 0.41;
    let key = Key::Tab(s.nav.open_tab());
    let card = face(&p, u, width, bh, |pen| pen.text_field(s, board));
    let body = face(&p, u, w, kh, |pen| {
        if board.voice.modal() {
            pen.voice(board, pad);
            return;
        }
        pen.keycaps(board, 0, pad);
        if pad {
            let mut hints = vec![
                ("A", "Escribir"),
                ("B", "Cerrar"),
                ("X", "Borrar"),
                ("Y", "Espacio"),
            ];
            if jobs {
                hints.push(("LB RB", "Elegir"));
            }
            hints.push(("RT", "Listo"));
            pen.keys(pen.px(4.44), &hints);
        }
    });
    let home = Shape::of(input, radius).moved(0., 0.35 * u as f32);
    out.put(
        key,
        input,
        radius,
        home,
        card,
        (s.nav.page() as usize, usize::MAX - 1, true),
    );
    let below = Shape::of(keys, radius).moved(0., kh as f32 + l.margin as f32);
    // Keep the keyboard in place when changing case or alphabet. Only the
    // recording and review screens need to guard against a trailing press.
    let scene = match board.voice {
        Voice::Starting | Voice::Listening => 1,
        Voice::Review(_) => 2,
        _ => 0,
    };
    out.put(
        Key::Keyboard,
        keys,
        radius,
        below,
        body,
        (usize::MAX - 1, scene, true),
    );
    let note = match board.voice {
        Voice::Failed(problem) => problem.label(),
        _ => notice,
    };
    if !note.is_empty() {
        out.toast(l, note);
    }
    out
}

impl Pen<'_> {
    fn mic(&mut self, cx: f32, cy: f32, size: f32, ink: u32) {
        let d = size;
        let line = (d * 0.074).max(1.);
        let mic = Shape::new(cx - d * 0.195, cy - d * 0.5, d * 0.39, d * 0.63, d * 0.195);
        self.c.stroke(mic, line, ink);
        let arc = mic.grown(d * 0.155);
        let clip = self.c.clip;
        let y = (cy - d * 0.12).round() as i32;
        self.c
            .within(clip.intersect(Rect::new(0, y, self.c.w, self.c.h - y)));
        self.c.stroke(arc, line, ink);
        self.c.within(clip);
        self.c.fill(
            Shape::new(cx - line * 0.5, cy + 0.23 * d, line, d * 0.26, 0.),
            ink,
        );
        self.c.fill(
            Shape::new(cx - d * 0.19, cy + 0.42 * d, d * 0.38, line, line / 2.),
            ink,
        );
    }

    fn backspace(&mut self, cx: f32, cy: f32, ink: u32) {
        let d = self.u * 0.49;
        let pen = (d * 0.043).max(0.65);
        let path = [
            (-0.49, 0.),
            (-0.23, -0.30),
            (0.37, -0.30),
            (0.44, -0.28),
            (0.48, -0.21),
            (0.48, 0.21),
            (0.44, 0.28),
            (0.37, 0.30),
            (-0.23, 0.30),
            (-0.49, 0.),
        ];
        for pair in path.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            let (dx, dy) = (d * (x1 - x0), d * (y1 - y0));
            let steps = dx.hypot(dy).ceil() as usize;
            for step in 0..steps {
                let t = step as f32 / steps as f32;
                self.c.fill(
                    Shape::circle(cx + d * x0 + dx * t, cy + d * y0 + dy * t, pen),
                    ink,
                );
            }
        }
        self.icon(icons::X, 0.224, cx + d * 0.10, cy, ink);
    }

    fn keycaps(&mut self, board: &Keyboard, offset: i32, pad: bool) {
        let inset = self.px(0.18) as i32;
        let gap = (self.u * 0.086).round().max(1.) as i32;
        let row = (self.u * 4.14) as i32;
        let line = self.w as i32 - 2 * inset + gap;
        for i in 0..kb::COUNT {
            let slot = Slot::at(i).expect("keyboard geometry");
            let cap = board.cap(i).expect("keyboard layout");
            let index = (i / 10) as i32;
            let x = inset + line * slot.left / 100;
            let end = inset + line * slot.right / 100 - gap;
            let y = offset + inset + (row + gap) * index / 4;
            let height = offset + inset + (row + gap) * (index + 1) / 4 - gap - y;
            let area = Shape::of(Rect::new(x, y, end - x, height), self.px(0.185));
            let (cx, cy) = (area.x + area.w / 2., area.y + area.h / 2.);
            let p = self.p;
            let selected = pad && i == board.selected;
            let active =
                (cap == Cap::Shift && board.shifted) || (cap == Cap::Accent && board.accent);
            let regular = matches!(cap, Cap::Char(_) | Cap::Space);
            let (bg, ink) = if cap == Cap::Done {
                (p.blue, p.on_blue)
            } else if active || (selected && !p.high) {
                (p.text, p.island)
            } else if cap == Cap::Voice && !p.high {
                (mix(p.inner, p.blue, 48), p.blue)
            } else if regular {
                (
                    if p.high {
                        p.inner
                    } else {
                        mix(p.button, p.text, 13)
                    },
                    p.text,
                )
            } else {
                (p.inner, p.text)
            };
            self.plate(area, bg);
            if selected {
                self.focus = Some(area.grown(-self.px(0.04)));
            }
            let size = 0.365;
            match cap {
                Cap::Voice => self.mic(cx, cy, self.u * 0.40, ink),
                Cap::Left => self.icon(icons::ARROW_LEFT, size, cx, cy, ink),
                Cap::Right => self.icon(icons::ARROW_RIGHT, size, cx, cy, ink),
                Cap::Erase => self.backspace(cx, cy, ink),
                Cap::Shift => {
                    self.icon(icons::CHEVRON_UP, 0.44, cx, cy - self.px(0.035), ink);
                    let d = self.px(0.044).max(1.);
                    self.c.fill(
                        Shape::new(cx - d / 2., cy - self.px(0.084), d, self.px(0.23), d / 2.),
                        ink,
                    );
                }
                _ => {
                    let (label, size) = match cap {
                        Cap::Char(ch) => (ch.to_string(), 0.405),
                        Cap::Accent => ("á".to_string(), 0.365),
                        Cap::Space => ("espacio".into(), 0.268),
                        Cap::Letters => ("ABC".into(), 0.26),
                        Cap::Numbers => ("123".into(), 0.26),
                        Cap::Symbols => ("#+=".into(), 0.24),
                        Cap::Done if board.field == Field::External => ("Intro".into(), 0.275),
                        Cap::Done => ("Listo".into(), 0.275),
                        _ => unreachable!(),
                    };
                    let upper = label
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_uppercase() || c.is_numeric());
                    let at = if !upper && matches!(cap, Cap::Char(_)) {
                        cy - self.px(0.025)
                    } else {
                        cy
                    };
                    self.middle(
                        if regular { Medium } else { Semi },
                        size,
                        cx,
                        at,
                        area.w - self.px(0.08),
                        ink,
                        &label,
                    );
                }
            }
            let name = match (&board.voice, cap) {
                (Voice::Failed(error), Cap::Voice) => format!("Dictar por voz. {}", error.label()),
                (_, Cap::Shift | Cap::Accent) => format!(
                    "{}, {}",
                    cap.name(board.field),
                    if active { "activadas" } else { "desactivadas" }
                ),
                _ => cap.name(board.field),
            };
            self.target(kb::FIRST + i, area, name);
        }
    }

    fn text_field(&mut self, s: &State, b: &Keyboard) {
        let p = self.p;
        let naming = matches!(b.field, Field::Question | Field::Name);
        let cy = if naming { self.px(0.75) } else { self.px(0.61) };
        let mark = if naming { icons::PENCIL } else { icons::SEARCH };
        self.icon(mark, 0.38, self.px(0.56), cy, p.dim);
        let right = self.w - self.px(0.60);
        let clear = !b.text.is_empty() || b.can_restore();
        let x = self.px(0.98);
        let max = right - x - self.px(if clear { 2.49 } else { 1.55 });
        let extension = if b.field == Field::Name {
            s.work.retained_suffix()
        } else {
            None
        };
        let placeholder = match b.field {
            Field::Name if s.work.rename.is_some() => "Nuevo nombre",
            Field::Name if s.work.text_file => "Nombre del documento",
            Field::Name => "Nombre de la carpeta",
            Field::Question => "Pregunta para Neo",
            Field::Files if s.files.is_search() => "Filtrar los resultados",
            Field::Files => "Buscar en esta carpeta",
            _ => "Buscar aplicaciones",
        };
        if !b.voice.modal() {
            // This field belongs to the panel. Never mirror another app's
            // text or an unconfirmed dictation in an accessibility label.
            let mut label = if b.field == Field::Question {
                format!("{placeholder}, {} caracteres", b.text.chars().count())
            } else if b.text.is_empty() {
                format!("{placeholder}, campo vacío")
            } else if b.all_selected() {
                format!("{placeholder}, {}, seleccionado. Ir al final", b.text)
            } else {
                format!("{placeholder}, {}. Seleccionar todo", b.text)
            };
            if let Some(ext) = &extension {
                label.push_str(". Se conserva la extensión ");
                label.push_str(ext);
            }
            let inset = self.px(0.18);
            self.target(
                kb::TEXT,
                Shape::new(
                    inset,
                    cy - self.px(0.40),
                    x + max - inset,
                    self.px(0.80),
                    self.px(0.20),
                ),
                label,
            );
            self.round_button(kb::CLOSE, icons::CHEVRON_DOWN, right, cy, "Ocultar teclado");
            if b.field != Field::Question {
                self.round_button(
                    kb::SYSTEM,
                    icons::KEYBOARD,
                    right - self.px(0.94),
                    cy,
                    "Usar teclado de Windows",
                );
            }
            if b.can_restore() {
                self.round_button(
                    kb::RESTORE,
                    icons::ROTATE_CCW,
                    right - self.px(1.88),
                    cy,
                    "Deshacer borrado",
                );
            } else if clear {
                self.round_button(
                    kb::CLEAR,
                    icons::X,
                    right - self.px(1.88),
                    cy,
                    "Borrar texto",
                );
            }
        }
        // The preserved extension is separate from the selection. Don't
        // obscure the name or show a misleading half-extension on long types.
        let size = self.u * 0.35;
        let mut max = max;
        if let Some(ext) = extension {
            let width = measure(Medium, size, &ext);
            if width <= max * 0.3 {
                max -= width;
                self.c.text(Medium, size, x + max, cy, p.dim, &ext);
                max -= self.px(0.09);
            }
        }
        if b.text.is_empty() {
            self.text(
                Medium,
                0.35,
                x + self.px(0.07),
                cy,
                max - self.px(0.07),
                p.dim,
                placeholder,
            );
        }
        let (mut prefix, suffix) = b.text.split_at(b.byte_cursor());
        let selected;
        if b.all_selected() {
            selected = file_label(prefix, size, max - self.px(0.14));
            prefix = &selected;
        } else {
            while !prefix.is_empty() && measure(Medium, size, prefix) > max - self.px(0.14) {
                prefix = &prefix[prefix.chars().next().unwrap().len_utf8()..];
            }
        }
        let ink = if b.all_selected() {
            self.c.fill(
                Shape::new(
                    x,
                    cy - self.px(0.255),
                    measure(Medium, size, prefix),
                    self.px(0.51),
                    self.px(0.05),
                ),
                p.blue,
            );
            p.on_blue
        } else {
            p.text
        };
        let caret = self.c.text(Medium, size, x, cy, ink, prefix);
        let line = self.px(0.034).max(1.);
        self.c.fill(
            Shape::new(caret, cy - self.px(0.24), line, self.px(0.48), line / 2.),
            p.blue,
        );
        self.text(
            Medium,
            0.35,
            caret + line,
            cy,
            (x + max - caret - line).max(0.),
            p.text,
            suffix,
        );
        if naming {
            return;
        }
        let deeper = s.deeper_row();
        if s.items() == 0 || deeper == Some(0) {
            self.middle(
                Medium,
                0.30,
                self.w / 2.,
                self.px(if deeper.is_some() { 2.06 } else { 2.42 }),
                self.w - self.u,
                p.dim,
                "Sin coincidencias",
            );
        }
        for i in 0..s.items().min(3) {
            // The way on stays put, however many there are above it.
            let slot = if deeper == Some(i) { 2 } else { i };
            let y = self.px(1.17 + slot as f32 * 0.89);
            let area = Shape::new(
                self.px(0.18),
                y,
                self.w - 2. * self.px(0.18),
                self.px(0.86),
                self.px(0.22),
            );
            let cy = area.y + area.h / 2.;
            let current = i == s.nav.selected();
            if current {
                self.plate(area, p.button);
            }
            let cx = self.px(0.60);
            let title = if b.field == Field::Library {
                let Some(index) = s.app_at(i) else { continue };
                self.mark(&s.app_mark(index), 0.50, cx, cy);
                s.catalog[index].name.clone()
            } else if deeper == Some(i) {
                self.icon(icons::SEARCH, 0.38, cx, cy, p.blue);
                super::BELOW.to_owned()
            } else {
                let Some(file) = s.files.at(i) else { continue };
                if let Some(icon) = file.icon_type().and_then(|kind| s.file_icons.get(kind)) {
                    self.mark(&Mark(Some(icon.clone()), file.glyph), 0.48, cx, cy);
                } else {
                    self.icon(file.glyph, 0.38, cx, cy, p.blue);
                }
                file.label()
            };
            self.text(
                Medium,
                0.29,
                self.px(1.05),
                cy,
                self.w - self.px(2.05),
                p.text,
                &title,
            );
            if current {
                self.icon(
                    icons::ARROW_UP_RIGHT,
                    0.31,
                    self.w - self.px(0.60),
                    cy,
                    p.dim,
                );
            }
            if !b.voice.modal() {
                self.target(CARD + i, area, title);
            }
        }
    }

    fn voice(&mut self, b: &Keyboard, pad: bool) {
        let (w, h) = (self.w, self.c.h as f32);
        let (cx, p) = (w / 2., self.p);
        if let Voice::Review(phrase) = &b.voice {
            self.middle(
                Semi,
                0.255,
                cx,
                self.px(0.56),
                w - self.u,
                p.dim,
                "Texto dictado",
            );
            let max = w - self.px(1.10);
            let (lines, size, spacing) = review_layout(phrase, self.u, max, h);
            let middle = (h - self.px(0.54)) / 2.;
            for (i, line) in lines.iter().enumerate() {
                let cy = middle + (i as f32 - (lines.len() - 1) as f32 / 2.) * spacing;
                self.middle(Medium, size, cx, cy, max, p.text, line);
            }
            let width = self.px(3.35).min(cx - self.px(0.45));
            for (apply, action, label) in [
                (false, kb::DISCARD, "Descartar"),
                (true, kb::ACCEPT, "Insertar"),
            ] {
                let x = cx
                    + if apply {
                        self.px(0.10)
                    } else {
                        -width - self.px(0.10)
                    };
                let area = Shape::new(x, h - self.px(1.30), width, self.px(0.93), self.px(0.31));
                let (bg, ink) = if apply {
                    (p.blue, p.on_blue)
                } else {
                    (p.button, p.text)
                };
                self.plate(area, bg);
                self.middle(
                    Semi,
                    0.29,
                    x + width / 2.,
                    area.y + area.h / 2.,
                    width - self.px(0.3),
                    ink,
                    label,
                );
                self.target(
                    action,
                    area,
                    format!("{label} texto dictado. Pendiente de revisión"),
                );
                if pad && b.use_phrase == apply {
                    self.focus = Some(area);
                }
            }
        } else {
            let ready = b.voice == Voice::Listening;
            let y = h * 0.30;
            let bg = if p.high {
                p.button
            } else {
                mix(p.island, if ready { p.red } else { p.blue }, 52)
            };
            self.disc(cx, y, 1.30, bg);
            self.mic(cx, y, self.u * 0.67, if ready { p.text } else { p.blue });
            let status = if ready {
                format!("Escuchando · {} s", tabular(&b.seconds_left.to_string()))
            } else {
                "Preparando micrófono…".into()
            };
            self.middle(Semi, 0.36, cx, h * 0.57, w - self.u, p.text, &status);
            let width = self.px(3.3);
            let stop = Shape::new(
                cx - width / 2.,
                h - self.px(1.28),
                width,
                self.px(0.91),
                self.px(0.34),
            );
            self.plate(stop, p.button);
            self.middle(
                Semi,
                0.28,
                cx,
                stop.y + stop.h / 2.,
                width,
                p.text,
                "Cancelar",
            );
            // Stable during the countdown: replacing a native button every
            // second could interrupt a press on Cancel. No phrase is exposed.
            self.target(
                kb::DISCARD,
                stop,
                if ready {
                    "Cancelar dictado. Escuchando"
                } else {
                    "Cancelar dictado. Preparando micrófono"
                },
            );
            if pad {
                self.focus = Some(stop);
            }
        }
    }
}

/// Reserve the title and both actions even for a 120-character phrase on
/// a narrow portrait screen. Keep the usual size for short sentences.
pub(super) fn review_layout(text: &str, u: f32, max: f32, h: f32) -> (Vec<&str>, f32, f32) {
    let available = (h - 2.40 * u).max(u);
    let mut size = 0.34;
    loop {
        let lines = review_lines(text, u * size, max);
        let spacing = u * size * 1.35;
        if spacing * lines.len() as f32 <= available || size <= 0.21 {
            return (lines, size, spacing);
        }
        size -= 0.02;
    }
}

/// Do not elide the end of a proposed insertion, even for an unbroken word.
fn review_lines(mut text: &str, size: f32, max: f32) -> Vec<&str> {
    let mut lines = vec![];
    while !text.is_empty() {
        let (mut end, mut space) = (0, 0);
        for (byte, ch) in text.char_indices() {
            let next = byte + ch.len_utf8();
            if end > 0 && measure(Medium, size, &text[..next]) > max {
                break;
            }
            end = next;
            if ch.is_whitespace() {
                space = end;
            }
        }
        if end < text.len() && space > end * 3 / 4 {
            end = space;
        }
        lines.push(&text[..end]);
        text = &text[end..];
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_review_never_clips_text_or_covers_its_actions() {
        for w in [9.4, 10., 14.] {
            for h in [4.5, 5.2, 5.5] {
                for phrase in [
                    "W".repeat(120),
                    "WÁWM WWW ".repeat(13),
                    "i".repeat(120),
                    "Música".to_owned(),
                ] {
                    let (u, max, height) = (70., 70. * (w - 1.1), 70. * h);
                    let (lines, size, spacing) = review_layout(&phrase, u, max, height);
                    assert_eq!(lines.concat(), phrase);
                    assert!(size >= 0.22);
                    assert!(spacing * lines.len() as f32 <= height - 2.4 * u);
                    assert!(lines.iter().all(|l| fit(Medium, size * u, l, max) == *l));
                }
            }
        }
    }
}
