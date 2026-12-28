//! Portable preferences, with a staged preview for visual and input changes.
use crate::{
    home::Theme,
    icons,
    input::{Diagnostic, Pace, Profile, Zone},
    panel::Page,
    ui::{Density, Palette, Preferences, State},
};

pub const HUB: &[(Page, char)] = &[
    (Page::Appearance, icons::IMAGE),
    (Page::FileSettings, icons::FOLDER),
    (Page::Controller, icons::GAMEPAD_2),
    (Page::Touch, icons::HAND),
    (Page::Options, icons::PANEL_BOTTOM),
    (Page::Maintenance, icons::ZAP),
    (Page::Neo, icons::AUDIO_LINES),
];

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Surface {
    #[default]
    Dark,
    Light,
    Daylight,
    Contrast,
}
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Accent {
    #[default]
    Theme,
    Blue,
    Jade,
    Amber,
    Lilac,
    Rose,
}
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Size {
    #[default]
    Normal,
    Large,
    Largest,
}
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub struct Style {
    pub surface: Surface,
    pub accent: Accent,
    pub size: Size,
    pub calm: bool,
}

macro_rules! options {
    ($ty:ident, $($id:ident => $name:literal),+) => {
        impl $ty {
            const ALL: &'static [Self] = &[$(Self::$id),+];
            fn cycle(&mut self, step: i32) {
                let i = (*self as i32 + step.signum()).rem_euclid(Self::ALL.len() as i32);
                *self = Self::ALL[i as usize];
            }
            pub fn label(self) -> &'static str {
                match self { $(Self::$id => $name),+ }
            }
        }
    };
}
options!(Surface, Dark => "Oscuro", Light => "Claro", Daylight => "Claro de 7 a 20 h", Contrast => "Alto contraste");
options!(Accent, Theme => "Del fondo", Blue => "Azul", Jade => "Jade", Amber => "Ámbar", Lilac => "Lila", Rose => "Rosa");
options!(Size, Normal => "Normal", Large => "Grande", Largest => "Muy grande");
options!(Density, Auto => "Automática", Thumbs => "5 filas", Six => "6 filas");
options!(Zone, Normal => "Normal", Wide => "Amplia", Precise => "Pequeña");
options!(Pace, Normal => "Normal", Slow => "Lenta", Fast => "Rápida", Single => "Sin repetir");

impl Size {
    pub fn units(self) -> f32 {
        [0.29, 0.32, 0.35][self as usize]
    }
}

const LIGHT: Palette = Palette {
    high: false,
    island: 0xfff1_f4fa,
    inner: 0xffff_ffff,
    button: 0xffe1_e8f2,
    line: 0xffcd_d7e5,
    tick: 0xff75_8499,
    text: 0xff10_1d31,
    dim: 0xff43_5267,
    blue: 0xff13_54a7,
    on_blue: 0xffff_ffff,
    green: 0xff08_7149,
    red: 0xffa4_232e,
    go: 0xff0a_7050,
};

impl Style {
    pub fn palette(self, theme: Theme, hour: u16) -> Palette {
        if self.surface == Surface::Contrast {
            return Palette::system(0xff00_0000, 0xffff_ffff, 0xffff_e557, 0xff00_0000);
        }
        let dark = theme.palette(hour);
        let light = self.surface == Surface::Light
            || (self.surface == Surface::Daylight && (7..20).contains(&hour));
        let mut p = if light { LIGHT } else { dark };
        let pair = match self.accent {
            Accent::Theme => (dark.blue, theme.light_accent(hour)),
            Accent::Blue => (0xff8f_c7ff, LIGHT.blue),
            Accent::Jade => (0xff81_e4ce, 0xff00_6355),
            Accent::Amber => (0xffff_bc87, 0xff8c_4200),
            Accent::Lilac => (0xffc5_afff, 0xff62_36a5),
            Accent::Rose => (0xffff_a6c9, 0xff9a_2059),
        };
        p.blue = if light { pair.1 } else { pair.0 };
        p
    }
}

impl Preferences {
    pub fn palette(&self, hour: u16) -> Palette {
        self.style.palette(self.theme, hour)
    }
    pub fn reduced(&self) -> bool {
        self.lightweight || self.style.calm || self.style.surface == Surface::Contrast
    }

