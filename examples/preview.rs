//! Renders the panel on the Mac with the code the console runs.
//! cargo run --release --example preview -- <material> <output> [film | part of a name]
//! cargo run --release --example preview -- --demo <output> [icon directory]  (no material required)
#[cfg(windows)]
fn main() {}

#[cfg(not(windows))]
fn main() {
    let mut args = std::env::args_os().skip(1).map(std::path::PathBuf::from);
    let (Some(from), Some(to)) = (args.next(), args.next()) else {
        eprintln!(
            "preview <material> <output> [film | part of a name]\npreview --demo <output> [icon directory]"
        );
        std::process::exit(2);
    };
    std::fs::create_dir_all(&to).unwrap();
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

    fn demo_state(from: Option<&Path>) -> State {
        use legion_panel::icons;
        let apps = [
            ("Notas", icons::PENCIL, 0xffffce7b),
            ("Galería", icons::IMAGE, 0xffa4bcff),
            ("Terminal", icons::TERMINAL, 0xff71e2c0),
            ("Mapas", icons::GLOBE, 0xff86d5ff),
            ("Carpetas", icons::FOLDER, 0xffffa176),
            ("Reloj", icons::CLOCK, 0xffd5aafa),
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
            apps.iter().map(|(name, _, _)| *name).collect()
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
                .map(|&(_, glyph, color)| {
                    let mut img = Image::new(160, 160, 0);
                    let mut c = img.canvas();
                    c.fill(Shape::new(0., 0., 160., 160., 42.), color);
                    c.icon(glyph, 96., 80., 80., 0xff111c35);
                    Some(Rc::new(img))
                })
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
                link: legion_panel::network::Link::WiFi,
                bluetooth: legion_panel::tray::Bluetooth::On,
                output: Some("Altavoces".into()),
                power: legion_panel::tray::Power {
                    plugged: Some(false),
                    remaining: Some(11100),
                },
            },
            area,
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

    pub fn demo(to: &Path, from: Option<&Path>) {
        use legion_panel::{
            files::Listing,
            icons,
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
        hold(&s, 81, Some(ui::EXTRA));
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
        hold(&s, 33, None);
        let name = entries[2].label();
        for c in name.chars() {
            s.work.type_char(c);
            hold(&s, 6, None);
        }
        hold(&s, 36, Some(ui::CARD));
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
        s.notice = "Cambios guardados.".into();
        hold(&s, 84, None);
        s.notice.clear();
        s.nav.tab(3);
        hold(&s, 56, None);
        s.nav.select(7);
        hold(&s, 35, Some(ui::CARD + 7));
        s.nav.push(Page::Options);
        hold(&s, 45, None);
        s.nav.select(4);
        hold(&s, 54, Some(ui::EXTRA));
        for _ in 0..4 {
            s.prefs.theme = s.prefs.theme.next();
            let next = (s.prefs.theme != home::Theme::Graphite).then_some(ui::EXTRA);
            hold(&s, 56, next);
        }
        let updated = home::themed(
            SIZE.0,
            SIZE.1,
            s.clock,
            None,
            None,
            &home::pins(&s),
            s.prefs.theme,
        )
        .image;
        demo_bar(&mut out, &updated, &mut s, true);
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
