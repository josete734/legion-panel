//! Renders the panel on the Mac with the code the console runs.
//! cargo run --release --example preview -- <material> <output> [film | part of a name]
//! cargo run --release --example preview -- --gallery <output> [icon directory] (stills only)
//! cargo run --release --example preview -- --demo <output> [icon directory]  (no material required)
#[cfg(windows)]
fn main() {}

#[cfg(not(windows))]
fn main() {
    let mut args = std::env::args_os().skip(1).map(std::path::PathBuf::from);
    let (Some(from), Some(to)) = (args.next(), args.next()) else {
        eprintln!(
            "preview <material> <output> [film | part of a name]\npreview --demo <output> [icon directory]\npreview --gallery <output> [icon directory]"
        );
        std::process::exit(2);
    };
    std::fs::create_dir_all(&to).unwrap();
    if from == std::path::Path::new("--workspace") {
        return mac::workspace(&to);
    }
    if from == std::path::Path::new("--onboarding") {
        return mac::onboarding(&to);
    }
    if from == std::path::Path::new("--gallery") {
        return mac::gallery(&to, args.next().as_deref());
    }
    if from == std::path::Path::new("--demo") {
        return mac::demo(&to, args.next().as_deref());
    }
    let set = mac::Set::load(&from);
    let only = args.next().map(|s| s.to_string_lossy().into_owned());
    match only.as_deref() {
        Some("film") => set.film(&to.join("panel.mp4")),
        only => set.stills(&to, only.unwrap_or_default()),
    }
}

#[cfg(not(windows))]
mod mac {
    use legion_panel::{
        canvas::{Canvas, Image, Shape},
        desktop::Window,
        home,
        input::{Action, Sample},
        launch::{self, FavoriteEditor},
        layout::Rect,
        media::{Controls, Playback, Playing, Timeline},
        panel::{Effect, Page},
        practice::{Practice, Tab},
        stage::{Desk, Ground, Stage},
        ui::{self, Clock, Frame, Game, Look, Pad, Palette, Song, State},
    };
    use std::{
        io::Write,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        rc::Rc,
        sync::Arc,
    };

    const SECOND: i64 = 10_000_000;

    pub struct Set {
        from: PathBuf,
        desks: Vec<Image>,
        thumbs: Vec<Image>,
        covers: Vec<Arc<Image>>,
    }

    fn read(path: &Path, w: usize, h: usize) -> Image {
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(bytes.len(), w * h * 4);
        let (px, _) = bytes.as_chunks::<4>();
        let px = px.iter().map(|&b| u32::from_le_bytes(b)).collect();
        Image { w, h, px }
    }

