//! Single large, centred sheet. All active controls are ordinary native
//! targets, including the choices offered after an optional sound test.
use super::*;
use crate::{
    onboarding::{Check, Command, Endpoint, Guide, Scan, Sound, Step},
    startup::Startup,
};

const WIDTH: f32 = 15.8;
const HEIGHT: f32 = 10.72;
const EDGE: f32 = 0.56;
const BOTTOM: f32 = 9.14;

impl Guide {
    pub fn frame(&self, p: Palette, w: i32, h: i32) -> Frame {
        if self.practicing {
            return self.practice.frame(Some(p), w, h);
        }
        let mut layout = Layout::build(w, h, false);
        layout.unit = layout.unit.min(w * 10 / 108).max(1);
        let u = layout.unit as f32;
        layout.card = (WIDTH * u).round().min(w as f32 - 0.8 * u) as i32;
        layout.tall = ((HEIGHT * u).ceil() as i32 + 1).min(h);
        let mut frame = Frame::new(w, h, layout.unit, p);
        let mut announcement = String::new();
        let mut panel = sheet(&p, &layout, p.island, ring(&p), |pen| {
            pen.at = self.selected;
            pen.assistant(self, &mut announcement);
            HEIGHT * u
        });
        panel.targets.sort_by_key(|t| t.id);
        let (width, height) = (panel.face.w as i32, panel.face.h as i32);
        let area = Rect::new((w - width) / 2, (h - height) / 2, width, height);
        let r = u * 0.49;
        let home = Shape::of(area, r).moved(0., 0.38 * u);
        let scene = (200 + self.step as usize, self.sound as usize, true);
        frame.put(Key::Tab(3), area, r, home, panel, scene);
        frame.announcement = Some((
            Rect::new(
                area.x + (EDGE * u) as i32,
                area.y + (1.6 * u) as i32,
                width - (2. * EDGE * u) as i32,
                u as i32,
            ),
            announcement,
        ));
        frame
    }
}

fn result(state: Check) -> &'static str {
    match state {
        Check::Reported => "Ya lo probaste",
        Check::Passed => "Probado ahora",
        Check::Detected => "Detectado",
        Check::Pending => "Sin probar",
        Check::Attention => "Revisar",
    }
}

fn icon_status(s: Check) -> char {
    match s {
        Check::Passed => icons::CHECK,
        Check::Reported => icons::HISTORY,
        Check::Attention => icons::TRIANGLE_ALERT,
        Check::Detected => icons::CIRCLE_DOT,
        Check::Pending => icons::CIRCLE,
    }
}

fn startup_label(value: Startup) -> &'static str {
    match value {
        Startup::Off => "Apertura manual",
        Startup::On => "Inicio automático activo",
        Startup::Stopped => "Detenido en Windows",
        Startup::Elsewhere => "Se abre otra versión",
        Startup::Taken => "Acceso en uso por otra app",
        Startup::Unknown => "Sin confirmar",
    }
}

fn keys(g: &Guide) -> &'static str {
    match (g.devices.panel_key, g.devices.keyboard_key) {
        (true, true) => "Ctrl + Mayús + F10 y F8",
        (false, true) => "F10 ocupado · Usa Inicio",
        (true, false) => "F8 ocupado · Usa Teclado",
        (false, false) => "Ocupados · Abre desde Inicio",
    }
}

fn device(value: Endpoint) -> &'static str {
    match value {
        Endpoint::Found => "Disponible en Windows",
        Endpoint::Missing => "Sin dispositivo predeterminado",
        Endpoint::Unknown => "Sin confirmar",
    }
}

/// Keep every character on screen, even for long unbroken words. The
/// review is local and never enters a native notification or target label.
fn trial_lines(text: &str, u: f32, width: f32) -> (Vec<&str>, f32, f32) {
    keyboard_ui::review_layout(text, u, width - 2., 5.34 * u)
}

