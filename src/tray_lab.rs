//! A standalone test executable. No entry point in the desktop supervisor or
//! the normal panel creates a tray host.
use legion_panel::{
    canvas::{self, Face, Image, Shape},
    icons,
};
use std::{io::Write, process::ExitCode};
use tray_host::{Owner, Receiver, Reply, Report};
mod tray_host;
#[cfg(any(windows, test))]
mod tray_image;
#[cfg(windows)]
mod tray_native;
#[cfg(windows)]
mod tray_sender;
mod tray_wire;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Simulate,
    Check,
    Watch,
    Observe,
}

fn options(args: &[String]) -> Option<(Mode, bool)> {
    let (cmd, rest) = args.split_first()?;
    let mode = match cmd.as_str() {
        "simular" => Mode::Simulate,
        "comprobar" => Mode::Check,
        "ver" => Mode::Watch,
        "observar" => Mode::Observe,
        _ => return None,
    };
    match rest {
        [] => Some((mode, false)),
        [s] if s == "--vista" && mode != Mode::Observe => Some((mode, true)),
        _ => None,
    }
}

// Reproduce the seven messages offline. No native calls or actual handles.
// Layout is written independently from the decoder so offsets are testable.
fn packets() -> Vec<Vec<u8>> {
    let mut list = Vec::new();
    for (op, id, flags, icon, text) in [
        (0, 7, 7, 1, "Notas"),
        (4, 7, 0, 0, ""),
        (0, 8, 46, 2, "Reloj"),
        (1, 8, 44, 0, "Temporizador"),
        (1, 7, 6, 3, "Notas nuevas"),
        (2, 8, 32, 0, ""),
        (2, 7, 0, 0, ""),
    ] {
        let mut bytes = vec![0; 1484];
        let mut put = |at: usize, n: u32| bytes[at..at + 4].copy_from_slice(&n.to_le_bytes());
        put(0, 0x34753423);
        put(4, op);
        put(8, 956);
        put(12, 4242);
        put(16, id);
        put(20, flags);
        put(24, 0x8000 + 37);
        put(28, icon);
        if id == 8 {
            put(944, 0x899bd09a);
            put(288, u32::from(op == 0));
            put(292, 1);
        }
        if op == 4 {
            put(808, 4);
        }
        for (pair, ch) in bytes[32..288]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(text.encode_utf16())
        {
            pair.copy_from_slice(&ch.to_le_bytes());
        }
        list.push(bytes);
    }
    list
}

fn artwork(index: u32) -> Option<Image> {
    let (glyph, color) = match index {
        1 => (icons::APP_WINDOW, 0xff70_b6ff),
        2 => (icons::CLOCK, 0xff94_eaca),
        3 => (icons::FOLDER, 0xfffe_c269),
        _ => return None,
    };
    let mut image = Image::new(48, 48, 0);
    let mut c = image.canvas();
    c.fill(Shape::new(0., 0., 48., 48., 13.), color);
    c.icon(glyph, 28., 24., 24., 0xff14_2031);
    Some(image)
}

fn replay(mut observe: impl FnMut(&Receiver)) -> Option<Report> {
    let owner = Owner {
        pid: 12,
        tid: 34,
        hwnd: 4242,
    };
    let mut trial = Receiver::default();
    for (n, packet) in packets().iter().enumerate() {
        trial.book.prune(|now| now == owner);
        let expected = if n == 4 {
            Reply::SelectFixture
        } else {
            Reply::Accept
        };
        if trial.receive(owner, 1, packet, true, artwork) != expected {
            return None;
        }
        observe(&trial);
    }
    trial.report.complete().then_some(trial.report)
}

fn simulate() -> Option<Report> {
    replay(|_| {})
}

fn transition(from: &Image, to: &Image, ms: u128) -> Image {
    if ms >= 160 {
        return to.clone();
    }
    let remaining = 1. - ms as f32 / 160.;
    let weight = (256. * (1. - remaining.powi(3))).round() as u32;
    let mut scene = from.clone();
    for (a, b) in scene.px.iter_mut().zip(&to.px) {
        if *a != *b {
            *a = canvas::mix(*a, *b, weight);
        }
    }
    scene
}