    fn ffmpeg(size: (i32, i32), rate: u32, to: &Path, extra: &[&str]) -> std::process::Child {
        Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "bgra"])
            .args([
                "-s",
                &format!("{}x{}", size.0, size.1),
                "-r",
                &rate.to_string(),
            ])
            .args(["-i", "-"])
            .args(extra)
            .arg(to)
            .stdin(Stdio::piped())
            .spawn()
            .expect("ffmpeg")
    }

    fn send(out: &mut std::process::Child, img: &Image) {
        let bytes: Vec<u8> = img.px.iter().flat_map(|p| p.to_le_bytes()).collect();
        out.stdin.as_mut().unwrap().write_all(&bytes).unwrap();
    }

    // Independent of Set: the public demo never opens a capture or an app.
    const SIZE: (i32, i32) = (1920, 1200);
    const FPS: u32 = 60;

    // Original sample icons for a redistributable demo. Real installations
    // use Windows icons and never call this renderer.
    fn demo_icon(glyph: char, top: u32, bottom: u32) -> Image {
        use legion_panel::{canvas::mix, icons};
        let mut img = Image::new(192, 192, 0);
        let mut c = img.canvas();
        let tile = Shape::new(4., 4., 184., 184., 46.);
        c.fill(tile, top);
        for y in 4..188 {
            let weight = ((y - 4) * 255 / 183) as u32;
            for x in 4..188 {
                let value = &mut c.row(y, x, x + 1)[0];
                if *value >> 24 == 255 {
                    *value = mix(top, bottom, weight);
                }
            }
        }
        let white = 0xfffe_ffff;
        match glyph {
            icons::PENCIL => {
                c.fill(Shape::new(4., 4., 184., 84., 46.), 0xffff_c53e);
                c.fill(Shape::new(4., 47., 184., 40., 0.), 0xffff_ba29);
                c.fill(Shape::new(4., 59., 184., 32., 0.), white);
                for i in 0..4 {
                    c.fill(
                        Shape::new(22., 79. + i as f32 * 25., 148., 3., 1.),
                        0xffb3_c4d0,
                    );
                }
                c.fill(Shape::new(45., 59., 3., 121., 1.), 0xffec_9c99);
            }
            icons::CLOCK => {
                c.fill(Shape::circle(96., 96., 79.), white);
                for i in 0..12 {
                    let a = i as f32 * std::f32::consts::TAU / 12.;
                    c.fill(
                        Shape::circle(
                            96. + a.cos() * 65.,
                            96. + a.sin() * 65.,
                            if i % 3 == 0 { 4. } else { 2. },
                        ),
                        0xff29_3953,
                    );
                }
                for (angle, length, radius, color) in [
                    (-2.44f32, 36, 5., 0xff14_253f),
                    (-0.88, 52, 4., 0xff14_253f),
                    (1.72, 57, 1.8, 0xffef_671e),
                ] {
                    for d in 0..=length {
                        c.fill(
                            Shape::circle(
                                96. + angle.cos() * d as f32,
                                96. + angle.sin() * d as f32,
                                radius,
                            ),
                            color,
                        );
                    }
                }
                c.fill(Shape::circle(96., 96., 6.), 0xffff_802e);
            }
            icons::FOLDER => {
                c.fill(Shape::new(20., 43., 71., 40., 12.), 0xfff3_9420);
                c.fill(Shape::new(20., 57., 152., 85., 13.), 0xfff3_9420);
                c.fill(Shape::new(29., 67., 134., 75., 8.), white);
                c.fill(Shape::new(19., 79., 154., 74., 12.), 0xffff_d76c);
                c.fill(Shape::new(36., 97., 54., 7., 3.), 0xffca_7d22);
            }
            icons::IMAGE => {
                c.fill(Shape::circle(130., 55., 24.), 0xffff_df82);
                for x in 15..177 {
                    let hill = (105. + 19. * ((x as f32 - 85.) / 27.).sin()).round();
                    let rise = (135. + 14. * ((x as f32 - 10.) / 29.).sin()).round();
                    for (edge, tone) in [(hill, 0xff6e_d6aa), (rise, 0xff24_928d)] {
                        c.within(Rect::new(x, edge as i32, 1, 190));
                        c.fill(tile, tone);
                    }
                }
                c.within(Rect::new(0, 0, 192, 192));
            }
            icons::TERMINAL => {
                c.fill(Shape::new(20., 29., 152., 134., 18.), 0xff0a_1726);
                for (i, color) in [0xffed_8163, 0xffff_cf51, 0xff6c_d9a5]
                    .into_iter()
                    .enumerate()
                {
                    c.fill(Shape::circle(36. + i as f32 * 15., 44., 4.7), color);
                }
                c.icon(glyph, 96., 94., 99., 0xff97_f3d3);
            }
            icons::SUN => {
                c.fill(Shape::circle(96., 91., 39.), 0xffff_f1ad);
                c.icon(glyph, 132., 96., 91., 0xffff_e19b);
                for (x, y, r) in [(91., 139., 17.), (117., 128., 28.), (145., 138., 18.)] {
                    c.fill(Shape::circle(x, y, r), white);
                }
                c.fill(Shape::new(90., 138., 56., 18., 0.), white);
            }
            _ => c.icon(glyph, 112., 96., 96., white),
        }
        c.stroke(tile, 2., 0x4cff_ffff);
        img
    }

    fn demo_state(from: Option<&Path>) -> State {
        use legion_panel::icons;
        let apps = [
            ("Notas", icons::PENCIL, 0xffff_ffff, 0xffea_f2fa),
            ("Galería", icons::IMAGE, 0xff3d_90f5, 0xffbf_eaff),
            ("Terminal", icons::TERMINAL, 0xff5d_718a, 0xff1a_2536),
            ("Navegador", icons::GLOBE, 0xff52_cbf9, 0xff05_58d8),
            ("Archivos", icons::FOLDER, 0xffff_f5da, 0xffee_aa42),
            ("Reloj", icons::CLOCK, 0xff48_5062, 0xff10_1725),
            ("Música", icons::MUSIC, 0xfffd_8784, 0xffde_2957),
            ("Tiempo", icons::SUN, 0xff32_91fa, 0xff47_cbf6),
            ("Reproductor", icons::PLAY, 0xffb6_8dec, 0xff62_44bf),
            ("Llamadas", icons::HEADPHONES, 0xff76_ded7, 0xff12_8da5),
            ("Documentos", icons::FILE_TEXT, 0xff93_b8fd, 0xff29_59c9),
            ("Descargas", icons::DOWNLOAD, 0xff5d_d597, 0xff17_9767),
        ];
        // Optional local fixtures only. Do not load desktops, cover art,
        // personal names, preferences or launch commands from this directory.
        let fixtures = [
            ("Bloc de notas", "notepad"),
            ("Visual Studio Code", "vscode"),
            ("Terminal", "terminal"),
            ("Microsoft Edge", "edge"),
            ("Archivos", "files"),
            ("T3 Code", "t3"),
            ("Spotify", "spotify"),
            ("Telegram", "telegram"),
            ("Steam", "steam"),
            ("Discord", "discord"),
            ("Xbox", "xbox"),
            ("Playnite", "playnite"),
            ("Documentos", "documents"),
            ("Descargas", "downloads"),
        ];
        let names: Vec<_> = if from.is_some() {
            fixtures.iter().map(|(name, _)| *name).collect()
        } else {
            apps.iter().map(|(name, ..)| *name).collect()
        };
        let mut catalog = launch::catalog(
            names
                .iter()
                .enumerate()
                .map(|(i, &name)| launch::Installed {
                    name: name.into(),
                    id: format!("demo!{i:02}"),
                    path: Some(format!("demo{i}.exe")),
                    options: None,
                })
                .collect(),
        );
        catalog.retain(|app| app.id.starts_with("demo!"));
        catalog.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(catalog.len(), names.len());
        if from.is_none() {
            for (i, exe) in [
                (3, "browser.exe"),
                (6, "music.exe"),
                (8, "player.exe"),
                (9, "call.exe"),
            ] {
                catalog[i].exe = exe.into();
            }
        }
        let mut area = legion_panel::area::demo();
        let icons: Vec<_> = if let Some(dir) = from {
            if let legion_panel::area::Listing::Ready(entries) = &mut area {
                entries[1].label = "Telegram".into();
                entries[2].label = "Discord".into();
            }
            fixtures
                .iter()
                .map(|(_, key)| {
                    Some(Rc::new(read(
                        &dir.join(format!("icon-{key}.bgra")),
                        256,
                        256,
                    )))
                })
                .collect()
        } else {
            apps.iter()
                .map(|&(_, glyph, a, b)| Some(Rc::new(demo_icon(glyph, a, b))))
                .collect()
        };
        let titles = if from.is_some() {
            ["Lista de viaje", "Proyecto", "Consola", "Ruta de montaña"]
        } else {
            ["Lista de viaje", "Paisajes", "Proyecto", "Ruta de montaña"]
        };
        let windows = titles
            .into_iter()
            .enumerate()
            .map(|(i, title)| Window {
                hwnd: i as isize + 1,
                pid: 1,
                exe: catalog[i].exe.clone(),
                title: title.into(),
            })
            .collect();
        let looks = (0..4)
            .map(|i| Look {
                name: catalog[i].name.clone(),
                icon: icons[i].clone(),
            })
            .collect();
        State {
            windows,
            rehearsal: true,
            looks,
            icons,
            favorites: vec![5, 3, 4, 0, 1, 2],
            filtered: launch::filtered(&catalog, ""),
            catalog,
            volume: Some((62, false)),
            brightness: Some(70),
            battery: Some((87, false)),
            tray: legion_panel::tray::Details {
                internet: Some(true),
                link: legion_panel::network::Link::WiFi,
                bluetooth: legion_panel::tray::Bluetooth::On,
                output: Some("Altavoces".into()),
                power: legion_panel::tray::Power {
                    plugged: Some(false),
                    remaining: Some(11100),
                },
            },
            area,
            mixer: legion_panel::mixer::Listing::demo(),
            online: true,
            pad: Pad::Ready,
            clock: Clock {
                hour: 7,
                minute: 42,
                weekday: 6,
                day: 26,
                month: 12,
            },
            prefs: ui::Preferences {
                dock: true,
                previews: false,
                ..Default::default()
            },
            ..State::default()
        }
    }

    fn demo_bar(out: &mut std::process::Child, wall: &Image, s: &mut State, fold: bool) {
        use legion_panel::dock::{Running, Status};
        let (width, height) = SIZE;
        let work = home::wallpaper(width, height, s.clock, s.prefs.theme);
        let pins: Vec<_> = s
            .favorites
            .iter()
            .take(3)
            .map(|&i| (i, s.icons[i].clone().unwrap()))
            .collect();
        let pinned = pins
            .iter()
            .map(|(i, _)| s.catalog[*i].exe.clone())
            .collect::<Vec<_>>();
        let mut running = legion_panel::running::ordered(&[], s.windows.clone(), &pinned, 3)
            .into_iter()
            .map(|window| {
                let i = s
                    .windows
                    .iter()
                    .position(|w| w.hwnd == window.hwnd)
                    .unwrap();
                Running {
                    icon: s.looks[i].icon.clone(),
                    active: !fold && i == 0,
                    favorite: None,
                }
            })
            .collect::<Vec<_>>();
        // Moving a running app to the first slot also removes its duplicate from
        // the running section. The remaining windows keep their order.
        assert_eq!(running.len(), if fold { 2 } else { 3 });
        let status = Status {
            width,
            height,
            clock: s.clock,
            battery: s.battery,
            signals: legion_panel::tray::Signals {
                link: legion_panel::network::Link::WiFi,
                sound: s.volume,
            },
            palette: s.prefs.theme.palette(s.clock.hour),
            folded: false,
            copy: None,
        };
        let full = status.draw_on_desktop(None);
        let compact = Status {
            folded: true,
            ..status
        }
        .draw_on_desktop(None);
        let mut show = |background: &Image, bar: &Image, count| {
            let mut img = background.clone();
            let (w, h) = (bar.w as i32, bar.h as i32);
            img.canvas().image(
                bar,
                Shape::of(Rect::new((width - w) / 2, height - h - h / 10, w, h), 0.),
            );
            for _ in 0..count {
                send(out, &img)
            }
        };
        show(
            wall,
            if fold { &full.image } else { &compact.image },
            if fold { 36 } else { 48 },
        );
        let duration = if fold { 0.145 } else { 0.185 };
        for n in 0..(duration * FPS as f32).ceil() as usize {
            let remaining = (1. - n as f32 / (duration * FPS as f32)).powi(3);
            show(
                wall,
                &full.folding(&compact, if fold { remaining } else { 1. - remaining }),
                1,
            );
        }
        if fold {
            show(wall, &compact.image, 42);
        } else {
            show(wall, &full.image, 94);
            // The work strip appears while another app has focus.
            let before = status.draw_with_running(None, &pins, &running);
            show(&work, &before.image, 27);
            running[0].active = false;
            running[1].active = true;
            let next = status.draw_with_running(None, &pins, &running);
            for frame in 0..32 {
                let elapsed = frame * 1000 / u64::from(FPS);
                show(&work, &next.focus_frame(&before, elapsed), 1);
            }
            let pins = home::pins(s);
            for focus in [0, 4, 5] {
                let mut active = home::draw(width, height, s.clock, None, Some(focus), &pins);
                let rect = active.targets[focus].0;
                for frame in 0..25 {
                    let elapsed = frame * 1000 / u64::from(FPS);
                    if let Some(lift) = &active.lift {
                        lift.paint(&mut active.image.canvas(), elapsed);
                    } else {
                        home::animate_icon(&mut active.image.canvas(), rect, focus, elapsed);
                    }
                    if elapsed >= home::ICON_MS {
                        show(&active.image, &full.image, 25 - frame);
                        break;
                    }
                    show(&active.image, &full.image, 1);
                }
            }
            show(wall, &full.image, 15);
            let tray = status.draw_on_desktop(Some(legion_panel::dock::Shortcut::Open(Page::Tray)));
            show(wall, &tray.image, 10);
        }
    }

    fn still_png(path: &Path, image: &Image) {
        let mut png = ffmpeg(
            (image.w as i32, image.h as i32),
            1,
            path,
            &["-frames:v", "1", "-update", "1"],
        );
        send(&mut png, image);
        assert!(png.wait().unwrap().success());
    }

    fn panel_still(s: &State, size: (i32, i32)) -> Image {
        let (w, h) = size;
        rendered(s, ui::frame(s, w, h))
    }

    fn rendered(s: &State, frame: Frame) -> Image {
        let (w, h) = (frame.w, frame.h);
        let desk = Desk::new(home::wallpaper(w, h, s.clock, s.prefs.theme), h);
        let mut screen = Image::new(w, h, 0);
        let mut stage = Stage::new(0., true);
        stage.aim(&frame, 0.);
        stage.draw(&mut screen.canvas(), &Ground::Desktop(&desk), 1.);
        screen
    }

    /// Generated examples only. This never runs device or account checks.
    pub fn onboarding(to: &Path) {
        use legion_panel::{
            onboarding::{Command, Devices, Endpoint, Equipment, Guide, Scan, Sound, Step},
            settings::{Style, Surface},
            startup::Startup,
        };
        let mut s = demo_state(None);
        let mut g = Guide::default();
        g.devices = Devices {
            pad: Some(0),
            touch: Some(10),
            panel_key: true,
            keyboard_key: true,
            ..Default::default()
        };
        g.scan = Scan::Ready(Equipment {
            build: Some(26300),
            package: true,
            explorer: true,
            startup: Startup::Off,
            local_copy: true,
            free: Some(311 << 30),
            microphone: Endpoint::Found,
            speaker: Endpoint::Found,
            paired: true,
            runtime: true,
        });
        let draw = |g: &Guide, name: &str| {
            for (suffix, w, h, surface) in [
                ("", 1280, 800, Surface::Dark),
                ("-portrait", 800, 1280, Surface::Light),
                ("-contrast", 1024, 600, Surface::Contrast),
            ] {
                let p = Style {
                    surface,
                    ..Default::default()
                }
                .palette(s.prefs.theme, 16);
                let frame = g.frame(p, w, h);
                still_png(
                    &to.join(format!("{name}{suffix}.png")),
                    &rendered(&s, frame),
                );
            }
        };
        for (i, step) in Step::ALL.into_iter().enumerate() {
            g.step = step;
            if step == Step::Summary {
                g.reported = true;
            }
            draw(&g, &format!("setup-{}", i + 1));
        }
        g.step = Step::Sound;
        g.command(Command::Listen);
        g.heard(Ok("Hola, esta es una prueba de voz en español.".into()));
        draw(&g, "setup-voice");
        g.sound = Sound::Idle;
        g.step = Step::Equipment;
        g.scan = Scan::Ready(Equipment::default());
        g.devices = Devices::default();
        draw(&g, "setup-fail");
        s.nav.tab(Page::Controls.tab());
        s.nav.push(Page::Settings);
        still_png(
            &to.join("setup-settings.png"),
            &panel_still(&s, (1280, 800)),
        );
    }

    /// A small original seascape for the demo's sample JPEG. No access to
    /// the device's photos or any external image assets.
    fn sample_preview() -> legion_panel::files::Preview {
        use legion_panel::canvas::mix;
        let mut coast = Image::new(960, 600, 0);
        let blend = |a, b, t: f32| mix(a, b, (256. * t.clamp(0., 1.)) as u32);
        let mut seed = 375_u32;
        let mut grain = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 16777216. - 0.5
        };
        // Layered headlands and a low sun. The water mirrors the sky in
        // narrow bands that grow farther apart toward the foreground.
        for row in 0..600 {
            let y = row as f32 / 600.;
            let depth = (y - 0.55).max(0.);
            let shift = grain() * (0.036 + depth * 0.58);
            for col in 0..960 {
                let x = col as f32 / 960.;
                let ridge = |t: f32| {
                    0.021 * (28. * t).sin()
                        + 0.009 * (98. * t).cos()
                        + 0.005 * (167. * t).sin()
                        + 0.002 * (531. * t).cos()
                };
                let dx = x - 0.65;
                let sky = blend(0xff214967, 0xfff79779, (y / 0.55).powf(1.25));
                let dist = (dx * 1.6).hypot(y - 0.418);
                let mut color = blend(sky, 0xffffce89, (1. - dist * 1.7).max(0.).powi(3));
                color = blend(color, 0xfffff1c0, (0.073 - dist) * 600.);
                if depth > 0. {
                    let wave = (depth.sqrt() * 540. + (x * 52. + y * 100.).sin()).sin();
                    let light = ((dx + shift).abs() / (0.014 + depth * 0.16)).min(1.);
                    let sea = blend(
                        0xffe29b7a,
                        0xff0f3454,
                        (depth * 2.45).powf(0.55) - wave * 0.055,
                    );
                    color = blend(sea, 0xffffdf93, (1. - light) * (1. + wave * 0.6 - depth));
                }
                for (offset, start, end, peak, water, tone) in [
                    (0.72, 1., 0.42, 0.38, 0.57, 0xff946b7e),
                    (0.35, 0., 0.56, 0.34, 0.60, 0xff534e70),
                    (0.22, 1., 0.71, 0.44, 0.64, 0xff443e5b),
                    (0.14, 0., 0.39, 0.38, 0.72, 0xff243451),
                    (0.47, 1., 0.81, 0.56, 0.82, 0xff172c46),
                    (0.18, 0., 0.51, 0.59, 1.13, 0xff0a1d34),
                ] {
                    let t = (x - start) / (end - start);
                    let top = peak + (water - peak) * t.powi(2) + ridge(x + offset);
                    if t < 1. && y > top && y < water - 0.04 * t + 0.1 * ridge(x) {
                        color = blend(tone, 0xfffa9871, (0.024 - (y - top)) * 4.);
                    }
                }
                coast.px[row * 960 + col] = blend(color, 0xfff8dabe, 0.023 + grain() * 0.04);
            }
        }
        legion_panel::files::Preview::Photo {
            image: Arc::new(coast),
            width: 3840,
            height: 2400,
        }
    }

    /// Full native frames with only synthetic entries and no desktop capture.
    pub fn workspace(to: &Path) {
        use legion_panel::files::{Listing, Operation};
        let show = |s: &mut State, name: &str, size| {
            s.sync_file_layout();
            still_png(&to.join(format!("{name}.png")), &panel_still(s, size));
        };
        let mut s = demo_state(None);
        s.nav.tab(1);
        s.nav.push(Page::Files);
        s.pad = Pad::Ready;
        let wide = (1280, 800);
        show(&mut s, "places", wide);
        s.files.enter(1);
        s.files.finish(Some(Listing::sample_documents()), None);
        s.nav.select(3);
        show(&mut s, "large", wide);
        s.pad = Pad::Missing;
        show(&mut s, "thumbs", wide);
        show(&mut s, "portrait", (800, 1280));
        s.work.transfer = Some(Operation::Copy(s.files.item(2).unwrap()));
        s.file_tabs.split = true;
        s.file_tabs.switch(&mut s.files, 2).unwrap();
        s.files.enter(0);
        let mut list = Listing::sample_documents_with_photo("Dunas.png");
        list.entries.truncate(3);
        s.files.finish(Some(list), None);
        s.nav.select(1);
        s.pad = Pad::Ready;
        show(&mut s, "split", wide);
        s.files.finish(Some(Listing::default()), None);
        s.nav.select(0);
        show(&mut s, "split-empty", wide);
        let op = s.work.transfer.take().unwrap();
        s.work
            .prepare(legion_panel::tasks::Request::Change(op), &s.files.trail());
        s.nav.push(Page::Confirm);
        s.work.begin_review();
        show(&mut s, "review", wide);
        s.nav.tab(3);
        s.nav.push(Page::Settings);
        show(&mut s, "settings", wide);
        s.settings_page(Page::Appearance);
        s.change_setting(2, 1);
        s.nav.select(2);
        show(&mut s, "appearance", wide);
        s.change_setting(5, 1);
        s.change_setting(6, -1);
        s.change_setting(7, -1);
        s.nav.select(7);
        s.pad = Pad::Missing;
        show(&mut s, "light", wide);
        show(&mut s, "light-small", (720, 1280));
        s.apply_settings();
        s.nav.tab(1);
        s.nav.push(Page::Files);
        s.files.finish(Some(Listing::sample_documents()), None);
        show(&mut s, "light-files", wide);
        s.prefs = Default::default();
        s.pad = Pad::Ready;
        s.nav.tab(3);
        s.nav.push(Page::Settings);
        s.settings_page(Page::Controller);
        s.change_setting(2, 1);
        s.nav.select(4);
        show(&mut s, "controller", wide);
        s.settings_page(Page::PadTest);
        s.nav.select(1);
        let profile = s.trial();
        for (i, buttons) in [0x1000, 0x2000, 0x4000, 0x0100, 0x0200]
            .into_iter()
            .enumerate()
        {
            for (step, key) in [0, 0, buttons, 0].into_iter().enumerate() {
                let raw = legion_panel::input::Sample {
                    buttons: key,
                    ..Default::default()
                };
                s.diagnostic
                    .sample(((i * 4 + step) * 150) as u64, Some(0), raw, profile);
            }
        }
        show(&mut s, "pad-test", wide);
        use legion_panel::maintenance::{Group, Report, Scan, Space, Usage};
        s.discard_settings();
        s.nav.tab(3);
        s.nav.push(Page::Settings);
        s.settings_page(Page::Maintenance);
        let mut report = Report::default();
        report.groups[0] = Group {
            count: 2,
            allocated: 4096,
        };
        report.groups[2] = Group {
            count: 1,
            allocated: 8192,
        };
        report.space = Some(Space {
            disk: 'C',
            free: 312 * 1024 * 1024 * 1024,
            total: 475 * 1024 * 1024 * 1024,
        });
        s.maintenance.scan = Scan::Ready(report);
        s.maintenance.usage = Usage {
            private: Some(26_540_032),
            cpu: Some(4),
        };
        show(&mut s, "performance", wide);
        s.nav.push(Page::Cleanup);
        s.maintenance.toggle(0);
        s.maintenance.toggle(2);
        show(&mut s, "cleanup", wide);
        s.nav.push(Page::CleanConfirm);
        show(&mut s, "confirm-cleanup", wide);
        s.nav.tab(3);
        s.nav.select(8);
        show(&mut s, "neo-controls", wide);
        s.nav.push(Page::Neo);
        show(&mut s, "neo-local", wide);
        s.neo.linked = true;
        s.pad = Pad::Ready;
        show(&mut s, "neo", wide);
        s.neo.choose();
        show(&mut s, "neo-mode", wide);
        show(&mut s, "neo-mode-portrait", (720, 1280));
        assert!(s.neo.begin(1));
        s.neo.call = legion_panel::neo::Call::Live;
        show(&mut s, "neo-live", wide);
        s.neo.clear();
        s.neo
            .review("¿Cómo comparo dos carpetas con el mando de la Legion?", 0);
        s.nav.select(2);
        show(&mut s, "neo-review", wide);
        let (id, _) = s.neo.submit(600).unwrap();
        s.nav.select(0);
        s.neo.receive(id, 2240, Ok("En Archivos, activa la vista doble. Cambia de lado con las flechas y elige una carpeta en cada pestaña.".into()));
        s.pad = Pad::Missing;
        show(&mut s, "neo-reply", wide);
        s.neo.clear();
        s.neo.review(&"W".repeat(120), 0);
        show(&mut s, "neo-narrow", (720, 1280));
        s.show_keyboard();
        show(&mut s, "neo-keyboard", wide);
    }

    pub fn gallery(to: &Path, from: Option<&Path>) {
        use legion_panel::{
            dock::Status,
            files::Listing,
            keyboard::{self as kb, Cap, Field, Keyboard, Voice},
        };
        let mut s = demo_state(from);
        s.home_open = home::usage(&s, &s.windows);
        let high = Palette::system(0xff00_0000, 0xffff_ffff, 0xffff_e434, 0xff00_0000);
        let save = |name: &str, image: &Image| still_png(&to.join(format!("{name}.png")), image);
        let show = |name: &str, s: &State| save(name, &panel_still(s, SIZE));
        let (w, h) = SIZE;
        let p = s.prefs.theme.palette(s.clock.hour);
        let status = Status {
            width: w,
            height: h,
            palette: p,
            battery: s.battery,
            folded: false,
            clock: s.clock,
            signals: legion_panel::tray::Signals {
                link: s.tray.link,
                sound: s.volume,
            },
            copy: None,
        };
        // Home, and below it the window that covers the Windows taskbar.
        let area = h - legion_panel::dock::reserved_height(w, h);
        let pins = home::pins(&s);
        let theme = s.prefs.theme;
        let mut wall = home::themed(w, area, h, s.clock, None, None, &pins, theme).image;
        let foot = home::foot(w, h, area, s.clock.hour, theme, p);
        wall.canvas()
            .image(&foot, Shape::of(Rect::new(0, area, w, h - area), 0.));
        let strip = status.draw_on_desktop(None);
        let (sw, sh) = (strip.image.w as i32, strip.image.h as i32);
        wall.canvas().image(
            &strip.image,
            Shape::of(Rect::new((w - sw) / 2, h - sh - sh / 10, sw, sh), 0.),
        );
        save("desktop", &wall);
        let pins = s
            .favorites
            .iter()
            .take(3)
            .map(|&i| (i, s.icons[i].clone().unwrap()))
            .collect::<Vec<_>>();
        let mut working = home::wallpaper(w, h, s.clock, s.prefs.theme);
        let run = [0, 1, 2].map(|i| legion_panel::dock::Running {
            icon: s.looks[i].icon.clone(),
            active: i == 0,
            favorite: None,
        });
        let bar = status.draw_with_running(None, &pins, &run);
        let (bw, bh) = (bar.image.w as i32, bar.image.h as i32);
        working.canvas().image(
            &bar.image,
            Shape::of(Rect::new((w - bw) / 2, h - bh - bh / 10, bw, bh), 0.),
        );
        save("bar", &working);
        s.nav.tab(3);
        s.nav.push(Page::Tray);
        show("tray", &s);
        s.nav.push(Page::Mixer);
        show("mixer", &s);
        s.nav.tab(3);
        let current_volume = s.volume;
        s.volume = Some((0, true));
        show("muted", &s);
        s.volume = current_volume;
        s.nav.push(Page::Options);
        s.nav.push(Page::Dock);
        s.nav.select(2);
        show("bar-settings", &s);
        s.nav.tab(3);
        s.rehearsal = true;
        s.nav.select(8);
        show("supervised", &s);
        s.work.menu = Some(legion_panel::tasks::Menu::leave());
        s.nav.push(Page::Actions);
        show("leaving", &s);
        s.nav.back();
        s.startup = legion_panel::startup::Startup::On;
        s.nav.push(Page::DesktopStatus);
        s.finish_reading(
            legion_panel::shell_policy::Report::Observed {
                policy: legion_panel::shell_policy::Policy::Default,
                explorer: legion_panel::rescue::Desktop::Ready,
                supervised: true,
                own_tray: false,
            },
            s.clock,
        );
        show("desktop-status", &s);
        s.rehearsal = false;
        s.nav.tab(1);
        s.search("");
        show("library", &s);
        s.show_keyboard();
        show("keyboard", &s);
        s.pad = Pad::Missing;
        show("keyboard-touch", &s);
        save("keyboard-portrait", &panel_still(&s, (800, 1280)));
        s.board.as_mut().unwrap().apply(Cap::Numbers);
        show("numbers", &s);
        s.board.as_mut().unwrap().apply(Cap::Letters);
        s.board.as_mut().unwrap().apply(Cap::Voice);
        s.board.as_mut().unwrap().voice = Voice::Listening;
        show("listening", &s);
        s.board.as_mut().unwrap().recognized(Ok("Música".into()));
        show("voice", &s);
        s.board.as_mut().unwrap().press(kb::ACCEPT);
        s.edit_text();
        show("inserted", &s);
        s.write(false);
        s.nav.tab(1);
        s.nav.push(Page::Files);
        show("roots", &s);
        assert!(s.files.drives());
        s.files.finish(Some(Listing::sample_drives()), None);
        show("drives", &s);
        for (at, name) in [(0, "drive-kept"), (1, "drive-card")] {
            assert!(s.files.enter(at));
            s.files.finish(Some(Listing::sample_documents()), None);
            show(name, &s);
            s.files.up();
            s.files.finish(Some(Listing::sample_drives()), None);
        }
        s.files.up();
        s.files.enter(1);
        s.files.finish(Some(Listing::sample_documents()), None);
        s.pad = Pad::Ready;
        show("files", &s);
        {
            use legion_panel::{files::Operation, tasks::Request};
            // These scenes operate only on the captured sample listing.
            for (slot, name) in [(2, "preview"), (3, "info"), (4, "excerpt")] {
                s.work.menu = s.file_actions(Some(slot));
                s.work.preview = match slot {
                    2 => sample_preview(),
                    4 => legion_panel::files::Preview::Text("Sábado, 21 de diciembre\n\nCamino del faro. Salir temprano para ver el amanecer desde la bahía.\n\nLlevar agua, una chaqueta y la cámara.".into()),
                    _ => legion_panel::files::Preview::Info,
                };
                s.nav.push(Page::Preview);
                show(name, &s);
                save(&format!("{name}-portrait"), &panel_still(&s, (800, 1280)));
                s.nav.back();
                s.work = Default::default();
            }
            let file = s.files.item(2).unwrap();
            s.work.request = Some(Request::Change(s.files.duplicate(file.clone()).unwrap()));
            s.nav.push(Page::Confirm);
            show("duplicate", &s);
            s.nav.back();
            s.work = Default::default();
            s.work.menu = s.file_actions(Some(0));
            s.nav.push(Page::Actions);
            show("folder-actions", &s);
            s.nav.back();
            s.work.menu = s.file_actions(Some(2));
            s.nav.push(Page::Actions);
            show("file-actions", &s);
            s.nav.select(s.items() - 1);
            show("more-actions", &s);
            s.nav.back();
            let shortcut = Listing::sample_documents_with_photo("Isla.lnk").entries[2].clone();
            s.files.finish(
                Some(Listing {
                    entries: vec![shortcut],
                    ..Listing::default()
                }),
                None,
            );
            s.work.request = Some(Request::Open(
                s.files.item(0).unwrap(),
                Some(r"C:\Program Files (x86)\Steam\steam.exe -applaunch 730 -windowed -w 1280 -h 800 +exec consola.cfg".into()),
            ));
            s.nav.push(Page::Confirm);
            show("shortcut", &s);
            save("shortcut-portrait", &panel_still(&s, (800, 1280)));
            s.nav.back();
            s.files.finish(Some(Listing::sample_documents()), None);
            s.work.request = Some(Request::Change(Operation::Trash(s.files.item(0).unwrap())));
            s.nav.push(Page::Confirm);
            show("trash", &s);
            save("trash-portrait", &panel_still(&s, (800, 1280)));
            s.nav.back();
            s.work = Default::default();
            let mut listing = Listing::sample_documents_with_photo("Viaje a la costa.zip");
            listing.entries[2].glyph = listing.entries[3].glyph;
            s.files.finish(Some(listing), None);
            s.work.menu = s.file_actions(Some(2));
            s.nav.push(Page::Actions);
            show("zip-actions", &s);
            s.nav.back();
            let zip = s.files.item(2).unwrap();
            let extract = s.files.extract(zip.clone()).unwrap();
            s.work = Default::default();
            s.work.request = Some(Request::Change(extract));
            s.nav.push(Page::Confirm);
            show("extract", &s);
            save("extract-portrait", &panel_still(&s, (800, 1280)));
            s.work.request = None;
            s.copy = Some(legion_panel::tasks::Copying {
                extracting: true,
                item: zip,
                destination: s.files.location.clone(),
                stage: legion_panel::files::CopyStage::Copying(41),
                at: 0,
                of: 1,
            });
            show("extracting", &s);
            save("extracting-portrait", &panel_still(&s, (800, 1280)));
            s.nav.back();
            show("files-extracting", &s);
            s.copy.as_mut().unwrap().stage = legion_panel::files::CopyStage::Checking;
            save("files-extracting-portrait", &panel_still(&s, (800, 1280)));
            s.copy = None;
            let mut photos = Listing::sample_photos();
            photos
                .entries
                .push(Listing::sample_documents().entries[2].clone());
            photos
                .entries
                .push(Listing::sample_documents_with_photo("Dunas.png").entries[2].clone());
            s.files.finish(Some(photos), None);
            s.work.menu = s.file_actions(Some(3));
            s.work.preview = sample_preview();
            s.nav.push(Page::Preview);
            show("browse", &s);
            save("browse-portrait", &panel_still(&s, (800, 1280)));
            s.nav.back();
            s.work = Default::default();
            s.files.finish(Some(Listing::sample_documents()), None);
            s.work.begin_name(Some(file.clone()));
            s.nav.push(Page::Name);
            s.show_keyboard();
            show("rename", &s);
            s.write(false);
            s.nav.back();
            s.work = Default::default();
            // Several at once. With pages there is less room for the header.
            let choose = |s: &mut State, listing: Listing| {
                s.files.end_selection();
                s.files.finish(Some(listing), None);
                assert!(s.files.select());
                for row in [0, 2, 3] {
                    s.files.toggle_mark(row);
                }
                s.nav.select(2);
            };
            let mut pages = Listing::sample_documents();
            pages.entries.extend(Listing::sample_photos().entries);
            choose(&mut s, pages);
            show("selecting-pages", &s);
            choose(&mut s, Listing::sample_documents());
            show("selecting", &s);
            save("selecting-portrait", &panel_still(&s, (800, 1280)));
            s.palette = Some(high);
            show("selecting-contrast", &s);
            s.palette = None;
            s.work.menu = s.file_actions(None);
            s.nav.push(Page::Actions);
            show("batch-actions", &s);
            s.nav.back();
            let items = s.files.marked_items();
            let copies = items.iter().cloned().map(Operation::Copy).collect();
            s.work = Default::default();
            // Seen from where they would be pasted.
            let source = std::mem::take(&mut s.files);
            assert!(s.files.enter(3));
            s.files.finish(Some(Listing::default()), None);
            s.work.request = Some(Request::Change(Operation::batch(copies).unwrap()));
            s.nav.push(Page::Confirm);
            show("batch-confirm", &s);
            s.work.request = None;
            s.copy = Some(legion_panel::tasks::Copying {
                extracting: false,
                item: items[0].clone(),
                destination: s.files.location.clone(),
                stage: legion_panel::files::CopyStage::Copying(41),
                at: 1,
                of: items.len(),
            });
            show("batch-copying", &s);
            s.copy = None;
            s.nav.back();
            s.work = Default::default();
            s.files = source;
            s.files.end_selection();
            let transfer_file = file.clone();
            s.work.transfer = Some(Operation::Move(file));
            s.file_tabs.switch(&mut s.files, 2).unwrap();
            show("second-tab", &s);
            assert!(s.files.enter(3));
            s.files.finish(Some(Listing::sample_photos()), None);
            show("folders", &s);
            s.palette = Some(high);
            show("folders-contrast", &s);
            s.palette = None;
            save("folders-portrait", &panel_still(&s, (800, 1280)));
            s.files.finish(Some(Listing::default()), None);
            show("paste", &s);
            s.work.request = Some(Request::Change(s.paste_in_empty_folder().unwrap().clone()));
            s.nav.push(Page::Confirm);
            show("transfer", &s);
            s.work.request = Some(Request::Change(Operation::Copy(transfer_file)));
            s.work.busy = true;
            let request = s.work.request.take().unwrap();
            s.copy = Some(legion_panel::tasks::Copying {
                extracting: false,
                item: request.copy_source().unwrap().clone(),
                destination: s.files.location.clone(),
                stage: legion_panel::files::CopyStage::Copying(64),
                at: 0,
                of: 1,
            });
            show("copying", &s);
            s.nav.back();
            s.work = Default::default();
            s.file_tabs.switch(&mut s.files, 0).unwrap();
            s.files.finish(Some(Listing::sample_documents()), None);
        }
        s.show_keyboard();
        s.board.as_mut().unwrap().apply(Cap::Char('m'));
        s.edit_text();
        show("file-search", &s);
        s.palette = Some(high);
        show("keyboard-contrast", &s);
        s.palette = None;
        s.write(false);
        {
            use legion_panel::files::Listing;
            let both = |name: &str, s: &State| {
                show(name, s);
                save(&format!("{name}-portrait"), &panel_still(s, (800, 1280)));
            };
            let find = |s: &mut State, text: &str| {
                s.nav.select(0);
                s.files.filter(text, 0);
            };
            let copy = s.copy.take();
            find(&mut s, "factura");
            both("nothing-here", &s);
            s.show_keyboard();
            both("nothing-typing", &s);
            s.write(false);
            find(&mut s, "costa");
            both("deeper", &s);
            assert!(s.files.search(0));
            both("searching", &s);
            s.files.finish(Some(Listing::sample_found()), None);
            both("found", &s);
            s.work.menu = s.file_actions(Some(3));
            s.nav.push(Page::Actions);
            both("found-actions", &s);
            s.nav.back();
            s.work = Default::default();
            s.files.list.partial = true;
            show("found-partial", &s);
            s.files.finish(Some(Listing::default()), None);
            show("found-nothing", &s);
            s.files.up();
            s.files.finish(Some(Listing::sample_documents()), None);
            s.copy = copy;
        }
        s.nav.push(Page::Name);
        s.show_keyboard();
        let board = s.board.as_mut().unwrap();
        board.apply(Cap::Voice);
        board.recognized(Ok("W".repeat(120)));
        save("voice-long", &panel_still(&s, (800, 1280)));
        let external = Keyboard::new(Field::External, "");
        let face = ui::keyboard_ui::floating(&external, w, h, &p, false);
        let image = face.surface(None, &p);
        let (kw, kh) = (image.w as i32, image.h as i32);
        let mut work = home::wallpaper(w, h, s.clock, s.prefs.theme);
        work.canvas().image(
            &image,
            Shape::of(Rect::new((w - kw) / 2, h - kh - kh / 22, kw, kh), 0.),
        );
        save("floating", &work);
    }

    fn demo_floating(out: &mut std::process::Child, s: &State, to: &Path) {
        use legion_panel::keyboard::{self as kb, Field, Keyboard};
        let (w, h) = SIZE;
        let p = s.prefs.theme.palette(s.clock.hour);
        let mut board = Keyboard::new(Field::External, "");
        let work = home::wallpaper(w, h, s.clock, s.prefs.theme);
        for (frame, key) in [
            (0, None),
            (64, Some(kb::FIRST + 30)),
            (116, Some(kb::FIRST + 30)),
            (162, Some(kb::POSITION)),
        ] {
            if let Some(id) = key {
                board.press(id);
            }
            let top = frame == 162;
            let face = ui::keyboard_ui::floating(&board, w, h, &p, top);
            let surface = face.surface(None, &p);
            let (kw, kh) = (surface.w as i32, surface.h as i32);
            let edge = if top { kh / 22 } else { h - kh - kh / 22 };
            let mut shown = work.clone();
            for n in 0..match frame {
                0 => 64,
                64 => 52,
                116 => 46,
                _ => 58,
            } {
                let ms = if frame == 0 || top {
                    n * 1000 / u64::from(FPS)
                } else {
                    kb::REVEAL_MS
                };
                if n == 0 || ms < kb::REVEAL_MS + 17 {
                    let (dy, alpha) = kb::reveal(ms, kh, top);
                    let mut image = work.clone();
                    let area = Shape::of(Rect::new((w - kw) / 2, edge + dy, kw, kh), 0.);
                    image.canvas().image(&surface, area);
                    if alpha < 255 {
                        for (pixel, &base) in image.px.iter_mut().zip(&work.px) {
                            *pixel = legion_panel::canvas::mix(base, *pixel, u32::from(alpha));
                        }
                    }
                    shown = image;
                }
                if frame == 0 && n == 36 {
                    still_png(&to.join("floating.png"), &shown);
                }
                send(out, &shown);
            }
        }
    }

    // Use the same menus, keyboard and captured operation as Windows. Only
    // the directory snapshots after a successful operation are synthetic.
    fn photo_demo(s: &mut State, hold: &mut impl FnMut(&State, usize, Option<usize>)) {
        use legion_panel::{
            files::{Listing, Operation},
            keyboard::{self as kb, Cap},
            tasks::{Command, Request},
        };
        let open = |s: &mut State, row: Option<usize>, command: Command| {
            let menu = s.file_actions(row).unwrap();
            let at = menu.entries.iter().position(|&c| c == command).unwrap();
            s.work.menu = Some(menu);
            s.nav.push(Page::Actions);
            s.nav.select(at);
            ui::CARD + at - s.nav.start()
        };
        let photo = s
            .files
            .list
            .entries
            .iter()
            .position(|e| e.icon_type() == Some("jpg"))
            .unwrap();
        s.nav.select(photo);
        hold(s, 42, Some(ui::MORE + photo - s.nav.start()));
        let inspect = open(s, Some(photo), Command::Inspect);
        hold(s, 38, Some(inspect));
        s.work.preview = sample_preview();
        s.nav.push(Page::Preview);
        hold(s, 80, Some(ui::CARD));
        s.nav.back();
        s.nav.back();
        s.work = Default::default();
        hold(s, 28, Some(ui::MORE + photo - s.nav.start()));
        let rename = open(s, Some(photo), Command::Rename);
        hold(s, 52, Some(rename));
        s.work.begin_name(s.files.item(photo));
        s.nav.push(Page::Name);
        s.show_keyboard();
        hold(s, 65, None);
        for key in [
            Cap::Shift,
            Cap::Char('C'),
            Cap::Char('a'),
            Cap::Char('b'),
            Cap::Char('o'),
        ] {
            let board = s.board.as_ref().unwrap();
            let at = (0..kb::COUNT).find(|&i| board.cap(i) == Some(key)).unwrap();
            hold(s, 15, Some(kb::FIRST + at));
            s.board.as_mut().unwrap().press(kb::FIRST + at);
            s.edit_text();
        }
        hold(s, 35, Some(kb::FIRST + 37));
        s.write(false);
        let op = s.work.named_operation().unwrap();
        let Operation::Rename(_, name) = &op else {
            unreachable!()
        };
        assert_eq!(name, "Cabo.jpg");
        let mut next = Listing::sample_documents_with_photo(name);
        next.entries.insert(2, s.files.list.entries[2].clone());
        s.work.request = Some(Request::Change(op));
        s.nav.push(Page::Confirm);
        hold(s, 53, None);
        s.nav.select(1);
        hold(s, 34, Some(ui::CARD + 1));
        for _ in 0..3 {
            s.nav.back();
        }
        assert_eq!(s.nav.page(), Page::Files);
        s.work = Default::default();
        s.files.finish(Some(next), None);
        s.nav.select(photo);
        s.notice = "Nombre cambiado.".into();
        hold(s, 60, Some(ui::MORE + photo - s.nav.start()));
        s.notice.clear();
        let relocate = open(s, Some(photo), Command::Move);
        hold(s, 47, Some(relocate));
        s.nav.back();
        let file = s.files.item(photo).unwrap();
        assert_eq!(file.label(), "Cabo.jpg");
        let moved = s.files.list.entries[photo].clone();
        s.work.menu = None;
        s.work.transfer = Some(Operation::Move(file));
        s.notice = "Elige el destino en la otra pestaña y pulsa «Pegar aquí».".into();
        hold(s, 63, Some(ui::FILE_TAB));
        s.notice.clear();
        s.file_tabs.switch(&mut s.files, photo).unwrap();
        s.nav.select(3);
        hold(s, 52, Some(ui::CARD + 3));
        assert!(s.files.enter(3));
        s.nav.select(0);
        s.files.finish(Some(Listing::default()), None);
        hold(s, 79, Some(ui::CARD));
        s.work.request = Some(Request::Change(s.paste_in_empty_folder().unwrap().clone()));
        s.nav.push(Page::Confirm);
        hold(s, 85, None);
        s.nav.select(1);
        hold(s, 38, Some(ui::CARD + 1));
        s.nav.back();
        assert_eq!(s.nav.page(), Page::Files);
        s.work = Default::default();
        s.files.finish(
            Some(Listing {
                entries: vec![moved],
                partial: false,
            }),
            None,
        );
        s.nav.select(0);
        s.notice = "Elemento movido.".into();
        hold(s, 72, None);
        s.notice.clear();
    }

    pub fn demo(to: &Path, from: Option<&Path>) {
        use legion_panel::{
            files::Listing,
            icons,
            keyboard::{self as kb, Cap, Voice},
            tasks::{Menu, Request},
        };
        let path = to.join(format!(
            "legion-panel-{}.mp4",
            env!("CARGO_PKG_VERSION").replace('.', "")
        ));
        let mut out = ffmpeg(
            SIZE,
            FPS,
            &path,
            &[
                "-an",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "15",
                "-pix_fmt",
                "yuv420p",
                "-threads",
                "3",
                "-movflags",
                "+faststart",
            ],
        );
        let mut s = demo_state(from);
        if from.is_some() {
            s.file_icons.insert("folder", s.icons[4].clone().unwrap());
        }
        s.home_open = home::usage(&s, &s.windows);
        let high = Palette::system(0xff00_0000, 0xffff_ffff, 0xffff_e434, 0xff00_0000);
        for (name, (w, h), hour, palette, focus) in [
            ("home-portrait", (800, 1280), 22, None, Some(5)),
            ("home-contrast", (1280, 800), 7, Some(high), Some(4)),
            ("home", SIZE, 7, None, None),
            ("home-day", SIZE, 13, None, Some(4)),
            ("home-dusk", SIZE, 19, None, Some(6)),
            ("home-night", SIZE, 22, None, Some(5)),
        ] {
            let frame = home::draw(
                w,
                h,
                Clock { hour, ..s.clock },
                palette,
                focus,
                &home::pins(&s),
            );
            let mut png = ffmpeg(
                (w, h),
                1,
                &to.join(format!("{name}.png")),
                &["-frames:v", "1", "-update", "1"],
            );
            send(&mut png, &frame.image);
            assert!(png.wait().unwrap().success());
        }
        let wall = home::draw(SIZE.0, SIZE.1, s.clock, None, None, &home::pins(&s)).image;
        demo_bar(&mut out, &wall, &mut s, false);
        let mut theme = s.prefs.theme;
        let mut desk = Desk::new(
            home::wallpaper(SIZE.0, SIZE.1, s.clock, s.prefs.theme),
            SIZE.1,
        );
        let mut screen = wall.clone();
        let mut stage = Stage::new(0., false);
        let mut tick = 0;
        let mut hold = |s: &State, frames: usize, press: Option<usize>| {
            if theme != s.prefs.theme {
                theme = s.prefs.theme;
                desk = Desk::new(home::wallpaper(SIZE.0, SIZE.1, s.clock, theme), SIZE.1);
                stage.refresh();
            }
            let frame = ui::frame(s, SIZE.0, SIZE.1);
            let time = |n: usize| n as f64 / f64::from(FPS);
            stage.mark(None, None, time(tick));
            stage.aim(&frame, time(tick));
            for i in 0..frames {
                if i + 6 == frames
                    && let Some(id) = press
                {
                    let target = frame.target(id).expect("visible demo control");
                    stage.mark(
                        Some(Shape::of(target.area, target.radius)),
                        None,
                        time(tick),
                    );
                }
                stage.draw(&mut screen.canvas(), &Ground::Desktop(&desk), time(tick));
                if i + 8 == frames {
                    let still = match s.nav.page() {
                        Page::Name if s.board.is_some() => match &s.board.as_ref().unwrap().voice {
                            Voice::Review(_) => Some("dictation-review"),
                            Voice::Listening => Some("listening"),
                            _ => None,
                        },
                        Page::Library if s.board.is_some() => match s.query.as_str() {
                            "" => Some("keyboard"),
                            "ter" => Some("keyboard-results"),
                            _ => None,
                        },
                        Page::Mixer if s.nav.selected() == 0 => Some("mixer"),
                        Page::Dock if s.nav.selected() == 2 => Some("bar-settings"),
                        Page::Library
                            if s.nav.grid() && s.notice.is_empty() && s.nav.selected() == 0 =>
                        {
                            Some("library")
                        }
                        Page::Library if !s.nav.grid() && s.notice.is_empty() => {
                            Some("library-list")
                        }
                        Page::Library if s.nav.start() == 9 => Some("library-page"),
                        Page::LibraryOptions if s.nav.selected() == 2 => Some("customize"),
                        Page::LibraryOrder => Some("order"),
                        Page::Visibility if s.nav.selected() == 3 => Some("visibility"),
                        Page::Tray if s.nav.selected() == 0 => Some("tray"),
                        Page::TrayIcons if s.nav.selected() == 0 => Some("icons"),
                        Page::Files if s.files.home() => Some("locations"),
                        Page::Files if s.files.searchable() && s.files.list.entries.len() == 6 => {
                            Some(s.files.sort_label())
                        }
                        Page::Options if s.nav.selected() == 4 => Some(s.prefs.theme.name()),
                        _ => None,
                    };
                    if let Some(name) = still {
                        let mut png = ffmpeg(
                            SIZE,
                            1,
                            &to.join(format!("{name}.png")),
                            &["-frames:v", "1", "-update", "1"],
                        );
                        send(&mut png, &screen);
                        assert!(png.wait().unwrap().success());
                    }
                }
                send(&mut out, &screen);
                tick += 1;
            }
        };
        s.nav.tab(3);
        s.nav.push(Page::Tray);
        hold(&s, 94, None);
        s.nav.select(4);
        hold(&s, 34, Some(ui::MORE + 4));
        s.volume = Some((67, false));
        hold(&s, 30, None);
        s.nav.select(5);
        hold(&s, 22, Some(ui::MORE + 5));
        s.brightness = s.brightness.map(|v| v.saturating_add(5).min(100));
        hold(&s, 25, None);
        s.nav.select(6);
        hold(&s, 32, Some(ui::CARD + 6));
        s.nav.push(Page::Mixer);
        hold(&s, 64, Some(ui::MORE));
        if let legion_panel::mixer::Listing::Ready(channels) = &mut s.mixer {
            channels[0].level += 5;
        }
        hold(&s, 31, None);
        s.nav.select(1);
        hold(&s, 34, Some(ui::CARD + 1));
        if let legion_panel::mixer::Listing::Ready(channels) = &mut s.mixer {
            channels[1].muted = true;
        }
        hold(&s, 54, Some(ui::HEADER_BACK));
        s.nav.back();
        s.nav.select(7);
        hold(&s, 38, Some(ui::CARD + 7));
        s.nav.push(Page::TrayIcons);
        hold(&s, 62, None);
        s.nav.select(1);
        hold(&s, 40, Some(ui::HEADER_BACK));
        s.nav.back();
        hold(&s, 40, None);
        s.nav.reopen();
        hold(&s, 70, None);
        s.nav.select(1);
        hold(&s, 32, Some(ui::MORE + 1));
        s.work.menu = Some(Menu::window(
            s.windows[1].clone(),
            s.looks[1].name.clone(),
            false,
            false,
            false,
        ));
        s.nav.push(Page::Actions);
        hold(&s, 46, None);
        s.nav.select(2);
        hold(&s, 33, None);
        s.nav.select(3);
        hold(&s, 38, Some(ui::CARD + 3));
        s.work.request = Some(Request::Close(s.windows[1].clone()));
        s.nav.push(Page::Confirm);
        hold(&s, 100, Some(ui::CARD));
        s.nav.back();
        s.nav.back();
        s.work = Default::default();
        hold(&s, 32, None);
        s.nav.tab(1);
        hold(&s, 60, None);
        s.nav.select(s.favorites.len());
        hold(&s, 31, Some(ui::CARD + s.nav.selected()));
        s.search("");
        if s.items() > s.nav.per_page() {
            hold(&s, 98, Some(ui::NEXT_PAGE));
            s.nav.act(legion_panel::input::Action::NextPage, s.items());
            hold(&s, 62, Some(ui::PREV_PAGE));
            s.nav.act(legion_panel::input::Action::PrevPage, s.items());
        }
        hold(&s, 54, Some(ui::FIND));
        s.show_keyboard();
        hold(&s, 60, None);
        for ch in "ter".chars() {
            let b = s.board.as_ref().unwrap();
            let index = (0..kb::COUNT)
                .find(|&i| b.cap(i) == Some(Cap::Char(ch)))
                .unwrap();
            hold(&s, 18, Some(kb::FIRST + index));
            s.board.as_mut().unwrap().press(kb::FIRST + index);
            s.edit_text();
        }
        hold(&s, 65, Some(kb::CLEAR));
        s.board.as_mut().unwrap().press(kb::CLEAR);
        s.edit_text();
        hold(&s, 32, Some(kb::CLOSE));
        s.write(false);
        hold(&s, 60, Some(ui::EXTRA));
        s.nav.push(Page::LibraryOptions);
        s.nav.select(1);
        hold(&s, 44, Some(ui::CARD + 1));
        s.nav.push(Page::LibraryOrder);
        hold(&s, 73, Some(ui::HEADER_BACK));
        s.nav.back();
        s.nav.select(2);
        hold(&s, 69, Some(ui::CARD + 2));
        s.nav.back();
        s.organize(Page::Visibility);
        s.nav.select(3);
        hold(&s, 46, Some(ui::CARD + 3));
        s.draft.as_mut().unwrap().toggle(&s.catalog[s.filtered[3]]);
        hold(&s, 65, Some(ui::MORE + 2));
        assert!(s.promote(2));
        hold(&s, 58, Some(ui::EXTRA));
        assert!(s.commit_library(|_| true));
        s.notice = "Biblioteca guardada.".into();
        hold(&s, 65, Some(ui::EXTRA));
        s.notice.clear();
        s.nav.push(Page::LibraryOptions);
        hold(&s, 46, Some(ui::CARD));
        s.library.list = true;
        s.nav.back();
        s.search("");
        hold(&s, 80, Some(ui::EXTRA));
        s.nav.push(Page::LibraryOptions);
        s.nav.select(3);
        hold(&s, 52, Some(ui::CARD + 3));
        s.nav.back();
        s.organize(Page::Edit);
        let row = s.filtered.iter().position(|&i| i == 1).unwrap();
        s.nav.select(row);
        hold(&s, 68, Some(ui::MORE + row - s.nav.start()));
        assert!(s.promote(row));
        s.notice = "En primer lugar. Guarda para aplicar el cambio.".into();
        hold(&s, 77, Some(ui::EXTRA));
        assert!(s.editor.commit(&mut s.favorites, |_| true));
        s.home_open = home::usage(&s, &s.windows);
        s.finish_organization();
        s.notice = "Favoritos guardados.".into();
        hold(&s, 43, Some(ui::HEADER_BACK));
        s.nav.back();
        s.notice.clear();
        hold(&s, 53, None);
        s.nav.select(s.favorites.len() + 1);
        hold(&s, 33, Some(ui::CARD + s.nav.selected()));
        s.nav.push(Page::Files);
        hold(&s, 72, Some(ui::EXTRA));
        assert!(s.files.drives());
        s.files.finish(Some(Listing::sample_drives()), None);
        hold(&s, 56, None);
        s.nav.select(1);
        hold(&s, 48, Some(ui::HEADER_BACK));
        s.files.up();
        s.nav.select(1);
        hold(&s, 48, Some(ui::CARD + 1));

        // Reuse the built-in folder names as a mock directory snapshot.
        let mut entries = [3, 5, 4].map(|i| s.files.list.entries[i].clone());
        for e in &mut entries {
            e.glyph = icons::FOLDER;
        }
        assert!(s.files.enter(1));
        s.files.finish(
            Some(Listing {
                entries: Listing::sample_documents().entries,
                partial: false,
            }),
            None,
        );
        s.nav.select(3);
        for _ in 0..3 {
            hold(&s, 74, Some(ui::SORT));
            let at = s.files.cycle_sort(s.nav.selected());
            s.nav.select(at);
        }
        s.nav.select(0);
        hold(&s, 60, Some(ui::EXTRA));
        s.work.menu = Menu::files(&s.files, None, false);
        s.nav.push(Page::Actions);
        hold(&s, 72, Some(ui::CARD));
        s.work.begin_name(None);
        s.nav.push(Page::Name);
        s.show_keyboard();
        let name = entries[2].label();
        hold(&s, 55, Some(kb::FIRST + kb::MICROPHONE));
        // Synthetic events only. The renderer never opens a microphone.
        let b = s.board.as_mut().unwrap();
        b.press(kb::FIRST + kb::MICROPHONE);
        b.voice = Voice::Listening;
        hold(&s, 60, None);
        s.board.as_mut().unwrap().recognized(Ok(name.clone()));
        hold(&s, 52, None);
        s.board.as_mut().unwrap().pad(Action::Right);
        hold(&s, 47, Some(kb::ACCEPT));
        s.board.as_mut().unwrap().press(kb::ACCEPT);
        s.edit_text();
        hold(&s, 45, Some(kb::FIRST + 37));
        s.write(false);
        s.work.request = Some(Request::Change(s.work.named_operation().unwrap()));
        s.nav.push(Page::Confirm);
        hold(&s, 62, None);
        s.nav.select(1);
        hold(&s, 41, Some(ui::CARD + 1));
        for _ in 0..3 {
            s.nav.back();
        }
        assert_eq!(s.nav.page(), Page::Files);
        s.work = Default::default();
        let at = s.files.finish(
            Some(Listing {
                entries: {
                    let mut documents = Listing::sample_documents().entries;
                    documents.insert(2, entries[2].clone());
                    documents
                },
                partial: false,
            }),
            Some((name, 0)),
        );
        s.nav.select(at);
        s.notice = "Carpeta creada.".into();
        hold(&s, 62, None);
        s.notice.clear();
        photo_demo(&mut s, &mut hold);
        s.nav.tab(3);
        hold(&s, 56, None);
        s.nav.select(7);
        hold(&s, 35, Some(ui::CARD + 7));
        s.nav.push(Page::Options);
        hold(&s, 45, None);
        s.nav.select(4);
        hold(&s, 34, Some(ui::CARD + 4));
        s.nav.push(Page::Dock);
        s.nav.select(2);
        hold(&s, 61, None);
        s.nav.select(5);
        for _ in 0..2 {
            hold(&s, 42, Some(ui::CARD + 5));
            s.prefs.modules.toggle(legion_panel::dock::Modules::MUSIC);
        }
        hold(&s, 33, Some(ui::HEADER_BACK));
        s.nav.back();
        hold(&s, 54, Some(ui::EXTRA));
        for _ in 0..4 {
            s.prefs.theme = s.prefs.theme.next();
            let next = (s.prefs.theme != home::Theme::Graphite).then_some(ui::EXTRA);
            hold(&s, 56, next);
        }
        let updated = home::themed(
            SIZE.0,
            SIZE.1,
            SIZE.1,
            s.clock,
            None,
            None,
            &home::pins(&s),
            s.prefs.theme,
        )
        .image;
        demo_bar(&mut out, &updated, &mut s, true);
        demo_floating(&mut out, &s, to);
        drop(out.stdin.take());
        assert!(out.wait().unwrap().success());
        println!("{}", path.display());
    }

    impl Set {
        pub fn load(from: &Path) -> Self {
            Self {
                desks: ["1", "2", "3", "2p"]
                    .map(|name| {
                        let (w, h) = if name == "2p" {
                            (1600, 2560)
                        } else {
                            (2560, 1600)
                        };
                        read(&from.join(format!("desk-{name}.bgra")), w, h)
                    })
                    .into(),
                thumbs: (1..=6)
                    .map(|i| read(&from.join(format!("thumb-{i}.bgra")), 1280, 800))
                    .collect(),
                covers: (1..=3)
                    .map(|i| Arc::new(read(&from.join(format!("cover-{i}.bgra")), 384, 384)))
                    .collect(),
                from: from.into(),
            }
        }

        fn icon(&self, name: &str) -> Option<Rc<Image>> {
            let path = self.from.join(format!("icon-{name}.bgra"));
            path.exists().then(|| Rc::new(read(&path, 256, 256)))
        }

        fn song(&self, cover: usize, title: &str, artist: &str) -> Song {
            let player = Look {
                name: "Spotify".into(),
                icon: self.icon("spotify"),
            };
            let playing = Playing {
                app: "Spotify.exe".into(),
                title: title.into(),
                artist: artist.into(),
                state: Playback::Playing,
                controls: Controls {
                    play_pause: true,
                    next: true,
                    previous: true,
                },
                timeline: Some(Timeline {
                    start: 0,
                    end: 213 * SECOND,
                    position: 76 * SECOND,
                    updated: 1,
                    rate: 1.,
                }),
                art: self.covers.get(cover).cloned(),
            };
            Song::new(playing, player)
        }

        fn state(&self, windows: usize) -> State {
            // The number of the picture that stands for each window goes last.
            let list = [
                ("T3 Code.exe", "Repartir la cola de tareas", "t3", 2),
                (
                    "msedge.exe",
                    "Huerto en un balcón pequeño - Edge",
                    "edge",
                    3,
                ),
                ("explorer.exe", "Documentos", "files", 4),
                ("Code.exe", "cola.ts - tienda-demo", "vscode", 1),
                ("vlc.exe", "Atardecer en la costa.mp4", "playnite", 5),
                ("WindowsTerminal.exe", "PowerShell", "terminal", 6),
                ("Telegram.exe", "Telegram (3)", "telegram", 3),
                ("Discord.exe", "Discord", "discord", 2),
                ("notepad.exe", "notas.txt: Bloc de notas", "notepad", 4),
            ];
            let names = [
                "",
                "",
                "",
                "VS Code",
                "Vídeo",
                "Terminal",
                "Telegram",
                "Discord",
                "Bloc de notas",
            ];
            let catalog = launch::sample();
            let icons = catalog.iter().map(|a| {
                let name = match a.name.as_str() {
                    "T3 Code" => "t3",
                    "Edge" => "edge",
                    "Explorador" => "files",
                    "Playnite" => "playnite",
                    "Descargas" => "downloads",
                    "Documentos" => "documents",
                    "Steam" => "steam",
                    "Xbox" => "xbox",
                    "Bloc de notas" => "notepad",
                    "Spotify" => "spotify",
                    "Telegram" => "telegram",
                    "Terminal" => "terminal",
                    _ => return None,
                };
                self.icon(name)
            });
            State {
                icons: icons.collect(),
                filtered: launch::filtered(&catalog, ""),
                favorites: (0..6).collect(),
                catalog,
                windows: (0..windows)
                    .map(|i| Window {
                        hwnd: list[i].3,
                        pid: 1,
                        exe: list[i].0.into(),
                        title: list[i].1.into(),
                    })
                    .collect(),
                looks: (0..windows)
                    .map(|i| Look {
                        name: names[i].into(),
                        icon: self.icon(list[i].2),
                    })
                    .collect(),
                song: Some(self.song(0, "Marea baja", "Las Horas Azules")),
                volume: Some((64, false)),
                brightness: Some(80),
                battery: Some((84, false)),
                online: true,
                pad: Pad::Ready,
                clock: Clock {
                    hour: 18,
                    minute: 42,
                    weekday: 6,
                    day: 26,
                    month: 12,
                },
                now: 1,
                ..State::default()
            }
        }

        /// What the compositor adds on the console: each window from its top.
        fn thumbs(&self, c: &mut Canvas, frame: &Frame) {
            for &(hwnd, r) in &frame.thumbs {
                let img = &self.thumbs[hwnd as usize - 1];
                let h = r.w * img.h as i32 / img.w as i32;
                c.within(r);
                let s = Rect::new(r.x, r.y, r.w, h.max(r.h));
                c.image(img, Shape::of(s, 0.));
            }
            c.within(Rect::new(0, 0, c.w, c.h));
        }

        /// The start of the name picks the desktop behind.
        fn back(&self, name: &str, w: i32, h: i32) -> Desk {
            let i = match name.split('-').next() {
                _ if w < h => 3,
                Some("wall" | "files") => 0,
                Some("bright") => 2,
                _ => 1,
            };
            let desk = self.desks[i].scaled(w as usize, h as usize);
            // Their taskbar is 96 pixels tall at full size.
            Desk::new(desk, h - 96 * w / if w < h { 1600 } else { 2560 })
        }

        fn still(&self, to: &Path, name: &str, size: (i32, i32), frame: &Frame) {
            let mut img = Image::new(size.0, size.1, 0);
            let mut stage = Stage::new(0., true);
            stage.aim(frame, 0.);
            let desk = self.back(name, size.0, size.1);
            let back = match frame.palette.high {
                true => Ground::Plain(frame.palette.island),
                false => Ground::Desktop(&desk),
            };
            let mut c = img.canvas();
            stage.draw(&mut c, &back, 9.);
            self.thumbs(&mut c, frame);
            let mut out = ffmpeg(
                size,
                1,
                &to.join(format!("{name}.png")),
                &["-frames:v", "1"],
            );
            send(&mut out, &img);
            assert!(out.wait().unwrap().success());
            println!("{name}");
        }

        pub fn stills(&self, to: &Path, only: &str) {
            const WIDE: (i32, i32) = (2560, 1600);
            const TALL: (i32, i32) = (1600, 2560);
            let show = |name: &str, size: (i32, i32), s: &State| {
                if name.contains(only) {
                    self.still(to, name, size, &ui::frame(s, size.0, size.1));
                }
            };
            for folded in [false, true] {
                let name = if folded { "dock-folded" } else { "dock" };
                if name.contains(only) {
                    let s = self.state(4);
                    let mut img = self.desks[0].clone();
                    let pins: Vec<_> = s
                        .favorites
                        .iter()
                        .take(3)
                        .filter_map(|&i| s.icons[i].clone().map(|icon| (i, icon)))
                        .collect();
                    let strip = legion_panel::dock::Status {
                        clock: s.clock,
                        battery: s.battery,
                        signals: legion_panel::tray::Signals {
                            link: legion_panel::network::Link::WiFi,
                            sound: s.volume,
                        },
                        palette: ui::DARK,
                        folded,
                        width: WIDE.0,
                        height: WIDE.1 - 96,
                        copy: None,
                    }
                    .draw(None, &pins)
                    .image;
                    let (w, h) = (strip.w as i32, strip.h as i32);
                    let area = Rect::new((WIDE.0 - w) / 2, WIDE.1 - 96 - h - h / 6, w, h);
                    img.canvas().image(&strip, Shape::of(area, 0.));
                    let mut out = ffmpeg(
                        WIDE,
                        1,
                        &to.join(format!("{name}.png")),
                        &["-frames:v", "1"],
                    );
                    send(&mut out, &img);
                    assert!(out.wait().unwrap().success());
                }
            }
            let mut practice = Practice::default();
            let mut rehearse = |name: &str, size: (i32, i32), change: &dyn Fn(&mut Practice)| {
                change(&mut practice);
                if name.contains(only) {
                    self.still(to, name, size, &practice.frame(None, size.0, size.1));
                }
            };
            rehearse("practice-none", WIDE, &|_| {});
            rehearse("practice-pad", WIDE, &|p| {
                let pad = |buttons, x, rx, rt| {
                    Some(Sample {
                        buttons,
                        x,
                        rx,
                        rt,
                        ..Sample::default()
                    })
                };
                for (t, sample) in [
                    (0, pad(0, 0, 0, 0)),
                    (130, pad(0, 0, 0, 0)),
                    (140, pad(8, 0, 0, 0)),
                ]
                .into_iter()
                .chain([(160, pad(0x1208, 21_000, -14_000, 170))])
                {
                    p.poll(t, [sample, None, None, None]);
                }
            });
            rehearse("practice-reach", WIDE, &|p| {
                p.tab = Tab::Reach;
                for id in [ui::CARD, ui::CARD + 1, ui::CARD + 4, ui::PREV, ui::ACCEPT] {
                    p.press(id);
                }
            });
            rehearse("tall-practice-reach", TALL, &|_| {});
            rehearse("practice-guide", WIDE, &|p| p.tab = Tab::Guide);
            for n in [0, 1, 2, 4, 5, 9] {
                show(&format!("windows-{n}"), WIDE, &self.state(n));
            }
            let on = |tab: usize, selected: usize| {
                let mut s = self.state(4);
                s.nav.tab(tab);
                s.nav.select(selected);
                s
            };
            let sub = |tab: usize, page: Page, selected: usize| {
                let mut s = on(tab, 0);
                s.nav.push(page);
                s.nav.select(selected);
                s
            };
            show("apps", WIDE, &on(1, 1));
            show("files", WIDE, &sub(1, Page::Files, 0));
            show("files-tall", TALL, &sub(1, Page::Files, 3));
            show("music-1", WIDE, &on(2, 0));
            let mut s = on(2, 2);
            s.song = Some(self.song(
                1,
                "Canción para cuando anochece en la bahía",
                "Marta y los Faros",
            ));
            show("music-2", WIDE, &s);
            s.song = Some(self.song(2, "Norte", "Iker Sanz"));
            s.nav.select(5);
            show("music-3", WIDE, &s);
            s.song = Some(self.song(9, "Emisión en directo", ""));
            s.song.as_mut().unwrap().playing.timeline = None;
            show("music-no-cover", WIDE, &s);
            s.song = None;
            s.nav.select(1);
            show("music-none", WIDE, &s);
            show("controls", WIDE, &on(3, 0));
            let mut s = on(3, 2);
            s.volume = Some((30, true));
            s.battery = Some((12, false));
            show("controls-muted", WIDE, &s);
            show("options", WIDE, &sub(3, Page::Options, 1));
            show("help", WIDE, &on(4, 0));
            show("help-3", WIDE, &on(4, 8));
            show("library", WIDE, &sub(1, Page::Library, 1));
            show("library-2", WIDE, &sub(1, Page::Library, 10));
            // The touch keyboard covers the lower half while it is out.
            let mut s = sub(1, Page::Library, 0);
            s.write(true);
            show("library-typing", WIDE, &s);
            s.search("te");
            show("library-typing-te", WIDE, &s);
            s.pad = Pad::Missing;
            show("touch-library-typing", WIDE, &s);
            show("tall-touch-library-typing", TALL, &s);
            s.pad = Pad::Ready;
            s.search("steamy");
            show("library-typing-empty", WIDE, &s);
            s.keys = false;
            s.search("te");
            s.notice = "Abre el teclado con Legion L + B.".into();
            show("toast-typing", WIDE, &s);
            s.notice.clear();
            s.write(false);
            show("library-search", WIDE, &s);
            s.search("steamy");
            show("library-empty", WIDE, &s);
            let mut s = sub(1, Page::Edit, 2);
            s.editor = FavoriteEditor::begin(&s.favorites);
            show("edit", WIDE, &s);
            s.editor.toggle(6);
            s.nav.push(Page::Replace);
            show("replace", WIDE, &s);
            let mut s = sub(1, Page::Game, 0);
            s.game = Some(Game::App(6));
            show("game", WIDE, &s);
            let mut s = sub(1, Page::Matches, 0);
            s.matches = vec![1, 3];
            show("matches", WIDE, &s);
            // Without a pad.
            for (tab, name) in ["windows", "apps", "music", "controls", "help"]
                .iter()
                .enumerate()
            {
                let mut s = on(tab, 0);
                s.pad = Pad::Missing;
                show(&format!("touch-{name}"), WIDE, &s);
                show(&format!("tall-touch-{name}"), TALL, &s);
                s.pad = Pad::Ready;
                show(&format!("wall-{name}"), WIDE, &s);
                show(&format!("bright-{name}"), WIDE, &s);
                show(&format!("tall-{name}"), TALL, &s);
                show(&format!("small-{name}"), (1280, 800), &s);
            }
            let mut s = on(1, 0);
            s.pad = Pad::Held("A");
            show("toast", WIDE, &s);
            s.notice = "No se pudo confirmar el cambio. Usa Win + Tab si hace falta.".into();
            show("toast-tall", TALL, &s);
            let theme = Palette::system(0xff00_0000, 0xffff_ffff, 0xff1a_ebff, 0xff00_0000);
            for (tab, name) in ["windows", "apps", "music", "controls", "help"]
                .iter()
                .enumerate()
            {
                let mut s = on(tab, 0);
                s.palette = Some(theme);
                show(&format!("contrast-{name}"), WIDE, &s);
                if tab == 3 {
                    s.volume = Some((64, true));
                    show("contrast-muted", WIDE, &s);
                }
            }
        }

        pub fn film(&self, to: &Path) {
            use Action::*;
            const SIZE: (i32, i32) = (1920, 1200);
            const RATE: u32 = 60;
            // Seconds and what is pressed then.
            let script = [
                (1.1, Right),
                (1.4, Down),
                (1.9, NextTab),
                (2.7, Right),
                (2.9, Right),
                (3.4, NextTab),
                (4.6, Down),
                (4.8, Right),
                (5.3, NextTab),
                (6.0, Right),
                (6.1, Right),
                (6.2, Right),
                (6.3, Right),
                (6.7, Down),
                (7.0, Down),
                (7.4, NextTab),
                (8.4, NextTab),
                (9.0, PrevTab),
                (9.12, PrevTab),
                (9.24, PrevTab),
                (9.36, PrevTab),
                (14.6, Back),
            ];
            // The whole list, the magnifying glass, what is written and the list again.
            let search = [
                (10.2, None),
                (11.3, Some("")),
                (12.1, Some("t")),
                (12.3, Some("te")),
                (12.5, Some("tel")),
                (13.8, None),
            ];
            let mut s = self.state(4);
            let desk = self.back("wall", SIZE.0, SIZE.1);
            let mut stage = Stage::new(0.4, false);
            let mut img = self.desks[0].scaled(SIZE.0 as usize, SIZE.1 as usize);
            let mut out = ffmpeg(
                SIZE,
                RATE,
                to,
                &[
                    "-c:v", "libx264", "-preset", "slow", "-crf", "16", "-pix_fmt", "yuv420p",
                ],
            );
            let mut frame = ui::frame(&s, SIZE.0, SIZE.1);
            let (mut next, mut written) = (0, 0);
            let (mut worst, mut total, mut drawn) = (0f64, 0f64, 0u32);
            let mut calm_at = 0.;
            for n in 0..16 * RATE {
                let now = f64::from(n) / f64::from(RATE);
                if now >= 0.4 {
                    let mut again = (now - 0.4) < 0.001;
                    while next < script.len() && script[next].0 <= now {
                        let count = s.items();
                        if let Effect::Adjust(0, d) = s.nav.act(script[next].1, count) {
                            let (level, muted) = s.volume.unwrap();
                            s.volume = Some((level.saturating_add_signed(5 * d as i8), muted));
                        }
                        next += 1;
                        again = true;
                    }
                    while written < search.len() && search[written].0 <= now {
                        let text = search[written].1;
                        s.write(text.is_some());
                        s.search(text.unwrap_or_default());
                        written += 1;
                        again = true;
                    }
                    let seconds = (now as i64) * SECOND;
                    again |= seconds != s.now;
                    s.now = seconds;
                    if again {
                        frame = ui::frame(&s, SIZE.0, SIZE.1);
                        stage.aim(&frame, now);
                    }
                    let start = std::time::Instant::now();
                    stage.draw(&mut img.canvas(), &Ground::Desktop(&desk), now);
                    let spent = start.elapsed().as_secs_f64() * 1000.;
                    (worst, total, drawn) = (worst.max(spent), total + spent, drawn + 1);
                    if stage.busy(now) {
                        calm_at = now;
                    }
                }
                let mut shown = img.clone();
                if now - calm_at > 0.02 && now >= 0.4 {
                    self.thumbs(&mut shown.canvas(), &frame);
                }
                send(&mut out, &shown);
            }
            drop(out.stdin.take());
            assert!(out.wait().unwrap().success());
            println!(
                "draw: {:.2} ms mean, {worst:.2} ms worst",
                total / f64::from(drawn)
            );
        }
    }
}
