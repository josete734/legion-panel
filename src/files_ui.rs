//! File window. Only one Browser owns live commands. The small capture
//! opposite it is one switch target and cannot open, paste or delete files.
use super::*;
use crate::files::{self, Browser, Entry};

impl Pen<'_> {
    fn rule(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.c.fill(Shape::new(x, y, w, h, 0.), self.p.line);
    }

    pub(super) fn workspace_header(
        &mut self,
        s: &State,
        title: &str,
        note: &str,
        extras: &[(usize, char, &str)],
    ) -> f32 {
        let cy = self.px(0.64);
        let back = if s.closes_tab() {
            (icons::X, "Cerrar pestaña")
        } else if s.files.selecting() {
            way_out(s)
        } else {
            (icons::ARROW_LEFT, "Volver")
        };
        self.round_button(HEADER_BACK, back.0, self.px(0.64), cy, back.1);
        let mut right = self.w - self.px(0.24);
        let close = Shape::new(
            right - self.px(0.78),
            cy - self.px(0.4),
            self.px(0.78),
            self.px(0.8),
            self.px(0.25),
        );
        self.icon(icons::X, 0.39, close.x + close.w / 2., cy, self.p.dim);
        self.target(FILE_EXIT, close, "Salir de Archivos");
        right = close.x - self.px(0.10);
        let pages = s.items() > s.nav.per_page();
        if pages {
            right = self.arrows(s, right, cy);
        }
        for &(id, icon, name) in extras.iter().filter(|e| e.0 != FIND) {
            self.round_button(id, icon, right - self.px(0.38), cy, name);
            right -= self.px(0.94);
        }
        let expanded = self.w > self.px(14.5) && !pages;
        if s.can_switch_files() {
            let width = self.px(if expanded { 2.92 } else { 0.86 });
            let split = s.file_tabs.split;
            let button = Shape::new(
                right - width,
                cy - self.px(0.4),
                width,
                self.px(0.8),
                self.px(0.28),
            );
            let (fill, ink, glyph) = if split {
                (self.p.blue, self.p.on_blue, self.p.on_blue)
            } else {
                (
                    self.p.button,
                    self.p.text,
                    if self.p.high {
                        self.p.text
                    } else {
                        self.p.blue
                    },
                )
            };
            self.plate(button, fill);
            let name = if split { "Una lista" } else { "Dos paneles" };
            let x = button.x + self.px(0.43);
            let icon = Shape::new(
                x - self.px(0.16),
                cy - self.px(0.13),
                self.px(0.32),
                self.px(0.26),
                self.px(0.04),
            );
            let line = self.px(0.032).max(1.);
            self.c.stroke(icon, line, glyph);
            if !split {
                self.c
                    .fill(Shape::new(x - line / 2., icon.y, line, icon.h, 0.), glyph);
            }
            if expanded {
                self.text(
                    Semi,
                    0.255,
                    x + self.px(0.34),
                    cy,
                    button.w - self.px(0.83),
                    ink,
                    name,
                );
            }
            self.target(FILE_SPLIT, button, format!("{name} · F6"));
            right = button.x - self.px(0.22);
        }
        if let Some(&(_, icon, hint)) = extras.iter().find(|e| e.0 == FIND) {
            let space = right - self.px(5.5);
            if space >= self.px(2.8) {
                let w = self.px(4.92).min(space);
                let b = Shape::new(right - w, cy - self.px(0.4), w, self.px(0.8), self.px(0.28));
                self.plate(b, self.p.inner);
                self.c.stroke(b, self.hair(), self.p.line);
                self.icon(icon, 0.34, b.x + self.px(0.44), cy, self.p.dim);
                let label = if s.files.is_search() {
                    hint.to_owned()
                } else {
                    format!("Buscar en {}", s.files.title())
                };
                self.text(
                    Medium,
                    0.26,
                    b.x + self.px(0.8),
                    cy,
                    w - self.px(1.),
                    self.p.dim,
                    &label,
                );
                self.target(FIND, b, hint);
                right = b.x - self.px(0.24);
            } else {
                self.round_button(FIND, icon, right - self.px(0.38), cy, hint);
                right -= self.px(0.94);
            }
        }
        self.title(self.px(1.28), right, title, note)
    }

    pub(super) fn workspace_body(&mut self, s: &State) -> f32 {
        let wide = self.w >= 11.7 * self.u;
        let split = wide && s.file_tabs.split;
        let margin = self.px(0.24);
        let top = self.px(1.24);
        let floor = self.c.h as f32 - self.px(1.21);
        self.rule(margin, top, self.w - 2. * margin, self.hair());
        self.rule(0., floor, self.w, self.hair());
        let left = if wide && !split && !s.files.home() {
            self.places(s, top, floor);
            self.px(3.57)
        } else {
            margin
        };
        let tabs = Shape::new(
            left,
            self.px(1.41),
            self.w - margin - left,
            self.px(0.84),
            self.px(0.26),
        );
        self.workspace_tabs(s, tabs);
        let list = Shape::new(left, self.px(2.40), tabs.w, self.px(6.), self.px(0.31));
        let active = if split {
            let w = ((list.w - self.px(0.18)) / 2.).floor();
            let lhs = Shape { w, ..list };
            let rhs = Shape {
                x: list.x + list.w - w,
                w,
                ..list
            };
            let (active, other) = if s.file_tabs.second() {
                (rhs, lhs)
            } else {
                (lhs, rhs)
            };
            self.other_folder(s, other);
            active
        } else {
            list
        };
        self.plate(active, self.p.inner);
        if s.files.count() == 0 {
            self.folder_message(s, active);
        } else {
            let start = s.nav.start();
            let count = s.nav.per_page();
            for pos in 0..count {
                let Some(entry) = s.file_at(start + pos) else {
                    break;
                };
                let row = self.file_slot(active, pos, count);
                self.file_entry(s, pos, row, entry);
            }
            if s.files.at(s.nav.selected()).is_some() && !s.files.home() && !s.files.is_drive_list()
            {
                let suffix = s
                    .folder_hint
                    .as_ref()
                    .filter(|(at, _)| *at == s.nav.selected())
                    .map_or_else(String::new, |(_, text)| format!(". {text}"));
                self.reading(CARD + self.at, format!(". Fila actual{suffix}"));
            }
        }
        self.workspace_footer(s, floor, wide);
        self.c.h as f32
    }

    fn places(&mut self, s: &State, top: f32, floor: f32) {
        let line = self.px(3.34);
        self.rule(line, top, self.hair(), floor - top);
        self.text(
            Semi,
            0.208,
            self.px(0.44),
            top + self.px(0.51),
            line,
            self.p.dim,
            "L U G A R E S",
        );
        for (i, (name, glyph)) in files::ROOTS
            .iter()
            .map(|r| (r.1, r.2))
            .chain([("Unidades", icons::LAYERS)])
            .enumerate()
        {
            let drives = i == files::ROOTS.len();
            let cy = if drives {
                floor - self.px(0.64)
            } else {
                top + self.px(1.36 + i as f32 * 0.84)
            };
            if drives {
                self.rule(self.px(0.38), cy - self.px(0.58), self.px(2.6), self.hair());
            }
            let tile = Shape::new(
                self.px(0.22),
                cy - self.px(0.39),
                self.px(2.90),
                self.px(0.78),
                self.px(0.23),
            );
            let chosen = s.files.root_index() == Some(i);
            let ink = if chosen {
                self.plate(
                    tile,
                    if self.p.high {
                        self.p.blue
                    } else {
                        mix(self.p.island, self.p.blue, 39)
                    },
                );
                if self.p.high {
                    self.p.on_blue
                } else {
                    self.p.blue
                }
            } else if s.files.selecting() || s.files.loading {
                self.p.dim
            } else {
                self.p.text
            };
            self.icon(glyph, 0.31, self.px(0.62), cy, ink);
            self.text(
                if chosen { Semi } else { Medium },
                0.26,
                self.px(0.98),
                cy,
                self.px(2.10),
                ink,
                name,
            );
            if s.can_switch_files() && !s.files.selecting() {
                self.target(
                    FILE_PLACE + i,
                    tile,
                    format!("Ir a {name} en la pestaña actual"),
                );
            }
        }
    }

    fn workspace_tabs(&mut self, s: &State, tabs: Shape) {
        self.plate(tabs, self.p.inner);
        let names = s.tab_names();
        let gap = self.px(0.05);
        let w = (tabs.w * 0.5).floor();
        for (i, name) in names.iter().enumerate() {
            let current = s.file_tabs.second() == (i == 1);
            let b = Shape {
                x: tabs.x + i as f32 * w,
                w,
                ..tabs
            };
            let cy = b.y + b.h * 0.5;
            let (glyph, ink, accent) = if current {
                self.plate(
                    b.grown(-gap),
                    if self.p.high {
                        self.p.blue
                    } else {
                        self.p.button
                    },
                );
                (
                    if s.files.is_search() {
                        icons::SEARCH
                    } else {
                        icons::FOLDER
                    },
                    if self.p.high {
                        self.p.on_blue
                    } else {
                        self.p.text
                    },
                    if self.p.high {
                        self.p.on_blue
                    } else {
                        self.p.blue
                    },
                )
            } else {
                if s.can_switch_files() {
                    let label = s.file_tabs.other_title().unwrap_or_else(|| name.clone());
                    self.target(
                        FILE_TAB,
                        b,
                        format!("Cambiar a la pestaña {} · {label}", i + 1),
                    );
                }
                (
                    match s.file_tabs.other_is_search() {
                        None => icons::PLUS,
                        Some(true) => icons::SEARCH,
                        Some(false) => icons::FOLDER,
                    },
                    self.p.dim,
                    self.p.dim,
                )
            };
            let text = file_label(name, self.u * 0.28, w - self.px(0.88));
            let x = b.x
                + ((w - measure(Medium, self.u * 0.28, &text) - self.px(0.48)) / 2.)
                    .max(self.px(0.13));
            self.icon(glyph, 0.32, x + self.px(0.15), cy, accent);
            self.text(
                Medium,
                0.28,
                x + self.px(0.48),
                cy,
                w - self.px(0.68),
                ink,
                &text,
            );
        }
    }

    fn file_slot(&self, list: Shape, pos: usize, count: usize) -> Shape {
        let edge = |i: usize| list.y + (list.h * i as f32 / count as f32).round();
        let pad = self.px(if count == 5 { 0.10 } else { 0.07 });
        Shape::new(
            list.x + pad,
            edge(pos) + pad,
            list.w - 2. * pad,
            if count == 5 {
                self.u
            } else {
                edge(pos + 1) - edge(pos) - 2. * pad
            },
            self.px(0.24),
        )
    }

    fn file_entry(&mut self, s: &State, pos: usize, row: Shape, entry: &Entry) {
        let files = &s.files;
        let nav = files.home() || files.is_drive_list();
        let name = entry.label();
        let cy = row.y + row.h / 2.;
        let left = row.x + self.px(0.40);
        let x = row.x + self.px(0.84);
        let ink = if self.p.high {
            self.p.text
        } else {
            self.p.blue
        };
        let right = row.x + row.w;
        if pos > 0 {
            self.rule(
                x,
                row.y - self.px(if s.nav.per_page() == 5 { 0.1 } else { 0.07 }),
                right - x - self.px(0.2),
                self.hair(),
            );
        }
        let selected = pos == self.at;
        if selected && !self.p.high {
            self.c.fill(row, mix(self.p.inner, self.p.blue, 26));
        }
        if !nav && let Some(icon) = entry.icon_type().and_then(|kind| s.file_icons.get(kind)) {
            self.mark(&Mark(Some(icon.clone()), entry.glyph), 0.51, left, cy);
        } else {
            self.icon(
                entry.glyph,
                0.36,
                left,
                cy,
                if entry.directory { ink } else { self.p.text },
            );
        }
        let mut detail = if files.is_drive_list() {
            entry.space().unwrap_or_default()
        } else {
            files.detail(entry)
        };
        let hint = s
            .folder_hint
            .as_ref()
            .filter(|(at, _)| entry.directory && !nav && *at == s.nav.start() + pos);
        let mut label = name.clone();
        if !detail.is_empty() {
            label.push_str(&format!(", {detail}"));
        }
        if let Some((_, text)) = hint {
            detail = text.clone();
        }
        let mut hit = row;
        let mut end = right - self.px(0.20);
        if nav {
            if detail.is_empty() {
                self.icon(
                    icons::CHEVRON_RIGHT,
                    0.32,
                    right - self.px(0.36),
                    cy,
                    self.p.dim,
                );
                end -= self.px(0.4);
            }
        } else if files.selecting() {
            let yes = files.is_marked(entry);
            label.push_str(if yes { ", marcado" } else { ", sin marcar" });
            let cx = right - self.px(0.47);
            let d = self.px(0.40);
            let tick = Shape::new(cx - d / 2., cy - d / 2., d, d, self.px(0.12));
            if yes {
                self.plate(tick, self.p.blue);
                self.icon(icons::CHECK, 0.29, cx, cy, self.p.on_blue);
            } else {
                self.c.stroke(tick, self.px(0.026).max(1.), self.p.dim);
            }
            end = tick.x - self.px(0.20);
        } else {
            let side = row.h;
            let cx = right - side / 2.;
            self.disc(cx, cy, 0.70, self.p.button);
            self.dots(cx, cy);
            let button = Shape::new(right - side, row.y, side, side, row.r);
            self.target(MORE + pos, button, format!("Acciones de {name}"));
            hit.w = button.x - row.x - self.px(if s.nav.per_page() == 5 { 0.20 } else { 0.08 });
            end = button.x - self.px(0.13);
        }
        let size = self.u * 0.23;
        if !detail.is_empty() {
            detail = fit(Medium, size, &detail, ((end - x) * 0.42).min(self.px(4.5)));
            let dx = end - measure(Medium, size, &detail);
            self.c.text(Medium, size, dx, cy, self.p.dim, &detail);
            end = dx - self.px(0.23);
        }
        let size = self.u * self.row_size;
        let title = file_label(&name, size, end - x);
        self.c.text(Medium, size, x, cy, self.p.text, &title);
        self.item(pos, hit, label);
        if selected {
            self.focus = Some(row);
        }
    }

    fn other_folder(&mut self, s: &State, list: Shape) {
        let cache = s.file_tabs.glance();
        let ink = self.p.dim;
        self.plate(list, mix(self.p.island, self.p.inner, 146));
        let next = if cache.is_some() {
            "Activar y actualizar"
        } else {
            "Elegir otra carpeta"
        };
        if s.can_switch_files() {
            self.target(
                FILE_OTHER,
                list,
                format!(
                    "{next} · {}",
                    s.tab_names()[usize::from(!s.file_tabs.second())]
                ),
            );
        }
        let cx = list.x + list.w / 2.;
        let left = list.x + self.px(0.28);
        let cy = list.y + self.px(0.42);
        let mode = if cache.is_some_and(|c| c.filtered) {
            "Vista filtrada"
        } else {
            "Vista anterior"
        };
        if let Some(c) = cache {
            let title = if c.trail.is_empty() {
                "Carpetas"
            } else {
                &c.trail
            };
            let status = format!("{mode} · {title}");
            self.text(Semi, 0.235, left, cy, list.w - self.px(0.56), ink, &status);
            self.rule(
                left,
                cy + self.px(0.37),
                list.w - self.px(0.56),
                self.hair(),
            );
        }
        if let Some(c) = cache.filter(|c| !c.rows.is_empty()) {
            for (i, row) in c.rows.iter().enumerate() {
                let cy = list.y + self.px(1.16 + 0.72 * i as f32);
                if row.selected {
                    self.c.fill(
                        Shape::new(
                            left - self.px(0.14),
                            cy - self.px(0.34),
                            list.w - self.px(0.28),
                            self.px(0.68),
                            self.px(0.17),
                        ),
                        self.p.inner,
                    );
                }
                let glyph = if row.marked { icons::CHECK } else { row.glyph };
                self.icon(glyph, 0.30, left + self.px(0.20), cy, ink);
                let note = fit(Medium, self.u * 0.22, &row.detail, self.px(1.5));
                let at = list.x + list.w - self.px(0.34) - measure(Medium, self.u * 0.22, &note);
                self.c.text(Medium, self.u * 0.22, at, cy, ink, &note);
                let x = left + self.px(0.62);
                let text = file_label(&row.title, self.u * 0.255, at - x - self.px(0.2));
                self.c
                    .text(Medium, self.u * 0.255, x, cy, self.p.text, &text);
            }
        } else {
            self.icon(
                icons::FOLDER,
                0.68,
                cx,
                list.y + self.px(2.40),
                accent_ink(self.p),
            );
            let label = if cache.is_some() {
                "Sin elementos en la vista anterior"
            } else {
                "Abre aquí la segunda carpeta"
            };
            self.middle(
                Semi,
                0.29,
                cx,
                list.y + self.px(3.21),
                list.w - self.px(0.6),
                self.p.text,
                label,
            );
        }
        let hint = if s.can_switch_files() {
            next
        } else {
            "Espera a que termine la lectura"
        };
        self.middle(
            Semi,
            0.25,
            cx,
            list.y + list.h - self.px(0.51),
            list.w - self.px(0.6),
            accent_ink(self.p),
            hint,
        );
    }

    fn folder_message(&mut self, s: &State, list: Shape) {
        let files = &s.files;
        let pending = s.work.transfer_label();
        let paste = s.paste_in_empty_folder().is_some();
        let deep = s.deeper_row().is_some();
        let (title, hint) = if paste {
            ("Carpeta vacía", pending.as_deref().unwrap_or_default())
        } else if !files.query.is_empty() && !files.loading && !files.failed {
            (
                "Sin coincidencias",
                if deep {
                    "Puedes buscar también en las subcarpetas."
                } else {
                    "Prueba con menos letras o borra la búsqueda."
                },
            )
        } else {
            folder_status(files)
        };
        self.reading(HEADER_BACK, format!(". {title}. {hint}"));
        let cx = list.x + list.w / 2.;
        let width = list.w - self.px(0.68);
        let y = list.y + self.px(if deep || paste { 1.26 } else { 2. });
        let glyph = if files.failed {
            icons::TRIANGLE_ALERT
        } else if files.loading {
            icons::CLOCK
        } else if deep || files.is_search() {
            icons::SEARCH
        } else {
            icons::FOLDER
        };
        self.icon(glyph, 0.73, cx, y, accent_ink(self.p));
        self.middle(Semi, 0.33, cx, y + self.px(0.80), width, self.p.text, title);
        for (i, line) in wrap(Medium, self.u * 0.25, hint, width, 3)
            .iter()
            .enumerate()
        {
            self.middle(
                Medium,
                0.25,
                cx,
                y + self.px(1.35 + i as f32 * 0.33),
                width,
                self.p.dim,
                line,
            );
        }
        if paste || deep {
            let w = self.px(5.8).min(width);
            let b = Shape::new(
                cx - w / 2.,
                list.y + list.h - self.px(1.56),
                w,
                self.px(1.05),
                self.px(0.28),
            );
            let label = if paste { "Pegar aquí" } else { BELOW };
            let name = if paste {
                format!("Pegar aquí · {hint} · Revisar en {}", files.trail())
            } else {
                BELOW.into()
            };
            self.plate(b, self.p.blue);
            self.middle(
                Semi,
                0.28,
                cx,
                b.y + b.h / 2.,
                b.w - self.px(0.32),
                self.p.on_blue,
                label,
            );
            self.item(0, b, name);
        }
    }

    fn workspace_footer(&mut self, s: &State, floor: f32, wide: bool) {
        let files = &s.files;
        let x = self.px(0.43);
        let cy = floor + self.px(0.54);
        let height = self.px(0.86);
        let mut end = self.w - self.px(0.3);
        let mut button = |pen: &mut Pen<'_>, id, icon, text: &str, name: String, primary: bool| {
            let w = (measure(Semi, pen.u * 0.25, text) + pen.px(0.98)).min(end - x);
            let b = Shape::new(end - w, cy - height / 2., w, height, pen.px(0.25));
            let (fill, ink) = if primary {
                (pen.p.blue, pen.p.on_blue)
            } else {
                (pen.p.inner, accent_ink(pen.p))
            };
            pen.plate(b, fill);
            pen.icon(icon, 0.30, b.x + pen.px(0.42), cy, ink);
            pen.text(
                Semi,
                0.25,
                b.x + pen.px(0.75),
                cy,
                w - pen.px(0.85),
                ink,
                text,
            );
            pen.target(id, b, name);
            end = b.x - pen.px(0.15);
        };
        let pending = s.work.transfer_label().filter(|_| !files.selecting());
        if files.home() {
            button(
                self,
                EXTRA,
                icons::LAYERS,
                "Unidades y tarjetas SD",
                "Unidades y tarjetas SD".into(),
                false,
            );
        } else if files.searchable() && files.count() > 0 {
            let sort = files.sort_label();
            button(
                self,
                SORT,
                icons::MOVE_VERTICAL,
                sort,
                format!("Orden actual: {sort}. Cambiar orden"),
                false,
            );
            if let Some(label) = &pending
                && s.paste_here().is_some()
            {
                button(
                    self,
                    PASTE_HERE,
                    icons::DOWNLOAD,
                    "Pegar aquí",
                    format!("Pegar aquí · {label} · Revisar en {}", files.trail()),
                    true,
                );
            } else if files.deeper() {
                button(
                    self,
                    DEEPER,
                    icons::SEARCH,
                    if wide { BELOW } else { "Subcarpetas" },
                    BELOW.into(),
                    false,
                );
            }
        }
        let trail = format!("Archivos / {}", files.trail());
        let note = foot(files, &trail, pending.as_deref());
        if files.is_kept() && !files.failed && !files.loading {
            self.reading(HEADER_BACK, format!(". {note}"));
        }
        if !files.home() && (s.touch() || note != trail || trail.matches('/').count() > 1 || !wide)
        {
            let note = if files.is_drive_list() {
                "Solo unidades locales disponibles"
            } else {
                note
            };
            let width = end - x;
            if width > self.px(0.6) {
                let text = file_label(note, self.u * 0.25, width);
                self.c.text(Medium, self.u * 0.25, x, cy, self.p.dim, &text);
            }
        } else if !s.touch() {
            let full = self.w;
            self.w = end;
            self.keys(cy - self.px(0.37), &hints(s));
            self.w = full;
        } else if end - x > self.px(2.4) {
            self.text(
                Semi,
                0.26,
                x,
                cy,
                end - x,
                self.p.dim,
                "Carpetas personales",
            );
        }
    }
}