/// Feed the same read-only UI to a local video encoder on the build Mac.
#[cfg(not(windows))]
fn demo_frames() -> Result<(), u8> {
    use std::io::IsTerminal;
    let mut out = std::io::stdout().lock();
    if out.is_terminal() {
        return Err(64);
    }
    let mut scenes = vec![live(&[], Some(0))];
    replay(|trial| scenes.push(live(&trial.book.pixels(), Some(trial.report.step)))).ok_or(1u8)?;
    for (step, scene) in scenes.iter().enumerate() {
        let previous = &scenes[step.saturating_sub(1)];
        let mut pixels = Vec::new();
        for i in 0..60 {
            if i <= 10 {
                let picture = transition(previous, scene, i * 1000 / 60);
                pixels.clear();
                pixels.extend(picture.px.into_iter().flat_map(u32::to_le_bytes));
            }
            out.write_all(&pixels).map_err(|_| 74u8)?;
        }
    }
    Ok(())
}

// Two owned images from the fixture, frozen just before NIM_DELETE. Never
// save third-party icons, tooltips, paths, identifiers or a screen capture.
fn gallery(report: &Report, simulation: bool) -> Image {
    let mut out = Image::new(800, 454, 0xff0d_121e);
    let mut c = out.canvas();
    let ink = 0xfff2_f6ff;
    let dim = 0xffad_b9cd;
    let cyan = 0xff7c_d8ff;
    let mint = 0xff87_e5bd;
    c.icon(icons::PANEL_BOTTOM, 28., 53., 50., cyan);
    c.text(Face::Semi, 20., 80., 50., cyan, "Legion Panel");
    c.text(
        Face::Medium,
        18.,
        511.,
        50.,
        dim,
        if simulation {
            "Simulación sin Windows"
        } else {
            "Prueba en Windows"
        },
    );
    c.text(Face::Display, 38., 38., 107., ink, "Bandeja sin Explorer");
    for (n, (name, image)) in report.picture.iter().take(2).enumerate() {
        let top = 159. + 95. * n as f32;
        c.fill(Shape::new(36., top, 728., 87., 20.), 0xff1a_2334);
        c.image(image, Shape::new(58., top + 19., 48., 48., 0.));
        c.text(Face::Semi, 24., 128., top + 43., ink, name);
        c.text(
            Face::Medium,
            18.,
            526.,
            top + 43.,
            dim,
            if n == 0 {
                "Imagen actualizada"
            } else {
                "De oculto a visible"
            },
        );
    }
    c.fill(Shape::circle(52., 392., 16.), 0xff1d_4039);
    c.icon(icons::CHECK, 20., 52., 392., mint);
    c.text(Face::Semi, 20., 82., 392., mint, "7 mensajes aceptados");
    c.text(
        Face::Medium,
        19.,
        364.,
        392.,
        dim,
        "Los dos iconos se retiraron al salir.",
    );
    out
}