fn summary(g: &Guide) -> (&'static str, String) {
    use Step::{Controls, Equipment, Summary, Welcome};
    let d = g.equipment().unwrap_or_default();
    match g.step {
        Welcome => (
            "Configura tu Legion",
            "Elige qué probar. Puedes volver desde Preferencias.".into(),
        ),
        Equipment if g.scan == Scan::Running => (
            "Comprobando el equipo",
            "Revisando Windows y los archivos del panel…".into(),
        ),
        Equipment if g.scan == Scan::Failed => (
            "Comprobación incompleta",
            "Vuelve a intentarlo con el panel en primer plano.".into(),
        ),
        Equipment if !d.package => (
            "Revisa la copia",
            "Faltan archivos o han cambiado. Comprueba el paquete original.".into(),
        ),
        Equipment => (
            "Tu equipo",
            format!(
                "{} de 6 comprobaciones correctas. El inicio de sesión no cambia.",
                g.automatic_count()
            ),
        ),
        Controls => (
            "Mandos y tacto",
            "Si ya hiciste Práctica, puedes indicarlo aquí.".into(),
        ),
        Step::Sound => match g.sound {
            Sound::Idle => (
                "Voz y sonido",
                "Pruebas opcionales. Ninguna envía una pregunta a Neo.".into(),
            ),
            Sound::Listening => (
                "Te escucho",
                "Di una frase corta. Solo se reconoce en esta consola.".into(),
            ),
            Sound::Speaking => (
                "Sonido de prueba",
                "Se está leyendo una frase en la salida de audio de Windows.".into(),
            ),
            Sound::Linking => (
                "Conectando con el mini",
                "Se comprueba el vínculo de Neo sin enviar una pregunta.".into(),
            ),
            Sound::Heard => (
                "¿Has oído la muestra?",
                "Confirma si se ha escuchado la frase.".into(),
            ),
            Sound::Review => (
                "¿Es lo que has dicho?",
                "La frase se descarta al salir de esta prueba.".into(),
            ),
        },
        Summary => {
            let title = if g.automatic_count() == 6 {
                "Tu panel"
            } else {
                "Resumen de pruebas"
            };
            (
                title,
                "Para repetir las pruebas, abre Preferencias → Asistente inicial.".into(),
            )
        }
    }
}