    pub fn previews_enabled(&self) -> bool {
        self.previews && !self.lightweight
    }
    /// Keep the v1 prefix readable by the previous portable build. Refuse a
    /// truncated or otherwise malformed extension as one indivisible unit.
    pub fn extension(&self) -> String {
        let s = self.style;
        let p = self.profile;
        let values = [
            s.surface as u8,
            s.accent as u8,
            s.size as u8,
            s.calm as u8,
            self.compact_files as u8,
            self.density as u8,
            self.folder_hints as u8,
            self.start_split as u8,
            self.always_sides as u8,
            self.flip_sides as u8,
            p.zone as u8,
            p.pace as u8,
            p.swap_xy as u8,
            p.swap_banks as u8,
            self.lightweight as u8,
            self.neo_read_aloud as u8,
            self.neo_r3 as u8,
        ];
        let mut out = "s3 ".to_owned();
        out.extend(values.map(|d| char::from(b'0' + d)));
        out
    }
    pub fn read_extension<'a>(&mut self, mut words: impl Iterator<Item = &'a str>) -> Option<()> {
        let mut bytes = [b'0'; 17];
        let prefix = match words.next()? {
            "s2" => &mut bytes[..16],
            "s3" => &mut bytes[..],
            _ => return None,
        };
        let value = words.next()?.as_bytes();
        if value.len() != prefix.len()
            || !value.iter().all(u8::is_ascii_digit)
            || words.next().is_some()
        {
            return None;
        }
        prefix.copy_from_slice(value);
        let v = bytes.map(|b| (b - b'0') as usize);
        let bit = |i: usize| [false, true].get(v[i]).copied();
        let next = Self {
            style: Style {
                surface: *Surface::ALL.get(v[0])?,
                accent: *Accent::ALL.get(v[1])?,
                size: *Size::ALL.get(v[2])?,
                calm: bit(3)?,
            },
            compact_files: bit(4)?,
            density: *Density::ALL.get(v[5])?,
            folder_hints: bit(6)?,
            start_split: bit(7)?,
            always_sides: bit(8)?,
            flip_sides: bit(9)?,
            profile: Profile {
                zone: *Zone::ALL.get(v[10])?,
                pace: *Pace::ALL.get(v[11])?,
                swap_xy: bit(12)?,
                swap_banks: bit(13)?,
            },
            lightweight: bit(14)?,
            neo_read_aloud: bit(15)?,
            neo_r3: bit(16)?,
            ..self.clone()
        };
        *self = next;
        Some(())
    }
}

