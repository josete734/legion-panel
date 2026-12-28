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
    pub(super) fn neo(&mut self, s: &State) -> f32 {
        use crate::neo::{Call, Issue, Phase};
        let c = &s.neo;
        let phase = c.phase();
        let pages = c.pages();
        let label = if c.linked { "Mac mini" } else { "Prueba local" };
        let y = self.header(s, "Neo", label, &[]);
        let (heading, text) = match phase {
            Phase::Idle if c.linked => (
                "Hablar con Neo".into(),
                "Elige el modo de voz o revisa una frase antes de enviarla.",
            ),
            Phase::Idle => (
                "Sin vincular".into(),
                "Puedes probar el micrófono y la voz de Windows. Vincula el mini y vuelve a entrar para consultar a Neo.",
            ),
            Phase::Choose => (
                "Modo de voz".into(),
                "Por turnos se envía el texto al mini sin revisar. En directo se envía audio a Google Live a través del mini.",
            ),
            Phase::Conversation => {
                let (title, details) = match c.call {
                    Call::Connecting => (
                        "Conectando",
                        "El micrófono se activará cuando el mini esté listo.",
                    ),
                    Call::Preparing => (
                        "Preparando el micrófono",
                        "Espera a que aparezca «Escuchando».",
                    ),
                    Call::Listening => (
                        "Escuchando",
                        "Windows enviará el texto al mini. Di «terminar conversación» para parar.",
                    ),
                    Call::Waiting => ("Consultando a Neo", c.caption.as_str()),
                    Call::Speaking => ("Neo está hablando", c.caption.as_str()),
                    Call::Live => (
                        "Micrófono activo",
                        "Audio en directo con Google Live a través del mini.",
                    ),
                };
                (
                    format!("{title} · {}:{:02}", c.elapsed / 60, c.elapsed % 60),
                    details,
                )
            }
            Phase::Listening => {
                let ready = c
                    .capture
                    .as_ref()
                    .filter(|b| b.voice == crate::keyboard::Voice::Listening);
                let title = ready
                    .map(|b| format!("Escuchando · {} s", b.seconds_left))
                    .unwrap_or_else(|| "Preparando el micrófono".into());
                (
                    title,
                    "Di una frase. Cuando termines, podrás corregirla o descartarla.",
                )
            }
            Phase::Review => ("Revisa tu pregunta".into(), c.question()),
            Phase::Pending => (
                format!("Consultando a Neo · {} s", c.elapsed),
                "Puedes parar la espera. Si se corta la conexión, la consulta podría continuar en el mini.",
            ),
            Phase::Stopping => (
                "Parando".into(),
                "Esperando la confirmación del mini. No se reproducirán respuestas tardías.",
            ),
            Phase::Answer | Phase::Speaking => {
                let mut title = if c.delay.is_some() {
                    "Respuesta de Neo"
                } else {
                    "Lectura local"
                }
                .to_owned();
                if pages.len() > 1 {
                    title.push_str(&format!(" · {} de {}", c.page + 1, pages.len()));
                }
                (title, pages.get(c.page).copied().unwrap_or(""))
            }
            Phase::Failed => (
                if matches!(c.issue, Some(Issue::Cancelled | Issue::Aborted)) {
                    "Consulta detenida"
                } else {
                    "No se completó"
                }
                .into(),
                c.issue.unwrap_or(Issue::Invalid).label(),
            ),
        };
        let pad = self.px(PAD);
        let compact = phase == Phase::Idle;
        let height = if compact && c.linked {
            2.68
        } else if compact {
            3.64
        } else {
            4.29
        };
        let card = Shape::new(pad, y, self.w - 2. * pad, self.px(height), self.px(ROUND));
        self.plate(card, self.p.inner);
        let mid = self.w / 2.;
        let max = card.w - self.px(0.52);
        let active = matches!(phase, Phase::Listening | Phase::Speaking)
            || (phase == Phase::Conversation && matches!(c.call, Call::Listening | Call::Live));
        let ink = if active { self.p.green } else { self.p.blue };
        for (i, ratio) in [2., 4., 3., 6., 9., 5., 8., 4., 6., 3., 2.]
            .into_iter()
            .enumerate()
        {
            let step = self.px(0.061).max(1.);
            let x = mid + (i as f32 - 5.) * step * 1.91;
            let h = (ratio * step * if active { 1.22 } else { 1. }).max(step);
            self.c.fill(
                Shape::new(
                    x - step / 2.,
                    y + self.px(0.58) - h / 2.,
                    step,
                    h,
                    step / 2.,
                ),
                ink,
            );
        }
        self.middle(
            Semi,
            0.32,
            mid,
            y + self.px(1.21),
            max,
            self.p.text,
            &heading,
        );
        let (lines, size, spacing) =
            keyboard_ui::review_layout(text, self.u, max - 3., self.px(4.74));
        let top = y + self.px(if compact && c.linked {
            2.02
        } else if compact {
            2.52
        } else {
            2.77
        }) - (lines.len() as f32 - 1.) * spacing / 2.;
        for (index, line) in lines.iter().enumerate() {
            self.middle(
                Medium,
                size,
                mid,
                top + index as f32 * spacing,
                max,
                self.p.text,
                line,
            );
        }
        let rows = match phase {
            Phase::Choose => vec![
                self.value(icons::AUDIO_LINES, "Por turnos", "Windows"),
                self.value(icons::HEADPHONES, "Probar directo", "Google Live"),
                self.value(icons::ARROW_LEFT, "Volver", ""),
            ],
            Phase::Conversation => {
                let mut actions = vec![self.value(icons::X, "Terminar conversación", "B")];
                if c.call == Call::Speaking {
                    actions.push(self.value(icons::SKIP_FORWARD, "Saltar respuesta", ""));
                }
                actions
            }
            Phase::Idle => {
                let mut actions = vec![
                    if c.linked {
                        self.value(icons::AUDIO_LINES, "Conversación", "Elegir modo")
                    } else {
                        self.value(icons::AUDIO_LINES, "Probar micrófono", "Una frase")
                    },
                    self.value(icons::KEYBOARD, "Escribir", ""),
                    self.toggle(icons::VOLUME_2, "Leer respuestas en voz alta", c.read_aloud),
                    self.toggle(icons::GAMEPAD_2, "Preguntar al mantener R3", s.prefs.neo_r3),
                ];
                if c.linked {
                    actions.push(self.value(icons::AUDIO_LINES, "Preguntar por voz", "Revisar"));
                }
                actions
            }
            Phase::Listening => vec![self.value(icons::SQUARE, "Parar y descartar", "")],
            Phase::Review => vec![
                self.value(icons::X, "Descartar", ""),
                self.value(icons::KEYBOARD, "Corregir", ""),
                if c.linked {
                    row(
                        icons::ARROW_UP_RIGHT,
                        "Consultar a Neo",
                        Tail::Text("Solo texto".into()),
                        self.p.blue,
                    )
                } else {
                    self.value(icons::VOLUME_2, "Leer aquí", "Sin enviar")
                },
            ],
            Phase::Pending => vec![self.value(icons::SQUARE, "Parar consulta", "")],
            Phase::Stopping => vec![self.value(icons::X, "Salir sin esperar", "")],
            Phase::Answer | Phase::Speaking => {
                let mut actions = vec![if phase == Phase::Speaking {
                    self.value(icons::VOLUME_X, "Parar lectura", "")
                } else {
                    self.value(icons::PLAY, "Repetir en voz alta", "")
                }];
                if pages.len() > 1 {
                    actions.push(self.value(
                        icons::CHEVRON_RIGHT,
                        if c.page + 1 == pages.len() {
                            "Primera página"
                        } else {
                            "Página siguiente"
                        },
                        "",
                    ));
                }
                actions.push(self.value(icons::AUDIO_LINES, "Nueva pregunta", ""));
                actions
            }
            Phase::Failed => vec![
                self.value(icons::ARROW_LEFT, "Volver al inicio", ""),
                self.value(icons::KEYBOARD, "Escribir otra pregunta", ""),
            ],
        };
        // Keep the sheet and its header stable while listening or replying.
        let controls_y = y + card.h + self.px(GUTTER);
        let mut y = self
            .list(controls_y, 0, &rows)
            .max(y + self.px(2.68 + 5. * ROW + GUTTER));
        let note = if c.issue == Some(Issue::Sound) {
            "Audio no disponible. Puedes leer el texto.".into()
        } else if let Some(ms) = c.delay {
            format!("Respuesta del mini en {:.1} s", ms as f32 / 1000.)
        } else if phase == Phase::Choose {
            "Hasta 10 minutos. Usa auriculares en directo.".into()
        } else if phase == Phase::Conversation {
            "Pulsa B o cambia de ventana para terminar.".into()
        } else if phase == Phase::Review && c.linked {
            "El mini puede guardar esta consulta.".into()
        } else if phase == Phase::Idle && (s.prefs.neo_r3 || s.nav.selected() == 3) {
            if s.prefs.no_pad {
                "Activa Leer el mando en Panel y barra.".into()
            } else {
                "Con el panel delante, mantén R3 un segundo y suelta.".into()
            }
        } else if !c.linked {
            "Nada sale de la Legion.".into()
        } else if phase == Phase::Idle {
            "El micrófono está apagado.".into()
        } else {
            String::new()
        };
        if !note.is_empty() {
            y = self.setting_note(y, &note);
        }
        self.legend(s, y)
    }
    pub(super) fn maintenance(&mut self, s: &State) -> f32 {
        use crate::files::size_text;
        let m = &s.maintenance;
        let y = self.header(s, Page::Maintenance.title(), "", &[]);
        let pad = self.px(PAD);
        let x = self.px(0.52);
        let w = self.w - x * 2.;
        let area = Shape::new(pad, y, self.w - 2. * pad, self.px(1.46), self.px(ROUND));
        self.plate(area, self.p.inner);
        self.text(Semi, 0.28, x, y + self.px(0.43), w, self.p.text, &m.disk());
        let bar = Shape::new(x, y + self.px(0.75), w, self.px(0.11), self.px(0.055));
        self.c.fill(bar, self.p.button);
        let report = m.report();
        if let Some(space) = report.and_then(|r| r.space).filter(|s| s.total > 0) {
            let used = 1. - space.free.min(space.total) as f32 / space.total as f32;
            self.c.fill(
                Shape {
                    w: bar.w * used,
                    ..bar
                },
                self.p.blue,
            );
        }
        let sub = report
            .and_then(|r| Some((r.result.as_ref()?.before?, r.space?.free)))
            .map(|(before, after)| {
                let sign = if after >= before { "+" } else { "−" };
                format!(
                    "Variación del espacio libre · {sign}{}",
                    size_text(after.abs_diff(before))
                )
            })
            .unwrap_or_else(|| "Espacio ocupado en la unidad de Windows".into());
        self.text(Medium, 0.22, x, y + self.px(1.13), w, self.p.dim, &sub);
        let y = y + area.h + self.px(GUTTER);
        let h = self.px(1.19);
        let stats = [
            ("CPU del panel", m.usage.cpu_label()),
            ("Memoria privada", m.usage.private_label()),
        ];
        for (i, (label, value)) in stats.iter().enumerate() {
            let r = self.tile(i, 2, y, h);
            self.plate(r, self.p.inner);
            let x = r.x + self.px(0.28);
            let w = r.w - self.px(0.56);
            self.text(Medium, 0.23, x, y + self.px(0.35), w, self.p.dim, label);
            self.text(Semi, 0.37, x, y + self.px(0.79), w, self.p.blue, value);
        }
        let space = report
            .map(|r| {
                let g = r.selected(7);
                if g.count == 0 {
                    if r.limited {
                        "Parcial"
                    } else {
                        "Sin duplicados"
                    }
                    .into()
                } else {
                    format!("{} · {}", g.count, size_text(g.allocated))
                }
            })
            .unwrap_or_else(|| "—".into());
        let rows = [
            self.toggle(icons::ZAP, "Optimizar panel", s.prefs.lightweight),
            self.value(icons::FOLDER, "Revisar temporales", &space),
            row(
                icons::SQUARE_ARROW_OUT_UP_RIGHT,
                "Limpieza de Windows",
                Tail::Glyph(icons::ARROW_UP_RIGHT, self.p.dim),
                self.p.text,
            ),
            self.value(icons::REFRESH_CW, "Actualizar", ""),
        ];
        let y = self.list(y + h + self.px(GUTTER), 0, &rows);
        let note = if s.nav.selected() == 0 && report.is_some_and(|r| r.result.is_none()) {
            if s.prefs.lightweight {
                "Modo ligero activo. Toca otra vez para desactivarlo."
            } else {
                "Reduce caché, miniaturas, lecturas y movimiento."
            }
        } else {
            &m.status()
        };
        let y = self.setting_note(y, note);
        self.reading(
            CARD,
            format!(
                ". {}. CPU del panel {}. Memoria privada {}. {}",
                m.disk(),
                stats[0].1,
                stats[1].1,
                note
            ),
        );
        self.legend(s, y)
    }

    pub(super) fn cleanup(&mut self, s: &State) -> f32 {
        use crate::{files::size_text, maintenance::GROUPS};
        let m = &s.maintenance;
        let y = self.header(s, Page::Cleanup.title(), "", &[]);
        let y = self.setting_note(y, "Copias idénticas a los ajustes, con más de 7 días.");
        let rows: Vec<_> = GROUPS
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let g = m.report().map(|r| &r.groups[i]);
                let tail = match g {
                    Some(g) if g.count > 0 => Tail::Mark(
                        m.selected & (1 << i) != 0,
                        format!("{} · {}", g.count, size_text(g.allocated)),
                    ),
                    _ => Tail::Text("Sin copias".into()),
                };
                row(
                    [icons::IMAGE, icons::STAR, icons::LAYOUT_GRID][i],
                    name,
                    tail,
                    self.p.text,
                )
            })
            .collect();
        let y = self.list(y + self.px(0.18), 0, &rows);
        let summary = m
            .summary()
            .map(|g| format!("Elegidos {} · {} en disco", g.count, size_text(g.allocated)))
            .unwrap_or_else(|| "Marca los grupos que quieras eliminar.".into());
        let y = self.setting_note(y, &summary);
        let note = if m.report().is_some_and(|r| r.limited || r.protected > 0) {
            m.status()
        } else {
            "Se conservan los originales y los cambios sin guardar.".into()
        };
        let y = self.setting_note(y, &note);
        let y = self.setting_buttons(3, y + self.px(0.18), ["Cancelar", "Continuar"]);
        self.legend(s, y)
    }

    pub(super) fn clean_confirm(&mut self, s: &State) -> f32 {
        use crate::{files::size_text, maintenance::GROUPS};
        let m = &s.maintenance;
        let y = self.header(s, Page::CleanConfirm.title(), "", &[]);
        let note = m
            .summary()
            .map(|g| {
                format!(
                    "{} temporales · {} en disco",
                    g.count,
                    size_text(g.allocated)
                )
            })
            .unwrap_or_else(|| "No hay temporales elegidos".into());
        let y = self.setting_note(y, &note);
        let mut y = y + self.px(0.15);
        for (i, title) in GROUPS.iter().enumerate() {
            if m.selected & (1 << i) != 0
                && let Some(r) = m.report()
            {
                y = self.setting_note(y, &format!("{} · {}", title, r.groups[i].count));
            }
        }
        let y = self.setting_note(y, "El borrado es permanente. Se conservan tus ajustes.");
        let y = self.setting_pair(0, y + self.px(0.25), ["Cancelar", "Eliminar"], true);
        self.reading(CARD + 1, format!(". {note}. Borrado permanente."));
        self.legend(s, y)
    }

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
    pub(super) fn setting_buttons(&mut self, first: usize, y: f32, labels: [&str; 2]) -> f32 {
        self.setting_pair(first, y, labels, false)
    }
    fn setting_pair(&mut self, first: usize, y: f32, labels: [&str; 2], destructive: bool) -> f32 {
        let h = self.px(0.9);
        for (i, label) in labels.into_iter().enumerate() {
            let r = self.tile(i, 2, y, h);
            let (bg, fg) = if i == 1 && destructive && !self.p.high {
                (0xffaa_2536, 0xffff_ffff)
            } else if i == 1 {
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
        let mut rows: Vec<_> = HUB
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
        rows.push(row(
            icons::HISTORY,
            "Asistente inicial",
            Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim),
            self.p.blue,
        ));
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
        let single = s.nav.selected() < 4;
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
            &[(
                EXTRA,
                icons::ROTATE_CCW,
                if single {
                    "Restablecer esta fila"
                } else {
                    "Restablecer todo el mando"
                },
            )],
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
                "Restablecer todo el mando",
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
        let y = self.setting_note(
            y,
            if single {
                "La flecha restaura esta fila. B descarta los cambios."
            } else {
                "Solo en el panel. A elige y B descarta los cambios."
            },
        );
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