impl Pen<'_> {
    fn guide_button(&mut self, g: &Guide, command: Command, rect: Shape, main: bool) {
        let Some(i) = g.commands().iter().position(|&c| c == command) else {
            return;
        };
        let p = self.p;
        let (fill, ink) = if main {
            (p.blue, p.on_blue)
        } else {
            (p.button, p.text)
        };
        self.plate(rect, fill);
        let mut size = 0.31;
        let label = command.label();
        while size > 0.24 && measure(Semi, size * self.u, label) > rect.w - self.px(0.30) {
            size -= 0.01;
        }
        self.middle(
            Semi,
            size,
            rect.x + rect.w / 2.,
            rect.y + rect.h / 2.,
            rect.w - self.px(0.16),
            ink,
            label,
        );
        self.item(i, rect, label);
    }

    fn step_header(&mut self, g: &Guide, announcement: &mut String) {
        let p = self.p;
        let edge = EDGE * self.u;
        let wide = self.w / self.u > 12.;
        let (title, sub) = summary(g);
        self.icon(
            icons::GAMEPAD_2,
            0.51,
            edge + self.px(0.26),
            self.px(0.65),
            p.blue,
        );
        let word = if wide {
            concat!("Legion Panel   ·   ", env!("CARGO_PKG_VERSION"))
        } else {
            "Legion Panel"
        };
        self.text(
            Semi,
            0.32,
            edge + self.px(0.69),
            self.px(0.65),
            self.px(4.),
            p.text,
            word,
        );
        let caption = format!("{} de 5", g.step as usize + 1);
        let later = g.commands().contains(&Command::Later);
        let right = self.w - edge;
        let x = right - if later { self.px(3.83) } else { self.px(1.03) };
        self.text(Semi, 0.27, x, self.px(0.65), self.px(1.14), p.dim, &caption);
        let w = (self.w - edge * 2. - self.px(0.48)) / 5.;
        for i in 0..5 {
            let rail = Shape::new(
                edge + i as f32 * (w + self.px(0.12)),
                self.px(1.24),
                w,
                self.px(0.07).max(2.),
                self.px(0.03),
            );
            self.c
                .fill(rail, if i <= g.step as usize { p.blue } else { p.line });
        }
        let title_size = if wide { 0.64 } else { 0.51 };
        self.text(
            Display,
            title_size,
            edge,
            self.px(1.99),
            self.w - 2. * edge,
            p.text,
            title,
        );
        let size = if wide { 0.32 } else { 0.29 };
        let lines = wrap(Medium, size * self.u, &sub, self.w - 2. * edge, 2);
        for (i, line) in lines.iter().enumerate() {
            self.text(
                Medium,
                size,
                edge,
                self.px(2.62 + 0.36 * i as f32),
                self.w - 2. * edge,
                p.dim,
                line,
            );
        }
        *announcement = format!("{caption}. {title}. {sub}");
        self.guide_button(
            g,
            Command::Later,
            Shape::new(
                right - self.px(2.47),
                self.px(0.24),
                self.px(2.47),
                self.px(0.83),
                self.px(0.28),
            ),
            false,
        );
    }

    fn step_footer(&mut self, g: &Guide) {
        use Command::*;
        let edge = EDGE * self.u;
        let r = self.px(0.30);
        let h = self.px(1.07);
        let y = self.px(BOTTOM);
        let right = self.w - edge;
        let button = |a: f32, b: f32| Shape::new(a, y, b, h, r);
        let line = Shape::new(edge, y - self.px(0.31), self.w - 2. * edge, self.hair(), 0.);
        self.c.fill(line, self.p.line);
        let wide = self.w / self.u > 12.;
        if g.step == Step::Equipment && g.bad_package() {
            self.guide_button(g, ClosePanel, button(edge, self.px(3.43)), false);
            self.guide_button(g, Retry, button(right - self.px(3.36), self.px(3.36)), true);
            return;
        }
        if g.step == Step::Welcome {
            let width = self.px(4.44);
            self.guide_button(g, Check, button(right - width, width), true);
            let text = if wide {
                "Cruceta para moverte   ·   A para elegir   ·   B para volver"
            } else {
                "Cruceta   ·   A elige   ·   B vuelve"
            };
            self.text(
                Medium,
                if wide { 0.29 } else { 0.26 },
                edge,
                y + h / 2.,
                right - width - edge - self.px(0.18),
                self.p.dim,
                text,
            );
            return;
        }
        if g.step == Step::Sound && g.sound != Sound::Idle {
            if matches!(g.sound, Sound::Heard | Sound::Review) {
                self.guide_button(g, Stop, button(edge, self.px(3.62)), false);
                self.guide_button(g, No, button(right - self.px(4.89), self.px(2.34)), false);
                self.guide_button(g, Yes, button(right - self.px(2.34), self.px(2.34)), true);
            } else {
                self.guide_button(g, Stop, button(right - self.px(3.65), self.px(3.65)), false);
            }
            return;
        }
        self.guide_button(g, Back, button(edge, self.px(2.31)), false);
        if g.step == Step::Equipment {
            self.guide_button(
                g,
                Retry,
                button(right - self.px(6.08), self.px(2.49)),
                false,
            );
        }
        let action = if g.step == Step::Summary {
            Finish
        } else {
            Next
        };
        self.guide_button(
            g,
            action,
            button(right - self.px(3.36), self.px(3.36)),
            true,
        );
    }

    fn handheld(&mut self, box_: Shape) {
        let p = self.p;
        let (cx, cy) = (box_.x + box_.w / 2., box_.y + box_.h / 2.);
        let s = box_.w / 6.;
        let rect = |x: f32, y: f32, w: f32, h: f32, r: f32| {
            Shape::new(cx + s * x, cy + s * y, s * w, s * h, s * r)
        };
        let circle = |x: f32, y: f32, r: f32| Shape::circle(cx + x * s, cy + y * s, r * s);
        let accent = p.blue;
        let frame = if p.high { p.button } else { 0xff191e2a };
        let edge = if p.high { p.text } else { 0xff67758e };
        let dark = if p.high { p.island } else { 0xff080c13 };
        self.plate(
            box_,
            if p.high {
                p.island
            } else {
                mix(p.inner, p.blue, 20)
            },
        );
        self.c.within(box_.snapped().inset((box_.r * 0.4) as i32));
        if !p.high {
            for (r, alpha) in [(2.18, 13), (1.86, 17), (1.54, 26)] {
                self.c
                    .fill(circle(0., 0., r), mix(p.inner, p.blue, alpha + 21));
            }
        }
        let console = rect(-2.51, -1.06, 5.02, 2.12, 0.41);
        self.c.fill(console.moved(0., 0.105 * s), dark);
        self.c.fill(console, frame);
        self.c.stroke(console, 0.024 * s, edge);
        self.c.fill(rect(-1.78, -1.06, 3.56, 2.12, 0.08), dark);
        let screen = rect(-1.66, -0.945, 3.32, 1.89, 0.08);
        if p.high {
            self.c.stroke(screen, self.hair(), p.text);
            self.icon(icons::GAMEPAD_2, 0.74, cx, cy, accent);
        } else {
            let wallpaper = crate::home::wallpaper(
                screen.w.ceil() as i32,
                screen.h.ceil() as i32,
                Clock {
                    hour: 7,
                    ..Default::default()
                },
                crate::home::Theme::Blue,
            );
            self.c.image(&wallpaper, screen);
            for i in 0..5 {
                self.c.fill(
                    rect(-0.74 + i as f32 * 0.30, 0.58, 0.24, 0.18, 0.086),
                    if i == 2 { accent } else { 0xe9171b28 },
                );
            }
        }
        for (x, y) in [(-2.14, -0.41), (2.14, 0.23)] {
            self.c.fill(circle(x, y, 0.24), dark);
            self.c.stroke(circle(x, y, 0.214), s * 0.028, accent);
            self.c.fill(circle(x, y, 0.157), edge);
            self.c.fill(circle(x, y, 0.125), frame);
        }
        for (w, h) in [(0.42, 0.14), (0.14, 0.42)] {
            self.c
                .fill(rect(-2.14 - w / 2., 0.24 - h / 2., w, h, 0.034), edge);
        }
        for (x, y) in [(0., -0.17), (0.17, 0.), (0., 0.17), (-0.17, 0.)] {
            self.c.fill(
                circle(2.14 + x, -0.44 + y, 0.076),
                if y > 0. { accent } else { edge },
            );
        }
        self.c.fill(rect(1.95, 0.59, 0.38, 0.24, 0.05), edge);
        for x in [-2.27, -2.06] {
            self.c.fill(circle(x, 0.73, 0.060), edge);
        }
        self.c
            .within(Rect::new(0, 0, self.w as i32, self.px(HEIGHT) as i32));
    }

    fn welcome(&mut self, announcement: &mut String) {
        let p = self.p;
        let u = self.u;
        let large = self.w / u > 13.8;
        let mut width = self.w - 2. * EDGE * u;
        if large {
            let illustration = Shape::new(
                self.w - (EDGE + 6.6) * u,
                3.26 * u,
                6.6 * u,
                5.15 * u,
                0.37 * u,
            );
            self.handheld(illustration);
            width -= 7.0 * u;
        }
        for (i, (glyph, name, note)) in [
            (
                icons::MONITOR,
                "Windows y archivos",
                "Copiaremos y borraremos un archivo de prueba de 32 KiB.",
            ),
            (
                icons::GAMEPAD_2,
                "Mando y pantalla",
                "Puedes probar los controles o indicar que ya lo hiciste.",
            ),
            (
                icons::AUDIO_LINES,
                "Voz y Neo",
                "El micrófono solo se activa si eliges probarlo.",
            ),
        ]
        .iter()
        .enumerate()
        {
            let y = (4.01 + i as f32 * 1.79) * u;
            let x = (EDGE + 1.30) * u;
            self.plate(
                Shape::new(EDGE * u, y - 0.50 * u, 1.01 * u, 1.01 * u, 0.30 * u),
                p.inner,
            );
            self.icon(*glyph, 0.51, (EDGE + 0.505) * u, y, p.blue);
            self.text(Semi, 0.36, x, y - 0.37 * u, width - 1.3 * u, p.text, name);
            let lines = wrap(Medium, 0.292 * u, note, width - 1.3 * u, 2);
            for (row, line) in lines.iter().enumerate() {
                self.text(
                    Medium,
                    0.292,
                    x,
                    y + (0.075 + row as f32 * 0.36) * u,
                    width - 1.3 * u,
                    p.dim,
                    line,
                );
            }
            announcement.push_str(&format!(" {name}. {note}"));
        }
    }

    fn assistant_row(
        &mut self,
        cy: f32,
        glyph: char,
        name: &str,
        value: &str,
        check: Check,
        announcement: &mut String,
    ) {
        let p = self.p;
        let u = self.u;
        let x = EDGE * u;
        let wide = self.w / u > 12.;
        let at = if wide { 6.5 } else { 4.9 };
        let left = (EDGE + 0.70) * u;
        let status = self.w - (EDGE + 0.37) * u;
        self.icon(glyph, 0.37, x + 0.25 * u, cy * u, p.blue);
        self.text(
            Semi,
            if wide { 0.33 } else { 0.296 },
            left,
            cy * u,
            at * u - left - 0.11 * u,
            p.text,
            name,
        );
        let max = status - at * u - 0.38 * u;
        let mut size = if wide { 0.305 } else { 0.286 };
        while size > 0.235 && measure(Medium, size * u, value) > max {
            size -= 0.01;
        }
        let lines = wrap(Medium, size * u, value, max, 2);
        for (i, line) in lines.iter().enumerate() {
            let dy = if lines.len() == 1 {
                0.
            } else {
                (i as f32 - 0.5) * 0.32
            };
            self.text(Medium, size, at * u, (cy + dy) * u, max, p.dim, line);
        }
        let active = matches!(check, Check::Passed | Check::Reported);
        let ink = if active {
            p.blue
        } else if check == Check::Attention {
            p.text
        } else {
            p.dim
        };
        self.icon(icon_status(check), 0.38, status, cy * u, ink);
        announcement.push_str(&format!(" {name}. {value}."));
    }

    fn equipment_rows(&mut self, g: &Guide, announcement: &mut String) {
        let d = g.equipment().unwrap_or_default();
        let marks = g.checks();
        let wait = if g.scan == Scan::Running {
            "Comprobando…"
        } else {
            "Sin lectura"
        };
        let version = d.build.map_or_else(
            || "Comprueba tu edición de Windows".into(),
            |n| format!("Windows 11 Pro · {n}"),
        );
        let explorer = if d.explorer {
            "Explorer activo"
        } else if g.devices.rehearsal {
            "Sal del ensayo y repite"
        } else {
            "Revisa el escritorio de Windows"
        };
        let disk = match (d.local_copy, d.free) {
            (true, Some(n)) => format!("Copia correcta · {} libres", crate::files::size_text(n)),
            (true, None) => "Copia correcta · Sin medida".into(),
            _ => "Revisa permisos y espacio".into(),
        };
        let rows = [
            (icons::MONITOR, "Sistema", &*version),
            (
                icons::LAYERS,
                "Paquete",
                if d.package {
                    "11 archivos verificados"
                } else {
                    "Revisa la copia original"
                },
            ),
            (icons::APP_WINDOW, "Escritorio", explorer),
            (icons::POWER, "Inicio de sesión", startup_label(d.startup)),
            (icons::KEYBOARD, "Atajos", keys(g)),
            (icons::FOLDER, "Almacenamiento", &*disk),
        ];
        for (i, (icon, title, value)) in rows.into_iter().enumerate() {
            let cy = 3.68 + i as f32 * 0.886;
            let ready = matches!(g.scan, Scan::Ready(_));
            let state = if !ready {
                Check::Pending
            } else if marks[i] {
                Check::Passed
            } else {
                Check::Attention
            };
            self.assistant_row(
                cy,
                icon,
                title,
                if ready { value } else { wait },
                state,
                announcement,
            );
            if i < 5 {
                self.divider(cy + 0.446);
            }
        }
    }

    fn divider(&mut self, at: f32) {
        self.c.fill(
            Shape::new(
                EDGE * self.u,
                at * self.u,
                self.w - 2. * EDGE * self.u,
                self.hair(),
                0.,
            ),
            self.p.line,
        );
    }

    fn pair_buttons(&mut self, g: &Guide, commands: [Command; 2]) {
        let w = (self.w - self.u * (EDGE * 2. + 0.20)) / 2.;
        for (i, c) in commands.into_iter().enumerate() {
            let area = Shape::new(
                EDGE * self.u + (w + self.u * 0.20) * i as f32,
                7.36 * self.u,
                w,
                1.08 * self.u,
                self.u * 0.3,
            );
            self.guide_button(g, c, area, false);
        }
    }

    fn controls_rows(&mut self, g: &Guide, announcement: &mut String) {
        let p = self.p;
        let u = self.u;
        let pad = if g.devices.controller_disabled {
            "Desactivado en el panel".to_owned()
        } else if g.pad() == Check::Reported {
            result(Check::Reported).to_owned()
        } else if let Some(slot) = g.devices.pad {
            format!(
                "Mando {} · {}/24 controles",
                slot + 1,
                g.practice.diagnostic.count()
            )
        } else {
            "Acopla los mandos y apaga FPS".into()
        };
        let touch = if g.touch() == Check::Reported {
            result(Check::Reported).to_owned()
        } else if g.devices.touch.is_some() || g.practice.contacts != 0 {
            format!("{}/10 zonas con el dedo", g.practice.contacts.count_ones())
        } else {
            "Sin detección táctil".into()
        };
        for (i, (glyph, name, status, detail)) in [
            (icons::GAMEPAD_2, "Mando", g.pad(), pad),
            (icons::HAND, "Pantalla táctil", g.touch(), touch),
        ]
        .into_iter()
        .enumerate()
        {
            let w = (self.w - u * (2. * EDGE + 0.20)) / 2.;
            let x = EDGE * u + i as f32 * (w + 0.2 * u);
            let area = Shape::new(x, 3.33 * u, w, 3.1 * u, 0.36 * u);
            self.plate(area, p.inner);
            self.icon(glyph, 0.64, x + 0.67 * u, 4.04 * u, p.blue);
            self.icon(icon_status(status), 0.38, x + w - 0.58 * u, 4.04 * u, p.dim);
            self.text(
                Semi,
                0.395,
                x + 0.32 * u,
                4.92 * u,
                w - 0.56 * u,
                p.text,
                name,
            );
            let lines = wrap(Medium, 0.296 * u, &detail, w - 0.58 * u, 2);
            for (j, line) in lines.iter().enumerate() {
                self.text(
                    Medium,
                    0.296,
                    x + 0.32 * u,
                    (5.52 + j as f32 * 0.36) * u,
                    w - 0.58 * u,
                    p.dim,
                    line,
                );
            }
            announcement.push_str(&format!(" {name}. {detail}."));
        }
        let hint = "En Práctica, mantén B o toca Salir para volver aquí.";
        self.text(
            Medium,
            0.283,
            EDGE * u,
            6.91 * u,
            self.w - EDGE * 2. * u,
            p.dim,
            hint,
        );
        announcement.push_str(&format!(" {hint}"));
        self.pair_buttons(g, [Command::TryControls, Command::Remember]);
    }

    fn audio_rows(&mut self, g: &Guide, announcement: &mut String) {
        let u = self.u;
        let p = self.p;
        let d = g.equipment().unwrap_or_default();
        let wide = self.w / u > 12.;
        if g.sound != Sound::Idle {
            let (glyph, text) = match g.sound {
                Sound::Linking => (
                    icons::WIFI,
                    "Comprobando el acceso privado al Mac mini".into(),
                ),
                Sound::Speaking => (
                    icons::VOLUME_2,
                    "«La salida de sonido de Legion Panel está lista»".into(),
                ),
                Sound::Heard => (
                    icons::VOLUME_2,
                    "Marca Sí solo si la has oído correctamente.".into(),
                ),
                Sound::Listening if g.seconds == 0 => {
                    (icons::AUDIO_LINES, "Preparando el micrófono…".into())
                }
                Sound::Listening => (icons::AUDIO_LINES, format!("Escuchando · {} s", g.seconds)),
                Sound::Review => (icons::AUDIO_LINES, format!("«{}»", g.phrase)),
                Sound::Idle => unreachable!(),
            };
            self.plate(
                Shape::new(
                    EDGE * u,
                    3.3 * u,
                    self.w - 2. * EDGE * u,
                    5.08 * u,
                    0.36 * u,
                ),
                p.inner,
            );
            self.icon(glyph, 0.84, self.w / 2., 4.22 * u, p.blue);
            let w = self.w - (2. * EDGE + 0.68) * u;
            if g.sound == Sound::Review {
                let (lines, size, spacing) = trial_lines(&text, u, w);
                let top = 6.38 * u - (lines.len() as f32 - 1.) * spacing / 2.;
                for (i, line) in lines.iter().enumerate() {
                    self.middle(
                        Medium,
                        size,
                        self.w / 2.,
                        top + i as f32 * spacing,
                        w,
                        p.text,
                        line,
                    );
                }
                return;
            }
            let size = if wide { 0.39 } else { 0.32 };
            let lines = wrap(Semi, size * u, &text, w, 6);
            let dy = if wide { 0.50 } else { 0.435 };
            for (i, line) in lines.iter().enumerate() {
                let at = 6.38 + (i as f32 - (lines.len() as f32 - 1.) / 2.) * dy;
                self.middle(Semi, size, self.w / 2., at * u, w, p.text, line);
            }
            announcement.push_str(&format!(" {text}."));
            return;
        }
        let mic = match g.microphone {
            Check::Passed => "Frase confirmada",
            Check::Attention => g
                .mic_error
                .map_or("Frase incorrecta. Repite la prueba.", |e| e.label()),
            _ => device(d.microphone),
        };
        let out = match g.speaker {
            Check::Passed => "Muestra escuchada",
            Check::Attention => "Revisa el volumen y la salida de audio.",
            _ => device(d.speaker),
        };
        let link = match g.link {
            Some(Ok(())) => "Acceso al mini verificado",
            Some(Err(crate::neo::Issue::Network)) => "Comprueba Tailscale y el mini.",
            Some(Err(crate::neo::Issue::Rejected)) => "El mini no aceptó el vínculo.",
            Some(Err(crate::neo::Issue::Unpaired)) => "Falta vincular la Legion.",
            Some(Err(crate::neo::Issue::Unavailable)) => "Revisa Node en Windows.",
            Some(Err(_)) => "Sin respuesta verificable del mini.",
            None if g.equipment().is_none() => "Sin comprobar",
            None if !d.runtime => "Falta Node en Windows.",
            None if d.paired => "Vinculado · Conexión sin probar",
            None => "Falta vincular la Legion.",
        };
        for (i, (icon, title, note, c)) in [
            (icons::AUDIO_LINES, "Micrófono", mic, Command::Listen),
            (icons::VOLUME_2, "Salida de audio", out, Command::Play),
            (icons::WIFI, "Neo en el Mac mini", link, Command::Link),
        ]
        .into_iter()
        .enumerate()
        {
            let cy = 4.0 + 1.79 * i as f32;
            let begin = if wide { 1.6 } else { 1.19 };
            let button = if wide { 4.0 } else { 3.28 };
            let room = self.w - (begin + EDGE + button + 0.19) * u;
            self.icon(
                icon,
                if wide { 0.50 } else { 0.36 },
                if wide { 0.95 * u } else { 0.75 * u },
                cy * u,
                p.blue,
            );
            self.text(
                Semi,
                if wide { 0.35 } else { 0.32 },
                begin * u,
                (cy - 0.33) * u,
                room,
                p.text,
                title,
            );
            let size = if wide { 0.302 } else { 0.27 };
            for (j, line) in wrap(Medium, size * u, note, room, 2).iter().enumerate() {
                self.text(
                    Medium,
                    size,
                    begin * u,
                    (cy + 0.13 + j as f32 * 0.332) * u,
                    room,
                    p.dim,
                    line,
                );
            }
            let area = Shape::new(
                self.w - (EDGE + button) * u,
                (cy - 0.5) * u,
                button * u,
                u,
                0.3 * u,
            );
            self.guide_button(g, c, area, false);
            announcement.push_str(&format!(" {title}. {note}."));
            if i < 2 {
                self.divider(cy + 0.91);
            }
        }
    }

    fn summary_rows(&mut self, g: &Guide, announcement: &mut String) {
        let automatic = if g.automatic_count() == 6 {
            Check::Passed
        } else {
            Check::Attention
        };
        self.assistant_row(
            3.55,
            icons::MONITOR,
            "Equipo",
            &format!("{}/6 comprobaciones", g.automatic_count()),
            automatic,
            announcement,
        );
        let proof = |count: u32, total: u32, s| match s {
            Check::Passed => format!("{count}/{total} ahora"),
            Check::Reported => result(Check::Reported).into(),
            _ if count > 0 => format!("{count}/{total} ahora"),
            _ => result(Check::Pending).into(),
        };
        self.assistant_row(
            4.29,
            icons::GAMEPAD_2,
            "Mando",
            &proof(g.practice.diagnostic.count(), 24, g.pad()),
            g.pad(),
            announcement,
        );
        self.assistant_row(
            5.03,
            icons::HAND,
            "Tacto",
            &proof(g.practice.contacts.count_ones(), 10, g.touch()),
            g.touch(),
            announcement,
        );
        let (sound, audio) = match (g.microphone, g.speaker) {
            (Check::Passed, Check::Passed) => ("Ambos confirmados", Check::Passed),
            (Check::Attention, Check::Attention) => ("Revisa ambos dispositivos", Check::Attention),
            (Check::Attention, Check::Passed) => {
                ("Revisa el micro · Salida correcta", Check::Attention)
            }
            (Check::Passed, Check::Attention) => {
                ("Micro correcto · Revisa la salida", Check::Attention)
            }
            (Check::Attention, _) => ("Revisa el micro · Salida pendiente", Check::Attention),
            (_, Check::Attention) => ("Micro pendiente · Revisa la salida", Check::Attention),
            (Check::Passed, _) => ("Micro correcto · Salida pendiente", Check::Pending),
            (_, Check::Passed) => ("Micro pendiente · Salida correcta", Check::Pending),
            _ => ("Sin probar", Check::Pending),
        };
        self.assistant_row(
            5.77,
            icons::VOLUME_2,
            "Micro y salida",
            sound,
            audio,
            announcement,
        );
        let (note, link) = match g.link {
            Some(Ok(())) => ("Conexión verificada", Check::Passed),
            Some(Err(_)) => ("Revisar el enlace", Check::Attention),
            None => ("Sin probar", Check::Pending),
        };
        self.assistant_row(6.51, icons::WIFI, "Neo", note, link, announcement);
        self.pair_buttons(g, [Command::Appearance, Command::Files]);
    }

    fn assistant(&mut self, g: &Guide, announcement: &mut String) {
        self.step_header(g, announcement);
        match g.step {
            Step::Welcome => self.welcome(announcement),
            Step::Equipment => self.equipment_rows(g, announcement),
            Step::Controls => self.controls_rows(g, announcement),
            Step::Sound => self.audio_rows(g, announcement),
            Step::Summary => self.summary_rows(g, announcement),
        }
        self.step_footer(g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        input::Action,
        onboarding::{Equipment, Guide},
    };

    #[test]
    fn local_review_shows_the_whole_phrase_but_never_exposes_it_to_target_names_or_announcements() {
        let mut g = Guide::default();
        g.command(Command::Check);
        g.scanned(Some(Equipment {
            package: true,
            ..Default::default()
        }));
        g.command(Command::Next);
        g.command(Command::Next);
        for phrase in [
            "W".repeat(120),
            "WÉ WÁ ".repeat(20),
            "Hola, ¿puedes oírme?".into(),
        ] {
            g.command(Command::Listen);
            g.heard(Ok(phrase.clone()));
            assert_eq!(g.sound, Sound::Review);
            let text = format!("«{phrase}»");
            for (w, h) in [(320, 240), (720, 1280), (1280, 800), (1600, 2560)] {
                let frame = g.frame(DARK, w, h);
                let u = frame.unit as f32;
                let width = ((w as f32 - 0.8 * u).min(WIDTH * u) - (2. * EDGE + 0.68) * u).floor();
                let (lines, size, spacing) = trial_lines(&text, u, width);
                assert_eq!(lines.concat(), text);
                assert!(lines.len() as f32 * spacing <= 2.95 * u);
                assert!(lines.iter().all(|l| fit(Medium, size * u, l, width) == *l));
                assert!(frame.targets.iter().all(|t| !t.name.contains(&phrase)));
                assert!(!frame.announcement.unwrap().1.contains(&phrase));
            }
            g.act(Action::Back);
            assert!(g.phrase.is_empty());
        }
    }
}