impl State {
    pub fn look(&self) -> &Preferences {
        if self.nav.page() == Page::Appearance {
            self.pending_settings.as_ref().unwrap_or(&self.prefs)
        } else {
            &self.prefs
        }
    }
    pub fn trial(&self) -> Profile {
        self.pending_settings
            .as_ref()
            .unwrap_or(&self.prefs)
            .profile
    }
    pub fn required_control(&self) -> Option<usize> {
        self.diagnostic.required(self.prefs.profile, self.trial())
    }
    pub fn settings_page(&mut self, page: Page) {
        if matches!(page, Page::Controller | Page::Appearance) {
            self.pending_settings = Some(self.prefs.clone());
            self.diagnostic = Diagnostic::default();
        }
        if page == Page::PadTest {
            self.diagnostic = Diagnostic::default();
        }
        self.nav.push(page);
        if page == Page::Appearance {
            self.nav.select(self.prefs.theme as usize)
        }
    }
    pub fn discard_settings(&mut self) {
        self.pending_settings = None;
        self.diagnostic = Diagnostic::default();
    }
    pub fn reset_selection(&mut self) {
        if self.nav.page() != Page::Controller || self.nav.selected() >= 4 {
            return self.reset_trial();
        }
        if let Some(p) = &mut self.pending_settings {
            let before = p.profile;
            match self.nav.selected() {
                0 => p.profile.zone = Zone::default(),
                1 => p.profile.pace = Pace::default(),
                2 => p.profile.swap_xy = false,
                3 => p.profile.swap_banks = false,
                _ => return,
            }
            if p.profile != before {
                self.diagnostic = Diagnostic::default();
            }
        }
    }
    pub fn reset_trial(&mut self) {
        if let Some(p) = &mut self.pending_settings {
            match self.nav.page() {
                Page::Appearance => {
                    p.theme = Theme::Auto;
                    p.style = Style::default();
                }
                Page::Controller => {
                    p.profile = Profile::default();
                    self.diagnostic = Diagnostic::default();
                }
                _ => {}
            }
        }
    }
    /// Only the page being edited can commit. Ignore changes to other pages
    /// made while the preview was open.
    pub fn apply_settings(&mut self) -> bool {
        let Some(p) = &self.pending_settings else {
            return false;
        };
        match self.nav.page() {
            Page::Appearance => {
                self.prefs.theme = p.theme;
                self.prefs.style = p.style;
            }
            Page::Controller if self.required_control().is_none() => self.prefs.profile = p.profile,
            _ => return false,
        }
        self.discard_settings();
        true
    }
    /// Only direct preferences request a write. Profile and appearance
    /// changes remain provisional until Apply.
    pub fn change_setting(&mut self, i: usize, by: i32) -> bool {
        let p = &mut self.prefs;
        match self.nav.page() {
            Page::Appearance => {
                if let Some(p) = &mut self.pending_settings {
                    match i {
                        0..5 => p.theme = Theme::from_code(i as u8),
                        5 => p.style.surface.cycle(by),
                        6 => p.style.accent.cycle(by),
                        7 => p.style.size.cycle(by),
                        8 => p.style.calm = !p.style.calm,
                        _ => {}
                    }
                }
                return false;
            }
            Page::Controller => {
                if let Some(p) = &mut self.pending_settings {
                    match i {
                        0 => p.profile.zone.cycle(by),
                        1 => p.profile.pace.cycle(by),
                        2 => p.profile.swap_xy ^= true,
                        3 => p.profile.swap_banks ^= true,
                        _ => return false,
                    }
                    self.diagnostic = Diagnostic::default();
                }
                return false;
            }
            Page::FileSettings => match i {
                0 => {
                    p.compact_files = !p.compact_files;
                    if p.compact_files {
                        p.start_split = false;
                        self.file_tabs.split = false;
                    }
                }
                1 => p.density.cycle(by),
                2 => {
                    p.start_split = !p.start_split;
                    if p.start_split {
                        p.compact_files = false
                    }
                    self.file_tabs.split = p.start_split;
                }
                3 => p.folder_hints = !p.folder_hints,
                _ => return false,
            },
            Page::Touch => match i {
                0 => p.always_sides ^= true,
                1 => p.flip_sides ^= true,
                2 => p.left = (p.left - by.signum()).clamp(-2, 2),
                3 => p.right = (p.right - by.signum()).clamp(-2, 2),
                _ => return false,
            },
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        input::Sample,
        ui::{self, Pad},
    };

    #[test]
    fn preview_cancel_apply_and_system_contrast_are_independent() {
        let mut s = State::default();
        s.settings_page(Page::Appearance);
        s.change_setting(3, 1);
        s.change_setting(5, 1);
        s.change_setting(6, -1);
        s.change_setting(7, -1);
        s.change_setting(8, 1);
        let preview = s.look().clone();
        assert_eq!(s.prefs, Preferences::default());
        assert_eq!(
            preview.style,
            Style {
                surface: Surface::Light,
                accent: Accent::Rose,
                size: Size::Largest,
                calm: true
            }
        );
        assert_eq!(
            ui::frame(&s, 1280, 800).palette,
            preview.palette(s.clock.hour)
        );
        s.palette = Some(Palette::system(1, 2, 3, 4));
        assert_eq!(ui::frame(&s, 1280, 800).palette, s.palette.unwrap());
        s.discard_settings();
        assert_eq!(s.look(), &Preferences::default());
        assert!(!s.apply_settings());
        s.pending_settings = Some(preview.clone());
        s.prefs.no_pad = true;
        assert!(s.apply_settings());
        assert_eq!(s.prefs.theme, Theme::Ember);
        assert_eq!(s.prefs.style, preview.style);
        assert!(s.prefs.reduced() && s.prefs.no_pad);
    }

    #[test]
    fn valid_settings_roundtrip_and_a_damaged_tail_cannot_remap_input() {
        let mut p = Preferences {
            always_sides: true,
            flip_sides: true,
            folder_hints: true,
            start_split: true,
            density: Density::Thumbs,
            lightweight: true,
            neo_read_aloud: false,
            neo_r3: true,
            ..Default::default()
        };
        p.style = Style {
            surface: Surface::Contrast,
            accent: Accent::Lilac,
            size: Size::Large,
            calm: true,
        };
        p.profile = Profile {
            zone: Zone::Precise,
            pace: Pace::Single,
            swap_xy: true,
            swap_banks: true,
        };
        let text = p.extension();
        for end in 0..text.len() {
            let mut other = Preferences::default();
            assert!(
                other
                    .read_extension(text[..end].split_whitespace())
                    .is_none()
            );
            assert_eq!(other, Preferences::default());
        }
        for i in 3..text.len() {
            let mut bad = text.clone();
            bad.replace_range(i..i + 1, "9");
            let mut other = Preferences::default();
            assert!(other.read_extension(bad.split_whitespace()).is_none());
            assert_eq!(other, Preferences::default());
        }
        let mut other = Preferences::default();
        other.read_extension(text.split_whitespace()).unwrap();
        assert_eq!(other, p);
        let mut old = String::from("s2 ");
        old.push_str(&text[3..text.len() - 1]);
        other.read_extension(old.split_whitespace()).unwrap();
        assert_eq!(other, Preferences { neo_r3: false, ..p });
        assert!(
            other
                .read_extension(format!("{text} extra").split_whitespace())
                .is_none()
        );
        assert!(!other.neo_r3);
    }

    #[test]
    fn a_single_factory_reset_keeps_the_other_fields_and_never_approves_a_new_setting() {
        let initial = Profile {
            zone: Zone::Precise,
            pace: Pace::Single,
            swap_xy: true,
            swap_banks: true,
        };
        for (index, expected) in [
            Profile {
                zone: Zone::Normal,
                ..initial
            },
            Profile {
                pace: Pace::Normal,
                ..initial
            },
            Profile {
                swap_xy: false,
                ..initial
            },
            Profile {
                swap_banks: false,
                ..initial
            },
        ]
        .into_iter()
        .enumerate()
        {
            let mut s = State::default();
            s.prefs.profile = initial;
            s.settings_page(Page::Controller);
            s.nav.select(index);
            s.reset_selection();
            assert_eq!(s.prefs.profile, initial);
            assert_eq!(s.trial(), expected);
            assert!(s.apply_settings());
            assert_eq!(s.prefs.profile, expected);
            s.nav.back();
            s.settings_page(Page::Controller);
            s.change_setting(0, -1);
            s.nav.select(1);
            s.reset_selection();
            assert!(!s.apply_settings());
            s.nav.select(5);
            s.reset_selection();
            assert!(s.apply_settings());
            assert_eq!(s.prefs.profile, Profile::default());
        }
    }

    #[test]
    fn input_changes_require_a_trial_and_reset_can_always_restore_the_default() {
        let mut s = State::default();
        s.settings_page(Page::Controller);
        assert!(!s.change_setting(2, 1));
        assert!(!s.apply_settings());
        assert_eq!(s.prefs.profile, Profile::default());
        assert_eq!(s.required_control(), Some(0));
        s.settings_page(Page::PadTest);
        let profile = s.trial();
        assert!(!s.apply_settings());
        let mut t = 0;
        for key in [0x1000, 0x4000, 0x8000] {
            for buttons in [0, 0, key, 0] {
                s.diagnostic.sample(
                    t,
                    Some(0),
                    Sample {
                        buttons,
                        ..Default::default()
                    },
                    profile,
                );
                t += 150;
            }
        }
        assert_eq!(s.required_control(), None);
        s.nav.back();
        assert!(s.apply_settings());
        assert!(s.prefs.profile.swap_xy);
        s.nav.back();
        s.settings_page(Page::Controller);
        s.change_setting(1, 1);
        assert!(!s.apply_settings());
        s.reset_trial();
        assert!(s.apply_settings());
        assert_eq!(s.prefs.profile, Profile::default());
    }

    #[test]
    fn left_handed_controls_swap_hit_areas_without_turning_off_touch() {
        let mut s = State {
            pad: Pad::Ready,
            ..Default::default()
        };
        s.settings_page(Page::Touch);
        assert!(!s.touch());
        s.change_setting(0, 1);
        let before = ui::frame(&s, 1280, 800);
        s.change_setting(1, 1);
        let after = ui::frame(&s, 1280, 800);
        for (a, b) in [(ui::PREV, ui::NEXT), (ui::BACK, ui::ACCEPT)] {
            assert_eq!(
                before.target(a).unwrap().area,
                after.target(b).unwrap().area
            );
        }
        s.change_setting(0, 1);
        s.pad = Pad::Missing;
        assert!(s.touch());
    }

    #[test]
    fn compact_and_split_cannot_hide_each_other() {
        let mut s = State::default();
        s.settings_page(Page::FileSettings);
        assert!(s.change_setting(2, 1));
        assert!(s.prefs.start_split && s.file_tabs.split && !s.prefs.compact_files);
        assert!(s.change_setting(0, 1));
        assert!(!s.prefs.start_split && !s.file_tabs.split && s.prefs.compact_files);
        assert!(s.change_setting(2, 1));
        assert!(s.prefs.start_split && s.file_tabs.split && !s.prefs.compact_files);
    }

    #[test]
    fn all_palette_text_and_accent_pairs_have_readable_contrast() {
        fn luminance(c: u32) -> f64 {
            let linear = |v: u32| {
                let n = (v & 255) as f64 / 255.;
                if n <= 0.04045 {
                    n / 12.92
                } else {
                    ((n + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(c >> 16) + 0.7152 * linear(c >> 8) + 0.0722 * linear(c) + 0.05
        }
        for &surface in Surface::ALL {
            for &accent in Accent::ALL {
                let style = Style {
                    surface,
                    accent,
                    ..Default::default()
                };
                for hour in 0..24 {
                    for code in 0..5 {
                        let p = style.palette(Theme::from_code(code), hour);
                        let check = |a, b| {
                            let ratio = luminance(a) / luminance(b);
                            assert!(ratio.max(1. / ratio) >= 4.5, "{style:?}, {a:x} {b:x}");
                        };
                        for bg in [p.island, p.inner, p.button] {
                            for ink in [p.text, p.dim, p.blue] {
                                check(ink, bg);
                            }
                        }
                        check(p.blue, p.on_blue);
                    }
                }
            }
        }
    }
}