fn bitmap(image: Image) -> Vec<u8> {
    // 32-bit top-down BI_RGB. Width and height are fixed by gallery().
    let mut data = vec![0; 54];
    data[..2].copy_from_slice(b"BM");
    for (at, value) in [
        (2, 54 + image.px.len() as i32 * 4),
        (10, 54),
        (14, 40),
        (18, image.w as i32),
        (22, -(image.h as i32)),
        (26, 0x00200001),
    ] {
        data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    data.extend(image.px.into_iter().flat_map(u32::to_le_bytes));
    data
}

fn run() -> Result<(), u8> {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|s| s.into_string().map_err(|_| 64u8))
        .collect::<Result<_, _>>()?;
    #[cfg(windows)]
    if let [command, desk, owner] = args.as_slice()
        && matches!(command.as_str(), "--emisor" | "--emisor-visual")
    {
        return tray_native::sender(
            desk,
            owner.parse().map_err(|_| 64u8)?,
            command == "--emisor-visual",
        );
    }
    #[cfg(not(windows))]
    if args == ["simular", "--fotogramas"] {
        return demo_frames();
    }
    let (mode, save) = options(&args).ok_or(64u8)?;
    let simulated = mode == Mode::Simulate;
    let report = if simulated {
        println!("Simulación local con datos ficticios. Sin llamadas a Windows.");
        simulate().ok_or(1u8)?
    } else {
        #[cfg(not(windows))]
        return Err(11);
        #[cfg(windows)]
        tray_native::run(mode)?
    };
    println!(
        "Mensajes aceptados {} · rechazados {} · máximo visible {}",
        report.accepted, report.rejected, report.peak
    );
    if mode == Mode::Observe {
        return if report.peak > 0 && report.rejected == 0 {
            Ok(())
        } else {
            Err(1)
        };
    }
    if !report.complete() {
        return Err(1);
    }
    if save {
        let file = if simulated {
            "Bandeja-simulada.bmp"
        } else {
            "Bandeja-Windows.bmp"
        };
        let mut out = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(file)
            .map_err(|_| 74u8)?;
        out.write_all(&bitmap(gallery(&report, simulated)))
            .and_then(|_| out.sync_all())
            .map_err(|_| 74u8)?;
        println!("Vista de los dos iconos de prueba guardada en {file}.");
    }
    println!("Dos altas, versión 4, dos cambios y dos bajas. Una selección de prueba.");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => {
            eprintln!(
                "{}",
                match code {
                    10 => "Se requiere una sesión normal desbloqueada, sin elevación y sin Cometa.",
                    11 => "La prueba nativa requiere Windows y Explorer en el escritorio habitual.",
                    12 => "No se pudo confirmar el aislamiento o la limpieza de la prueba.",
                    64 => "Uso de Bandeja.exe  ver|comprobar|simular [--vista]  u  observar",
                    74 =>
                        "No se pudo crear la vista. Comprueba si ya existe un archivo con ese nombre.",
                    _ =>
                        "Prueba incompleta o incompatibilidad del protocolo. No se ha verificado el soporte.",
                }
            );
            code.into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_modes_and_only_our_own_images_can_be_exported() {
        for arg in ["observar", "simular", "comprobar", "ver"] {
            assert!(options(&[arg.into()]).is_some());
            assert_eq!(
                options(&[arg.into(), "--vista".into()]).is_some(),
                arg != "observar"
            );
            assert!(options(&[arg.into(), "otra.exe".into()]).is_none());
        }
        assert!(options(&[]).is_none());
        assert!(options(&["--emisor".into()]).is_none());
    }

    #[test]
    fn round_trip_produces_independent_snapshots_after_removal() {
        let report = simulate().unwrap();
        assert_eq!(report.picture[0].1, artwork(3).unwrap());
        assert_eq!(report.picture[1].1, artwork(2).unwrap());
        let pic = bitmap(gallery(&report, true));
        assert_eq!(pic.len(), 54 + 800 * 454 * 4);
        assert!(pic.starts_with(b"BM"));
    }
}

/// Live, read-only view. Only pixels and a count leave the test desktop.
/// The 8×8 grid covers the entire bounded book without paging or scrolling.
fn live(icons: &[Image], step: Option<usize>) -> Image {
    let mut image = Image::new(552, 612, 0xff0d_121e);
    let mut c = image.canvas();
    c.text(
        Face::Display,
        28.,
        24.,
        38.,
        0xfff2_f6ff,
        "Bandeja de prueba",
    );
    c.text(
        Face::Medium,
        17.,
        24.,
        73.,
        0xffad_b9cd,
        if !cfg!(windows) {
            "Simulación   ·   Datos ficticios"
        } else if step.is_some() {
            "Dos iconos de prueba   ·   Sin Explorer"
        } else {
            "Escritorio temporal   ·   Solo lectura"
        },
    );
    c.fill(Shape::new(459., 21., 68., 34., 17.), 0xff1a_3549);
    c.centered(
        Face::Semi,
        18.,
        493.,
        38.,
        0xff7c_d8ff,
        &icons.len().to_string(),
    );
    if let Some(step) = step {
        let steps = [
            "Añadir el primer icono",
            "Activar las respuestas de la versión 4",
            "Registrar el segundo icono oculto",
            "Mostrar el segundo icono",
            "Cambiar la imagen y probar la selección",
            "Retirar el segundo icono",
            "Retirar el primer icono",
        ];
        c.fill(Shape::new(22., 105., 508., 91., 19.), 0xff1a_2334);
        for (i, picture) in icons.iter().take(2).enumerate() {
            c.image(
                picture,
                Shape::new(48. + 73. * i as f32, 126., 48., 48., 0.),
            );
        }
        if icons.is_empty() {
            c.icon(icons::PANEL_BOTTOM, 30., 64., 150., 0xff87_9db2);
            c.text(Face::Medium, 18., 104., 150., 0xffad_b9cd, "Bandeja vacía");
        }
        for (i, label) in steps.iter().enumerate() {
            let y = 245. + 52. * (i as f32);
            let done = i < step;
            let active = i + 1 == step;
            let ink = if active { 0xfff2_f6ff } else { 0xffad_b9cd };
            if active {
                c.fill(Shape::new(22., y - 24., 508., 48., 15.), 0xff1c_2e3e);
            }
            if done {
                c.fill(Shape::circle(49., y, 14.), 0xff1d_4039);
                c.icon(icons::CHECK, 17., 49., y, 0xff87_e5bd);
            } else {
                c.stroke(Shape::circle(49., y, 13.), 1.4, 0xff49_5e76);
            }
            c.text(
                if active { Face::Semi } else { Face::Medium },
                19.,
                82.,
                y,
                ink,
                label,
            );
        }
        return image;
    }
    if icons.is_empty() {
        c.icon(icons::PANEL_BOTTOM, 56., 276., 270., 0xff7c_d8ff);
        c.centered(Face::Semi, 22., 276., 337., 0xfff2_f6ff, "Esperando iconos");
        c.centered(
            Face::Medium,
            16.,
            276.,
            374.,
            0xffad_b9cd,
            "Solo aparecerán los de clientes de prueba.",
        );
    }
    for (n, item) in icons.iter().take(64).enumerate() {
        let x = 24. + 64. * (n % 8) as f32;
        let y = 99. + 62. * (n / 8) as f32;
        c.fill(Shape::new(x, y, 56., 56., 14.), 0xff1a_2334);
        c.image(item, Shape::new(x + 6., y + 6., 44., 44., 0.));
    }
    image
}

#[test]
fn all_steps_have_distinct_frames_and_settle_without_a_residual_icon() {
    let mut previous = live(&[], Some(0));
    let endpoint = replay(|trial| {
        let next = live(&trial.book.pixels(), Some(trial.report.step));
        assert!(previous != next);
        assert!(transition(&previous, &next, 0) == previous);
        let middle = transition(&previous, &next, 65);
        assert!(middle != previous && middle != next);
        assert!(transition(&previous, &next, 160) == next);
        previous = next;
    })
    .unwrap();
    assert!(endpoint.complete());
    assert!(previous == live(&[], Some(7)));
}

#[test]
fn live_monitor_covers_the_last_slot_and_leaves_no_ghost_after_exit() {
    let empty = live(&[], None);
    let icons = vec![artwork(2).unwrap(); 64];
    let full = live(&icons, None);
    for i in 0..64 {
        let center = (99 + 28 + 62 * (i / 8)) * full.w + (24 + 28 + 64 * (i % 8));
        assert_ne!(empty.px[center], full.px[center]);
    }
    assert!(live(&[], None) == empty);
}
