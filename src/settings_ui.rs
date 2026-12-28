//! Settings are navigable with the same focus model and native touch
//! targets as the panel. Trial controls never double as navigation.
use super::*;
use crate::{home::Theme, input::CHECKS, settings::HUB};

fn row(icon: char, title: &str, tail: Tail, color: u32) -> Row {
    Row {
        mark: Lead::Glyph(icon, color),
        title: title.into(),
        tail,
    }
}

impl Pen<'_> {
    fn value(&self, icon: char, title: &str, value: &str) -> Row {
        row(icon, title, Tail::Text(value.into()), self.p.text)
    }
    fn toggle(&self, icon: char, title: &str, on: bool) -> Row {
        row(icon, title, Tail::Check(on), self.p.text)
    }
    fn setting_note(&mut self, top: f32, text: &str) -> f32 {
        let pad = self.px(0.41);
        self.text(
            Medium,
            0.24,
            pad,
            top + self.px(0.37),
            self.w - 2. * pad,
            self.p.dim,
            text,
        );
        top + self.px(0.65)
    }
    fn setting_buttons(&mut self, first: usize, y: f32, labels: [&str; 2]) -> f32 {
        let h = self.px(0.9);
        for (i, label) in labels.into_iter().enumerate() {
            let r = self.tile(i, 2, y, h);
            let (bg, fg) = if i == 1 {
                (self.p.blue, self.p.on_blue)
            } else {
                (self.p.inner, self.p.text)
            };
            self.plate(r, bg);
            self.middle(
                Semi,
                0.28,
                r.x + r.w / 2.,
                y + h / 2.,
                r.w - self.px(0.2),
                fg,
                label,
            );
            self.item(first + i, r, label);
        }
        y + h
    }
    pub(super) fn settings(&mut self, s: &State) -> f32 {
        let y = self.header(s, Page::Settings.title(), "", &[]);
        let rows: Vec<_> = HUB
            .iter()
            .map(|&(page, icon)| {
                row(
                    icon,
                    page.title(),
                    Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim),
                    self.p.blue,
                )
            })
            .collect();
        let y = self.list(y, 0, &rows);
        self.legend(s, y)
    }
    pub(super) fn appearance(&mut self, s: &State) -> f32 {
        let p = s.look();
        let y = self.header(
            s,
            "Apariencia",
            "Vista previa",
            &[(EXTRA, icons::ROTATE_CCW, "Probar valores iniciales")],
        );
        let h = self.px(1.40);
        for i in 0..5 {
            let theme = Theme::from_code(i as u8);
            let active = theme == p.theme;
            let r = self.tile(i, 5, y, h);
            self.plate(r, if active { self.p.blue } else { self.p.inner });
            let ink = if active { self.p.on_blue } else { self.p.text };
            let margin = self.px(0.07);
            let art = Shape::new(
                r.x + margin,
                r.y + margin,
                r.w - 2. * margin,
                self.px(0.84),
                self.px(0.22),
            );
            let cx = r.x + r.w / 2.;
            if !self.p.high {
                self.c.image(theme.swatch(s.clock.hour), art);
            }
            if active {
                let cy = art.y + art.h / 2.;
                self.disc(cx, cy, 0.48, self.p.blue);
                self.icon(icons::CHECK, 0.32, cx, cy, self.p.on_blue);
            } else if i == 0 {
                let cy = art.y + art.h / 2.;
                self.disc(cx, cy, 0.46, self.p.island);
                self.icon(icons::CLOCK, 0.31, cx, cy, self.p.text);
            }
            self.middle(
                Semi,
                0.22,
                cx,
                y + self.px(1.12),
                r.w - margin,
                ink,
                if i == 0 { "Auto" } else { theme.name() },
            );
            let label = if active { "elegido" } else { "probar" };
            self.item(i, r, format!("Fondo {}, {label}", theme.name()));
        }
        let style = p.style;
        let rows = [
            self.value(icons::MOON, "Panel", style.surface.label()),
            row(
                icons::CIRCLE_DOT,
                "Acento",
                Tail::Text(style.accent.label().into()),
                self.p.blue,
            ),
            self.value(icons::FILE_TEXT, "Texto de listas", style.size.label()),
            self.toggle(icons::ZAP, "Reducir movimiento", style.calm),
        ];
        let y = self.list(y + h + self.px(0.18), 5, &rows);
        let note = if s.palette.is_some() {
            "El contraste de Windows tiene prioridad."
        } else if p.lightweight {
            "Modo ligero activo. Movimiento reducido."
        } else if self.p.high {
            "El alto contraste usa colores fijos."
        } else {
            "Los cambios se guardan al aplicar."
        };
        let y = self.setting_note(y, note);
        let y = self.setting_buttons(9, y, ["Cancelar", "Aplicar"]);
        self.legend(s, y)
    }
    pub(super) fn file_settings(&mut self, s: &State) -> f32 {
        let p = &s.prefs;
        let y = self.header(s, "Vista de archivos", "", &[]);
        let rows = [
            self.value(
                icons::APP_WINDOW,
                "Ventana",
                if p.compact_files {
                    "Compacta"
                } else {
                    "Grande"
                },
            ),
            self.value(icons::LAYOUT_GRID, "Densidad", p.density.label()),
            self.toggle(icons::LAYERS, "Iniciar con dos paneles", p.start_split),
            self.toggle(icons::FOLDER, "Contar al enfocar", p.folder_hints),
        ];
        let y = self.list(y, 0, &rows);
        let note = match s.nav.selected() {
            1 => "Auto usa 5 filas con botones táctiles y 6 con mando.",
            2 => "La vista doble necesita la ventana grande en horizontal.",
            3 => "Solo carpetas locales. No recorre subcarpetas.",
            _ => "La ventana grande deja más espacio a los nombres.",
        };
        let y = self.setting_note(y, note);
        self.legend(s, y)
    }
    pub(super) fn touch_settings(&mut self, s: &State) -> f32 {
        let p = &s.prefs;
        let y = self.header(s, "Controles táctiles", "", &[]);
        let height = |name, v: i32| {
            let text = if v == 0 {
                "Centro".into()
            } else {
                format!("{:+} mm", -5 * v).replace('-', "−")
            };
            row(icons::MOVE_VERTICAL, name, Tail::Steps(text), self.p.text)
        };
        let rows = [
            self.toggle(icons::HAND, "Laterales con mando", p.always_sides),
            self.toggle(icons::REPLACE, "Elegir a la izquierda", p.flip_sides),
            height("Altura izquierda", p.left),
            height("Altura derecha", p.right),
        ];
        let y = self.list(y, 0, &rows);
        let y = self.setting_note(
            y,
            "Sin mando, los botones laterales siempre están visibles.",
        );
        self.legend(s, y)
    }
    pub(super) fn controller(&mut self, s: &State) -> f32 {
        let p = s.trial();
        let note = if s.required_control().is_some() {
            "Prueba pendiente"
        } else if p != s.prefs.profile {
            "Sin guardar"
        } else {
            ""
        };
        let y = self.header(
            s,
            "Mando",
            note,
            &[(EXTRA, icons::ROTATE_CCW, "Probar valores iniciales")],
        );
        let rows = [
            self.value(icons::CROSSHAIR, "Zona muerta", p.zone.label()),
            self.value(icons::REPEAT, "Repetición", p.pace.label()),
            self.toggle(icons::REPLACE, "Intercambiar X e Y", p.swap_xy),
            self.toggle(icons::SHUFFLE, "Cambiar LB/RB por LT/RT", p.swap_banks),
            row(
                icons::GAMEPAD_2,
                "Probar mando",
                Tail::Text(format!("{}/24", s.diagnostic.count())),
                self.p.blue,
            ),
            row(
                icons::ROTATE_CCW,
                "Restablecer",
                Tail::Text(String::new()),
                self.p.text,
            ),
            row(
                icons::SAVE,
                "Aplicar",
                Tail::Text(
                    if s.required_control().is_some() {
                        "Probar antes"
                    } else {
                        ""
                    }
                    .into(),
                ),
                self.p.blue,
            ),
        ];
        let y = self.list(y, 0, &rows);
        let y = self.setting_note(y, "Solo en el panel. A elige y B vuelve. Salir descarta.");
        self.legend(s, y)
    }
    pub(super) fn pad_test(&mut self, s: &State) -> f32 {
        let d = &s.diagnostic;
        let label = format!("{} de 24", d.count());
        let y = self.header(s, "Probar el mando", &label, &[]);
        let pending = s.required_control();
        let next = pending.or_else(|| d.next());
        let message = if s.prefs.no_pad {
            "Activa Leer el mando en Panel y barra".to_string()
        } else if d.slot().is_none() {
            "Conecta el mando con FPS apagado".to_string()
        } else if let Some(name) = d.held {
            format!("Suelta {name}")
        } else if let Some(i) = next {
            format!("Pulsa y suelta · {}", CHECKS[i])
        } else {
            "Comprobados los 24 controles".to_string()
        };
        self.middle(
            Semi,
            0.30,
            self.w / 2.,
            y + self.px(0.32),
            self.w - self.px(0.66),
            self.p.blue,
            &message,
        );
        let top = y + self.px(0.78);
        let h = self.px(0.65);
        let narrow = self.w < self.px(7.);
        for (i, name) in CHECKS.into_iter().enumerate() {
            let mut r = self.tile(i, 4, top, h);
            r.r = self.px(0.19);
            let name = if narrow {
                name.replace("Cruceta ", "")
            } else {
                name.into()
            };
            let done = d.passed(i);
            let (bg, fg) = if done {
                (self.p.blue, self.p.on_blue)
            } else {
                (self.p.inner, self.p.text)
            };
            self.plate(r, bg);
            if Some(i) == next {
                self.c.stroke(r, self.px(0.032).max(1.), self.p.blue);
            }
            let cy = r.y + h / 2.;
            let mark = if done { self.px(0.24) } else { 0. };
            if done {
                self.icon(icons::CHECK, 0.21, r.x + self.px(0.17), cy, fg);
            }
            self.middle(
                Semi,
                0.23,
                r.x + (r.w + mark) / 2.,
                cy,
                r.w - mark - self.px(0.12),
                fg,
                &name,
            );
        }
        let bottom = top + h * 6. + self.px(GUTTER * 5.);
        let status = match d.slot() {
            Some(slot) => format!(
                "Mando {} · Palancas {} % y {} % · {}",
                slot + 1,
                d.peaks[0],
                d.peaks[1],
                if pending.is_some() {
                    "Falta probar"
                } else if s.trial() != s.prefs.profile {
                    "Listo para aplicar"
                } else {
                    "Sin acciones"
                }
            ),
            None => "Solo se cuentan pulsaciones de XInput.".into(),
        };
        let y = self.setting_note(bottom, &status);
        let y = self.setting_buttons(0, y, ["Reiniciar", "Volver"]);
        self.reading(
            CARD + 1,
            format!(". {label}. {message}. {status}. Mantén B para volver."),
        );
        self.legend(s, y)
    }
}