fn accent_ink(p: &Palette) -> u32 {
    if p.high { p.text } else { p.blue }
}

pub(super) fn folder_status(files: &Browser) -> (&'static str, &'static str) {
    if files.is_drive_list() && files.loading {
        ("Buscando unidades", "Puedes volver en cualquier momento.")
    } else if files.is_drive_list() {
        (
            "Sin unidades disponibles",
            "Conecta una unidad local y pulsa Actualizar.",
        )
    } else if files.loading && files.is_search() {
        (
            "Buscando en las subcarpetas",
            "Puedes volver en cualquier momento.",
        )
    } else if files.loading {
        ("Leyendo la carpeta", "Puedes volver en cualquier momento.")
    } else if files.failed {
        (
            "Carpeta no disponible",
            "Pulsa Actualizar o vuelve y elige otra carpeta.",
        )
    } else if files.is_search() && files.list.partial {
        (
            "Sin coincidencias",
            "Han quedado carpetas sin mirar. Prueba en una más concreta.",
        )
    } else if files.is_search() {
        (
            "Sin coincidencias",
            "Tampoco hay nada con ese texto en las subcarpetas.",
        )
    } else if files.list.partial {
        (
            "Lista incompleta",
            "Hay elementos que no se han podido leer.",
        )
    } else {
        (
            "Nada que mostrar",
            "Aquí solo se muestran archivos y carpetas locales.",
        )
    }
}
