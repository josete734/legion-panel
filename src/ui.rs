//! What the panel shows, as plain data and drawing. No window handle is used
//! here, so previews and tests go through the same code as the console.
//! Sizes are in units of `Layout::unit`, positions in pixels.

use crate::{
    canvas::{
        Canvas,
        Face::{self, Display, Medium, Semi},
        Image, Shape, excerpt_lines, fit, legible, measure, mix, tabular, wrap,
    },
    desktop::Window,
    icons,
    launch::{App, FavoriteEditor},
    layout::{Layout, Rect},
    media::{Playback, Playing},
    panel::{CONTROLS, MUSIC, Nav, OPTIONS, PAD_SETTING, Page},
    tasks::{Command as Task, Tasks},
};
use std::{rc::Rc, time::Duration};

#[path = "files_ui.rs"]
mod files_ui;
#[path = "keyboard_ui.rs"]
pub mod keyboard_ui;
#[path = "onboarding_ui.rs"]
mod onboarding_ui;
#[path = "settings_ui.rs"]
mod settings_ui;

pub const BACK: usize = 4;
pub const ACCEPT: usize = 5;
pub const PREV: usize = 6;
pub const NEXT: usize = 7;
pub const EXTRA: usize = 8;
pub const HEADER_BACK: usize = 9;
pub const TAB: usize = 10;
pub const SORT: usize = TAB + crate::panel::TABS.len();
const _: () = assert!(SORT < PREV_PAGE);
pub const PREV_PAGE: usize = 16;
pub const NEXT_PAGE: usize = 17;
pub const FIND: usize = 18;
pub const FILES: usize = 19;
/// The three ranges below add the position of the item on the screen.
pub const CARD: usize = 20;
// Files has at most six active items. These targets are private to that page.
pub const FILE_PLACE: usize = CARD + 7;
pub const FILE_SPLIT: usize = FILE_PLACE + 7;
pub const FILE_EXIT: usize = FILE_SPLIT + 1;
pub const FILE_OTHER: usize = FILE_EXIT + 1;
const _: () = assert!(FILE_OTHER < DEEPER);
// Reserved above the largest page of cards, below the stepper controls.
pub const DEEPER: usize = 37;
pub const PASTE_HERE: usize = 38;
pub const FILE_TAB: usize = 39;
pub const LESS: usize = 40;
pub const MORE: usize = 60;
pub const LIMIT: usize = crate::keyboard::LIMIT;

/// How an app or window looks, as far as Windows has told.
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub name: String,
    pub icon: Option<Rc<Image>>,
}

pub enum Game {
    App(usize),
    Window(Window),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pad {
    /// Reading is switched off in the options.
    Off,
    #[default]
    Missing,
    /// Nothing is accepted until this control is released.
    Held(&'static str),
    Ready,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub hour: u16,
    pub minute: u16,
    /// Sunday is 0, as in SYSTEMTIME.
    pub weekday: u16,
    pub day: u16,
    pub month: u16,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    #[default]
    Auto,
    Thumbs,
    Six,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub style: crate::settings::Style,
    pub profile: crate::input::Profile,
    pub always_sides: bool,
    pub flip_sides: bool,
    pub lightweight: bool,
    pub neo_read_aloud: bool,
    pub neo_r3: bool,
    pub start_split: bool,
    pub folder_hints: bool,
    pub compact_files: bool,
    pub density: Density,
    pub theme: crate::home::Theme,
    pub solid: bool,
    pub previews: bool,
    pub no_pad: bool,
    pub dock: bool,
    pub reserved: bool,
    /// The desktop leaves the Windows taskbar in sight.
    pub taskbar: bool,
    pub modules: crate::dock::Modules,
    pub left: i32,
    pub right: i32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            style: Default::default(),
            profile: Default::default(),
            always_sides: false,
            flip_sides: false,
            lightweight: false,
            neo_read_aloud: true,
            neo_r3: false,
            start_split: false,
            folder_hints: false,
            compact_files: false,
            density: Density::Auto,
            theme: crate::home::Theme::Auto,
            solid: false,
            previews: true,
            no_pad: false,
            dock: false,
            reserved: true,
            taskbar: false,
            modules: crate::dock::Modules::default(),
            left: 0,
            right: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Song {
    pub playing: Playing,
    pub player: Look,
    tint: u32,
}
impl Song {
    pub fn new(playing: Playing, player: Look) -> Self {
        let tint = playing.art.as_ref().map_or(CORAL, |art| tint(art));
        Self {
            playing,
            player,
            tint,
        }
    }
    pub fn sounding(&self) -> bool {
        self.playing.state == Playback::Playing
    }
}

/// A file name without its extension, however it is written.
pub fn stem(exe: &str) -> &str {
    match exe
        .len()
        .checked_sub(4)
        .and_then(|i| exe.split_at_checked(i))
    {
        Some((name, end)) if !name.is_empty() && end.eq_ignore_ascii_case(".exe") => name,
        _ => exe,
    }
}

const CORAL: u32 = 0xffff_7a57;

/// A light, lively version of the colour that stands out most in a cover.
fn tint(art: &Image) -> u32 {
    const HUES: usize = 24;
    let mut bins = [[0f32; 4]; HUES];
    for p in &art.px {
        let [b, g, r, _] = p.to_le_bytes().map(f32::from);
        let (top, low) = (r.max(g).max(b), r.min(g).min(b));
        // Vivid pixels count far more than large dull areas.
        let weight = (top - low) * (top - low);
        if weight < 400. {
            continue;
        }
        let bin = &mut bins[(hue(r, g, b) * HUES as f32) as usize % HUES];
        for (sum, v) in bin.iter_mut().zip([r, g, b, 1.]) {
            *sum += v * weight;
        }
    }
    let score =
        |i: usize| bins[i][3] + (bins[(i + 1) % HUES][3] + bins[(i + HUES - 1) % HUES][3]) / 2.;
    let best = (0..HUES)
        .max_by(|&a, &b| score(a).total_cmp(&score(b)))
        .unwrap_or(0);
    let [r, g, b, weight] = bins[best];
    // Barely any colour in the whole picture: stay neutral.
    if weight < art.px.len() as f32 * 60. {
        return 0xffd6_d6db;
    }
    let [r, g, b] = [r, g, b].map(|v| v / weight);
    // Blue and violet look darker, and the ink on top is dark.
    (67..=90)
        .map(|l| from_hsl(hue(r, g, b), 0.88, l as f32 / 100.))
        .find(|&c| luminance(c) > 0.36)
        .unwrap_or(0xffd6_d6db)
}

/// How bright a colour looks, from 0 to 1.
fn luminance(color: u32) -> f32 {
    let [b, g, r, _] = color.to_le_bytes().map(|v| (f32::from(v) / 255.).powf(2.2));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn hue(r: f32, g: f32, b: f32) -> f32 {
    let (top, low) = (r.max(g).max(b), r.min(g).min(b));
    let d = (top - low).max(1e-6);
    let h = if top == r {
        (g - b) / d
    } else if top == g {
        2. + (b - r) / d
    } else {
        4. + (r - g) / d
    };
    (h / 6.).rem_euclid(1.)
}

fn from_hsl(h: f32, s: f32, l: f32) -> u32 {
    let a = s * l.min(1. - l);
    let channel = |n: f32| {
        let k = (n + h * 12.) % 12.;
        ((l - a * (k - 3.).min(9. - k).clamp(-1., 1.)) * 255.).round() as u32
    };
    0xff00_0000 | channel(0.) << 16 | channel(8.) << 8 | channel(4.)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// The colours are the user's own high contrast theme.
    pub high: bool,
    pub island: u32,
    pub inner: u32,
    pub button: u32,
    pub line: u32,
    pub tick: u32,
    pub text: u32,
    pub dim: u32,
    pub blue: u32,
    pub on_blue: u32,
    pub green: u32,
    pub red: u32,
    pub go: u32,
}

pub const DARK: Palette = Palette {
    high: false,
    island: 0xff09_0b0c,
    inner: 0xff20_262e,
    button: 0xff2b_3038,
    line: 0xff34_3844,
    tick: 0xff41_4854,
    text: 0xfffa_fafc,
    dim: 0xffae_b5c2,
    blue: 0xff91_c9ff,
    on_blue: 0xff06_2433,
    green: 0xff29_d255,
    red: 0xffd6_332d,
    go: 0xff38_c778,
};

impl Palette {
    pub fn system(window: u32, text: u32, highlight: u32, on_highlight: u32) -> Self {
        Self {
            high: true,
            island: window,
            inner: window,
            button: window,
            line: text,
            tick: window,
            text,
            dim: text,
            blue: highlight,
            on_blue: on_highlight,
            green: highlight,
            red: text,
            go: highlight,
        }
    }
}

/// Everything the panel knows while it is open.
#[derive(Default)]
pub struct State {
    pub nav: Nav,
    pub files: crate::files::Browser,
    pub file_tabs: crate::files::Tabs,
    pub folder_hint: Option<(usize, String)>,
    pub work: Tasks,
    /// Outside `work`: leaving a page or the panel does not end it.
    pub copy: Option<crate::tasks::Copying>,
    pub rehearsal: bool,
    pub startup: crate::startup::Startup,
    pub report: crate::shell_policy::Report,
    pub readings: u32,
    pub read_at: Clock,
    pub windows: Vec<Window>,
    /// In the order of `windows`. May be shorter while icons load.
    pub looks: Vec<Look>,
    pub matches: Vec<usize>,
    pub catalog: Vec<App>,
    /// In the order of `catalog`. May be shorter while icons load.
    pub icons: Vec<Option<Rc<Image>>>,
    pub file_icons: std::collections::HashMap<&'static str, Rc<Image>>,
    pub favorites: Vec<usize>,
    /// Only the rehearsal dock updates these, from its caption-free snapshot.
    pub home_open: [bool; 4],
    pub editor: FavoriteEditor,
    pub library: crate::library::Library,
    pub draft: Option<crate::library::Library>,
    pub filtered: Vec<usize>,
    pub query: String,
    /// The query is being written on the touch keyboard, or at least it was
    /// asked for.
    pub typing: bool,
    pub board: Option<crate::keyboard::Keyboard>,
    /// The pad is of that keyboard and not of the panel.
    pub keys: bool,
    pub game: Option<Game>,
    pub song: Option<Song>,
    pub volume: Option<(u8, bool)>,
    pub brightness: Option<u8>,
    pub clock: Clock,
    /// As a FILETIME, for the position of the song.
    pub now: i64,
    pub battery: Option<(u8, bool)>,
    pub online: bool,
    pub tray: crate::tray::Details,
    pub area: crate::area::Listing,
    pub own_tray: bool,
    pub mixer: crate::mixer::Listing,
    pub pad: Pad,
    pub prefs: Preferences,
    pub pending_settings: Option<Preferences>,
    pub diagnostic: crate::input::Diagnostic,
    pub maintenance: crate::maintenance::Maintenance,
    pub neo: crate::neo::Conversation,
    pub notice: String,
    pub palette: Option<Palette>,
}

impl State {
    /// Only start a voice shortcut on a main tab or Neo's idle page.
    /// The host additionally requires a live, foreground, allowed session.
    pub fn voice_shortcut(&self) -> bool {
        self.prefs.neo_r3
            && !self.prefs.no_pad
            && !self.typing
            && !self.keys
            && self.board.is_none()
            && !self.work.busy
            && self.neo.phase() == crate::neo::Phase::Idle
            && (crate::panel::TABS.contains(&self.nav.page()) || self.nav.page() == Page::Neo)
    }

    pub fn file_window(&self) -> bool {
        self.nav.page() == Page::Files
            && !self.typing
            && self.board.is_none()
            && !self.prefs.compact_files
    }

    /// Update the page stride before asking for icons or handling touches.
    /// A hot-plug keeps the same absolute selection.
    pub fn sync_file_layout(&mut self) {
        let thumbs = match self.prefs.density {
            Density::Auto => self.touch(),
            Density::Thumbs => true,
            Density::Six => false,
        };
        self.nav
            .set_thumb_files(self.file_window() && !self.files.home() && thumbs);
    }

    /// Only a completed pair of samples gets a fresh stamp. A failed
    /// request must never make the preceding result look current.
    pub fn finish_reading(&mut self, report: crate::shell_policy::Report, at: Clock) {
        self.report = report;
        if matches!(report, crate::shell_policy::Report::Observed { .. }) {
            self.readings = self.readings.saturating_add(1);
            self.read_at = at;
        }
    }

    fn tab_names(&self) -> [String; 2] {
        let current = if self.files.home() {
            "Carpetas".into()
        } else {
            self.files.title()
        };
        let other = self.file_tabs.other_title().unwrap_or_else(|| {
            if self.work.transfer.is_some() {
                "Elegir destino".into()
            } else {
                "Otra carpeta".into()
            }
        });
        if current == other {
            [format!("1 · {current}"), format!("2 · {current}")]
        } else if self.file_tabs.second() {
            [other, current]
        } else {
            [current, other]
        }
    }

    /// An empty destination has no row for A or a tap to select. Offer
    /// exactly one action there, leading to the normal confirmation.
    pub fn paste_in_empty_folder(&self) -> Option<&crate::files::Operation> {
        if !self.files.list.entries.is_empty() {
            return None;
        }
        self.paste_here()
    }

    pub fn can_switch_files(&self) -> bool {
        self.nav.page() == Page::Files
            && !self.typing
            && self.board.is_none()
            && !self.work.busy
            && !self.files.loading
    }

    /// From the first screen of a tab, going back closes it if there is another.
    pub fn closes_tab(&self) -> bool {
        self.nav.page() == Page::Files && self.files.home() && self.file_tabs.has_other()
    }

    /// The progress screen is the confirmation page with nothing to confirm.
    pub fn showing_copy(&self) -> bool {
        self.nav.page() == Page::Confirm && self.work.request.is_none() && self.copy.is_some()
    }

    pub fn can_cancel_copy(&self) -> bool {
        use crate::files::CopyStage;
        self.showing_copy()
            && self
                .copy
                .as_ref()
                .is_some_and(|c| c.stage != CopyStage::Cancelling)
    }

    fn preview_index(&self) -> Option<usize> {
        if let Some(crate::tasks::Target::Entry(_, at)) = self.work.menu.as_ref().map(|m| &m.target)
        {
            return Some(*at);
        }
        None
    }

    pub fn preview_neighbours(&self) -> [Option<usize>; 2] {
        if self.nav.page() != Page::Preview || self.work.busy {
            return [None; 2];
        }
        self.preview_index()
            .map_or([None; 2], |at| self.files.preview_neighbours(at))
    }

    /// A batch that stopped after `done` items. What was done can be undone,
    /// so the rest of a move does not hide that.
    pub fn keep_partial(
        &mut self,
        operation: &crate::files::Operation,
        undo: Option<Box<crate::files::Undo>>,
        done: usize,
    ) {
        // With nothing done, what could be undone or pasted stays.
        if done == 0 {
            return;
        }
        self.work.undo = undo;
        if matches!(operation.kind(), crate::files::Operation::Move(_)) {
            self.work.transfer = None;
        }
    }

    pub fn file_actions(&self, index: Option<usize>) -> Option<crate::tasks::Menu> {
        if self.nav.page() != Page::Files || self.work.busy || self.typing {
            return None;
        }
        let mut menu = crate::tasks::Menu::files(&self.files, index, self.work.transfer.is_some())?;
        if self.paste_here().is_none() {
            menu.entries.retain(|entry| *entry != Task::Paste);
        }
        if !self.files.selecting()
            && self
                .work
                .undo
                .as_ref()
                .is_some_and(|ticket| ticket.applies_to(&self.files.location))
        {
            // The pad opens the row menu when a folder isn't empty.
            // Keep the first action on the row about the row itself.
            // «Abrir» and «Abrir con…» stay together, as pasting and not.
            let pair = |e: &Task| matches!(e, Task::OpenWith | Task::CancelTransfer);
            let at = menu.entries.iter().rposition(pair);
            let at = at.map_or(usize::from(index.is_some()), |i| i + 1);
            menu.entries.insert(at, Task::Undo);
        }
        if self.copy.is_some() {
            menu.entries.insert(0, Task::CopyStatus);
        }
        if self.file_window() && !self.files.selecting() {
            menu.entries.push(if self.file_tabs.split {
                Task::OnePane
            } else {
                Task::TwoPanes
            });
        }
        if self.file_tabs.has_other() && !self.files.selecting() {
            menu.entries.push(Task::CloseTab);
        }
        Some(if self.rehearsal {
            menu.internal_only()
        } else {
            menu
        })
    }

    pub fn paste_here(&self) -> Option<&crate::files::Operation> {
        use crate::files::Operation;
        let op = self.work.transfer.as_ref()?;
        let files = &self.files;
        if self.nav.page() != Page::Files
            || self.work.busy
            || self.typing
            || files.home()
            || files.read_only()
            || files.loading
            || files.failed
            || files.list.partial
            || !files.query.is_empty()
            || files.selecting()
        {
            return None;
        }
        let fits = |step: &Operation| match step {
            Operation::Copy(item) | Operation::Move(item) => !item.in_source_tree(files),
            _ => false,
        };
        op.steps().iter().all(fits).then_some(op)
    }

    /// The row that takes the search to the folders below: the last in sight
    /// while typing, and the only one when nothing here matches. Otherwise it is
    /// a button under the list.
    pub fn deeper_row(&self) -> Option<usize> {
        let here = self.files.count();
        let row =
            self.nav.page() == Page::Files && self.files.deeper() && (self.typing || here == 0);
        row.then_some(here.min(FOUND - 1))
    }
    /// The file or folder on a row, that may be about something else.
    pub fn file_at(&self, i: usize) -> Option<&crate::files::Entry> {
        self.files.at(i).filter(|_| self.deeper_row() != Some(i))
    }

    pub fn items(&self) -> usize {
        match self.nav.page() {
            Page::Windows => self.windows.len(),
            Page::Matches => self.matches.len(),
            Page::Apps => self.favorites.len() + 2,
            Page::Files => match self.deeper_row() {
                Some(row) => row + 1,
                None if self.typing => self.files.count().min(FOUND),
                None if self.paste_in_empty_folder().is_some() => 1,
                None => self.files.count(),
            },
            Page::Actions => self.work.menu.as_ref().map_or(0, |m| m.entries.len()),
            Page::Name | Page::Preview => 1,
            Page::Confirm if self.showing_copy() => 2 * usize::from(self.can_cancel_copy()),
            Page::Confirm if self.work.busy => 0,
            Page::Confirm => 2,
            Page::Library if self.typing => self.filtered.len().min(FOUND),
            Page::LibraryOptions => 4 + usize::from(self.library.has_hidden()),
            Page::LibraryOrder => crate::library::Order::ALL.len(),
            Page::Library | Page::Visibility | Page::Edit => self.filtered.len(),
            Page::Replace => self.editor.items().len(),
            // Without a song only the volume row is left.
            Page::Music if self.song.is_none() => VOLUME_ROW,
            Page::Music => MUSIC,
            Page::Controls => CONTROLS,
            Page::DesktopStatus => 1,
            Page::Tray => crate::panel::TRAY,
            Page::Mixer => self.mixer.count(),
            Page::TrayIcons => match &self.area {
                crate::area::Listing::Ready(entries) => entries.len().max(1),
                crate::area::Listing::Native(entries, _) => entries.len().max(1),
                crate::area::Listing::Loading => 0,
                _ => 1,
            },
            Page::Options => OPTIONS,
            Page::Settings => crate::settings::HUB.len() + 1,
            Page::Appearance => 11,
            Page::FileSettings => 4,
            Page::Controller => 7,
            Page::Touch => 4,
            Page::PadTest => 2,
            Page::Maintenance => 4,
            Page::Neo => self.neo.controls(),
            Page::Cleanup => 5,
            Page::CleanConfirm => 2,
            Page::Dock => crate::dock::Modules::COUNT + 1,
            Page::Help => HELP.len(),
            Page::Game => 2,
        }
    }
    /// The touch keyboard takes half of the screen and the pad, or gives them back.
    pub fn write(&mut self, on: bool) {
        self.board = None;
        if on && !self.typing {
            self.nav.select(0);
        }
        (self.typing, self.keys) = (on, on);
        if self.nav.page() == Page::Library {
            self.nav
                .set_grid(!on && self.query.is_empty() && !self.library.list);
        }
    }
    pub fn show_keyboard(&mut self) {
        use crate::keyboard::{Field, Keyboard};
        let keyboard = match self.nav.page() {
            Page::Library => Keyboard::new(Field::Library, &self.query),
            Page::Neo
                if matches!(
                    self.neo.phase(),
                    crate::neo::Phase::Idle | crate::neo::Phase::Review
                ) =>
            {
                Keyboard::new(Field::Question, self.neo.question())
            }
            Page::Files if self.files.searchable() => {
                Keyboard::new(Field::Files, &self.files.query)
            }
            Page::Name => {
                let mut board = Keyboard::new(Field::Name, &self.work.name);
                if self.work.rename.is_some() {
                    board.edit(crate::keyboard::EditKey::SelectAll);
                }
                board
            }
            _ => return,
        };
        self.write(true);
        self.keys = false;
        self.board = Some(keyboard);
    }

    pub fn edit_text(&mut self) {
        let Some(board) = &self.board else { return };
        match self.nav.page() {
            Page::Name => self.work.name.clone_from(&board.text),
            Page::Files => {
                self.files.filter(&board.text, 0);
                self.nav.select(0);
            }
            Page::Library => self.search(&board.text.clone()),
            _ => {}
        }
    }

    /// Shows the applications that match, or all. What a search found is still
    /// the chosen one when its text is gone, unless only the first ones are seen.
    pub fn search(&mut self, query: &str) {
        let here = self.nav.page() == Page::Library && query.is_empty() && !self.typing;
        let found = self.app_at(self.nav.selected()).filter(|_| here);
        self.nav.push(Page::Library);
        self.query = query.into();
        self.filtered = self
            .library
            .items(&self.catalog, &self.favorites, query, false);
        self.nav.set_grid(!self.searching() && !self.library.list);
        let at = self.filtered.iter().position(|&i| Some(i) == found);
        self.nav.select(at.unwrap_or(0));
    }
    pub fn searching(&self) -> bool {
        match self.nav.page() {
            Page::Library => self.typing || !self.query.is_empty(),
            Page::Files => self.typing || !self.files.query.is_empty(),
            Page::Name => true,
            Page::Neo => self.board.is_some(),
            _ => false,
        }
    }
    /// The volume row keeps its selection when what is above it comes or goes.
    pub fn set_song(&mut self, song: Option<Song>) {
        let had = std::mem::replace(&mut self.song, song).is_some();
        if self.nav.page() != Page::Music || had == self.song.is_some() {
            return;
        }
        let (at, above) = (self.nav.selected(), MUSIC - VOLUME_ROW);
        self.nav.select(match (had, at) {
            (true, _) => at.saturating_sub(above),
            // Nothing had been chosen yet: play goes first.
            (false, 0) => 0,
            (false, _) => at + above,
        });
    }
    /// Applications come and go, but the chosen one is still the chosen one.
    pub fn set_catalog(&mut self, catalog: Vec<App>, favorites: Vec<usize>) {
        let (page, at) = (self.nav.page(), self.nav.selected());
        let listed = matches!(page, Page::Apps | Page::Library);
        let chosen = self.app_at(at).filter(|_| listed);
        let chosen = chosen.map(|i| self.catalog[i].id.clone());
        let shortcut = (page == Page::Apps)
            .then(|| at.checked_sub(self.favorites.len()))
            .flatten();
        self.icons.clear();
        self.home_open = [false; 4];
        self.filtered = self.library.items(&catalog, &favorites, &self.query, false);
        if page == Page::Library {
            self.nav.set_grid(!self.searching() && !self.library.list);
        }
        (self.catalog, self.favorites) = (catalog, favorites);
        let same = |i: &usize| {
            let app = self.app_at(*i).map(|i| &self.catalog[i].id);
            app.is_some() && app == chosen.as_ref()
        };
        if let Some(i) = (0..self.items()).find(same) {
            self.nav.select(i);
        } else if let Some(offset) = shortcut {
            self.nav.select(self.favorites.len() + offset.min(1));
        } else if self.typing && page == Page::Library {
            // Out of the few in sight: its place is now of another one.
            self.nav.select(0);
        }
    }
    pub fn window_at(&self, i: usize) -> Option<usize> {
        match self.nav.page() {
            Page::Matches => self.matches.get(i).copied(),
            _ => (i < self.windows.len()).then_some(i),
        }
    }
    pub fn app_at(&self, i: usize) -> Option<usize> {
        match self.nav.page() {
            Page::Library | Page::Visibility | Page::Edit => self.filtered.get(i),
            Page::Replace => self.editor.items().get(i),
            _ => self.favorites.get(i),
        }
        .copied()
    }
    /// Editors include hidden entries. Keep focus by identity across both lists.
    pub fn organize(&mut self, page: Page) {
        let app = self.app_at(self.nav.selected());
        match page {
            Page::Visibility => self.draft = Some(self.library.clone()),
            Page::Edit => self.editor = FavoriteEditor::begin(&self.favorites),
            _ => return,
        }
        self.filtered = self.library.items(&self.catalog, &self.favorites, "", true);
        self.nav.push(page);
        self.nav.select(
            self.filtered
                .iter()
                .position(|&i| Some(i) == app)
                .unwrap_or(0),
        );
    }
    /// The editor remains open on a failed write, including its cursor and draft.
    pub fn commit_library(&mut self, write: impl FnOnce(&crate::library::Library) -> bool) -> bool {
        if self.nav.page() != Page::Visibility || !self.draft.as_ref().is_some_and(write) {
            return false;
        }
        self.library = self.draft.take().unwrap();
        self.finish_organization();
        true
    }
    pub fn finish_organization(&mut self) {
        let at = self.nav.selected();
        let app = self.app_at(at);
        self.nav.back();
        self.draft = None;
        self.editor = FavoriteEditor::default();
        self.search("");
        self.nav.select(
            self.filtered
                .iter()
                .position(|&i| Some(i) == app)
                .unwrap_or(at.min(self.filtered.len().saturating_sub(1))),
        );
    }
    fn can_promote(&self, row: usize) -> bool {
        let Some(index) = self.app_at(row) else {
            return false;
        };
        match self.nav.page() {
            Page::Edit => self.editor.rank(index).is_some_and(|rank| rank > 1),
            Page::Visibility => self.draft.as_ref().is_some_and(|draft| {
                let app = &self.catalog[index];
                !draft.visible(app)
                    || self
                        .app_at(0)
                        .is_some_and(|first| self.catalog[first].id != app.id)
            }),
            _ => false,
        }
    }
    pub fn promote(&mut self, row: usize) -> bool {
        if !self.can_promote(row) {
            return false;
        }
        if self.nav.page() == Page::Visibility
            && let Some(index) = self.app_at(row)
            && let Some(draft) = &mut self.draft
        {
            draft.promote(&self.catalog[index]);
            self.filtered = draft.items(&self.catalog, &self.favorites, "", true);
            // Start may list multiple names for one launch identity.
            self.nav
                .select(self.filtered.iter().position(|&i| i == index).unwrap_or(0));
            return true;
        }
        if self.nav.page() == Page::Edit
            && let Some(index) = self.app_at(row)
            && self.editor.promote(index)
        {
            self.nav.select(row);
            return true;
        }
        false
    }
    /// Without a pad the thumbs get their own buttons at both edges.
    pub fn touch(&self) -> bool {
        self.prefs.always_sides || matches!(self.pad, Pad::Off | Pad::Missing)
    }
    fn colors(&self) -> Palette {
        self.palette
            .unwrap_or_else(|| self.look().palette(self.clock.hour))
    }
    fn running(&self, app: &App) -> bool {
        !app.exe.is_empty()
            && self
                .windows
                .iter()
                .any(|w| w.exe.eq_ignore_ascii_case(&app.exe))
    }
    /// Only of the ones chosen by hand: the rest tell their own name and icon.
    fn known(&self, w: &Window) -> Option<usize> {
        self.catalog
            .iter()
            .position(|a| a.known() && a.exe.eq_ignore_ascii_case(&w.exe))
    }
    pub fn window_name(&self, i: usize) -> &str {
        let w = &self.windows[i];
        let known = self.known(w).map(|i| self.catalog[i].name.as_str());
        let told = self.looks.get(i).map(|look| look.name.as_str());
        known
            .or(told.filter(|name| legible(name)))
            .unwrap_or_else(|| stem(&w.exe))
    }
    fn window_mark(&self, i: usize) -> Mark {
        let app = self.known(&self.windows[i]);
        let icon = self.looks.get(i).and_then(|look| look.icon.clone());
        match app.map(|i| self.app_mark(i)) {
            Some(mark) => Mark(icon.or(mark.0), mark.1),
            None => Mark(icon, icons::APP_WINDOW),
        }
    }
    fn app_mark(&self, i: usize) -> Mark {
        Mark(
            self.icons.get(i).cloned().flatten(),
            self.catalog[i].glyph(),
        )
    }
    fn song_time(&self) -> Option<(Duration, Duration)> {
        let song = self.song.as_ref()?;
        song.playing.timeline?.at(self.now, song.sounding())
    }
}

/// Previous, next and play come first when there is a song.
pub const VOLUME_ROW: usize = 4;
/// Results that fit over the touch keyboard, which takes half of the screen.
const FOUND: usize = 3;
/// What takes a search on from the folder on screen.
const BELOW: &str = "Buscar en las subcarpetas";

/// An icon as Windows gives it or, failing that, a glyph on a tile.
#[derive(Clone)]
pub(crate) struct Mark(Option<Rc<Image>>, char);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Tab(usize),
    Keyboard,
    Left,
    Right,
    Toast,
}

/// Page, screen of the page and whether it is an open card. A change of scene
/// fades. Anything else is redrawn in place.
pub type Scene = (usize, usize, bool);
const STILL: Scene = (0, 0, false);

/// A piece that floats on its own over the desktop.
pub struct Island {
    pub key: Key,
    pub shape: Shape,
    /// Where it comes from and goes back to.
    pub home: Shape,
    pub fill: u32,
    pub face: Rc<Image>,
    pub scene: Scene,
    /// Bars that move with the music, inside the face.
    pub wave: Option<(Rect, u32, bool)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub id: usize,
    pub area: Rect,
    pub radius: f32,
    pub name: String,
    /// Follows the name and changes by itself, like a level or the time.
    /// The command is still the same: it must not take a press away.
    pub reading: String,
}

impl Target {
    pub fn label(&self) -> String {
        [self.name.as_str(), &self.reading].concat()
    }

    pub fn same_command(&self, other: &Self) -> bool {
        (self.id, self.area, self.radius, &self.name)
            == (other.id, other.area, other.radius, &other.name)
    }
}

pub struct Focus {
    pub key: Key,
    /// Relative to the face.
    pub shape: Shape,
    pub ring: u32,
}

pub struct Frame {
    pub w: i32,
    pub h: i32,
    pub unit: i32,
    pub palette: Palette,
    pub islands: Vec<Island>,
    pub targets: Vec<Target>,
    /// A native status label follows the visible notice without taking focus.
    pub announcement: Option<(Rect, String)>,
    pub focus: Option<Focus>,
    /// Windows to show live, and where.
    pub thumbs: Vec<(isize, Rect)>,
}

impl Frame {
    pub(crate) fn new(w: i32, h: i32, unit: i32, palette: Palette) -> Self {
        Self {
            w,
            h,
            unit,
            palette,
            islands: vec![],
            targets: vec![],
            announcement: None,
            focus: None,
            thumbs: vec![],
        }
    }

    pub fn target(&self, id: usize) -> Option<&Target> {
        self.targets.iter().find(|t| t.id == id)
    }

    /// Whether a press that began over those buttons means the same here.
    pub fn same_commands(&self, before: &[Target]) -> bool {
        let same = |(a, b): (&Target, &Target)| a.same_command(b);
        self.targets.len() == before.len() && self.targets.iter().zip(before).all(same)
    }

    /// Whether a touch there is meant for the desktop behind. Near misses are not.
    pub fn outside(&self, x: i32, y: i32) -> bool {
        let slack = self.unit / 5;
        let finger = Rect::new(x - slack, y - slack, 2 * slack, 2 * slack);
        let clear = |i: &Island| i.shape.bounds().intersect(finger).w == 0;
        self.islands.iter().all(clear)
    }

    pub(crate) fn put(
        &mut self,
        key: Key,
        area: Rect,
        r: f32,
        home: Shape,
        sheet: Sheet,
        scene: Scene,
    ) {
        let moved = |r: Rect| Rect::new(r.x + area.x, r.y + area.y, r.w, r.h);
        self.targets
            .extend(sheet.targets.into_iter().map(|t| Target {
                area: moved(t.area),
                ..t
            }));
        // The compositor draws the live windows above everything else.
        self.thumbs.retain(|t| t.1.intersect(area).w == 0);
        self.thumbs
            .extend(sheet.thumbs.into_iter().map(|(w, r)| (w, moved(r))));
        if let Some((shape, ring)) = sheet.focus {
            self.focus = Some(Focus { key, shape, ring });
        }
        self.islands.push(Island {
            key,
            shape: Shape::of(area, r),
            home,
            fill: sheet.fill,
            face: Rc::new(sheet.face),
            scene,
            wave: sheet.wave,
        });
    }

    /// The open card, the four closed pills and, for the thumbs, both sides.
    pub(crate) fn dock(
        &mut self,
        l: &Layout,
        open: usize,
        card: Sheet,
        scene: Scene,
        pills: [Sheet; 5],
    ) {
        let u = l.unit as f32;
        let round = l.pill as f32 * 0.19;
        let widths = pills.each_ref().map(|p| p.face.w as i32);
        let dock = l.dock(widths, open, card.face.h as i32);
        // The open pill is its own card, so it grows out of the dock.
        let home = |i: usize| {
            let a = dock[i];
            let w = widths[i].min(a.w);
            let y = l.h - l.margin - l.pill;
            Shape::of(Rect::new(a.x + (a.w - w) / 2, y, w, l.pill), round).moved(0., 1.4 * u)
        };
        // The card goes first: its controls are the first ones for the Tab key.
        self.put(
            Key::Tab(open),
            dock[open],
            0.24 * u,
            home(open),
            card,
            scene,
        );
        for (i, sheet) in pills.into_iter().enumerate().filter(|p| p.0 != open) {
            self.put(Key::Tab(i), dock[i], round, home(i), sheet, STILL);
        }
    }

    pub(crate) fn sides(
        &mut self,
        l: &Layout,
        raise: (i32, i32),
        faces: impl Fn(usize, Rect) -> Sheet,
    ) {
        let r = l.unit as f32 / 2.;
        for (i, area) in l.sides(raise.0, raise.1).into_iter().enumerate() {
            let away = if i == 0 { -3. } else { 3. } * r;
            let home = Shape::of(area, r).moved(away, 0.);
            self.put(
                [Key::Left, Key::Right][i],
                area,
                r,
                home,
                faces(i, area),
                STILL,
            );
        }
    }

    pub(crate) fn toast(&mut self, l: &Layout, text: &str) {
        let top = self
            .islands
            .iter()
            .map(|i| i.shape.bounds().y)
            .min()
            .unwrap_or(l.h);
        let mut sheet = toast(&self.palette, l, text, false);
        let compact = l.margin + sheet.face.h as i32 + l.gap > top;
        if compact {
            sheet = toast(&self.palette, l, text, true);
        }
        let (w, h) = (sheet.face.w as i32, sheet.face.h as i32);
        let y = if compact {
            ((top - h) / 2).max(0)
        } else {
            l.margin
        };
        let area = Rect::new((l.w - w) / 2, y, w, h);
        let r = (h.min(l.pill) / 2) as f32;
        let away = -(h + l.margin) as f32 - 0.4 * l.unit as f32;
        let home = Shape::of(area, r).moved(0., away);
        self.announcement = Some((area, text.to_owned()));
        self.put(Key::Toast, area, r, home, sheet, (0, text.len(), false));
    }
}

pub fn frame(s: &State, w: i32, h: i32) -> Frame {
    let touch = s.touch();
    let notice = match s.pad {
        Pad::Held(control) if s.notice.is_empty() => {
            format!("Suelta {control} para usar el mando")
        }
        _ => s.notice.clone(),
    };
    let mut l = Layout::build(w, h, touch);
    if s.file_window() {
        l.file_window(touch);
    }
    if let Some(board) = &s.board {
        return keyboard_ui::panel(s, board, &l, &notice);
    }
    if s.typing {
        // The text and what it finds, over the touch keyboard and under a notice.
        l.top = Some(l.unit * 4 / 5);
    }
    let p = s.colors();
    let mut out = Frame::new(w, h, l.unit, p);
    let start = match s.nav.page() {
        Page::Library if s.nav.grid() => 1 + s.nav.start() * 2,
        Page::Library => s.nav.start() * 2,
        Page::Files => {
            s.file_tabs.scene(&s.files, s.nav.start()) * 8
                + 4 * usize::from(s.file_window())
                + 2 * usize::from(s.file_tabs.split)
                + usize::from(s.nav.per_page() == 5)
        }
        Page::Confirm if s.work.reviewing() => 1,
        Page::Preview => s.preview_index().unwrap_or_default(),
        // Loading has no actions. Give results a separate scene so the
        // incoming buttons stay inert until their labels become readable.
        Page::TrayIcons if s.area == crate::area::Listing::Loading => 0,
        Page::TrayIcons => 1 + s.nav.start(),
        Page::Neo => s.neo.phase() as usize * 32 + s.neo.page,
        _ => s.nav.start(),
    };
    let scene = (s.nav.page() as usize, start, true);
    out.dock(
        &l,
        s.nav.open_tab(),
        card(s, &p, &l),
        scene,
        pills(s, &p, &l, touch),
    );
    if touch {
        out.sides(&l, (s.prefs.left, s.prefs.right), |i, area| {
            side(s, &p, &l, i, area)
        });
    }
    if !notice.is_empty() {
        out.toast(&l, &notice);
    }
    out
}

/// One finished face and what can be touched on it.
#[derive(Default)]
pub(crate) struct Sheet {
    face: Image,
    fill: u32,
    targets: Vec<Target>,
    wave: Option<(Rect, u32, bool)>,
    focus: Option<(Shape, u32)>,
    thumbs: Vec<(isize, Rect)>,
}

/// Draws one face. `at` is the selected position on the screen.
pub(crate) struct Pen<'a> {
    pub c: Canvas<'a>,
    pub p: &'a Palette,
    u: f32,
    w: f32,
    pub at: usize,
    row_size: f32,
    targets: Vec<Target>,
    focus: Option<Shape>,
    thumbs: Vec<(isize, Rect)>,
}

/// The width of a card on the console, in units.
const SHEET: f32 = 8.6;
const PAD: f32 = 0.24;
const GUTTER: f32 = 0.14;
const ROUND: f32 = 0.18;
const ROW: f32 = 0.98;
/// What Files has under its rows, at its start and in a folder: with the same
/// height, the header stays still from one to the other.
const FOOT: f32 = 0.86;
const LEGEND: f32 = 0.78;

impl<'a> Pen<'a> {
    fn new(face: &'a mut Image, p: &'a Palette, u: f32) -> Self {
        let w = face.w as f32;
        Self {
            c: face.canvas(),
            p,
            u,
            w,
            at: usize::MAX,
            row_size: 0.29,
            targets: vec![],
            focus: None,
            thumbs: vec![],
        }
    }
    pub fn px(&self, units: f32) -> f32 {
        (units * self.u).round()
    }
    fn hair(&self) -> f32 {
        (self.u / 60.).max(1.).round()
    }
    /// In high contrast the fills are all alike and only an outline tells.
    pub fn plate(&mut self, s: Shape, color: u32) {
        self.c.fill(s, color);
        if self.p.high {
            self.c.stroke(s, self.hair(), self.p.text);
        }
    }
    pub fn disc(&mut self, cx: f32, cy: f32, d: f32, color: u32) -> Shape {
        let s = Shape::circle(cx, cy, self.px(d / 2.));
        self.plate(s, color);
        s
    }
    pub fn icon(&mut self, icon: char, size: f32, cx: f32, cy: f32, color: u32) {
        self.c.icon(icon, size * self.u, cx, cy, color);
    }
    /// Cut to `max` pixels. Returns where it ends.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        face: Face,
        size: f32,
        x: f32,
        cy: f32,
        max: f32,
        color: u32,
        s: &str,
    ) -> f32 {
        let size = size * self.u;
        let s = fit(face, size, s, max.max(0.));
        self.c.text(face, size, x, cy, color, &s)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn middle(
        &mut self,
        face: Face,
        size: f32,
        cx: f32,
        cy: f32,
        max: f32,
        color: u32,
        s: &str,
    ) {
        let size = size * self.u;
        let s = fit(face, size, s, max.max(0.));
        self.c.centered(face, size, cx, cy, color, &s);
    }
    fn mark(&mut self, mark: &Mark, size: f32, cx: f32, cy: f32) {
        let d = self.px(size);
        let (x, y) = ((cx - d / 2.).round(), (cy - d / 2.).round());
        match &mark.0 {
            Some(icon) => self.c.image(icon, Shape::new(x, y, d, d, d * 0.04)),
            None => {
                self.plate(Shape::new(x, y, d, d, d * 0.26), self.p.button);
                let (cx, cy) = (x + d / 2., y + d / 2.);
                self.icon(mark.1, size * 0.58, cx, cy, self.p.text);
            }
        }
    }
    fn target(&mut self, id: usize, s: Shape, name: impl Into<String>) {
        self.targets.push(Target {
            id,
            area: s.snapped(),
            radius: s.r,
            name: name.into(),
            reading: String::new(),
        });
    }
    pub(crate) fn reading(&mut self, id: usize, text: String) {
        if let Some(target) = self.targets.iter_mut().find(|t| t.id == id) {
            target.reading = text;
        }
    }
    pub fn item(&mut self, pos: usize, s: Shape, name: impl Into<String>) {
        self.target(CARD + pos, s, name);
        if pos == self.at {
            self.focus = Some(s);
        }
    }
    pub fn round_button(&mut self, id: usize, icon: char, cx: f32, cy: f32, name: &str) {
        let s = self.disc(cx, cy, 0.76, self.p.inner);
        self.icon(icon, 0.36, cx, cy, self.p.text);
        self.target(id, s, name);
    }

    /// Title, way back, the page arrows and, before them, more round buttons.
    fn header(
        &mut self,
        s: &State,
        title: &str,
        note: &str,
        extras: &[(usize, char, &str)],
    ) -> f32 {
        if s.file_window() && self.w >= 11.7 * self.u {
            return self.workspace_header(s, title, note, extras);
        }
        let cy = self.px(0.64);
        let mut x = self.px(0.44);
        if s.nav.nested() && s.nav.page() != Page::Help {
            // Over a search the arrow leaves: the X on the right clears it.
            let choosing = s.nav.page() == Page::Files && s.files.selecting();
            let (icon, name) = if s.closes_tab() {
                (icons::X, "Cerrar pestaña")
            } else if matches!(s.nav.page(), Page::Library | Page::Files) && !choosing {
                (icons::ARROW_LEFT, "Volver")
            } else {
                way_out(s)
            };
            self.round_button(HEADER_BACK, icon, self.px(0.64), cy, name);
            x = self.px(1.24);
        }
        let mut right = self.arrows(s, self.w - self.px(PAD), cy);
        for &(id, icon, name) in extras {
            let cx = right - self.px(0.38);
            self.round_button(id, icon, cx, cy, name);
            right = cx - self.px(0.56);
        }
        self.title(x, right, title, note)
    }

    pub fn title(&mut self, x: f32, right: f32, title: &str, note: &str) -> f32 {
        let cy = self.px(0.64);
        let (size, note) = heading(title, note, right - x, self.u);
        let end = self.text(Display, size, x, cy, right - x, self.p.text, title);
        let x = end + self.px(0.2);
        let below = cy + self.px(0.03);
        self.text(Medium, 0.24, x, below, right - x, self.p.dim, note);
        self.px(1.2)
    }

    /// Returns how far to the left they reach.
    fn arrows(&mut self, s: &State, right: f32, cy: f32) -> f32 {
        if s.nav.page() == Page::Preview {
            let [previous, next] = s.preview_neighbours();
            if previous.is_none() && next.is_none() {
                return right;
            }
            // Both slots keep their positions at either end of the sequence.
            let mut x = right - self.px(0.38);
            for (slot, id, glyph, label) in [
                (
                    next,
                    NEXT_PAGE,
                    icons::CHEVRON_RIGHT,
                    "Vista previa siguiente",
                ),
                (
                    previous,
                    PREV_PAGE,
                    icons::CHEVRON_LEFT,
                    "Vista previa anterior",
                ),
            ] {
                if slot.is_some() && !matches!(s.work.preview, crate::files::Preview::Loading) {
                    self.round_button(id, glyph, x, cy, label);
                } else {
                    self.icon(glyph, 0.36, x, cy, self.p.dim);
                }
                x -= self.px(0.94);
            }
            return x + self.px(0.38);
        }
        let per_page = s.nav.per_page();
        let pages = s.items().div_ceil(per_page);
        if pages < 2 {
            return right;
        }
        let page = s.nav.start() / per_page + 1;
        let next = right - self.px(0.38);
        self.round_button(
            NEXT_PAGE,
            icons::CHEVRON_RIGHT,
            next,
            cy,
            "Página siguiente",
        );
        let label = |page| tabular(&format!("{page}/{pages}"));
        // As wide as it will get, so that nothing moves while turning pages.
        let widest = measure(Semi, 0.24 * self.u, &label(pages));
        let more = (widest - self.px(0.72)).max(0.);
        let room = self.px(0.8) + more;
        let cx = next - self.px(0.8) - more / 2.;
        self.middle(Semi, 0.24, cx, cy, room, self.p.dim, &label(page));
        let previous = cx - self.px(0.8) - more / 2.;
        self.round_button(
            PREV_PAGE,
            icons::CHEVRON_LEFT,
            previous,
            cy,
            "Página anterior",
        );
        previous - self.px(0.56)
    }

    /// Thumb buttons replace it when there is no pad.
    fn legend(&mut self, s: &State, y: f32) -> f32 {
        if s.touch() {
            return y + self.px(PAD);
        }
        self.keys(y, &hints(s))
    }

    /// What each button of the pad does here.
    pub fn keys(&mut self, y: f32, hints: &[(&str, &str)]) -> f32 {
        let mut x = self.px(0.44);
        let cy = y + self.px(0.37);
        for (keys, what) in hints {
            let label = 0.24 * self.u;
            let widths: Vec<_> = keys
                .split(' ')
                .map(|k| (measure(Semi, 0.21 * self.u, k) + self.px(0.16)).max(self.px(0.34)))
                .collect();
            let all = widths.iter().map(|w| w + self.px(0.07)).sum::<f32>();
            // A shorter one may still fit.
            if x + all + measure(Medium, label, what) > self.w - self.px(PAD) {
                continue;
            }
            for (key, w) in keys.split(' ').zip(widths) {
                let h = self.px(0.34);
                self.plate(Shape::new(x, cy - h / 2., w, h, h / 2.), self.p.button);
                match key {
                    "←" | "→" => self.icon(
                        if key == "←" {
                            icons::ARROW_LEFT
                        } else {
                            icons::ARROW_RIGHT
                        },
                        0.24,
                        x + w / 2.,
                        cy,
                        self.p.text,
                    ),
                    _ => self.middle(Semi, 0.21, x + w / 2., cy, w, self.p.text, key),
                }
                x += w + self.px(0.07);
            }
            x = self.text(Medium, 0.24, x, cy, self.w, self.p.dim, what) + self.px(0.22);
        }
        y + self.px(LEGEND)
    }

    pub fn tile(&self, pos: usize, cols: usize, y: f32, h: f32) -> Shape {
        let gap = self.px(GUTTER);
        let pad = self.px(PAD);
        let w = ((self.w - 2. * pad - gap * (cols - 1) as f32) / cols as f32).floor();
        let (col, row) = ((pos % cols) as f32, (pos / cols) as f32);
        Shape::new(
            pad + col * (w + gap),
            y + row * (h + gap),
            w,
            h,
            self.px(ROUND),
        )
    }

    /// A box of rows. Each one says what it is and where it goes.
    fn list(&mut self, y: f32, first: usize, rows: &[Row]) -> f32 {
        let (pad, row_h) = (self.px(PAD), self.px(ROW));
        let w = self.w - 2. * pad;
        let area = Shape::new(pad, y, w, row_h * rows.len() as f32, self.px(ROUND));
        self.plate(area, self.p.inner);
        for (i, row) in rows.iter().enumerate() {
            let top = y + i as f32 * row_h;
            if i > 0 {
                let x = pad + self.px(0.92);
                let line = Shape::new(x, top, pad + w - x - self.px(0.24), self.hair(), 0.);
                self.c.fill(line, self.p.line);
            }
            self.row(first + i, top, row);
        }
        y + area.h
    }

    fn row(&mut self, pos: usize, top: f32, row: &Row) {
        let pad = self.px(PAD);
        let (cy, inset) = (top + self.px(ROW / 2.), self.px(0.07));
        let right = self.w - pad - self.px(0.28);
        match &row.mark {
            Lead::Initial(letter) => {
                let cx = pad + self.px(0.48);
                self.disc(cx, cy, 0.55, self.p.button);
                self.middle(
                    Semi,
                    0.27,
                    cx,
                    cy,
                    self.px(0.45),
                    self.p.text,
                    &letter.to_string(),
                );
            }
            Lead::Glyph(icon, color) => self.icon(*icon, 0.36, pad + self.px(0.48), cy, *color),
            Lead::App(mark) => self.mark(mark, 0.56, pad + self.px(0.48), cy),
        }
        let x = pad + self.px(0.92);
        let (p, tail) = (*self.p, right - self.px(0.17));
        let end = match &row.tail {
            Tail::Actions(size) => {
                let cx = right - self.px(0.18);
                let button = self.disc(cx, cy, 0.72, p.button);
                self.dots(cx, cy);
                self.target(MORE + pos, button, format!("Acciones de {}", row.title));
                let end = button.x - self.px(0.14);
                // It may be the name of a folder.
                let size = fit(Medium, self.px(0.23), size, self.px(2.4));
                let x = end - measure(Medium, self.px(0.23), &size);
                self.c.text(Medium, self.u * 0.23, x, cy, p.dim, &size);
                x
            }
            Tail::Text(s) => {
                let size = 0.23 * self.u;
                let x = right - measure(Medium, size, s);
                self.c.text(Medium, size, x, cy, p.dim, s);
                x
            }
            Tail::Glyph(icon, color) => {
                self.icon(*icon, 0.32, tail, cy, *color);
                tail - self.px(0.2)
            }
            Tail::Visibility { visible, promote } => {
                let cx = right - self.px(0.18);
                let eye = if *promote { cx - self.px(0.78) } else { cx };
                let (mark, color) = if *visible {
                    (icons::EYE, p.blue)
                } else {
                    (icons::EYE_OFF, p.dim)
                };
                self.icon(mark, 0.34, eye, cy, color);
                if *promote {
                    let button = self.disc(cx, cy, 0.72, p.button);
                    self.icon(icons::CHEVRON_UP, 0.36, cx, cy, p.text);
                    self.target(
                        MORE + pos,
                        button,
                        format!("Mostrar {} en primer lugar", row.title),
                    );
                }
                eye - self.px(0.25)
            }
            Tail::Rank(rank) => {
                let cx = right - self.px(0.18);
                let badge = cx - self.px(0.75);
                self.disc(badge, cy, 0.44, p.blue);
                self.middle(
                    Semi,
                    0.25,
                    badge,
                    cy,
                    self.px(0.42),
                    p.on_blue,
                    &rank.to_string(),
                );
                if *rank > 1 {
                    let button = self.disc(cx, cy, 0.72, p.button);
                    self.icon(icons::CHEVRON_UP, 0.36, cx, cy, p.text);
                    self.target(
                        MORE + pos,
                        button,
                        format!("Mover {} al primer puesto", row.title),
                    );
                } else {
                    self.icon(icons::STAR_FILL, 0.32, cx, cy, p.blue);
                }
                badge - self.px(0.25)
            }
            Tail::Mark(on, note) => {
                let cx = right - self.px(0.18);
                let ring = Shape::circle(cx, cy, self.px(0.23));
                if *on {
                    self.disc(cx, cy, 0.46, p.blue);
                    self.icon(icons::CHECK, 0.29, cx, cy, p.on_blue);
                } else {
                    // The tick colour is too faint to say there is something to mark.
                    self.c
                        .stroke(ring, 2. * self.hair(), if p.high { p.text } else { p.dim });
                }
                let end = cx - self.px(0.42);
                let x = end - measure(Medium, self.px(0.23), note);
                self.c.text(Medium, self.u * 0.23, x, cy, p.dim, note);
                x
            }
            Tail::Check(on) => {
                if *on {
                    self.disc(tail, cy, 0.42, p.blue);
                    self.icon(icons::CHECK, 0.26, tail, cy, p.on_blue);
                } else {
                    let ring = Shape::circle(tail, cy, self.px(0.21));
                    self.c
                        .stroke(ring, 2. * self.hair(), if p.high { p.text } else { p.tick });
                }
                tail - self.px(0.26)
            }
            Tail::Steps(value) => {
                let more = self.step(
                    MORE + pos,
                    icons::PLUS,
                    right - self.px(0.31),
                    cy,
                    &row.title,
                );
                let less = self.step(
                    LESS + pos,
                    icons::MINUS,
                    more - self.px(0.48),
                    cy,
                    &row.title,
                );
                let cx = less - self.px(0.62);
                self.middle(Semi, 0.24, cx, cy, self.px(1.2), p.dim, &tabular(value));
                cx - self.px(0.6)
            }
        };
        let room = end - x - self.px(0.16);
        if matches!(row.tail, Tail::Actions(_) | Tail::Mark(..)) {
            let name = file_label(&row.title, self.u * self.row_size, room);
            self.c
                .text(Medium, self.u * self.row_size, x, cy, p.text, &name);
        } else {
            self.text(Medium, self.row_size, x, cy, room, p.text, &row.title);
        }
        let area = Shape::new(
            pad + inset,
            top + inset,
            self.w - 2. * (pad + inset),
            self.px(ROW) - 2. * inset,
            self.px(ROUND) - inset,
        );
        let name = match &row.tail {
            Tail::Text(note) | Tail::Actions(note) if note.is_empty() => row.title.clone(),
            Tail::Text(note) | Tail::Steps(note) | Tail::Actions(note) => {
                format!("{}, {note}", row.title)
            }
            Tail::Mark(on, note) => {
                let state = if *on { "marcado" } else { "sin marcar" };
                let note = if note.is_empty() {
                    String::new()
                } else {
                    format!(", {note}")
                };
                format!("{}{note}, {state}", row.title)
            }
            Tail::Check(true) => format!("{}, sí", row.title),
            Tail::Check(false) => format!("{}, no", row.title),
            Tail::Visibility { visible: true, .. } => format!("Ocultar {}", row.title),
            Tail::Visibility { visible: false, .. } => format!("Mostrar {}", row.title),
            Tail::Rank(rank) => format!("{}, favorito {rank}", row.title),
            Tail::Glyph(..) => row.title.clone(),
        };
        if pos == self.at {
            self.focus = Some(area);
        }
        // Buttons inside the row keep their own place to be touched.
        let w = if matches!(
            row.tail,
            Tail::Actions(_) | Tail::Rank(_) | Tail::Visibility { promote: true, .. }
        ) {
            right - self.px(0.61) - area.x
        } else if matches!(row.tail, Tail::Steps(_)) {
            end - area.x
        } else {
            area.w
        };
        self.target(CARD + pos, Shape { w, ..area }, name);
    }

    fn dots(&mut self, cx: f32, cy: f32) {
        for offset in [-0.125, 0., 0.125] {
            self.disc(cx + self.px(offset), cy, 0.065, self.p.text);
        }
    }

    /// Returns its left edge.
    fn step(&mut self, id: usize, icon: char, cx: f32, cy: f32, what: &str) -> f32 {
        let s = self.disc(cx, cy, 0.68, self.p.button);
        self.icon(icon, 0.30, cx, cy, self.p.text);
        let verb = if icon == icons::PLUS {
            "Subir"
        } else {
            "Bajar"
        };
        // Enlarge the hit box without making the glyph heavier.
        let hit = s.grown(self.px(0.09));
        self.target(id, hit, format!("{verb} {}", what.to_lowercase()));
        hit.x
    }

    fn label(&mut self, y: f32, s: &str) -> f32 {
        let x = self.px(0.44);
        self.text(
            Semi,
            0.24,
            x,
            y + self.px(0.42),
            self.w - 2. * x,
            self.p.dim,
            s,
        );
        y + self.px(0.74)
    }

    /// A page with nothing to choose explains what to do about it.
    fn empty(&mut self, y: f32, icon: char, title: &str, text: &str) -> f32 {
        let (cx, pad) = (self.w / 2., self.px(PAD));
        let box_h = self.px(3.);
        let w = self.w - 2. * pad;
        self.plate(Shape::new(pad, y, w, box_h, self.px(ROUND)), self.p.inner);
        self.icon(icon, 0.62, cx, y + self.px(0.78), self.p.dim);
        let max = w - self.px(0.8);
        self.middle(Semi, 0.32, cx, y + self.px(1.45), max, self.p.text, title);
        let mut cy = y + self.px(1.95);
        for line in wrap(Medium, 0.25 * self.u, text, max, 2) {
            self.middle(Medium, 0.25, cx, cy, max, self.p.dim, &line);
            cy += self.px(0.36);
        }
        y + box_h
    }

    fn windows(&mut self, s: &State) -> f32 {
        let page = s.nav.page();
        let refresh = (EXTRA, icons::REFRESH_CW, "Actualizar");
        let actions = [refresh, (FILES, icons::FOLDER, "Archivos")];
        let count = s.items();
        let note = if count > 0 {
            count.to_string()
        } else {
            String::new()
        };
        let y = self.header(
            s,
            page.title(),
            &note,
            if page == Page::Windows { &actions } else { &[] },
        );
        if count == 0 {
            let text = if s.touch() {
                "Toca la cuadrícula de abajo para abrir una de tus aplicaciones."
            } else {
                "Pulsa RB para abrir una de tus aplicaciones."
            };
            let y = self.empty(y, icons::APP_WINDOW, "No hay ventanas abiertas", text);
            return self.legend(s, y);
        }
        let cols = count.min(2);
        // Every page of a long list is as tall as a full one.
        let rows = count.min(page.per_page()).div_ceil(cols);
        let shot = match rows {
            1 if cols == 1 => 4.6,
            // As tall as the screen allows.
            3 => {
                let room = self.c.h as f32 - y - self.px(LEGEND) - 2. * self.px(GUTTER);
                (room / 3. / self.u - 0.96).min(2.)
            }
            _ => 2.2,
        };
        let h = self.px(shot + 0.94);
        let start = s.nav.start();
        for (pos, i) in (start..count.min(start + page.per_page())).enumerate() {
            let tile = self.tile(pos, cols, y, h);
            self.plate(tile, self.p.inner);
            let index = s.window_at(i).expect("listed window");
            self.window(s, index, tile, self.px(shot));
            let (name, title) = (s.window_name(index), &s.windows[index].title);
            if page == Page::Windows {
                let h = self.px(shot + 0.14);
                let caption = Shape::new(tile.x, tile.y + h, tile.w, tile.h - h, self.px(0.17));
                self.target(CARD + pos, Shape { h, ..tile }, format!("{name}. {title}"));
                self.target(MORE + pos, caption, format!("Acciones de {name}. {title}"));
                if self.at == pos {
                    self.focus = Some(tile);
                }
            } else {
                self.item(pos, tile, format!("{name}. {title}"));
            }
        }
        let end = self.tile((rows - 1) * cols, cols, y, h);
        self.legend(s, end.y + end.h)
    }

    fn window(&mut self, s: &State, i: usize, tile: Shape, shot: f32) {
        let inset = self.px(0.14);
        // The compositor cannot round corners, so neither does what it covers.
        let r = self.px(if s.prefs.previews_enabled() {
            0.05
        } else {
            ROUND - 0.14
        });
        let view = Shape::new(tile.x + inset, tile.y + inset, tile.w - 2. * inset, shot, r);
        let mark = s.window_mark(i);
        self.c.fill(
            view,
            if self.p.high {
                self.p.island
            } else {
                0xff13_1315
            },
        );
        let size = (shot / self.u * 0.5).min(1.2);
        self.mark(&mark, size, view.x + view.w / 2., view.y + view.h / 2.);
        if s.prefs.previews_enabled() {
            self.thumbs.push((s.windows[i].hwnd, view.bounds()));
        }
        let cy = (view.y + view.h + tile.y + tile.h) / 2.;
        self.mark(&mark, 0.46, tile.x + self.px(0.40), cy);
        let x = tile.x + self.px(0.76);
        let actions = s.nav.page() == Page::Windows;
        if actions {
            self.dots(tile.x + tile.w - self.px(0.35), cy);
        }
        let max = tile.x + tile.w - x - self.px(if actions { 0.64 } else { 0.18 });
        let (name, title) = (s.window_name(i), s.windows[i].title.as_str());
        if !legible(title) || title.eq_ignore_ascii_case(name) {
            self.text(Semi, 0.27, x, cy, max, self.p.text, name);
        } else {
            self.text(Semi, 0.27, x, cy - self.px(0.17), max, self.p.text, name);
            self.text(Medium, 0.23, x, cy + self.px(0.18), max, self.p.dim, title);
        }
    }

    fn app_tile(&mut self, s: &State, pos: usize, app: usize, tile: Shape) {
        self.plate(tile, self.p.inner);
        let cx = tile.x + tile.w / 2.;
        self.mark(&s.app_mark(app), 1., cx, tile.y + self.px(0.80));
        let app = &s.catalog[app];
        let running = s.running(app);
        let cy = tile.y + self.px(1.62);
        let max = tile.w - self.px(0.5);
        self.middle(Semi, 0.26, cx, cy, max, self.p.text, &app.name);
        if running {
            let (x, y) = (tile.x + tile.w - self.px(0.26), tile.y + self.px(0.26));
            self.c
                .fill(Shape::circle(x, y, self.px(0.075)), self.p.blue);
        }
        let state = if running { ", en uso" } else { "" };
        self.item(pos, tile, format!("{}{state}", app.name));
    }

    fn apps(&mut self, s: &State) -> f32 {
        let mut y = self.header(s, s.nav.page().title(), "", &[]);
        let h = self.px(2.);
        for (pos, &app) in s.favorites.iter().enumerate() {
            let tile = self.tile(pos, 3, y, h);
            self.app_tile(s, pos, app, tile);
        }
        let rows = s.favorites.len().div_ceil(3);
        y += rows as f32 * (h + self.px(GUTTER));
        let all = Row {
            mark: Lead::Glyph(icons::LAYOUT_GRID, self.p.blue),
            title: "Biblioteca".into(),
            tail: Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim),
        };
        let files = Row {
            mark: Lead::Glyph(icons::FOLDER, self.p.blue),
            title: "Archivos".into(),
            tail: Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim),
        };
        let y = self.list(y, s.favorites.len(), &[all, files]);
        self.legend(s, y)
    }

    /// The two slots keep their positions when the user changes sides.
    /// Use a filled selection and an icon, not color alone, in high contrast.
    fn folder_tabs(&mut self, s: &State) -> f32 {
        let y = self.px(1.09);
        let pad = self.px(PAD);
        let h = self.px(0.73);
        let band = Shape::new(pad, y, self.w - 2. * pad, h, self.px(0.24));
        self.plate(band, self.p.inner);
        let names = s.tab_names();
        let glyph = |search| if search { icons::SEARCH } else { icons::FOLDER };
        let cy = y + h / 2.;
        let w = (band.w / 2.).floor();
        for right in [false, true] {
            let current = right == s.file_tabs.second();
            let x = pad + if right { w } else { 0. };
            let name = &names[usize::from(right)];
            let (glyph, ink, accent) = if current {
                let d = self.px(0.045);
                let face = Shape::new(x + d, y + d, w - 2. * d, h - 2. * d, self.px(0.2));
                self.plate(
                    face,
                    if self.p.high {
                        self.p.blue
                    } else {
                        self.p.button
                    },
                );
                let (ink, accent) = if self.p.high {
                    (self.p.on_blue, self.p.on_blue)
                } else {
                    (self.p.text, self.p.blue)
                };
                (glyph(s.files.is_search()), ink, accent)
            } else {
                if s.can_switch_files() {
                    let other_label = s.file_tabs.other_title().unwrap_or_else(|| name.clone());
                    self.target(
                        FILE_TAB,
                        Shape::new(x, y, w, h, band.r),
                        format!(
                            "Cambiar a la pestaña {} · {other_label}",
                            if right { 2 } else { 1 }
                        ),
                    );
                }
                let other = s.file_tabs.other_is_search();
                (other.map_or(icons::PLUS, glyph), self.p.dim, self.p.dim)
            };
            let label = file_label(name, self.u * 0.265, w - self.px(0.82));
            let left = x
                + ((w - measure(Medium, self.u * 0.265, &label) - self.px(0.44)) / 2.)
                    .max(self.px(0.13));
            self.icon(glyph, 0.29, left + self.px(0.145), cy, accent);
            self.text(
                Medium,
                0.265,
                left + self.px(0.44),
                cy,
                w - self.px(0.58),
                ink,
                &label,
            );
        }
        y + h + self.px(0.10)
    }

    fn files(&mut self, s: &State) -> f32 {
        let files = &s.files;
        let transfer = s.work.transfer_label();
        let (page, mut actions, find) = if files.is_search() {
            (
                files.title(),
                "Acciones de la búsqueda".to_owned(),
                "Filtrar los resultados",
            )
        } else {
            (
                "Archivos".to_owned(),
                "Acciones de la carpeta".to_owned(),
                "Buscar en esta carpeta",
            )
        };
        if let Some(pending) = &transfer {
            actions = format!("{actions}, {pending}");
        }
        let open = (EXTRA, icons::SLIDERS_HORIZONTAL, actions.as_str());
        // As short as the header needs it.
        let copying = s.copy.as_ref().map(|copy| match copy.status() {
            (doing, Some(n)) => format!("{doing} · {n} %"),
            (doing, None) => doing,
        });
        let find = (FIND, icons::SEARCH, find);
        let y = if files.is_drive_list() {
            let refresh = [(EXTRA, icons::REFRESH_CW, "Actualizar unidades")];
            self.header(
                s,
                "Archivos",
                copying.as_deref().unwrap_or(&files.subtitle()),
                if files.loading { &[] } else { &refresh },
            )
        } else if files.failed {
            self.header(
                s,
                &page,
                &files.subtitle(),
                &[(EXTRA, icons::REFRESH_CW, "Actualizar carpeta")],
            )
        } else if files.selecting() && !s.typing {
            let actions = (EXTRA, icons::SLIDERS_HORIZONTAL, "Acciones de la selección");
            let note = if files.query.is_empty() {
                files.title()
            } else {
                format!("«{}»", files.query)
            };
            let count = crate::tasks::selection_title(files.mark_count());
            let note = copying.as_deref().unwrap_or(&note);
            self.header(s, &count, note, &[actions, find])
        } else if !files.query.is_empty() {
            let extras = [(EXTRA, icons::X, "Borrar la búsqueda"), find];
            self.header(
                s,
                &format!("«{}»", files.query),
                &files.filtered(),
                &extras[..2 - usize::from(s.typing)],
            )
        } else if s.typing {
            self.header(
                s,
                "Buscar",
                &files.title(),
                &[(EXTRA, icons::X, "Cerrar el teclado")],
            )
        } else {
            let buttons = [open, find];
            let n = if files.searchable() {
                2
            } else if files.home() || files.loading {
                0
            } else {
                1
            };
            let summary = if files.home() {
                String::new()
            } else {
                files.subtitle()
            };
            let y = self.header(
                s,
                &page,
                copying.as_deref().unwrap_or(&summary),
                &buttons[..n],
            );
            // Read out with the button, without renaming it at every percent.
            if let Some(status) = copying.as_ref().filter(|_| n > 0) {
                self.reading(EXTRA, format!(". {status}"));
            }
            y
        };
        if s.file_window() {
            return self.workspace_body(s);
        }
        let y = if s.typing { y } else { self.folder_tabs(s) };
        let start = s.nav.start();
        let items =
            (start..s.items().min(start + Page::Files.per_page())).filter_map(|i| s.file_at(i));
        let deeper = Row {
            mark: Lead::Glyph(icons::SEARCH, self.p.blue),
            title: BELOW.into(),
            tail: Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim),
        };
        let y = if files.count() == 0 && !files.query.is_empty() {
            let row = s.deeper_row().is_some();
            // Over the touch keyboard there is only room for the way on.
            let y = if row && s.typing {
                y
            } else {
                let text = if row && files.list.partial {
                    "La lista está incompleta. Puede estar aquí o en una subcarpeta."
                } else if row {
                    "Puede estar en una de sus subcarpetas."
                } else if files.list.partial {
                    "La búsqueda solo incluye los elementos visibles."
                } else {
                    "Prueba con menos letras o borra la búsqueda."
                };
                self.empty(y, icons::SEARCH, "Sin coincidencias", text)
                    + if row { self.px(GUTTER) } else { 0. }
            };
            if row { self.list(y, 0, &[deeper]) } else { y }
        } else if let Some(pending) = transfer.as_deref()
            && s.paste_in_empty_folder().is_some()
        {
            let pad = self.px(PAD);
            let w = self.w - 2. * pad;
            let cx = self.w / 2.;
            let summary = Shape::new(pad, y, w, self.px(1.95), self.px(ROUND));
            self.plate(summary, self.p.inner);
            self.icon(icons::FOLDER, 0.53, cx, y + self.px(0.61), self.p.dim);
            let text = file_label(pending, self.u * 0.29, w - 2. * pad);
            self.middle(
                Semi,
                0.29,
                cx,
                y + self.px(1.34),
                w - 2. * pad,
                self.p.text,
                &text,
            );
            let top = y + summary.h + self.px(GUTTER);
            let button = Shape::new(pad, top, w, self.px(1.), self.px(ROUND));
            self.plate(button, self.p.blue);
            self.middle(
                Semi,
                0.3,
                cx,
                top + button.h / 2.,
                w - pad,
                self.p.on_blue,
                "Pegar aquí",
            );
            self.item(
                0,
                button,
                format!("Pegar aquí · {pending} · Revisar en {}", files.trail()),
            );
            top + button.h
        } else if files.list.entries.is_empty() {
            let (title, note) = files_ui::folder_status(files);
            let icon = if files.is_search() {
                icons::SEARCH
            } else {
                icons::FOLDER
            };
            self.reading(HEADER_BACK, format!(". {title}. {note}"));
            self.empty(y, icon, title, note)
        } else if files.home() {
            let rows = items
                .map(|entry| Row {
                    mark: Lead::Glyph(entry.glyph, self.p.blue),
                    title: entry.label(),
                    tail: Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim),
                })
                .collect::<Vec<_>>();
            let end = self.list(y, 0, &rows);
            let pad = self.px(PAD);
            let h = self.px(FOOT - 0.08);
            let drives = Shape::new(
                pad,
                end + self.px(0.08),
                self.w - 2. * pad,
                h,
                self.px(ROUND),
            );
            let cy = drives.y + h * 0.5;
            self.plate(drives, self.p.inner);
            self.icon(
                icons::LAYERS,
                0.36,
                drives.x + self.px(0.48),
                cy,
                self.p.blue,
            );
            self.text(
                Semi,
                0.29,
                drives.x + self.px(0.92),
                cy,
                drives.w - self.px(1.9),
                self.p.text,
                "Unidades y tarjetas SD",
            );
            self.icon(
                icons::CHEVRON_RIGHT,
                0.29,
                drives.x + drives.w - self.px(0.45),
                cy,
                self.p.dim,
            );
            self.target(EXTRA, drives, "Unidades y tarjetas SD");
            end + self.px(FOOT)
        } else {
            let mut rows = items
                .map(|e| Row {
                    mark: if !files.is_drive_list()
                        && let Some(icon) = e.icon_type().and_then(|kind| s.file_icons.get(kind))
                    {
                        Lead::App(Mark(Some(icon.clone()), e.glyph))
                    } else {
                        Lead::Glyph(
                            e.glyph,
                            if e.directory {
                                self.p.blue
                            } else {
                                self.p.text
                            },
                        )
                    },
                    title: e.label(),
                    tail: if files.is_drive_list() {
                        e.space()
                            .map_or(Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim), Tail::Text)
                    } else if files.selecting() {
                        Tail::Mark(files.is_marked(e), files.detail(e))
                    } else {
                        Tail::Actions(files.detail(e))
                    },
                })
                .collect::<Vec<_>>();
            if s.deeper_row().is_some() {
                rows.push(deeper);
            }
            let end = self.list(y, 0, &rows);
            if s.typing {
                end
            } else {
                let y = if files.count() > Page::Files.per_page() {
                    y + self.px(ROW) * Page::Files.per_page() as f32
                } else {
                    end
                };
                if files.is_drive_list() {
                    self.label(y, "Solo unidades locales disponibles");
                } else {
                    // The navigation cursor moves independently of batch marks.
                    // Keep the command stable while an arrow key moves the cursor.
                    if files.at(s.nav.selected()).is_some() {
                        self.reading(CARD + self.at, ". Fila actual".into());
                    }
                    let trail = format!("Archivos / {}", files.trail());
                    // Nothing is pasted while choosing.
                    let transfer = transfer.as_deref().filter(|_| !files.selecting());
                    let note = foot(files, &trail, transfer);
                    if files.is_kept() {
                        self.reading(HEADER_BACK, format!(". {note}"));
                    }
                    let label = files.sort_label();
                    let x = self.px(0.44);
                    let width = measure(Semi, self.u * 0.245, label) + self.px(0.64);
                    let cx = self.w - x - width;
                    let cy = y + self.px(FOOT / 2.);
                    let mut room = cx - x - self.px(0.10);
                    if let Some(pending) = transfer
                        && s.paste_here().is_some()
                    {
                        let paste = "Pegar aquí";
                        let w = measure(Semi, self.u * 0.245, paste) + self.px(0.44);
                        let left = cx - w - self.px(0.08);
                        let h = self.px(0.69);
                        let button = Shape::new(left, cy - h / 2., w, h, self.px(0.22));
                        self.plate(button, self.p.blue);
                        self.middle(Semi, 0.245, left + w / 2., cy, w, self.p.on_blue, paste);
                        self.target(
                            PASTE_HERE,
                            button,
                            format!("Pegar aquí · {pending} · Revisar en {}", files.trail()),
                        );
                        room = left - x - self.px(0.12);
                    }
                    let ink = if self.p.high {
                        self.p.text
                    } else {
                        self.p.blue
                    };
                    if files.deeper() {
                        self.icon(icons::SEARCH, 0.26, x + self.px(0.13), cy, ink);
                        let left = x + self.px(0.36);
                        let end = self.text(Semi, 0.245, left, cy, room, ink, BELOW);
                        let pad = self.px(PAD);
                        let area = Shape::new(
                            pad,
                            y,
                            end - pad + self.px(0.17),
                            self.px(FOOT),
                            self.px(0.22),
                        );
                        self.target(DEEPER, area, BELOW);
                    } else if note == trail || transfer.is_some() {
                        let path = file_label(note, self.u * 0.235, room);
                        self.c
                            .text(Medium, self.u * 0.235, x, cy, self.p.dim, &path);
                    } else {
                        self.text(Medium, 0.235, x, cy, room, self.p.dim, note);
                    }
                    self.icon(icons::MOVE_VERTICAL, 0.26, cx + self.px(0.24), cy, ink);
                    self.text(
                        Semi,
                        0.245,
                        cx + self.px(0.47),
                        cy,
                        width - self.px(0.47),
                        ink,
                        label,
                    );
                    self.target(
                        SORT,
                        Shape::new(cx, y, width, self.px(FOOT), self.px(0.22)),
                        format!("Orden actual: {label}. Cambiar orden"),
                    );
                }
                y + self.px(FOOT)
            }
        };
        self.legend(s, y)
    }

    fn library_options(&mut self, s: &State) -> f32 {
        let p = *self.p;
        if s.nav.page() == Page::LibraryOrder {
            let y = self.header(s, "Ordenar por", "", &[]);
            let rows = crate::library::Order::ALL.map(|order| {
                let icon = match order {
                    crate::library::Order::Manual => icons::HAND,
                    crate::library::Order::Name => icons::MOVE_VERTICAL,
                    crate::library::Order::Favorites => icons::STAR,
                };
                Row {
                    mark: Lead::Glyph(icon, p.blue),
                    title: order.label().into(),
                    tail: Tail::Check(s.library.order == order),
                }
            });
            let y = self.list(y, 0, &rows);
            return self.legend(s, y);
        }
        let y = self.header(s, "Personalizar biblioteca", "", &[]);
        let mut rows = vec![
            Row {
                mark: Lead::Glyph(icons::LAYOUT_GRID, p.blue),
                title: "Vista".into(),
                tail: Tail::Text(s.library.view_label().into()),
            },
            Row {
                mark: Lead::Glyph(icons::MOVE_VERTICAL, p.blue),
                title: "Orden".into(),
                tail: Tail::Text(s.library.order.label().into()),
            },
            Row {
                mark: Lead::Glyph(icons::EYE, p.blue),
                title: "Mostrar y ordenar apps".into(),
                tail: Tail::Glyph(icons::CHEVRON_RIGHT, p.dim),
            },
            Row {
                mark: Lead::Glyph(icons::STAR, p.blue),
                title: "Editar favoritos".into(),
                tail: Tail::Glyph(icons::CHEVRON_RIGHT, p.dim),
            },
        ];
        if s.library.has_hidden() {
            rows.push(Row {
                mark: Lead::Glyph(icons::ROTATE_CCW, p.blue),
                title: "Mostrar todas las apps".into(),
                tail: Tail::Glyph(icons::CHEVRON_RIGHT, p.dim),
            });
        }
        let y = self.list(y, 0, &rows);
        self.legend(s, y)
    }

    fn library_grid(&mut self, s: &State, y: f32) -> f32 {
        let h = self.px(2.16);
        let start = s.nav.start();
        for (pos, &index) in s
            .filtered
            .iter()
            .skip(start)
            .take(s.nav.per_page())
            .enumerate()
        {
            let tile = self.tile(pos, 3, y, h);
            let cx = tile.x + tile.w / 2.;
            let app = &s.catalog[index];
            self.mark(&s.app_mark(index), 1.06, cx, tile.y + self.px(0.78));
            let max = tile.w - self.px(0.18);
            let lines = wrap(Medium, 0.25 * self.u, &app.name, max, 2);
            let top = if lines.len() == 1 { 1.66 } else { 1.55 };
            for (i, line) in lines.iter().enumerate() {
                self.middle(
                    Medium,
                    0.25,
                    cx,
                    tile.y + self.px(top + 0.30 * i as f32),
                    max,
                    self.p.text,
                    line,
                );
            }
            self.item(pos, tile, app.name.clone());
        }
        let rows = s.items().min(s.nav.per_page()).div_ceil(3);
        let end = y + h * rows as f32 + self.px(GUTTER) * rows.saturating_sub(1) as f32;
        self.legend(s, end)
    }

    fn library(&mut self, s: &State) -> f32 {
        let editing = s.nav.page() == Page::Edit;
        let count = s.items();
        let picked = s.editor.items().len();
        let find = (FIND, icons::SEARCH, "Buscar");
        let y = if let Some(draft) = &s.draft {
            let visible = s.catalog.iter().filter(|app| draft.visible(app)).count();
            let note = if visible == 1 {
                tabular("1 visible")
            } else {
                tabular(&format!("{visible} visibles"))
            };
            self.header(
                s,
                "Organizar",
                &note,
                &[(EXTRA, icons::SAVE, "Guardar cambios")],
            )
        } else if editing {
            let note = tabular(&format!("{picked}/{}", FavoriteEditor::LIMIT));
            let save = (EXTRA, icons::SAVE, "Guardar");
            self.header(s, "Editar favoritos", &note, &[save])
        } else if !s.query.is_empty() {
            let extras = [(EXTRA, icons::X, "Borrar la búsqueda"), find];
            let extras = &extras[..2 - usize::from(s.typing)];
            let all = s.filtered.len();
            let note = if count < all {
                tabular(&format!("{count} de {all}"))
            } else {
                String::new()
            };
            self.header(s, &format!("«{}»", s.query), &note, extras)
        } else if s.typing {
            let close = (EXTRA, icons::X, "Cerrar el teclado");
            self.header(s, "Buscar", "Escribe el nombre", &[close])
        } else {
            let edit = (EXTRA, icons::SLIDERS_HORIZONTAL, "Personalizar biblioteca");
            self.header(s, "Biblioteca", "", &[edit, find])
        };
        if count == 0 {
            if !s.searching() {
                let y = self.empty(
                    y,
                    icons::LAYOUT_GRID,
                    "Biblioteca vacía",
                    "En Personalizar puedes volver a mostrar las aplicaciones.",
                );
                return self.legend(s, y);
            }
            let text = "Prueba con menos letras o borra la búsqueda.";
            let y = self.empty(y, icons::SEARCH, "Sin coincidencias", text);
            return self.legend(s, y);
        }
        if s.nav.grid() {
            return self.library_grid(s, y);
        }
        let start = s.nav.start();
        let rows: Vec<_> = (start..count.min(start + s.nav.per_page()))
            .map(|i| {
                let index = s.filtered[i];
                let app = &s.catalog[index];
                let tail = if let Some(draft) = &s.draft {
                    Tail::Visibility {
                        visible: draft.visible(app),
                        promote: s.can_promote(i),
                    }
                } else if editing {
                    s.editor.rank(index).map_or(Tail::Check(false), Tail::Rank)
                } else if s.favorites.contains(&index) {
                    Tail::Glyph(icons::STAR_FILL, self.p.blue)
                } else if s.running(app) {
                    Tail::Text("En uso".into())
                } else {
                    Tail::Text(String::new())
                };
                Row {
                    mark: Lead::App(s.app_mark(index)),
                    title: app.name.clone(),
                    tail,
                }
            })
            .collect();
        self.list(y, 0, &rows);
        let shown = if count > rows.len() {
            s.nav.per_page()
        } else {
            count
        };
        let y = y + self.px(ROW) * shown as f32;
        self.legend(s, y)
    }

    fn replace(&mut self, s: &State) -> f32 {
        let y = self.header(s, s.nav.page().title(), "", &[]);
        let new = s.editor.candidate().and_then(|i| s.catalog.get(i));
        let text = format!("{} ocupará su lugar.", new.map_or("La nueva", |a| &a.name));
        let x = self.px(0.44);
        self.text(
            Medium,
            0.25,
            x,
            y + self.px(0.1),
            self.w - 2. * x,
            self.p.dim,
            &text,
        );
        let (y, h) = (y + self.px(0.42), self.px(2.));
        for (pos, &app) in s.editor.items().iter().enumerate() {
            let tile = self.tile(pos, 3, y, h);
            self.app_tile(s, pos, app, tile);
        }
        let rows = s.editor.items().len().div_ceil(3) as f32;
        let y = y + rows * (h + self.px(GUTTER)) - self.px(GUTTER);
        self.legend(s, y)
    }

    fn actions(&mut self, s: &State) -> f32 {
        let Some(menu) = &s.work.menu else {
            return self.header(s, "Acciones", "", &[]);
        };
        let heading = match menu.target {
            crate::tasks::Target::Desktop => "Salir o apagar",
            _ => "Acciones",
        };
        let y = self.header(s, heading, &menu.note, &[]);
        let title = self.label(y, &menu.title);
        let rows = menu
            .entries
            .iter()
            .skip(s.nav.start())
            .take(Page::Actions.per_page())
            .map(|cmd| {
                let (label, glyph) = cmd.label();
                let color = match cmd {
                    Task::Close | Task::Trash | Task::ConfirmPower => self.p.red,
                    Task::Paste
                    | Task::NewFolder
                    | Task::NewText
                    | Task::Undo
                    | Task::Open
                    | Task::OpenWith
                    | Task::Activate => self.p.blue,
                    _ => self.p.text,
                };
                Row {
                    mark: Lead::Glyph(glyph, if self.p.high { self.p.text } else { color }),
                    title: label.into(),
                    tail: if matches!(cmd, Task::Leave) {
                        Tail::Text("Ctrl + Mayús + F11".into())
                    } else {
                        Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim)
                    },
                }
            })
            .collect::<Vec<_>>();
        let mut y = self.list(title, 0, &rows);
        // The arrows stay under the finger from one page to the next.
        if s.items() > Page::Actions.per_page() {
            y = title + self.px(ROW) * Page::Actions.per_page() as f32;
        }
        self.legend(s, y)
    }

    fn preview(&mut self, s: &State) -> f32 {
        use crate::{files::Preview, tasks::Target};
        let Some(Target::Entry(item, _)) = s.work.menu.as_ref().map(|m| &m.target) else {
            return self.header(s, "Información", "", &[]);
        };
        let mut details = item.details();
        if let Preview::Fact(known) = &s.work.preview {
            let what = if item.is_dir() {
                "Carpeta"
            } else {
                "Acceso directo a"
            };
            details[0] = (what, known.clone());
        }
        let (heading, note) = match &s.work.preview {
            Preview::Photo { width, height, .. } => ("Vista previa", format!("{width} × {height}")),
            Preview::Text(_) => ("Primeras líneas", details[0].1.clone()),
            Preview::Loading => ("Vista previa", details[0].1.clone()),
            _ => ("Información", String::new()),
        };
        let y = self.header(s, heading, &note, &[]);
        let pad = self.px(PAD);
        let well = Shape::new(pad, y, self.w - 2. * pad, self.px(4.64), self.px(ROUND));
        self.plate(well, self.p.inner);
        let width = well.w - 2. * pad;
        let left = well.x + pad;
        let mid = y + well.h * 0.5;
        let center = self.w * 0.5;
        match &s.work.preview {
            Preview::Photo { image, .. } => {
                let scale = (well.w / image.w as f32).min(well.h / image.h as f32);
                let (w, h) = (image.w as f32 * scale, image.h as f32 * scale);
                self.c.image(
                    image,
                    Shape::new(
                        center - w * 0.5,
                        mid - h * 0.5,
                        w,
                        h,
                        self.px(0.20).min(w.min(h) * 0.5),
                    ),
                );
            }
            Preview::Text(text) if !text.trim().is_empty() => {
                let lines = excerpt_lines(self.u * 0.28, text, width, 10);
                for (row, part) in lines.iter().enumerate() {
                    self.text(
                        Medium,
                        0.28,
                        left,
                        y + self.px(0.48 + 0.40 * row as f32),
                        width,
                        self.p.text,
                        part,
                    );
                }
            }
            Preview::Loading | Preview::Text(_) => {
                let message = if matches!(s.work.preview, Preview::Loading) {
                    "Cargando…"
                } else {
                    "Sin texto visible"
                };
                self.middle(Medium, 0.28, center, mid, width, self.p.dim, message);
            }
            Preview::Info | Preview::Unavailable | Preview::Fact(_) => {
                for (i, (key, value)) in details.iter().enumerate() {
                    let top = y + self.px(0.38 + 0.94 * i as f32);
                    self.text(Medium, 0.23, left, top, width, self.p.dim, key);
                    let value = file_label(value, self.u * 0.29, width);
                    self.text(
                        Semi,
                        0.29,
                        left,
                        top + self.px(0.36),
                        width,
                        self.p.text,
                        &value,
                    );
                }
                if matches!(s.work.preview, Preview::Unavailable) {
                    self.text(
                        Medium,
                        0.24,
                        left,
                        y + self.px(4.20),
                        width,
                        self.p.dim,
                        "Vista previa no disponible",
                    );
                }
            }
        }
        let base = y + well.h;
        let label = file_label(&item.label(), self.u * 0.30, width);
        self.text(
            Semi,
            0.30,
            left,
            base + self.px(0.40),
            width,
            self.p.text,
            &label,
        );
        let caption = match &s.work.preview {
            Preview::Photo { .. } => format!("{} · {}", details[0].1, details[1].1),
            Preview::Info | Preview::Unavailable | Preview::Fact(_) => String::new(),
            _ => details[1].1.clone(),
        };
        self.text(
            Medium,
            0.24,
            left,
            base + self.px(0.79),
            width,
            self.p.dim,
            &caption,
        );
        let bottom = self.list(
            base + self.px(1.16),
            0,
            &[Row {
                mark: Lead::Glyph(icons::ARROW_LEFT, self.p.text),
                title: "Volver a Archivos".into(),
                tail: Tail::Text(String::new()),
            }],
        );
        if let Some(target) = self.targets.iter_mut().find(|t| t.id == CARD) {
            // Expose the visible metadata, never the contents of a text file
            // or the absolute local path. Keep the action first for UIA.
            let status = match &s.work.preview {
                Preview::Loading => "Cargando…",
                Preview::Unavailable => "Vista previa no disponible",
                _ => heading,
            };
            target.name = format!("Volver a Archivos. {}. {status}", item.label());
            if matches!(s.work.preview, Preview::Photo { .. }) {
                target.name.push_str(&format!(". {note}"));
            }
            target
                .name
                .push_str(&format!(". {}. {}", details[0].1, details[1].1));
        }
        self.legend(s, bottom)
    }

    fn name_field(&mut self, s: &State) -> f32 {
        let old = s.work.rename.as_ref();
        let title = if old.is_some() {
            "Cambiar nombre"
        } else if s.work.text_file {
            "Nuevo documento"
        } else {
            "Nueva carpeta"
        };
        let tools = [
            (EXTRA, icons::X, "Borrar nombre"),
            (FIND, icons::KEYBOARD, "Mostrar teclado"),
        ];
        let y = self.header(s, title, "", &tools);
        let pad = self.px(PAD);
        let field = Shape::new(pad, y, self.w - 2. * pad, self.px(0.94), self.px(0.26));
        self.plate(field, self.p.inner);
        let x = field.x + self.px(0.22);
        let middle = y + field.h / 2.;
        let hint = old.map(|item| item.label()).unwrap_or_else(|| {
            if s.work.text_file {
                "Nombre del documento".into()
            } else {
                "Nombre de la carpeta".into()
            }
        });
        if s.work.name.is_empty() {
            self.text(
                Medium,
                0.3,
                x,
                middle,
                field.w - 2. * pad,
                self.p.dim,
                &hint,
            );
        } else {
            // Keep the insertion point visible at the end of long names.
            let mut shown = s.work.name.as_str();
            while !shown.is_empty() && measure(Medium, self.u * 0.3, shown) > field.w - 2. * pad {
                shown = &shown[shown.chars().next().unwrap().len_utf8()..];
            }
            let end = self.text(
                Medium,
                0.3,
                x,
                middle,
                field.w - 2. * pad,
                self.p.text,
                shown,
            );
            self.plate(
                Shape::new(
                    end + self.hair(),
                    middle - self.px(0.18),
                    self.hair() * 2.,
                    self.px(0.36),
                    0.,
                ),
                self.p.blue,
            );
        }
        let y = self.label(
            y + field.h,
            if s.work.text_file {
                "Se guardará como texto (.txt)"
            } else if old.is_some_and(|i| !i.is_dir()) {
                "Se conserva la extensión del archivo"
            } else {
                "Escribe un nombre sin barras ni dos puntos"
            },
        );
        let y = self.list(
            y,
            0,
            &[Row {
                mark: Lead::Glyph(icons::CHECK, self.p.text),
                title: "Continuar".into(),
                tail: Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim),
            }],
        );
        self.legend(s, y)
    }

    fn copying(&mut self, s: &State, copy: &crate::tasks::Copying) -> f32 {
        let (item, what) = (&copy.item, copy.what());
        let (heading, value) = copy.status();
        let pad = self.px(PAD);
        let (name, place) = if copy.of > 1 {
            let all = crate::files::thousands(copy.of);
            let place = format!("{} de {all}", crate::files::thousands(copy.at + 1));
            (format!("{all} elementos"), place)
        } else {
            (item.label(), String::new())
        };
        let y = self.header(s, &heading, &place, &[]);
        let well = Shape::new(pad, y, self.w - 2. * pad, self.px(2.94), self.px(ROUND));
        self.plate(well, self.p.inner);
        let x = well.x + self.px(0.32);
        let width = self.w - 2. * x;
        let percent = value.map_or_else(String::new, |n| format!("{n} %"));
        let tail = measure(Semi, self.u * 0.30, &percent);
        let label = file_label(&name, self.u * 0.31, width - pad - tail);
        let mid = y + self.px(0.62);
        self.text(Semi, 0.31, x, mid, width - pad - tail, self.p.text, &label);
        self.text(
            Semi,
            0.30,
            self.w - x - tail,
            mid,
            tail + 1.,
            self.p.text,
            &percent,
        );
        let track = Shape::new(x, y + self.px(1.13), width, self.px(0.13), self.px(0.065));
        self.c.fill(track, self.p.button);
        if let Some(n) = value.filter(|n| *n > 0) {
            let w = track.w * f32::from(n) / 100.;
            self.c.fill(
                Shape {
                    w,
                    r: track.r.min(w * 0.5),
                    ..track
                },
                if self.p.high {
                    self.p.text
                } else {
                    self.p.blue
                },
            );
        }
        let target = format!("Destino · {}", copy.destination.trail());
        self.text(
            Medium,
            0.25,
            x,
            y + self.px(1.76),
            width,
            self.p.text,
            &target,
        );
        self.text(
            Medium,
            0.24,
            x,
            y + self.px(2.34),
            width,
            self.p.dim,
            &format!("La {what} sigue aunque ocultes el panel."),
        );
        let bottom = y + well.h + self.px(GUTTER);
        if !s.can_cancel_copy() {
            return self.legend(s, bottom);
        }
        let bottom = self.list(
            bottom,
            0,
            // Going back comes first: this is also reached from a menu.
            &[
                Row {
                    mark: Lead::Glyph(icons::CHEVRON_LEFT, self.p.text),
                    title: "Volver".into(),
                    tail: Tail::Text("Esc".into()),
                },
                Row {
                    mark: Lead::Glyph(icons::X, self.p.text),
                    title: format!("Cancelar {what}"),
                    tail: Tail::Text(String::new()),
                },
            ],
        );
        let label = if place.is_empty() {
            name
        } else {
            format!("{name}, {place}")
        };
        let progress = if percent.is_empty() {
            String::new()
        } else {
            format!(" {percent}.")
        };
        self.reading(CARD, format!(". {heading} {label}.{progress} {target}"));
        self.legend(s, bottom)
    }

    fn file_review(&mut self, s: &State, review: &crate::tasks::Review) -> f32 {
        let mut extras = Vec::new();
        if review.can_step(true) {
            extras.push((
                NEXT_PAGE,
                icons::CHEVRON_RIGHT,
                "Siguiente parte o elemento",
            ));
        }
        if review.can_step(false) {
            extras.push((PREV_PAGE, icons::CHEVRON_LEFT, "Parte o elemento anterior"));
        }
        let title = review.title();
        let top = self.header(s, &title, "", &extras);
        let pad = self.px(PAD);
        let body = Shape::new(pad, top, self.w - 2. * pad, self.px(5.15), self.px(ROUND));
        self.plate(body, self.p.inner);
        for (i, line) in review.visible().iter().enumerate() {
            let cy = top + self.px(0.39 + 0.36 * i as f32);
            self.c
                .text(Medium, self.u * 0.24, 2. * pad, cy, self.p.text, line);
        }
        let y = top + body.h + self.px(GUTTER);
        let action = review.action();
        let details = review.visible().join(" ");
        for (i, label) in ["Cancelar", &action].into_iter().enumerate() {
            let b = self.tile(i, 2, y, self.px(1.));
            let (fill, ink) = if i == 0 {
                (self.p.button, self.p.text)
            } else {
                (self.p.blue, self.p.on_blue)
            };
            self.plate(b, fill);
            self.middle(
                Semi,
                0.26,
                b.x + b.w / 2.,
                y + b.h / 2.,
                b.w - pad,
                ink,
                label,
            );
            self.item(i, b, format!("{label} · {title} · {details}"));
        }
        self.legend(s, y + self.px(1.))
    }

    fn confirm(&mut self, s: &State) -> f32 {
        let Some(request) = &s.work.request else {
            return match &s.copy {
                Some(copy) => self.copying(s, copy),
                None => self.header(s, "Confirmar", "", &[]),
            };
        };
        if s.work.busy {
            return self.empty(
                self.px(PAD),
                icons::CLOCK,
                "Trabajando…",
                "Mantén abierto el panel hasta que termine.",
            );
        }
        if let Some(review) = s.work.review.as_ref().filter(|r| r.active) {
            return self.file_review(s, review);
        }
        let destination = s.files.trail();
        let source = request.transfer_source();
        let (title, name, detail, verb) = request.detail(&destination);
        let note = if request.copy_source().is_some() && request.with_folders() {
            "Con todo su contenido"
        } else {
            ""
        };
        let details = [(EXTRA, icons::INFO, "Revisar nombres y rutas completos")];
        let extras = if s.work.review.is_some() {
            &details[..]
        } else {
            &[]
        };
        let verb = if s.work.review.as_ref().is_some_and(|r| r.required) {
            "Revisar"
        } else {
            verb
        };
        let y = self.header(s, &title, note, extras);
        let pad = self.px(PAD);
        let cx = self.w * 0.5;
        let width = self.w - 4. * pad;
        let about = if matches!(request, crate::tasks::Request::Open(_, Some(_))) {
            excerpt_lines(self.u * 0.26, &detail, width, REACH)
        } else {
            confirmation_lines(Medium, self.u * 0.26, &detail, width, 2)
        };
        let height = match source {
            Some(_) => 3.08,
            None => 2.20 + 0.34 * about.len().saturating_sub(2) as f32,
        };
        let well = Shape::new(pad, y, self.w - 2. * pad, self.px(height), self.px(ROUND));
        self.plate(well, self.p.inner);
        let lines = confirmation_lines(Semi, self.u * 0.31, &name, width, 3);
        let mut top = y + self.px(0.74) - ((lines.len() as f32 - 1.) * self.px(0.18));
        for line in lines {
            self.middle(Semi, 0.31, cx, top, width, self.p.text, &line);
            top += self.px(0.36);
        }
        let description = if let Some(origin) = source {
            // Each path gets its own width and line budget. A long source
            // must never push the destination off the confirmation.
            let left = well.x + pad;
            let column = self.px(1.14);
            for (i, (key, path)) in [("Origen", &origin), ("Destino", &destination)]
                .iter()
                .enumerate()
            {
                let center = y + self.px(1.70 + i as f32 * 0.80);
                let lines = confirmation_lines(Medium, self.u * 0.245, path, width - column, 2);
                let first = center - if lines.len() > 1 { self.px(0.16) } else { 0. };
                self.text(Semi, 0.235, left, first, column, self.p.dim, key);
                for (j, line) in lines.iter().enumerate() {
                    self.text(
                        Medium,
                        0.245,
                        left + column,
                        first + self.px(0.32 * j as f32),
                        width - column,
                        self.p.text,
                        line,
                    );
                }
            }
            let mut description = format!("{name} · Origen · {origin} · Destino · {destination}");
            if !note.is_empty() {
                description.push_str(" · ");
                description.push_str(note);
            }
            description
        } else {
            for (i, line) in about.iter().enumerate() {
                self.middle(
                    Medium,
                    0.26,
                    cx,
                    y + self.px(1.50 + 0.34 * i as f32),
                    width,
                    self.p.dim,
                    line,
                );
            }
            format!("{name} · {detail}")
        };
        let top = y + well.h + self.px(GUTTER);
        let h = self.px(1.);
        for (index, label) in ["Cancelar", verb].into_iter().enumerate() {
            let b = self.tile(index, 2, top, h);
            let (fill, ink) = if index == 0 {
                (self.p.button, self.p.text)
            } else {
                (self.p.blue, self.p.on_blue)
            };
            self.plate(b, fill);
            self.middle(
                Semi,
                0.29,
                b.x + b.w / 2.,
                top + h / 2.,
                b.w - pad,
                ink,
                label,
            );
            self.item(index, b, format!("{label} · {description}"));
        }
        self.legend(s, top + h)
    }

    fn game(&mut self, s: &State) -> f32 {
        let (name, mark) = match &s.game {
            Some(Game::App(i)) => (s.catalog[*i].name.as_str(), s.app_mark(*i)),
            Some(Game::Window(w)) => {
                let i = s.windows.iter().position(|o| o.hwnd == w.hwnd);
                let mark = i.map(|i| s.window_mark(i));
                (
                    i.map_or(stem(&w.exe), |i| s.window_name(i)),
                    mark.unwrap_or(Mark(None, icons::GAMEPAD_2)),
                )
            }
            None => ("Jugar", Mark(None, icons::GAMEPAD_2)),
        };
        let cy = self.px(1.14);
        self.mark(&mark, 1.36, self.px(1.12), cy);
        let x = self.px(2.1);
        let max = self.w - x - self.px(0.44);
        self.text(Display, 0.52, x, self.px(0.72), max, self.p.text, name);
        let mut line = self.px(1.24);
        let (text, open) = if s.rehearsal {
            (
                "El escritorio espera detrás. Recupera antes el perfil de juego en Legion Space.",
                "Abrir",
            )
        } else {
            (
                "El panel se cerrará. Recupera antes el perfil de juego en Legion Space.",
                "Salir y abrir",
            )
        };
        for s in wrap(Medium, 0.25 * self.u, text, max, 2) {
            self.text(Medium, 0.25, x, line, max, self.p.dim, &s);
            line += self.px(0.36);
        }
        let (pad, gap, h) = (self.px(0.36), self.px(0.2), self.px(1.16));
        let top = self.px(2.3);
        let back = Shape::new(pad, top, self.px(2.9), h, h / 2.);
        let x = back.x + back.w + gap;
        let go = Shape::new(x, top, self.w - pad - x, h, h / 2.);
        let ink = if self.p.high {
            self.p.on_blue
        } else {
            0xff04_2814
        };
        for (pos, (s, fill, color, label)) in [
            (back, self.p.button, self.p.text, "Volver"),
            (go, self.p.go, ink, open),
        ]
        .into_iter()
        .enumerate()
        {
            self.plate(s, fill);
            self.middle(Semi, 0.32, s.x + s.w / 2., s.y + h / 2., s.w, color, label);
            self.item(pos, s, label);
        }
        top + h + pad
    }

    /// A continuous level indicator. The two buttons, not the track, adjust it.
    fn slider(
        &mut self,
        pos: usize,
        top: f32,
        icon: char,
        title: &str,
        level: Option<u8>,
        on: bool,
    ) {
        let (pad, p) = (self.px(PAD), *self.p);
        let cy = top + self.px(ROW / 2.);
        let right = self.w - pad - self.px(0.28);
        self.icon(icon, 0.38, pad + self.px(0.48), cy, p.text);
        let control = if matches!(title, "Silenciar" | "Activar") {
            "Volumen"
        } else {
            title
        };
        let more = self.step(MORE + pos, icons::PLUS, right - self.px(0.31), cy, control);
        let less = self.step(LESS + pos, icons::MINUS, more - self.px(0.48), cy, control);
        let value = level.map_or("–".into(), |v| format!("{v} %"));
        let size = 0.25 * self.u;
        let wide = measure(Semi, size, &tabular("100 %"));
        let end = less - self.px(0.2);
        let own = measure(Semi, size, &tabular(&value));
        self.c
            .text(Semi, size, end - own, cy, p.text, &tabular(&value));
        let x = pad + self.px(0.92);
        self.text(Medium, 0.29, x, cy, self.px(1.4), p.text, title);
        let from = x + self.px(1.58);
        let width = (end - wide - self.px(0.20) - from).max(1.);
        let h = self.px(0.125).max(3.);
        let track = Shape::new(from, cy - h / 2., width, h, h / 2.);
        self.c.fill(track, p.tick);
        if let Some(value) = level.filter(|&v| v > 0) {
            let w = (width * f32::from(value.min(100)) / 100.).max(1.);
            self.c.fill(
                Shape {
                    w,
                    r: (w.min(h) / 2.),
                    ..track
                },
                if on || p.high { p.text } else { p.dim },
            );
        }
        if p.high {
            self.c.stroke(track, 1., p.text);
        }
        let inset = self.px(0.07);
        let row = Shape::new(
            pad + inset,
            top + inset,
            self.w - 2. * (pad + inset),
            self.px(ROW) - 2. * inset,
            self.px(ROUND) - inset,
        );
        let left = Shape {
            w: less - self.px(0.1) - row.x,
            ..row
        };
        let reading = if control == "Volumen" && level.is_none() {
            " no disponible".to_owned()
        } else {
            let mut reading = format!(", {value}");
            if !on {
                reading.push_str(", silenciado");
            }
            if title != control {
                reading.push_str(&format!(". {title} sonido"));
            }
            reading
        };
        self.target(CARD + pos, left, control);
        self.reading(CARD + pos, reading);
        if pos == self.at {
            self.focus = Some(row);
        }
    }

    fn tray(&mut self, s: &State) -> f32 {
        let y = self.header(
            s,
            "Bandeja",
            "",
            &[(EXTRA, icons::REFRESH_CW, "Actualizar la bandeja")],
        );
        let (p, t) = (*self.p, &s.tray);
        let (pad, gap, h) = (self.px(PAD), self.px(0.13), self.px(1.18));
        let width = self.w - 2. * pad;
        let side = width / 2.;
        let power = t.power.label(s.battery);
        let charged = s.battery.is_some_and(|(_, charging)| charging);
        let power_color = s
            .battery
            .map_or(p.dim, |(level, on)| battery_color(&p, level, on));
        let output = t
            .output
            .as_deref()
            .filter(|v| legible(v))
            .unwrap_or("Ver sonido");
        let cards = [
            (
                t.network_title(),
                t.link.label(),
                t.link.glyph(),
                if t.link.connected() { p.blue } else { p.dim },
            ),
            (
                "Bluetooth",
                t.bluetooth.label(),
                t.bluetooth.glyph(),
                if t.bluetooth == crate::tray::Bluetooth::On {
                    p.blue
                } else {
                    p.dim
                },
            ),
            (
                "Batería",
                power.as_str(),
                if charged {
                    icons::BATTERY_CHARGING
                } else {
                    icons::ZAP
                },
                power_color,
            ),
            ("Salida de audio", output, icons::SPEAKER, p.text),
        ];
        self.plate(Shape::new(pad, y, width, 2. * h, self.px(ROUND)), p.inner);
        let hair = self.hair();
        let inset = self.px(0.24);
        self.c.fill(
            Shape::new(pad + side, y + inset, hair, 2. * (h - inset), 0.),
            p.line,
        );
        self.c.fill(
            Shape::new(pad + inset, y + h, width - 2. * inset, hair, 0.),
            p.line,
        );
        for (i, (title, value, glyph, color)) in cards.into_iter().enumerate() {
            let x = pad + (i % 2) as f32 * side;
            let top = y + (i / 2) as f32 * h;
            let plate = Shape::new(x, top, side, h, self.px(ROUND));
            let cy = top + h * 0.5;
            self.icon(
                glyph,
                0.40,
                x + self.px(0.48),
                cy,
                if p.high { p.text } else { color },
            );
            let left = x + self.px(0.92);
            let room = side - self.px(1.08);
            self.text(Semi, 0.275, left, cy - self.px(0.18), room, p.text, title);
            let digits;
            let subtitle = if i == 2 {
                digits = tabular(value);
                digits.as_str()
            } else {
                value
            };
            self.text(
                Medium,
                0.235,
                left,
                cy + self.px(0.18),
                room,
                p.dim,
                subtitle,
            );
            self.item(i, plate, title);
            self.reading(CARD + i, format!(", {value}. Abrir ajustes"));
        }
        let top = y + 2. * h + gap;
        self.plate(
            Shape::new(pad, top, width, self.px(2. * ROW), self.px(ROUND)),
            p.inner,
        );
        let muted = s.volume.is_some_and(|(_, muted)| muted);
        self.slider(
            4,
            top,
            speaker(s.volume),
            if muted { "Activar" } else { "Silenciar" },
            s.volume.map(|v| v.0),
            !muted,
        );
        self.slider(
            5,
            top + self.px(ROW),
            icons::SUN,
            "Brillo",
            s.brightness,
            true,
        );
        let rows = [
            Row {
                mark: Lead::Glyph(icons::AUDIO_LINES, p.text),
                title: "Mezclador de volumen".into(),
                tail: Tail::Glyph(icons::CHEVRON_RIGHT, p.dim),
            },
            Row {
                mark: Lead::Glyph(icons::LAYOUT_GRID, p.blue),
                title: if s.own_tray {
                    "Iconos de aplicaciones"
                } else {
                    "Iconos de Windows"
                }
                .into(),
                tail: Tail::Glyph(icons::CHEVRON_RIGHT, p.dim),
            },
            Row {
                mark: Lead::Glyph(icons::INFO, p.text),
                title: "Ajustes de notificaciones".into(),
                tail: Tail::Glyph(icons::ARROW_UP_RIGHT, p.dim),
            },
        ];
        let end = self.list(top + self.px(2. * ROW) + gap, 6, &rows);
        self.legend(s, end)
    }

    fn mixer(&mut self, s: &State) -> f32 {
        use crate::mixer::Listing;
        let y = self.header(
            s,
            "Mezclador",
            "",
            &[(EXTRA, icons::REFRESH_CW, "Actualizar aplicaciones de audio")],
        );
        let (p, pad) = (*self.p, self.px(PAD));
        let channels = s.mixer.channels();
        if channels.is_empty() {
            let (title, note) = match s.mixer {
                Listing::Loading => (
                    "Buscando aplicaciones…",
                    "Consultando la salida de audio actual.",
                ),
                Listing::Unavailable => (
                    "Audio no disponible",
                    "Comprueba la salida de audio y vuelve a intentarlo.",
                ),
                _ => (
                    "Sin aplicaciones de audio",
                    "Reproduce algo en otra aplicación y pulsa Actualizar.",
                ),
            };
            let mut end = self.empty(y, icons::AUDIO_LINES, title, note);
            if s.items() > 0 {
                end = self.list(
                    end + self.px(0.13),
                    0,
                    &[Row {
                        mark: Lead::Glyph(icons::REFRESH_CW, p.blue),
                        title: "Actualizar".into(),
                        tail: Tail::Text(String::new()),
                    }],
                );
            }
            return self.legend(s, end);
        }
        let rows = &channels[s.nav.start()..channels.len().min(s.nav.start() + s.nav.per_page())];
        let h = self.px(1.20);
        let width = self.w - 2. * pad;
        let total = rows.len() as f32 * h;
        self.plate(Shape::new(pad, y, width, total, self.px(ROUND)), p.inner);
        for (i, ch) in rows.iter().enumerate() {
            let top = y + i as f32 * h;
            let cy = top + h / 2.;
            let x = pad + self.px(1.02);
            let right = self.w - pad - self.px(0.59);
            let more = self.step(MORE + i, icons::PLUS, right, cy, &ch.name);
            let less = self.step(LESS + i, icons::MINUS, more - self.px(0.48), cy, &ch.name);
            let end = less - self.px(0.20);
            if i > 0 {
                self.c.fill(
                    Shape::new(x, top, right - x + self.px(0.34), self.hair(), 0.),
                    p.line,
                );
            }
            let icon = ch
                .window_icon(&s.windows)
                .and_then(|i| s.looks.get(i)?.icon.clone())
                .or_else(|| {
                    ch.catalog_icon(&s.catalog)
                        .and_then(|i| s.icons.get(i).cloned().flatten())
                });
            let tint = if ch.muted && !p.high {
                p.red
            } else if ch.playing {
                p.blue
            } else {
                p.dim
            };
            let cx = pad + self.px(0.53);
            if let Some(icon) = icon.filter(|_| !ch.muted) {
                self.mark(&Mark(Some(icon), icons::VOLUME_2), 0.61, cx, cy);
            } else {
                self.icon(
                    if ch.muted {
                        icons::VOLUME_X
                    } else if ch.playing {
                        icons::AUDIO_LINES
                    } else {
                        icons::VOLUME_1
                    },
                    0.41,
                    cx,
                    cy,
                    tint,
                );
            }
            let value = tabular(&format!("{} %", ch.level));
            let amount = measure(Semi, self.u * 0.25, &value);
            let label_y = cy - self.px(0.13);
            self.text(
                Medium,
                0.29,
                x,
                label_y,
                end - x - amount - self.px(0.20),
                if ch.muted { p.dim } else { p.text },
                &ch.name,
            );
            self.c.text(
                Semi,
                self.u * 0.25,
                end - amount,
                label_y,
                if ch.muted { tint } else { p.text },
                &value,
            );
            let depth = self.px(0.09).max(3.);
            let track = Shape::new(x, cy + self.px(0.17), (end - x).max(1.), depth, depth / 2.);
            self.c.fill(track, p.tick);
            if ch.level > 0 {
                let w = (track.w * f32::from(ch.level.min(100)) / 100.).max(1.);
                self.c.fill(
                    Shape {
                        w,
                        r: depth.min(w) / 2.,
                        ..track
                    },
                    if ch.muted {
                        p.dim
                    } else if p.high {
                        p.text
                    } else {
                        p.blue
                    },
                );
            }
            if p.high {
                self.c.stroke(track, 1., p.text);
            }
            let area = Shape::new(
                pad + self.px(0.07),
                top + self.px(0.07),
                width - self.px(0.14),
                h - self.px(0.14),
                self.px(ROUND - 0.07),
            );
            self.target(
                CARD + i,
                Shape {
                    w: less - area.x - self.px(0.04),
                    ..area
                },
                format!(
                    "{} {}",
                    if ch.muted { "Activar" } else { "Silenciar" },
                    ch.name
                ),
            );
            self.reading(CARD + i, format!(", {} %", ch.level));
            if i == self.at {
                self.focus = Some(area);
            }
        }
        self.legend(s, y + total)
    }

    fn tray_icons(&mut self, s: &State) -> f32 {
        use crate::area::{Kind, Listing};
        let y = self.header(
            s,
            if s.own_tray {
                "Aplicaciones"
            } else if s.items() > Page::TrayIcons.per_page() {
                "Iconos"
            } else {
                "Iconos de Windows"
            },
            "",
            &[(EXTRA, icons::REFRESH_CW, "Actualizar iconos")],
        );
        let p = *self.p;
        let rows = match &s.area {
            Listing::Native(entries, _) if !entries.is_empty() => {
                let rows = entries
                    .iter()
                    .skip(s.nav.start())
                    .take(Page::TrayIcons.per_page())
                    .map(|entry| Row {
                        mark: Lead::App(Mark(Some(Rc::new(entry.art.clone())), icons::APP_WINDOW)),
                        title: entry.label.clone(),
                        tail: Tail::Glyph(icons::ARROW_UP_RIGHT, p.dim),
                    })
                    .collect::<Vec<_>>();
                let end = self.list(y, 0, &rows);
                let end = self.label(end, "Elige un icono para ver sus ventanas y acciones.");
                return self.legend(s, end);
            }
            Listing::Native(_, counts) => (
                "Sin iconos visibles",
                if counts.hidden > 0 {
                    "Las aplicaciones han ocultado sus iconos."
                } else if counts.pending > 0 {
                    "Esperando la imagen de la aplicación."
                } else {
                    "Aquí aparecen las aplicaciones que registren un icono."
                },
                "Actualizar",
                icons::REFRESH_CW,
            ),
            Listing::Ready(entries) if !entries.is_empty() => {
                let rows = entries
                    .iter()
                    .skip(s.nav.start())
                    .take(Page::TrayIcons.per_page())
                    .map(|entry| {
                        let mark = match entry.kind {
                            Kind::App => {
                                if let Some(index) = entry.catalog_icon(&s.catalog)
                                    && s.icons.get(index).is_some_and(Option::is_some)
                                {
                                    Lead::App(s.app_mark(index))
                                } else {
                                    entry
                                        .label
                                        .chars()
                                        .find(char::is_ascii_alphanumeric)
                                        .map_or(Lead::Glyph(icons::APP_WINDOW, p.text), |ch| {
                                            Lead::Initial(ch.to_ascii_uppercase())
                                        })
                                }
                            }
                            Kind::Overflow => Lead::Glyph(icons::CHEVRON_UP, p.blue),
                            Kind::QuickSettings => Lead::Glyph(icons::SLIDERS_HORIZONTAL, p.blue),
                            Kind::Notifications => Lead::Glyph(icons::INFO, p.blue),
                        };
                        Row {
                            mark,
                            title: entry.label.clone(),
                            tail: if entry.menu_only {
                                Tail::Text("Menú".into())
                            } else {
                                Tail::Glyph(icons::ARROW_UP_RIGHT, p.dim)
                            },
                        }
                    })
                    .collect::<Vec<_>>();
                let end = self.list(y, 0, &rows);
                let end = self.label(end, "Win + B lleva el foco a la bandeja de Windows.");
                return self.legend(s, end);
            }
            Listing::Loading => {
                let end = self.label(y, "Buscando iconos visibles…");
                return self.legend(s, end);
            }
            Listing::NoExplorer => (
                "Explorer no está activo",
                "Puedes seguir usando los controles de la bandeja del panel.",
                "Volver a comprobar",
                icons::REFRESH_CW,
            ),
            Listing::Unavailable => (
                "Bandeja no disponible",
                "Si Explorer está activo, prueba Win + B.",
                "Volver a comprobar",
                icons::REFRESH_CW,
            ),
            Listing::Ready(_) => (
                "Sin iconos compatibles",
                "Pulsa Win + B para ir a la bandeja de Windows.",
                "Configurar la barra de Windows",
                icons::PANEL_BOTTOM,
            ),
        };
        let y = self.empty(y, icons::PANEL_BOTTOM, rows.0, rows.1) + self.px(0.16);
        let end = self.list(
            y,
            0,
            &[Row {
                mark: Lead::Glyph(rows.3, p.blue),
                title: rows.2.into(),
                tail: Tail::Glyph(icons::CHEVRON_RIGHT, p.dim),
            }],
        );
        self.legend(s, end)
    }

    fn controls(&mut self, s: &State) -> f32 {
        let y = self.header(
            s,
            "Ajustes",
            "",
            &[(EXTRA, icons::PANEL_BOTTOM, "Bandeja del sistema")],
        );
        let (pad, gap) = (self.px(PAD), self.px(0.12));
        let (row, button) = (self.px(ROW), self.px(1.26));
        let inner = self.px(0.18);
        let h = 2. * row + button + 2. * inner;
        let w = self.w - 2. * pad;
        self.plate(Shape::new(pad, y, w, h, self.px(ROUND)), self.p.inner);
        let muted = s.volume.is_some_and(|v| v.1);
        let level = s.volume.map(|v| v.0);
        self.slider(
            0,
            y + inner / 2.,
            speaker(s.volume),
            "Volumen",
            level,
            !muted,
        );
        self.slider(
            1,
            y + inner / 2. + row,
            icons::SUN,
            "Brillo",
            s.brightness,
            true,
        );
        let top = y + 2. * row + inner;
        // Reserve both labels up front. Muting must not move any button
        // under a finger, even when the translated action is longer.
        let sound = ["Silenciar sonido", "Activar sonido"];
        let available = w - 2. * inner - 4. * gap;
        let first = sound
            .iter()
            .map(|s| measure(Semi, self.u * 0.215, s) + self.px(0.26))
            .fold(available / 5., f32::max)
            .ceil();
        let rest = (available - first) / 4.;
        let mut x = pad + inner;
        for (i, (icon, label)) in [
            (
                if muted {
                    icons::VOLUME_2
                } else {
                    icons::VOLUME_X
                },
                sound[usize::from(muted)],
            ),
            (
                if s.online {
                    icons::WIFI
                } else {
                    icons::WIFI_OFF
                },
                "Wi-Fi",
            ),
            (icons::BLUETOOTH, "Bluetooth"),
            (icons::MONITOR, "Pantalla"),
            (icons::HEADPHONES, "Sonido"),
        ]
        .into_iter()
        .enumerate()
        {
            let side = if i == 0 { first } else { rest };
            let b = Shape::new(x, top, side, button, self.px(0.32));
            // In high contrast red is the colour of the text.
            let alarm = i == 0 && muted && !self.p.high;
            self.plate(b, if alarm { self.p.red } else { self.p.button });
            let cx = x + side / 2.;
            self.icon(icon, 0.40, cx, top + self.px(0.46), self.p.text);
            let max = side - self.px(0.08);
            self.middle(
                Semi,
                0.215,
                cx,
                top + self.px(0.93),
                max,
                self.p.text,
                label,
            );
            self.item(2 + i, b, label);
            x += side + gap;
        }
        let y = self.label(y + h, if s.rehearsal { "Escritorio" } else { "Panel" });
        let y = self.setting_buttons(7, y, ["Preferencias", "Hablar con Neo"]) + self.px(GUTTER);
        let rows = [
            Row {
                mark: Lead::Glyph(icons::PANEL_BOTTOM, self.p.blue),
                title: if s.rehearsal {
                    "Estado del escritorio"
                } else {
                    "Probar escritorio"
                }
                .into(),
                tail: Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim),
            },
            Row {
                mark: Lead::Glyph(icons::POWER, self.p.red),
                title: if s.rehearsal {
                    "Salir o apagar"
                } else {
                    "Salir del panel"
                }
                .into(),
                tail: if s.rehearsal {
                    Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim)
                } else {
                    Tail::Text("Libera el atajo".into())
                },
            },
        ];
        let y = self.list(y, 9, &rows);
        self.legend(s, y)
    }

    fn desktop_status(&mut self, s: &State) -> f32 {
        use crate::{shell_policy::Report, startup::Startup};
        let y = self.header(
            s,
            "Estado del escritorio",
            "",
            &[(EXTRA, icons::REFRESH_CW, "Actualizar")],
        );
        let pad = self.px(PAD);
        let width = self.w - 2. * pad;
        let heading = if matches!(s.report, Report::Observed { .. }) && s.readings > 0 {
            format!(
                "{} · Lectura {} · {}",
                s.report.title(),
                s.readings,
                clock(&s.read_at)
            )
        } else {
            s.report.title().to_string()
        };
        let y = self.label(y, &heading);
        let well = Shape::new(pad, y, width, self.px(3.84), self.px(ROUND));
        self.plate(well, self.p.inner);
        let left = pad + self.px(0.30);
        let right = self.w - left;
        let mut summary = heading;
        for (i, (key, value)) in s.report.rows().into_iter().enumerate() {
            let top = y + self.px(i as f32 * 0.96);
            if i != 0 {
                self.c.fill(
                    Shape::new(left, top, right - left, self.hair(), 0.),
                    self.p.line,
                );
            }
            let mid = top + self.px(0.48);
            let x = right - measure(Semi, self.u * 0.28, value);
            self.text(Medium, 0.28, left, mid, x - left - pad, self.p.dim, key);
            self.text(Semi, 0.28, x, mid, right - x + 1., self.p.text, value);
            summary.push_str(&format!(". {key}, {value}"));
        }
        let bottom = self.list(
            y + well.h + self.px(0.2),
            0,
            &[Row {
                mark: Lead::Glyph(icons::PANEL_BOTTOM, self.p.blue),
                title: "Abrir al iniciar sesión".into(),
                tail: match s.startup {
                    Startup::Unknown => Tail::Text("—".into()),
                    Startup::Off => Tail::Check(false),
                    Startup::On => Tail::Check(true),
                    Startup::Stopped => Tail::Text("Desactivado".into()),
                    Startup::Elsewhere => Tail::Text("Otra copia".into()),
                    Startup::Taken => Tail::Text("Nombre ocupado".into()),
                },
            }],
        );
        let note = s.startup.note();
        for (i, line) in wrap(Medium, self.u * 0.24, note, right - left, 2)
            .iter()
            .enumerate()
        {
            let cy = bottom + self.px(0.32 + 0.32 * i as f32);
            self.text(Medium, 0.24, left, cy, right - left, self.p.dim, line);
        }
        // A report may come in while the switch is being pressed. Only
        // a different switch state changes what that press would do.
        self.reading(EXTRA, format!(". {summary}"));
        self.reading(CARD, format!(". {note}"));
        self.legend(s, bottom + self.px(0.84))
    }

    fn options(&mut self, s: &State) -> f32 {
        let theme = s.prefs.theme;
        let action = format!("Vista previa de apariencia. Tema actual, {}", theme.name());
        let y = self.header(
            s,
            "Panel y barra",
            theme.name(),
            &[(EXTRA, icons::IMAGE, &action)],
        );
        let p = &s.prefs;
        let text = self.p.text;
        let switch = |icon, title: &str, on| Row {
            mark: Lead::Glyph(icon, text),
            title: title.into(),
            tail: Tail::Check(on),
        };
        let rows = [
            switch(icons::GAMEPAD_2, "Leer el mando", !p.no_pad),
            switch(icons::IMAGE, "Ver el escritorio detrás", !p.solid),
            switch(
                icons::PICTURE_IN_PICTURE_2,
                if p.lightweight {
                    "Miniaturas al salir de ligero"
                } else {
                    "Miniaturas de las ventanas"
                },
                p.previews,
            ),
            // The desktop always has its own.
            if s.rehearsal {
                switch(icons::PANEL_BOTTOM, "Ver la barra de Windows", p.taskbar)
            } else {
                switch(icons::PANEL_BOTTOM, "Barra de escritorio", p.dock)
            },
            Row {
                mark: Lead::Glyph(icons::LAYERS, text),
                title: "Personalizar la barra".into(),
                tail: Tail::Glyph(icons::CHEVRON_RIGHT, self.p.dim),
            },
        ];
        const { assert!(PAD_SETTING == 0) };
        let y = self.list(y, 0, &rows);
        let y = self.label(y - self.px(0.10), "Altura de los botones laterales");
        let height = |title: &str, v: i32| Row {
            mark: Lead::Glyph(icons::MOVE_VERTICAL, text),
            title: title.into(),
            tail: Tail::Steps(match v {
                0 => "Centro".into(),
                // Half a unit is about 5 mm.
                v => format!("{:+} mm", 5 * v).replace('-', "−"),
            }),
        };
        let rows = [height("Izquierda", -p.left), height("Derecha", -p.right)];
        let y = self.list(y, 5, &rows);
        self.legend(s, y)
    }

    fn modules(&mut self, s: &State) -> f32 {
        use crate::dock::{Modules, Status};
        let modules = s.prefs.modules;
        let y = self.header(
            s,
            "Barra de escritorio",
            if s.prefs.dock { "" } else { "Desactivada" },
            &[(EXTRA, icons::ROTATE_CCW, "Restablecer accesos de la barra")],
        );
        let pins: Vec<_> = s
            .favorites
            .iter()
            .take(3)
            .filter_map(|&i| Some((i, s.app_mark(i).0?)))
            .collect();
        let strip = Status {
            clock: s.clock,
            battery: s.battery,
            signals: crate::tray::Signals {
                link: s.tray.link,
                sound: s.volume,
            },
            palette: *self.p,
            folded: false,
            width: 1520,
            height: 950,
            copy: None,
        }
        .render(None, &pins, s.rehearsal, &[], false, modules);
        let width = (self.w - self.px(0.65)).min(strip.image.w as f32 * self.u / 140.);
        let height = width * strip.image.h as f32 / strip.image.w as f32;
        let preview = Shape::new(
            (self.w - width) / 2.,
            y + (self.px(0.53) - height) / 2.,
            width,
            height,
            height * 0.43,
        );
        self.c.image(&strip.image, preview);
        self.c.stroke(preview, self.hair(), self.p.line);
        let switch = |icon, title: &str, on| Row {
            mark: Lead::Glyph(icon, self.p.text),
            title: title.into(),
            tail: Tail::Check(on),
        };
        let rows = [
            switch(icons::LAYERS, "Reservar espacio", s.prefs.reserved),
            switch(
                icons::SEARCH,
                "Buscar aplicaciones",
                modules.visible(Modules::SEARCH),
            ),
            switch(
                icons::KEYBOARD,
                "Teclado flotante",
                modules.visible(Modules::KEYBOARD),
            ),
            switch(
                icons::STAR,
                "Favoritos",
                modules.visible(Modules::FAVORITES),
            ),
            switch(icons::FOLDER, "Archivos", modules.visible(Modules::FILES)),
            switch(
                icons::AUDIO_LINES,
                "Música",
                modules.visible(Modules::MUSIC),
            ),
            switch(icons::CLOCK, "Reloj", modules.visible(Modules::CLOCK)),
        ];
        let y = self.list(y + self.px(0.66), 0, &rows);
        self.legend(s, y)
    }

    fn help(&mut self, s: &State) -> f32 {
        let (x, right) = (self.px(0.44), self.w - self.px(0.44));
        let time = tabular(&clock(&s.clock));
        let end = self.text(Display, 1.30, x, self.px(0.92), self.w, self.p.text, &time);
        let day = format!("{}, {}", day_name(&s.clock), date(&s.clock));
        self.text(Medium, 0.27, x, self.px(1.72), right - x, self.p.dim, &day);
        let (icon, tone, text) = match s.pad {
            Pad::Ready => (icons::GAMEPAD, self.p.blue, "Mando listo"),
            Pad::Held(_) => (icons::GAMEPAD, self.p.dim, "Suelta los botones"),
            Pad::Missing => (icons::GAMEPAD, self.p.dim, "Sin mando"),
            Pad::Off => (icons::GAMEPAD, self.p.dim, "Mando sin leer"),
        };
        let max = right - end - self.px(0.9);
        let mut lines = vec![];
        if let Some((level, charging)) = s.battery {
            let state = if charging { ", cargando" } else { "" };
            let color = battery_color(self.p, level, charging);
            lines.push((icons::ZAP, color, format!("Batería al {level} %{state}")));
        }
        lines.push((icon, tone, text.into()));
        for (i, (icon, color, text)) in lines.iter().enumerate() {
            let cy = self.px(if lines.len() > 1 {
                0.68 + 0.48 * i as f32
            } else {
                0.92
            });
            let size = 0.25 * self.u;
            let text = fit(Semi, size, text, max);
            let x = right - measure(Semi, size, &text);
            self.c.text(Semi, size, x, cy, self.p.text, &text);
            self.icon(*icon, 0.32, x - self.px(0.32), cy, *color);
        }
        let mut y = self.px(2.24);
        self.arrows(s, self.w - self.px(PAD), y + self.px(0.36));
        self.text(
            Semi,
            0.28,
            x,
            y + self.px(0.36),
            right - x,
            self.p.text,
            "Mandos y ayuda",
        );
        y += self.px(0.86);
        let list = &HELP[s.nav.start()..];
        let y = self.topics(y, 1.34, &list[..list.len().min(Page::Help.per_page())]);
        self.legend(s, y)
    }

    /// A box of explanations, `row` units tall each.
    pub fn topics(&mut self, y: f32, row: f32, list: &[Topic]) -> f32 {
        let (pad, row) = (self.px(PAD), self.px(row));
        let w = self.w - 2. * pad;
        let area = Shape::new(pad, y, w, row * list.len() as f32, self.px(ROUND));
        self.plate(area, self.p.inner);
        for (pos, topic) in list.iter().enumerate() {
            let top = y + pos as f32 * row;
            let tx = pad + self.px(0.92);
            if pos > 0 {
                let line = Shape::new(tx, top, w - self.px(1.16), self.hair(), 0.);
                self.c.fill(line, self.p.line);
            }
            let mut max = w - self.px(1.2);
            if topic.link.is_some() {
                let cx = pad + w - self.px(0.42);
                self.icon(icons::CHEVRON_RIGHT, 0.32, cx, top + row / 2., self.p.dim);
                max -= self.px(0.3);
            }
            let lines = wrap(Medium, 0.24 * self.u, topic.text, max, 2);
            // Title and text sit together in the middle of the row.
            let cy = top + row / 2. - self.px(0.02 + 0.155 * lines.len() as f32);
            self.icon(topic.icon, 0.36, pad + self.px(0.48), cy, self.p.blue);
            self.text(Semi, 0.27, tx, cy, max, self.p.text, topic.title);
            for (i, line) in lines.iter().enumerate() {
                let cy = cy + self.px(0.36 + 0.31 * i as f32);
                self.text(Medium, 0.24, tx, cy, max, self.p.dim, line);
            }
            let inset = self.px(0.07);
            let s = Shape::new(
                pad + inset,
                top + inset,
                w - 2. * inset,
                row - 2. * inset,
                self.px(ROUND) - inset,
            );
            self.item(pos, s, format!("{}. {}", topic.title, topic.text));
        }
        y + area.h
    }

    /// Mute, down, level, up and output. The last row of the music page.
    fn volume_row(&mut self, s: &State, first: usize, cy: f32, ink: u32) {
        let x = self.px(0.44);
        let w = (self.w - 2. * x) / 5.;
        let (level, muted) = s.volume.map_or((None, false), |(v, m)| (Some(v), m));
        let icon = speaker(s.volume);
        let mute = if muted {
            "Activar el sonido"
        } else {
            "Silenciar"
        };
        for (col, pos, icon, name) in [
            (0, first, icon, mute),
            (1, first + 1, icons::MINUS, "Bajar volumen"),
            (3, first + 2, icons::PLUS, "Subir volumen"),
            (4, first + 3, icons::HEADPHONES, "Sonido"),
        ] {
            let cx = x + (col as f32 + 0.5) * w;
            self.icon(icon, 0.42, cx, cy, ink);
            let h = self.px(0.9);
            let s = Shape::new(cx - w / 2., cy - h / 2., w, h, h / 2.);
            self.target(CARD + pos, s, name);
            if pos == self.at {
                self.focus = Some(Shape::circle(cx, cy, self.px(0.41)));
            }
        }
        let value = level.map_or("–".into(), |v| format!("{v} %"));
        self.middle(Semi, 0.27, self.w / 2., cy, w, ink, &tabular(&value));
    }

    fn silence(&mut self, s: &State) -> f32 {
        let y = self.header(s, "Música", "", &[]);
        let text = "Pon algo en Spotify, el navegador o cualquier reproductor y aparecerá aquí.";
        let y = self.empty(y, icons::MUSIC, "Nada sonando", text) + self.px(GUTTER);
        let (pad, h) = (self.px(PAD), self.px(1.1));
        let s_box = Shape::new(pad, y, self.w - 2. * pad, h, self.px(ROUND));
        self.plate(s_box, self.p.inner);
        self.volume_row(s, 0, y + h / 2., self.p.text);
        self.legend(s, y + h)
    }

    fn music(&mut self, s: &State, song: &Song) -> f32 {
        let c = Ink::new(self.p, song.tint);
        let (x, playing) = (self.px(0.54), &song.playing);
        let max = self.w - 2. * x;
        let cy = self.px(0.66);
        self.mark(
            &Mark(song.player.icon.clone(), icons::MUSIC),
            0.46,
            x + self.px(0.23),
            cy,
        );
        let from = x + self.px(0.62);
        self.text(
            Semi,
            0.26,
            from,
            cy,
            max - self.px(0.62),
            c.soft,
            &song.player.name,
        );
        let title = if legible(&playing.title) {
            &playing.title
        } else {
            "Sin título"
        };
        // One big line if it fits, or two smaller ones.
        let single = measure(Display, 0.96 * self.u, title) <= max;
        let (size, step, mut y) = if single {
            (0.96, 0., 1.56)
        } else {
            (0.66, 0.76, 1.42)
        };
        let lines = wrap(
            Display,
            size * self.u,
            title,
            max,
            if single { 1 } else { 2 },
        );
        for (i, line) in lines.iter().enumerate() {
            y += if i > 0 { step } else { 0. };
            self.text(Display, size, x, self.px(y), max, c.ink, line);
        }
        if legible(&playing.artist) {
            let cy = self.px(y + if single { 0.80 } else { 0.62 });
            self.text(Semi, 0.36, x, cy, max, c.soft, &playing.artist);
        }
        // The cover runs off the right edge.
        let side = self.px(3.6);
        let shown = (side * 0.82).round();
        let top = self.px(if single { 3.2 } else { 3.5 });
        let art = Shape::new(self.w - shown, top, side, side, (side * 0.17).round());
        match &playing.art {
            Some(img) => self.c.image(img, art),
            None => {
                self.c.fill(art, c.disc);
                self.icon(
                    icons::MUSIC_NOTES,
                    1.5,
                    art.x + shown / 2.,
                    art.y + art.h / 2.,
                    c.soft,
                );
            }
        }
        let bottom = art.y + art.h;
        let small = 1.02;
        let r = self.px(small / 2.);
        let (big, cy) = (2. * small + 0.2, bottom - r);
        let cx = x + self.px(big / 2.);
        let icon = if song.sounding() {
            icons::PAUSE
        } else {
            icons::PLAY
        };
        let name = if song.sounding() {
            "Pausar"
        } else {
            "Reproducir"
        };
        // The ring of high contrast would be lost on a bright disc.
        let (fill, ink) = if self.p.high {
            (c.disc, c.ink)
        } else {
            (c.ink, c.on_ink)
        };
        let play = self.disc(cx, cy - r - self.px(0.18 + big / 2.), big, fill);
        self.icon(icon, 0.84, cx, play.y + play.h / 2., ink);
        self.item(0, play, name);
        for (pos, icon, name, on) in [
            (1, icons::REWIND, "Anterior", playing.controls.previous),
            (2, icons::FAST_FORWARD, "Siguiente", playing.controls.next),
        ] {
            let cx = if pos == 1 {
                x + r
            } else {
                x + self.px(big) - r
            };
            let s = self.disc(cx, cy, small, c.disc);
            self.icon(icon, 0.42, cx, cy, if on { c.ink } else { c.faint });
            self.item(pos, s, name);
        }
        let mut y = bottom + self.px(0.34);
        if let Some((at, all)) = s.song_time() {
            let h = self.px(0.17);
            let bar = Shape::new(x, y, max, h, h / 2.);
            self.plate(bar, c.track);
            let done = (max * at.as_secs_f32() / all.as_secs_f32()).round();
            let clip = self.c.clip;
            self.c.within(Shape { w: done, ..bar }.bounds());
            self.c.fill(bar, c.ink);
            self.c.clip = clip;
            let cy = y + h + self.px(0.28);
            let left = format!("−{}", minutes(all.saturating_sub(at)));
            self.text(Semi, 0.24, x, cy, max, c.soft, &tabular(&minutes(at)));
            let end = x + max - measure(Semi, 0.24 * self.u, &tabular(&left));
            self.text(Semi, 0.24, end, cy, max, c.soft, &tabular(&left));
            y = cy + self.px(0.22);
        }
        self.volume_row(s, 3, y + self.px(0.46), c.soft);
        y + self.px(1.04)
    }
}

/// Dark ink on the colour of the cover, or the theme in high contrast.
struct Ink {
    ink: u32,
    on_ink: u32,
    soft: u32,
    faint: u32,
    disc: u32,
    track: u32,
}
impl Ink {
    fn new(p: &Palette, tint: u32) -> Self {
        if p.high {
            return Self {
                ink: p.text,
                on_ink: p.island,
                soft: p.text,
                faint: p.dim,
                disc: p.island,
                track: p.island,
            };
        }
        let ink = DARK.island;
        let blend = |part: f32| mix(tint, ink, (part * 256.) as u32);
        Self {
            ink,
            on_ink: DARK.text,
            soft: blend(0.70),
            faint: blend(0.36),
            disc: blend(0.13),
            track: blend(0.20),
        }
    }
}

/// What is said under a folder: the most useful thing, or where it is.
fn foot<'a>(files: &crate::files::Browser, trail: &'a str, transfer: Option<&'a str>) -> &'a str {
    if files.is_search() && files.list.partial {
        "Incompleta · Prueba en una carpeta más concreta"
    } else if files.is_kept() {
        "Solo lectura · Puedes copiar a tus carpetas"
    } else if let Some(text) = transfer {
        text
    } else if files.list.partial {
        "Lista parcial · Solo elementos disponibles"
    } else {
        trail
    }
}

/// Retain the actual ending of a long file name, including its extension.
/// The accessible target and all actions still use the full name.
fn file_label(name: &str, size: f32, max: f32) -> String {
    if measure(Medium, size, name) <= max {
        return name.into();
    }
    let mut tail = name.len();
    let budget = max * 0.43;
    for (i, _) in name.char_indices().rev().take(12) {
        if measure(Medium, size, &name[i..]) > budget {
            break;
        }
        tail = i;
    }
    let suffix = &name[tail..];
    let mut label = fit(
        Medium,
        size,
        &name[..tail],
        max - measure(Medium, size, suffix),
    );
    label.push_str(suffix);
    label
}

enum Lead {
    Initial(char),
    Glyph(char, u32),
    App(Mark),
}
enum Tail {
    Text(String),
    Actions(String),
    Glyph(char, u32),
    Check(bool),
    /// Chosen or not among several, after what would go with the row.
    Mark(bool, String),
    Rank(usize),
    Visibility {
        visible: bool,
        promote: bool,
    },
    Steps(String),
}
struct Row {
    mark: Lead,
    title: String,
    tail: Tail,
}

fn card(s: &State, p: &Palette, l: &Layout) -> Sheet {
    let page = s.nav.page();
    let song = s.song.as_ref().filter(|_| page == Page::Music);
    let fill = match song {
        Some(song) if !p.high => song.tint,
        _ => p.island,
    };
    let ring = if song.is_some() && !p.high {
        DARK.island
    } else {
        ring(p)
    };
    sheet(p, l, fill, ring, |pen| {
        pen.at = s.nav.selected() - s.nav.start();
        pen.row_size = s.look().style.size.units();
        match page {
            Page::Windows | Page::Matches => pen.windows(s),
            Page::Apps => pen.apps(s),
            Page::Files => pen.files(s),
            Page::Actions => pen.actions(s),
            Page::Preview => pen.preview(s),
            Page::Name => pen.name_field(s),
            Page::Confirm => pen.confirm(s),
            Page::Music => match song {
                Some(song) => pen.music(s, song),
                None => pen.silence(s),
            },
            Page::Controls => pen.controls(s),
            Page::DesktopStatus => pen.desktop_status(s),
            Page::Tray => pen.tray(s),
            Page::Mixer => pen.mixer(s),
            Page::TrayIcons => pen.tray_icons(s),
            Page::Help => pen.help(s),
            Page::Library | Page::Edit | Page::Visibility => pen.library(s),
            Page::LibraryOptions | Page::LibraryOrder => pen.library_options(s),
            Page::Replace => pen.replace(s),
            Page::Game => pen.game(s),
            Page::Options => pen.options(s),
            Page::Settings => pen.settings(s),
            Page::Appearance => pen.appearance(s),
            Page::FileSettings => pen.file_settings(s),
            Page::Touch => pen.touch_settings(s),
            Page::Controller => pen.controller(s),
            Page::PadTest => pen.pad_test(s),
            Page::Maintenance => pen.maintenance(s),
            Page::Neo => pen.neo(s),
            Page::Cleanup => pen.cleanup(s),
            Page::CleanConfirm => pen.clean_confirm(s),
            Page::Dock => pen.modules(s),
        }
    })
}

/// The colour of the outline around the selection on a plain card.
pub(crate) fn ring(p: &Palette) -> u32 {
    if p.high { p.blue } else { p.text }
}

/// A card as tall as what is drawn on it, which `draw` returns.
pub(crate) fn sheet(
    p: &Palette,
    l: &Layout,
    fill: u32,
    ring: u32,
    draw: impl FnOnce(&mut Pen) -> f32,
) -> Sheet {
    let mut face = Image::new(l.card, l.tall, fill);
    let mut pen = Pen::new(&mut face, p, l.unit as f32);
    let end = draw(&mut pen);
    debug_assert!(end <= l.tall as f32, "{end} {l:?}");
    let Pen {
        targets,
        focus,
        thumbs,
        ..
    } = pen;
    face.h = (end.ceil() as usize).min(face.h);
    face.px.truncate(face.w * face.h);
    Sheet {
        face,
        fill,
        targets,
        focus: focus.map(|shape| (shape, ring)),
        thumbs,
        ..Sheet::default()
    }
}

/// What is worth keeping of a note without room for all of it.
fn figure(note: &str) -> &str {
    let number = |part: &&str| part.starts_with(|c: char| c.is_ascii_digit());
    let part = note.split(" · ").find(number).unwrap_or(note);
    part.strip_suffix(" elementos").unwrap_or(part)
}

/// A long title gets smaller letters before it loses its end. The note takes
/// what is left, as its figure if need be, or goes: two letters say nothing.
fn heading<'a>(title: &str, note: &'a str, room: f32, u: f32) -> (f32, &'a str) {
    let size = 0.40 * (room / measure(Display, 0.40 * u, title)).clamp(0.8, 1.);
    let left = room - measure(Display, size * u, title) - 0.2 * u;
    let fits = |note: &str| measure(Medium, 0.24 * u, note) <= left;
    let note = if fits(note) { note } else { figure(note) };
    let shown = fits(note) || left > 1.2 * u;
    (size, if shown { note } else { "" })
}

/// The most lines that say where a shortcut leads.
const REACH: usize = 6;

/// Nothing of where a shortcut leads can be left out of its confirmation.
pub(crate) fn reads_whole(target: &str) -> bool {
    // As in a confirmation, with a line to spare for the rounding.
    let (size, width) = (26., 100. * (SHEET - 4. * PAD));
    excerpt_lines(size, target, width, REACH - 1)
        .last()
        .is_none_or(|line| !line.ends_with('…'))
}

/// Keep the final destination and the extension visible even when an
/// unbroken name is wider than a line. Buttons keep the unabridged text.
fn confirmation_lines(face: Face, size: f32, text: &str, width: f32, count: usize) -> Vec<String> {
    let lines = wrap(face, size, text, width, count);
    if !lines.iter().any(|line| line.ends_with('…')) {
        return lines;
    }
    let mut tail = text.len();
    for (at, _) in text.char_indices().rev() {
        if measure(face, size, &text[at..]) + measure(face, size, "…") > width {
            break;
        }
        tail = at;
    }
    let mut lines = wrap(face, size, &text[..tail], width, count - 1);
    lines.push(format!("…{}", &text[tail..]));
    lines
}

fn hints(s: &State) -> Vec<(&'static str, &'static str)> {
    let mut out = default_hints(s);
    if !s.typing && !s.keys && s.board.is_none() && s.nav.page() != Page::Neo {
        for (key, _) in &mut out {
            *key = s.prefs.profile.hint(key);
        }
    }
    out
}

fn default_hints(s: &State) -> Vec<(&'static str, &'static str)> {
    let b = if s.closes_tab() {
        ("B", "Cerrar pestaña")
    } else {
        ("B", way_out(s).1)
    };
    let mut out = match s.nav.page() {
        Page::Windows if s.windows.is_empty() => vec![b, ("X", "Actualizar")],
        Page::Windows => vec![("A", "Abrir"), b, ("X", "Acciones")],
        Page::Actions => vec![("A", "Elegir"), b],
        Page::Preview => {
            let mut hints = vec![("A B", "Volver")];
            if s.preview_neighbours().iter().any(Option::is_some) {
                hints.push(("LT RT", "Anterior y siguiente"));
            }
            return hints;
        }
        Page::Name => return vec![(if s.keys { "Menú" } else { "A" }, "Continuar"), b],
        Page::Confirm if s.showing_copy() && !s.can_cancel_copy() => return vec![b],
        Page::Confirm if s.work.reviewing() => return vec![("A", "Elegir"), b, ("LT RT", "Leer")],
        Page::Confirm if s.work.review.is_some() && !s.work.busy => {
            return vec![("A", "Elegir"), b, ("X", "Detalles")];
        }
        Page::Confirm => {
            return if s.work.busy {
                vec![]
            } else {
                vec![("A", "Elegir"), b]
            };
        }
        Page::Matches => vec![("A", "Abrir"), b],
        Page::Files => {
            let mut keys = vec![];
            if s.files.selecting() && !s.keys {
                if let Some(entry) = s.files.at(s.nav.selected()) {
                    let marked = s.files.is_marked(entry);
                    keys.push(("A", if marked { "Desmarcar" } else { "Marcar" }));
                }
            } else if s.paste_in_empty_folder().is_some() {
                keys.push(("A", "Pegar aquí"));
            } else if s.deeper_row() == Some(s.nav.selected()) {
                keys.push(("A", "Subcarpetas"));
            } else if let Some(entry) = s.files.at(s.nav.selected()) {
                keys.push((
                    "A",
                    if entry.directory {
                        "Entrar"
                    } else {
                        "Acciones"
                    },
                ));
            }
            keys.push(b);
            if s.keys {
                return if s.items() == 0 {
                    vec![b]
                } else {
                    vec![("Menú", "Elegir"), ("LB RB", "Mover"), b]
                };
            }
            if s.files.selecting() {
                keys.push(("X", "Acciones"));
            }
            if s.can_switch_files() {
                keys.push(("← →", "Pestaña"));
            }
            if s.files.selecting() {
            } else if s.files.home() {
                keys.push(("X", "Unidades"));
            } else if (s.files.is_drive_list() || s.files.failed) && !s.files.loading {
                keys.push(("X", "Actualizar"));
            } else if s.deeper_row().is_some() {
            } else if s.files.deeper() {
                keys.push(("X", "Subcarpetas"));
            } else if !s.files.query.is_empty() {
                keys.push(("X", "Borrar"));
            } else if !s.files.loading
                && !s.files.failed
                && s.files
                    .at(s.nav.selected())
                    .is_none_or(|entry| entry.directory)
            {
                keys.push(("X", "Acciones"))
            }
            keys
        }
        Page::Apps => vec![("A", "Abrir"), b, ("X", "Todas")],
        // On the touch keyboard they are Enter and the arrows.
        Page::Library if s.keys && s.items() > 0 => {
            return vec![("Menú", "Abrir"), ("LB RB", "Elegir"), b];
        }
        Page::Library if s.keys => return vec![b],
        Page::Library if s.filtered.is_empty() && s.searching() => vec![b],
        Page::Library if s.filtered.is_empty() => vec![b, ("X", "Personalizar")],
        Page::Library if s.searching() => vec![("A", "Abrir"), b],
        Page::Library => vec![("A", "Abrir"), b, ("X", "Personalizar")],
        Page::LibraryOptions | Page::LibraryOrder => vec![("A", "Elegir"), b],
        Page::Visibility => {
            let visible = s
                .app_at(s.nav.selected())
                .is_some_and(|i| s.draft.as_ref().is_some_and(|d| d.visible(&s.catalog[i])));
            vec![
                ("A", if visible { "Ocultar" } else { "Mostrar" }),
                b,
                ("X", "Guardar"),
            ]
        }
        Page::Edit => vec![("A", "Marcar"), b, ("X", "Guardar")],
        Page::Replace => vec![("A", "Sustituir"), b],
        Page::Options => vec![("A", "Cambiar"), b, ("X", "Apariencia")],
        Page::Settings => vec![("A", "Abrir"), b],
        Page::Neo if s.neo.pages().len() > 1 => vec![("A", "Elegir"), b, ("← →", "Leer")],
        Page::Neo => vec![("A", "Elegir"), b],
        Page::Maintenance => vec![("A", "Elegir"), b, ("X", "Actualizar")],
        Page::Cleanup | Page::CleanConfirm => return vec![("A", "Elegir"), b],
        Page::PadTest => return vec![("B", "Mantener para volver")],
        Page::Controller if s.nav.selected() < 4 => {
            vec![("A", "Elegir"), b, ("X", "Restaurar fila")]
        }
        Page::Controller | Page::Appearance => vec![("A", "Elegir"), b, ("X", "Restablecer")],
        Page::Touch | Page::FileSettings => vec![("A", "Cambiar"), b],
        Page::Dock => vec![("A", "Cambiar"), b, ("X", "Restablecer")],
        Page::Controls => vec![("A", "Elegir"), b, ("X", "Bandeja")],
        Page::DesktopStatus => {
            use crate::startup::Startup;
            let action = match s.startup {
                Startup::Unknown | Startup::Taken => "Comprobar",
                Startup::Stopped => "Abrir ajustes",
                _ => "Cambiar",
            };
            vec![("A", action), b, ("X", "Actualizar")]
        }
        Page::Mixer if s.items() == 0 => vec![b],
        Page::Mixer => {
            if let Some(ch) = s.mixer.at(s.nav.selected()) {
                vec![
                    ("← →", "Ajustar"),
                    ("A", if ch.muted { "Activar" } else { "Silenciar" }),
                    b,
                    ("X", "Actualizar"),
                ]
            } else {
                vec![("A", "Actualizar"), b]
            }
        }
        Page::TrayIcons if s.items() == 0 => vec![b],
        Page::Tray if s.nav.page().slides(s.nav.selected()) => {
            let action = if s.nav.selected() == 5 {
                "Pantalla"
            } else if s.volume.is_some_and(|v| v.1) {
                "Activar"
            } else {
                "Silenciar"
            };
            vec![("← →", "Ajustar"), ("A", action), b, ("X", "Actualizar")]
        }
        Page::Tray | Page::TrayIcons => vec![("A", "Elegir"), b, ("X", "Actualizar")],
        Page::Music => vec![("A", "Elegir"), b],
        _ => vec![b],
    };
    let page = s.nav.page();
    let topic = HELP.get(s.nav.selected());
    if page == Page::Help && topic.is_some_and(|t| t.link.is_some()) {
        out.insert(0, ("A", "Abrir"));
    }
    if s.can_promote(s.nav.selected()) {
        out.push(("Y", "Primero"));
    } else if page == Page::Library || page == Page::Files && s.files.searchable() {
        out.push(("Y", "Buscar"));
    } else if !s.nav.editing()
        && !matches!(
            page,
            Page::Help
                | Page::Actions
                | Page::Appearance
                | Page::Controller
                | Page::Neo
                | Page::Cleanup
                | Page::CleanConfirm
        )
    {
        out.push(("Y", "Ayuda"));
    }
    if s.items() > s.nav.per_page() {
        out.push(("LT RT", "Página"));
    }
    // The last one is the first to go when there is no room for all.
    if !s.nav.editing() {
        out.push(("LB RB", "Sección"));
    }
    out
}

use crate::tray::speaker;

fn battery_color(p: &Palette, level: u8, charging: bool) -> u32 {
    if charging {
        p.green
    } else if level <= 20 {
        p.red
    } else {
        p.text
    }
}

fn clock(c: &Clock) -> String {
    format!("{:02}:{:02}", c.hour, c.minute)
}
fn day_name(c: &Clock) -> &'static str {
    const DAYS: [&str; 7] = [
        "Domingo",
        "Lunes",
        "Martes",
        "Miércoles",
        "Jueves",
        "Viernes",
        "Sábado",
    ];
    DAYS[usize::from(c.weekday) % 7]
}
fn date(c: &Clock) -> String {
    const MONTHS: [&str; 12] = [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ];
    let month = MONTHS[usize::from(c.month.max(1) - 1) % 12];
    format!("{} de {month}", c.day)
}
fn minutes(d: Duration) -> String {
    let s = d.as_secs();
    if s < 3600 {
        format!("{}:{:02}", s / 60, s % 60)
    } else {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
}

/// What a closed pill is made of, from left to right.
pub(crate) enum Bit {
    Glyph(char, u32),
    Mark(Mark),
    Words(Face, String, u32),
    /// Title and artist, cut to these units.
    Track(String, String, f32),
    Cover,
    Wave,
    Battery(u8, bool),
    Level(u8),
    Badge(bool),
    Line,
}

impl Bit {
    fn width(&self, u: f32) -> f32 {
        let units = match self {
            Self::Glyph(..) => 0.42,
            Self::Mark(_) => 0.52,
            Self::Words(face, s, _) => return measure(*face, 0.27 * u, s),
            Self::Track(title, artist, max) => {
                let artist = if legible(artist) {
                    measure(Medium, 0.26 * u, artist) + 0.12 * u
                } else {
                    0.
                };
                return (measure(Semi, 0.26 * u, title) + artist).min(max * u);
            }
            Self::Cover => 0.58,
            Self::Wave => 0.42,
            Self::Battery(..) => 0.60,
            Self::Level(_) => return measure(Semi, 0.27 * u, &tabular("100 %")),
            Self::Badge(_) => 0.44,
            Self::Line => 0.02,
        };
        units * u
    }
    /// Round and square pieces sit closer to the round end of the pill.
    fn margin(&self) -> f32 {
        match self {
            Self::Cover => 0.12,
            Self::Mark(_) => 0.18,
            Self::Badge(_) => 0.19,
            _ => 0.25,
        }
    }
}

const SPACE: f32 = 0.15;

pub(crate) fn width(bits: &[Bit], u: f32) -> i32 {
    let ends = bits.first().map_or(0., Bit::margin) + bits.last().map_or(0., Bit::margin);
    let spaces = SPACE * bits.len().saturating_sub(1) as f32;
    let all: f32 = bits.iter().map(|b| b.width(u)).sum();
    (all + (ends + spaces) * u).ceil() as i32
}

/// What a pill can do without, from the last thing to leave to the first.
const THIRD: u32 = 1;
const BADGE: u32 = 2;
const LEVEL: u32 = 4;
const SONG: u32 = 8;
const SIGNAL: u32 = 16;
const PINS: u32 = 32;
const DATE: u32 = 64;

fn bits(s: &State, p: &Palette, tab: usize, extras: u32, room: f32) -> Vec<Bit> {
    let has = |extra| extras & extra != 0;
    match tab {
        0 if s.windows.is_empty() => vec![Bit::Glyph(icons::APP_WINDOW, p.text)],
        0 => {
            let mut marks: Vec<(&str, Mark)> = vec![];
            let most = if has(THIRD) { 3 } else { 2 };
            for (i, w) in s.windows.iter().enumerate() {
                if marks.len() < most
                    && marks
                        .iter()
                        .all(|(exe, _)| !w.exe.eq_ignore_ascii_case(exe))
                {
                    marks.push((&w.exe, s.window_mark(i)));
                }
            }
            let count = tabular(&s.windows.len().to_string());
            let mut out: Vec<_> = marks.into_iter().map(|m| Bit::Mark(m.1)).collect();
            out.push(Bit::Words(Semi, count, p.text));
            out
        }
        1 => {
            let mut out = vec![Bit::Glyph(icons::LAYOUT_GRID, p.blue)];
            if has(PINS) && !s.favorites.is_empty() {
                out.push(Bit::Line);
                let pins = s.favorites.iter().take(3);
                out.extend(pins.map(|&i| Bit::Mark(s.app_mark(i))));
            }
            out
        }
        2 => match &s.song {
            None => vec![Bit::Glyph(icons::MUSIC, p.text)],
            Some(song) => {
                let mut out = vec![Bit::Cover];
                if has(SONG) && legible(&song.playing.title) {
                    let Playing { title, artist, .. } = &song.playing;
                    out.push(Bit::Track(title.clone(), artist.clone(), room));
                }
                out.push(Bit::Wave);
                out
            }
        },
        3 => {
            let mut out = vec![Bit::Glyph(icons::SLIDERS_HORIZONTAL, p.blue)];
            if has(SIGNAL) {
                let icon = if s.online {
                    icons::WIFI
                } else {
                    icons::WIFI_OFF
                };
                out.push(Bit::Glyph(icon, p.text));
            }
            if has(LEVEL) {
                out.push(Bit::Glyph(speaker(s.volume), p.text));
            }
            if let Some((level, charging)) = s.battery
                && has(LEVEL)
            {
                out.push(Bit::Battery(level, charging));
                out.push(Bit::Level(level));
            }
            out
        }
        _ => {
            let mut out = vec![Bit::Words(Semi, tabular(&clock(&s.clock)), p.text)];
            if has(DATE) {
                let day: String = day_name(&s.clock).to_lowercase().chars().take(3).collect();
                let text = format!("{day}. {}", tabular(&s.clock.day.to_string()));
                out.push(Bit::Words(Medium, text, p.dim));
            }
            if has(BADGE) {
                out.push(Bit::Badge(s.pad == Pad::Ready));
            }
            out
        }
    }
}

/// The dock keeps the same content whichever pill is open.
fn pills(s: &State, p: &Palette, l: &Layout, touch: bool) -> [Sheet; 5] {
    const SHORT: f32 = 1.3;
    let (u, room) = (l.unit as f32, l.room(touch));
    let build = |extras, song| [0, 1, 2, 3, 4].map(|tab| bits(s, p, tab, extras, song));
    let widths = |all: &[Vec<Bit>; 5]| [0, 1, 2, 3, 4].map(|i| width(&all[i], u).max(l.pill));
    // The narrowest being the open one is the tightest case.
    let need = |w: [i32; 5]| w.iter().sum::<i32>() - w.iter().min().expect("five pills");
    // What comes after the song must not cut a title of the usual length.
    let song = s.song.as_ref();
    let title = song.map_or(0., |song| measure(Semi, 0.26, &song.playing.title));
    let title = title.clamp(SHORT, 2.2);
    let mut extras = 0;
    for extra in [THIRD, BADGE, LEVEL, SONG, SIGNAL, PINS, DATE] {
        let track = if extra > SONG { title } else { SHORT };
        if need(widths(&build(extras | extra, track))) <= room {
            extras |= extra;
        }
    }
    let spare = room - need(widths(&build(extras, SHORT)));
    let mut all = build(extras, SHORT + (spare as f32 / u).min(2.6));
    for bit in &mut all[2] {
        // The first letters of an artist say nothing.
        if let Bit::Track(title, artist, max) = bit {
            let left = *max * u - measure(Semi, 0.26 * u, title);
            if left < (1.7 * u).min(measure(Medium, 0.26 * u, artist) + 0.12 * u) {
                artist.clear();
            }
        }
    }
    let w = widths(&all);
    let names = [
        "Ventanas",
        "Favoritos",
        "Música",
        "Ajustes",
        "Mandos y ayuda",
    ];
    let mut readings = [
        match s.windows.len() {
            1 => ", 1 abierta".into(),
            n => format!(", {n} abiertas"),
        },
        String::new(),
        song.map_or(String::new(), |song| {
            format!(", {}, {}", song.playing.title, song.playing.artist)
        }),
        s.battery.map_or(String::new(), |(level, _)| {
            format!(", batería al {level} %")
        }),
        format!(", {}", clock(&s.clock)),
    ];
    std::array::from_fn(|i| {
        let mut sheet = pill(p, l, TAB + i, names[i], song, &all[i], w[i]);
        sheet.targets[0].reading = std::mem::take(&mut readings[i]);
        sheet
    })
}

/// `song` is what the cover and the bars belong to.
pub(crate) fn pill(
    p: &Palette,
    l: &Layout,
    id: usize,
    name: &str,
    song: Option<&Song>,
    bits: &[Bit],
    w: i32,
) -> Sheet {
    let mut face = Image::new(w, l.pill, p.island);
    let u = l.unit as f32;
    let mut pen = Pen::new(&mut face, p, u);
    let cy = l.pill as f32 / 2.;
    let natural = width(bits, u);
    let mut wave = None;
    let mut x = (w - natural) as f32 / 2. + bits.first().map_or(0., Bit::margin) * u;
    for bit in bits {
        let wide = bit.width(u);
        let cx = x + wide / 2.;
        match bit {
            Bit::Glyph(icon, color) => pen.icon(*icon, 0.40, cx, cy, *color),
            Bit::Mark(mark) => pen.mark(mark, 0.52, cx, cy),
            Bit::Words(font, text, color) => {
                pen.c.text(*font, 0.27 * u, x, cy, *color, text);
            }
            Bit::Track(title, artist, _) => {
                let end = pen.text(Semi, 0.26, x, cy, wide, p.text, title) + 0.12 * u;
                if x + wide > end {
                    pen.text(Medium, 0.26, end, cy, x + wide - end + 1., p.dim, artist);
                }
            }
            Bit::Cover => {
                let d = pen.px(0.58);
                let area = Shape::new(x.round(), (cy - d / 2.).round(), d, d, d * 0.42);
                match song.and_then(|song| song.playing.art.as_ref()) {
                    Some(art) => pen.c.image(art, area),
                    None => {
                        pen.plate(area, p.button);
                        pen.icon(icons::MUSIC_NOTES, 0.32, cx, cy, p.text);
                    }
                }
            }
            Bit::Wave => {
                let h = pen.px(0.36) as i32;
                let area = Rect::new(x.round() as i32, cy as i32 - h / 2, wide as i32, h);
                let color = song.map_or(p.text, |song| if p.high { p.text } else { song.tint });
                wave = Some((area, color, song.is_some_and(Song::sounding)));
            }
            Bit::Level(level) => {
                let value = tabular(&format!("{level} %"));
                let left = x + wide - measure(Semi, 0.27 * u, &value);
                pen.c.text(Semi, 0.27 * u, left, cy, p.text, &value);
            }
            Bit::Battery(level, charging) => {
                let (bw, bh) = (pen.px(0.52), pen.px(0.29));
                let body = Shape::new(x.round(), (cy - bh / 2.).round(), bw, bh, bh * 0.34);
                pen.c
                    .fill(body, if p.high { p.island } else { 0xff5a_5a5e });
                let clip = pen.c.clip;
                let full = (bw * f32::from((*level).clamp(8, 100)) / 100.).round();
                pen.c.within(Shape { w: full, ..body }.bounds());
                pen.c.fill(body, battery_color(p, *level, *charging));
                pen.c.clip = clip;
                if p.high {
                    pen.c.stroke(body, pen.hair(), p.text);
                }
                let (tw, th) = (pen.px(0.04).max(1.), pen.px(0.11));
                let tip = Shape::new(
                    body.x + bw + tw / 2.,
                    (cy - th / 2.).round(),
                    tw,
                    th,
                    tw / 2.,
                );
                pen.c.fill(tip, if p.high { p.text } else { 0xff5a_5a5e });
            }
            Bit::Badge(on) => {
                let (fill, ink) = if *on {
                    (p.blue, p.on_blue)
                } else {
                    (p.button, p.dim)
                };
                pen.disc(cx, cy, 0.44, fill);
                pen.icon(icons::GAMEPAD, 0.28, cx, cy, ink);
            }
            Bit::Line => {
                let h = pen.px(0.34);
                let line = Shape::new(x.round(), cy - h / 2., pen.hair(), h, 0.);
                pen.c.fill(line, if p.high { p.text } else { p.tick });
            }
        }
        x += wide + SPACE * u;
    }
    let area = Shape::new(0., 0., w as f32, l.pill as f32, l.pill as f32 / 2.);
    pen.target(id, area, name);
    let targets = pen.targets;
    Sheet {
        face,
        fill: p.island,
        targets,
        wave,
        ..Sheet::default()
    }
}

fn side(s: &State, p: &Palette, l: &Layout, i: usize, area: Rect) -> Sheet {
    thumbs(
        p,
        l,
        i ^ usize::from(s.prefs.flip_sides),
        area,
        way_out(s),
        [false; 2],
    )
}

/// What B does here. The panel stays ready when it is only hidden.
fn way_out(s: &State) -> (char, &'static str) {
    match s.nav.page() {
        Page::Edit | Page::Visibility | Page::Appearance | Page::Controller => {
            (icons::X, "Descartar")
        }
        // Leaving the progress screen cancels nothing.
        Page::Confirm if s.showing_copy() => (icons::X, "Volver"),
        Page::Neo
            if matches!(
                s.neo.phase(),
                crate::neo::Phase::Listening
                    | crate::neo::Phase::Pending
                    | crate::neo::Phase::Conversation
            ) =>
        {
            (icons::X, "Parar")
        }
        Page::Neo if s.neo.phase() == crate::neo::Phase::Review => (icons::X, "Descartar"),
        Page::Neo if s.neo.phase() == crate::neo::Phase::Speaking => (icons::VOLUME_X, "Silenciar"),
        Page::Replace | Page::Confirm | Page::Name | Page::Cleanup | Page::CleanConfirm => {
            (icons::X, "Cancelar")
        }
        Page::Library | Page::Files if s.typing => (icons::X, "Cerrar"),
        Page::Files if !s.files.query.is_empty() => (icons::X, "Borrar"),
        Page::Files if s.files.selecting() => (icons::X, "Terminar"),
        Page::Files if s.closes_tab() => (icons::X, "Cerrar"),
        Page::Library if !s.query.is_empty() => (icons::X, "Borrar"),
        _ if s.nav.nested() => (icons::ARROW_LEFT, "Volver"),
        _ => (icons::X, "Ocultar"),
    }
}

/// Two thumb buttons for one side: move and answer. A tried one is lit.
pub(crate) fn thumbs(
    p: &Palette,
    l: &Layout,
    side: usize,
    area: Rect,
    back: (char, &str),
    lit: [bool; 2],
) -> Sheet {
    let mut face = Image::new(area.w, area.h, p.island);
    let mut pen = Pen::new(&mut face, p, l.unit as f32);
    let (cx, half) = (area.w as f32 / 2., area.h as f32 / 2.);
    let (move_id, arrow, moving, answer, (icon, label), color) = if side == 0 {
        (PREV, icons::CHEVRON_LEFT, "Anterior", BACK, back, p.text)
    } else {
        let choose = (icons::CHECK, "Elegir");
        (
            NEXT,
            icons::CHEVRON_RIGHT,
            "Siguiente",
            ACCEPT,
            choose,
            p.blue,
        )
    };
    let tops = [half / 2. + pen.px(0.04), half * 1.5 - pen.px(0.2)];
    let mut spots = [(arrow, 0.46, p.text), (icon, 0.42, color)];
    for ((spot, cy), _) in spots.iter_mut().zip(tops).zip(lit).filter(|(_, lit)| *lit) {
        pen.disc(cx, cy, 0.58, p.blue);
        spot.2 = p.on_blue;
    }
    for ((icon, size, color), cy) in spots.into_iter().zip(tops) {
        pen.icon(icon, size, cx, cy, color);
    }
    // The longest word gets smaller letters rather than touching the edge.
    let max = area.w as f32 * 0.86;
    let size = 0.22 * (max / measure(Semi, 0.22 * pen.u, label)).min(1.);
    pen.middle(
        Semi,
        size,
        cx,
        half * 1.5 + pen.px(0.22),
        max + 1.,
        p.dim,
        label,
    );
    let w = pen.px(0.44);
    pen.c
        .fill(Shape::new(cx - w / 2., half, w, pen.hair(), 0.), p.line);
    let r = cx;
    let place = Shape::new(0., 0., area.w as f32, half, r);
    pen.target(move_id, place, moving);
    pen.target(answer, place.moved(0., half), label);
    for (id, marked) in [move_id, answer].into_iter().zip(lit) {
        if marked {
            pen.reading(id, ", marcado".into());
        }
    }
    let targets = pen.targets;
    Sheet {
        face,
        fill: p.island,
        targets,
        ..Sheet::default()
    }
}

/// Lines of a notice, at most: a batch of thousands and why it stopped.
const NOTICE: usize = 3;

fn toast(p: &Palette, l: &Layout, text: &str, compact: bool) -> Sheet {
    let u = l.unit as f32;
    let size = if compact { 0.235 } else { 0.27 } * u;
    let max = (l.w - 2 * l.margin) as f32 - 1.3 * u;
    let lines = if compact {
        wrap(Semi, size, text, max.min(17. * u), 2)
    } else {
        wrap(Semi, size, text, max.min(9. * u), NOTICE)
    };
    let wide = lines
        .iter()
        .map(|s| measure(Semi, size, s))
        .fold(0., f32::max);
    let h = if compact {
        (0.65 * u).ceil() as i32
    } else {
        l.pill + (0.36 * u) as i32 * (lines.len() as i32 - 1).max(0)
    };
    let mut face = Image::new((wide + 1.16 * u).ceil() as i32, h, p.island);
    let mut pen = Pen::new(&mut face, p, u);
    let cy = h as f32 / 2.;
    pen.icon(icons::INFO, 0.38, pen.px(0.44), cy, p.blue);
    let step = if compact { 0.30 } else { 0.36 } * u;
    let first = cy - lines.len().saturating_sub(1) as f32 * step / 2.;
    for (i, line) in lines.iter().enumerate() {
        let cy = first + i as f32 * step;
        pen.c.text(Semi, size, pen.px(0.78), cy, p.text, line);
    }
    Sheet {
        face,
        fill: p.island,
        ..Sheet::default()
    }
}

pub struct Topic {
    icon: char,
    title: &'static str,
    text: &'static str,
    /// Where choosing it leads.
    pub link: Option<Page>,
}

pub(crate) const fn topic(icon: char, title: &'static str, text: &'static str) -> Topic {
    Topic {
        icon,
        title,
        text,
        link: None,
    }
}

pub const HELP: [Topic; 20] = [
    topic(
        icons::POWER,
        "Encender o apagar un mando",
        "Mantén Legion\u{a0}L (izquierdo) o Legion\u{a0}R (derecho) durante 3\u{a0}segundos.",
    ),
    topic(
        icons::PLUG,
        "Si no conecta",
        "Tras 10\u{a0}minutos sin uso se apagan. Acopla los dos para cargarlos y recuperarlos.",
    ),
    topic(
        icons::GAMEPAD_2,
        "Con un solo mando suelto",
        "Pasa a doble D-input y el panel no lo lee. Acopla ambos o separa los dos.",
    ),
    topic(
        icons::CROSSHAIR,
        "Modo FPS",
        "Para navegar con el mando, deja en OFF el interruptor FPS del derecho.",
    ),
    topic(
        icons::KEYBOARD,
        "Teclado de Windows",
        "Dentro de cualquier aplicación, pulsa Legion\u{a0}L\u{a0}+\u{a0}B.",
    ),
    topic(
        icons::PANEL_BOTTOM,
        "Abrir el panel con Y1",
        "En el perfil de escritorio de Legion\u{a0}Space, asigna Ctrl\u{a0}+\u{a0}Mayús\u{a0}+\u{a0}F10 a ese botón.",
    ),
    topic(
        icons::LAYERS,
        "Cambiar de hilo en T3",
        "Ctrl\u{a0}+\u{a0}Tab avanza. Ctrl\u{a0}+\u{a0}Mayús\u{a0}+\u{a0}Tab retrocede. También sirve en el navegador.",
    ),
    topic(
        icons::PLANE,
        "Antes de volar el dron",
        "Sal del panel y recupera el perfil original antes de abrir Cometa.",
    ),
    Topic {
        icon: icons::REPLACE,
        title: "Si las pulsaciones se repiten",
        text: "Steam o Game\u{a0}Bar pueden duplicarlas. Apaga «Leer\u{a0}el\u{a0}mando» en Panel y barra.",
        link: Some(Page::Options),
    },
    Topic {
        icon: icons::HAND,
        title: "Sin mando, con los pulgares",
        text: "Ajusta la altura de los botones laterales o elige con la izquierda.",
        link: Some(Page::Touch),
    },
    topic(
        icons::SEARCH,
        "Buscar aplicaciones y archivos",
        "Toca la lupa o usa Buscar. En Archivos puedes seguir por las subcarpetas.",
    ),
    topic(
        icons::LOG_OUT,
        "Cerrar por completo",
        "Ajustes, «Salir del panel». Libera el atajo y no deja nada en marcha.",
    ),
    Topic {
        icon: icons::PANEL_BOTTOM,
        title: "Barra de escritorio",
        text: "Elige los accesos y si la barra ocupa espacio. La flecha circular los restablece.",
        link: Some(Page::Dock),
    },
    Topic {
        icon: icons::FOLDER,
        title: "Tus carpetas",
        text: "A entra. Abre Acciones con los tres puntos. Con ← y → cambia de pestaña.",
        link: Some(Page::Files),
    },
    topic(
        icons::HAND,
        "Desliza para pasar página",
        "Desliza hacia arriba sobre una fila para avanzar o hacia abajo para retroceder.",
    ),
    topic(
        icons::STAR,
        "Tus favoritos a mano",
        "Inicio muestra los cuatro primeros. La barra en horizontal muestra hasta tres con icono.",
    ),
    Topic {
        icon: icons::SLIDERS_HORIZONTAL,
        title: "Bandeja del sistema",
        text: "Toca la batería o pulsa X en Inicio. En la bandeja, toca la flecha para actualizar.",
        link: Some(Page::Tray),
    },
    Topic {
        icon: icons::AUDIO_LINES,
        title: "Volumen de cada aplicación",
        text: "A silencia la aplicación. Usa ← y → para ajustar el nivel.",
        link: Some(Page::Mixer),
    },
    topic(
        icons::KEYBOARD,
        "Escribir en otra aplicación",
        "Toca un campo y pulsa Ctrl + Mayús + F8. Repite el atajo para cerrar.",
    ),
    topic(
        icons::AUDIO_LINES,
        "Preguntar por voz",
        "Pulsa el micrófono. Revisa la frase y elige Insertar o Descartar.",
    ),
];

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        launch,
        layout::SCREENS,
        media::{Controls, Timeline},
        practice::{Practice, Tab},
        stage::OUTSIDE,
    };
    use std::{collections::HashMap, sync::Arc};

    const PAGES: [Page; 34] = [
        Page::Neo,
        Page::Maintenance,
        Page::Cleanup,
        Page::CleanConfirm,
        Page::Settings,
        Page::Appearance,
        Page::Controller,
        Page::FileSettings,
        Page::Touch,
        Page::PadTest,
        Page::Mixer,
        Page::Dock,
        Page::DesktopStatus,
        Page::Tray,
        Page::TrayIcons,
        Page::Actions,
        Page::Preview,
        Page::Name,
        Page::Confirm,
        Page::Files,
        Page::Windows,
        Page::Apps,
        Page::Music,
        Page::Controls,
        Page::Help,
        Page::Library,
        Page::LibraryOptions,
        Page::LibraryOrder,
        Page::Visibility,
        Page::Edit,
        Page::Replace,
        Page::Matches,
        Page::Game,
        Page::Options,
    ];

    fn song(title: &str, artist: &str, art: Option<u32>) -> Song {
        let playing = Playing {
            app: "Spotify.exe".into(),
            title: title.into(),
            artist: artist.into(),
            state: Playback::Playing,
            controls: Controls::default(),
            timeline: Some(Timeline {
                start: 0,
                end: 2_130_000_000,
                position: 760_000_000,
                updated: 0,
                rate: 1.,
            }),
            art: art.map(|color| Arc::new(Image::new(48, 48, color))),
        };
        Song::new(playing, Look::default())
    }

    /// The panel on one page with a bit of everything.
    pub(crate) fn state(page: Page, windows: usize) -> State {
        let catalog = launch::sample();
        let mut s = State {
            filtered: launch::filtered(&catalog, ""),
            favorites: (0..6).collect(),
            catalog,
            windows: (1..=windows)
                .map(|i| Window {
                    hwnd: i as isize,
                    pid: 1,
                    title: format!("Un documento con el título bastante largo {i}"),
                    exe: format!("programa{i}.exe"),
                })
                .collect(),
            song: Some(song("Marea baja", "Las Horas Azules", Some(0xffe0_8030))),
            volume: Some((64, false)),
            brightness: Some(80),
            battery: Some((100, true)),
            online: true,
            pad: Pad::Ready,
            ..State::default()
        };
        s.matches = (0..windows).collect();
        s.editor = FavoriteEditor::begin(&s.favorites);
        s.editor.toggle(7);
        s.game = Some(Game::App(0));
        s.area = crate::area::demo();
        s.mixer = crate::mixer::Listing::demo();
        s.tray.output = Some("Altavoces de la consola".into());
        match page {
            Page::Actions => {
                s.work.menu = Some(crate::tasks::Menu::window(
                    s.windows[0].clone(),
                    "Editor".into(),
                    false,
                    false,
                    false,
                ));
            }
            Page::Preview => {
                s.files.enter(1);
                s.files
                    .finish(Some(crate::files::Listing::sample_documents()), None);
                s.work.menu = crate::tasks::Menu::files(&s.files, Some(4), false);
                s.work.preview =
                    crate::files::Preview::Text("Sábado\nRecorrer la costa a primera hora.".into());
            }
            Page::Visibility => s.draft = Some(s.library.clone()),
            Page::Name => s.work.name = "Nueva carpeta de trabajo".into(),
            Page::Confirm => {
                s.files.enter(0);
                s.work.request = Some(crate::tasks::Request::Change(
                    crate::files::Operation::CreateFolder("Trabajo".into()),
                ));
            }
            _ => (),
        }
        s.nav.tab(page.tab());
        s.nav.push(page);
        s
    }

    /// What holds for any picture, whatever it shows.
    fn check(f: &Frame, what: &str) {
        let inside = |a: Rect, b: Rect| a.intersect(b) == a;
        for (i, a) in f.islands.iter().enumerate() {
            let area = a.shape.bounds();
            assert!(
                inside(area, Rect::new(0, 0, f.w, f.h)),
                "{what} {:?}",
                a.key
            );
            assert_eq!((a.face.w as i32, a.face.h as i32), (area.w, area.h));
            for b in &f.islands[..i] {
                let apart = area.intersect(b.shape.bounds()).w == 0;
                assert!(
                    apart,
                    "{what} {:?} {:?} {area:?} {:?}",
                    a.key,
                    b.key,
                    b.shape.bounds()
                );
            }
        }
        for (i, t) in f.targets.iter().enumerate() {
            assert!(t.id < LIMIT && !t.name.trim().is_empty(), "{what} {t:?}");
            // Some 6.5 mm on the console.
            let least = 0.65 * f.unit as f32;
            assert!(t.area.w.min(t.area.h) as f32 >= least, "{what} {t:?}");
            let holds = |i: &Island| inside(t.area, i.shape.bounds());
            assert!(f.islands.iter().any(holds), "{what} {t:?}");
            for o in &f.targets[..i] {
                let apart = t.id != o.id && t.area.intersect(o.area).w == 0;
                assert!(apart, "{what} {t:?} {o:?}");
            }
        }
        for (i, (_, slot)) in f.thumbs.iter().enumerate() {
            assert!(inside(*slot, f.islands[0].shape.bounds()), "{what}");
            assert!(f.thumbs[..i].iter().all(|t| t.1.intersect(*slot).w == 0));
        }
        if let Some(focus) = &f.focus {
            let home = f.islands.iter().find(|i| i.key == focus.key).unwrap();
            // Its outline may be drawn this much further out.
            let ring = focus.shape.grown(OUTSIDE * f.unit as f32).bounds();
            let face = Rect::new(0, 0, home.face.w as i32, home.face.h as i32);
            assert!(inside(ring, face), "{what} {:?}", focus.shape);
        }
    }

    #[test]
    fn hints_follow_the_two_tray_sliders_and_empty_file_search() {
        let mut s = state(Page::Tray, 1);
        for i in [4, 5] {
            s.nav.select(i);
            assert!(hints(&s).contains(&("← →", "Ajustar")));
        }
        assert!(hints(&s).contains(&("A", "Pantalla")));
        let mut s = state(Page::Files, 1);
        assert!(s.files.enter(0));
        s.files
            .finish(Some(crate::files::Listing::sample_documents()), None);
        s.files.filter("xxx", 0);
        s.typing = true;
        s.keys = true;
        // There are still the folders below, unless there are none.
        assert_eq!(hints(&s)[0], ("Menú", "Elegir"));
        s.files.list.entries.retain(|e| !e.directory);
        assert_eq!(hints(&s).len(), 1);
        assert_eq!(hints(&s)[0].0, "B");
    }

    #[test]
    fn mixer_absence_and_pages_do_not_alias_volume_controls() {
        use crate::mixer::Listing;
        let mut s = state(Page::Mixer, 1);
        let channels: Vec<_> = Listing::demo()
            .channels()
            .iter()
            .cloned()
            .cycle()
            .take(17)
            .collect();
        for (w, h) in SCREENS {
            for pad in [Pad::Ready, Pad::Missing] {
                s.pad = pad;
                for status in [
                    Listing::Loading,
                    Listing::Unavailable,
                    Listing::Ready(vec![]),
                ] {
                    s.mixer = status;
                    s.nav.select(0);
                    let f = frame(&s, w, h);
                    check(&f, "blank mixer");
                    assert!(f.target(MORE).is_none());
                    assert!(f.target(LESS).is_none());
                    assert!(f.target(EXTRA).is_some());
                }
                s.mixer = Listing::Ready(channels.clone());
                for at in [0, 6, 16] {
                    s.nav.select(at);
                    let f = frame(&s, w, h);
                    check(&f, "mixer");
                    assert!(hints(&s).contains(&("← →", "Ajustar")));
                    for (i, ch) in channels.iter().skip(s.nav.start()).take(6).enumerate() {
                        assert!(f.target(CARD + i).unwrap().name.contains(&ch.name));
                        assert!(f.target(MORE + i).unwrap().name.starts_with("Subir"));
                        assert!(f.target(LESS + i).unwrap().name.starts_with("Bajar"));
                    }
                }
            }
        }
    }

    #[test]
    fn preview_arrows_track_the_selected_photo_and_never_target_a_loading_photo() {
        use crate::files::{Listing, Preview};
        let mut s = state(Page::Files, 0);
        assert!(s.files.enter(1));
        let mut listing = Listing::sample_documents();
        for name in ["Bahía.png", "Dunas.jpeg"] {
            listing
                .entries
                .push(Listing::sample_documents_with_photo(name).entries[2].clone());
        }
        s.files.finish(Some(listing), None);
        for (index, prev, next) in [
            (2, None, Some(6)),
            (6, Some(2), Some(7)),
            (7, Some(6), None),
        ] {
            s.work.menu = s.file_actions(Some(index));
            s.nav.select(index);
            s.nav.push(Page::Actions);
            s.nav.push(Page::Preview);
            assert_eq!(s.preview_neighbours(), [prev, next]);
            for (w, h) in [(1280, 800), (800, 1280)] {
                for pad in [Pad::Ready, Pad::Missing] {
                    s.pad = pad;
                    s.work.preview = Preview::Loading;
                    let f = frame(&s, w, h);
                    assert!(f.target(NEXT_PAGE).is_none() && f.target(PREV_PAGE).is_none());
                    check(&f, "preview loading");
                    s.work.preview = Preview::Photo {
                        image: Arc::new(Image::new(240, 160, 0xff1a_3344)),
                        width: 3840,
                        height: 2400,
                    };
                    let f = frame(&s, w, h);
                    check(&f, "photo navigation");
                    let description = &f.target(CARD).unwrap().name;
                    assert!(description.starts_with("Volver a Archivos. "));
                    assert!(description.contains(&s.files.item(index).unwrap().label()));
                    assert!(description.contains("3840 × 2400"));
                    assert_eq!(f.target(PREV_PAGE).is_some(), prev.is_some());
                    assert_eq!(f.target(NEXT_PAGE).is_some(), next.is_some());
                }
            }
            s.nav.back();
            s.nav.back();
            assert_eq!(s.nav.selected(), index);
        }
    }

    #[test]
    fn duplicate_needs_confirmation_and_keeps_cancellation_available() {
        use crate::{files::Listing, tasks::Request};
        let mut s = state(Page::Files, 0);
        assert!(s.files.enter(1));
        s.files.finish(Some(Listing::sample_documents()), None);
        let menu = s.file_actions(Some(2)).unwrap();
        assert!(menu.entries.contains(&Task::Duplicate));
        let item = s.files.item(2).unwrap();
        let duplicate = s.files.duplicate(item).unwrap();
        s.work.request = Some(Request::Change(duplicate));
        s.nav.push(Page::Confirm);
        for (w, h) in [(1280, 800), (800, 1280)] {
            s.work.busy = false;
            let f = frame(&s, w, h);
            check(&f, "duplicate confirmation");
            assert!(f.target(CARD).unwrap().name.contains("Cancelar"));
            assert!(
                f.target(CARD + 1)
                    .unwrap()
                    .name
                    .contains("Costa norte - copia.jpg")
            );
            let request = s.work.request.take().unwrap();
            s.copy = Some(copying(&s, request.copy_source().unwrap().clone(), 64));
            assert!(s.can_cancel_copy());
            let f = frame(&s, w, h);
            check(&f, "duplicate progress");
            assert!(f.target(CARD + 1).unwrap().name.contains("Cancelar copia"));
            s.work.request = Some(request);
            s.copy = None;
        }
    }

    #[test]
    fn the_bin_asks_first_and_starts_on_cancel() {
        use crate::{
            files::{Listing, Operation},
            tasks::Request,
        };
        let mut s = state(Page::Files, 0);
        assert!(s.files.enter(1));
        s.files.finish(Some(Listing::sample_documents()), None);
        for (at, contents) in [(0, true), (4, false)] {
            let item = s.files.item(at).unwrap();
            s.work.request = Some(Request::Change(Operation::Trash(item)));
            s.nav.push(Page::Confirm);
            for (w, h) in SCREENS {
                let f = frame(&s, w, h);
                check(&f, "bin confirmation");
                let name = |at| &f.target(CARD + at).unwrap().name;
                assert!(name(s.nav.selected()).starts_with("Cancelar · "));
                assert!(name(1).starts_with("Enviar · "));
                assert!(name(1).contains(&s.files.at(at).unwrap().label()));
                assert_eq!(name(1).contains("todo su contenido"), contents);
            }
            s.nav.back();
        }
    }

    #[test]
    fn renaming_selects_the_editable_name_and_keeps_the_file_suffix() {
        use crate::{
            files::{Listing, Operation},
            keyboard::{self as kb, Cap},
        };
        let mut s = State::default();
        s.nav.push(Page::Files);
        assert!(s.files.enter(0));
        s.files.finish(Some(Listing::sample_documents()), None);
        s.nav.push(Page::Name);
        for (index, initial, expected) in [(0, "Imágenes", "Ñ"), (4, "Notas", "Ñ.txt")] {
            s.work.begin_name(s.files.item(index));
            s.show_keyboard();
            assert_eq!(s.work.name, initial);
            assert!(s.work.named_operation().is_none());
            let picture = frame(&s, 1280, 800);
            let field = &picture.target(kb::TEXT).unwrap().name;
            assert!(field.contains(initial));
            assert_eq!(field.contains("Se conserva la extensión .txt"), index == 4);
            let board = s.board.as_mut().unwrap();
            assert!(board.all_selected());
            assert_eq!(board.apply(Cap::Char('Ñ')), kb::Effect::Edit);
            s.edit_text();
            assert!(
                matches!(s.work.named_operation(), Some(Operation::Rename(_, name)) if name == expected)
            );
            assert!(!s.work.busy && s.work.request.is_none());
            if index == 4 {
                s.work.name = "Viaje.TXT".into();
                assert!(s.work.retained_suffix().is_none());
                assert!(
                    matches!(s.work.named_operation(), Some(Operation::Rename(_, name)) if name == "Viaje.TXT")
                );
            }
            s.write(false);
        }
    }

    #[test]
    fn file_transfer_and_completion_are_readable_in_the_source_folder() {
        use crate::files::{Listing, Operation};
        let mut s = State::default();
        s.nav.push(Page::Files);
        assert!(s.files.enter(0));
        s.files.finish(Some(Listing::sample_documents()), None);
        s.work.transfer = Some(Operation::Copy(s.files.item(0).unwrap()));
        s.files.finish(Some(Listing::default()), None);
        let destination = frame(&s, 1280, 800);
        assert!(
            destination
                .targets
                .iter()
                .any(|t| t.name.contains("Copiar · Imágenes"))
        );
        s.work.transfer = None;
        s.notice = "Copia completada.".into();
        let success = frame(&s, 1280, 800);
        assert_eq!(success.targets.len(), destination.targets.len());
        assert!(!success.targets.iter().any(|t| t.name.contains("Copiar ·")));
        assert_eq!(success.announcement.unwrap().1, s.notice);
        s.notice.clear();
        assert!(frame(&s, 1280, 800).announcement.is_none());
    }

    #[test]
    fn an_empty_destination_offers_one_shortcut_to_review_not_commit() {
        use crate::{
            files::{Listing, Operation},
            input::Action,
            panel::Effect,
            tasks::Request,
        };
        for copy in [true, false] {
            let mut s = State::default();
            s.nav.push(Page::Files);
            assert!(s.files.enter(1));
            s.files.finish(Some(Listing::sample_documents()), None);
            let file = s.files.item(2).unwrap();
            s.work.transfer = Some(if copy {
                Operation::Copy(file)
            } else {
                Operation::Move(file)
            });
            assert!(s.files.enter(0));
            assert!(s.paste_in_empty_folder().is_none());
            s.files.finish(Some(Listing::default()), None);
            assert_eq!(s.files.count(), 0);
            assert_eq!(s.items(), 1);
            assert!(hints(&s).contains(&("A", "Pegar aquí")));
            for pad in [Pad::Ready, Pad::Missing] {
                s.pad = pad;
                for (w, h) in [(1280, 800), (800, 1280), (2560, 1600)] {
                    let f = frame(&s, w, h);
                    check(&f, "empty destination");
                    let name = &f.target(CARD).unwrap().name;
                    assert!(name.starts_with("Pegar aquí"));
                    assert!(
                        name.contains("Costa norte.jpg") && name.contains("Documentos / Imágenes")
                    );
                    assert!(f.target(CARD + 1).is_none());
                    assert!(f.target(EXTRA).is_some());
                }
            }
            assert_eq!(s.nav.act(Action::Confirm, s.items()), Effect::Choose(0));
            s.work.request = Some(Request::Change(s.paste_in_empty_folder().unwrap().clone()));
            s.nav.push(Page::Confirm);
            assert!(s.paste_in_empty_folder().is_none());
            assert_eq!(s.nav.selected(), 0);
            assert!(
                frame(&s, 1280, 800)
                    .target(CARD)
                    .unwrap()
                    .name
                    .starts_with("Cancelar")
            );
            s.nav.back();
            s.work.request = None;
            assert!(s.paste_in_empty_folder().is_some());
            s.work.transfer = None;
            assert_eq!(s.items(), 0);
        }
    }

    #[test]
    fn quick_paste_is_absent_for_failed_filtered_partial_or_read_only_views() {
        use crate::files::{Listing, Operation};
        let mut s = State::default();
        s.nav.push(Page::Files);
        assert!(s.files.enter(0));
        s.files.finish(Some(Listing::sample_documents()), None);
        s.work.transfer = Some(Operation::Copy(s.files.item(0).unwrap()));
        s.files.filter("xxx", 0);
        assert!(s.paste_in_empty_folder().is_none());
        s.files.filter("", 0);
        assert!(s.files.enter(0));
        s.files.finish(Some(Listing::default()), None);
        assert!(s.paste_in_empty_folder().is_none()); // The folder itself.
        s.files.finish(Some(Listing::sample_documents()), None);
        assert!(s.files.enter(1));
        s.files.finish(Some(Listing::default()), None);
        assert!(s.paste_in_empty_folder().is_none()); // Its child.
        s.files = Default::default();
        assert!(s.files.enter(1));
        s.files.finish(None, None);
        assert!(s.paste_in_empty_folder().is_none());
        s.files.finish(
            Some(Listing {
                partial: true,
                ..Default::default()
            }),
            None,
        );
        assert!(s.paste_in_empty_folder().is_none());
        s.files.finish(Some(Listing::default()), None);
        assert!(s.paste_in_empty_folder().is_some());
        s.files.up();
        assert!(s.files.drives());
        s.files.finish(Some(Listing::sample_drives()), None);
        assert!(s.files.enter(0));
        s.files.finish(Some(Listing::default()), None);
        assert!(s.paste_in_empty_folder().is_none());
        assert!(frame(&s, 1280, 800).target(CARD).is_none());
        s.files.up();
        s.files.finish(Some(Listing::sample_drives()), None);
        assert!(s.files.enter(1));
        s.files.finish(Some(Listing::default()), None);
        assert!(s.paste_in_empty_folder().is_some());
    }

    #[test]
    fn tray_and_icon_pages_keep_distinct_touch_targets_with_or_without_a_pad() {
        use crate::area::Listing;
        let Listing::Ready(demo) = crate::area::demo() else {
            panic!("missing tray examples");
        };
        let full = Listing::Ready(demo.into_iter().cycle().take(24).collect());
        for (w, h) in [(1280, 800), (800, 1280)] {
            for pad in [Pad::Ready, Pad::Missing] {
                let mut s = state(Page::Tray, 0);
                s.pad = pad;
                s.nav.select(4);
                s.tray.output = Some("Audio".repeat(90));
                for volume in [Some((62, false)), Some((100, true)), None] {
                    s.volume = volume;
                    let f = frame(&s, w, h);
                    check(&f, "tray");
                    assert_eq!(
                        f.target(CARD + 4).unwrap().label(),
                        match volume {
                            Some((_, true)) => "Volumen, 100 %, silenciado. Activar sonido",
                            Some((_, false)) => "Volumen, 62 %. Silenciar sonido",
                            None => "Volumen no disponible",
                        }
                    );
                    assert_eq!(f.target(MORE + 4).unwrap().name, "Subir volumen");
                    assert_eq!(f.target(LESS + 4).unwrap().name, "Bajar volumen");
                    assert_eq!(f.target(MORE + 5).unwrap().name, "Subir brillo");
                    assert_eq!(f.target(LESS + 5).unwrap().name, "Bajar brillo");
                    assert_eq!(f.target(CARD + 6).unwrap().name, "Mezclador de volumen");
                    assert_eq!(f.target(CARD + 7).unwrap().name, "Iconos de Windows");
                }
                s.nav.push(Page::TrayIcons);
                for listing in [
                    Listing::Loading,
                    Listing::Unavailable,
                    Listing::NoExplorer,
                    Listing::Ready(Vec::new()),
                    full.clone(),
                ] {
                    s.area = listing;
                    s.nav.select(s.items().saturating_sub(1));
                    let f = frame(&s, w, h);
                    check(&f, "tray icons");
                    assert!(f.target(EXTRA).is_some());
                    let count = s.items().min(Page::TrayIcons.per_page());
                    for i in 0..=Page::TrayIcons.per_page() {
                        assert_eq!(f.target(CARD + i).is_some(), i < count);
                    }
                }
            }
        }
    }

    #[test]
    fn native_tray_uses_the_right_icon_on_short_last_pages_and_hidden_only_lists() {
        use crate::{
            area::Listing,
            tray_host::{Book, Owner, Unshown, artwork, packets},
        };
        let mut book = Book::default();
        let mut add = packets().remove(0);
        for id in 1u32..=64 {
            let owner = Owner {
                pid: id,
                tid: 2,
                hwnd: 4242 + id,
                started: 100,
            };
            add[12..16].copy_from_slice(&owner.hwnd.to_le_bytes());
            assert!(book.receive(owner, 1, &add, artwork));
        }
        let icons = book.notifications(|o| Some(format!("App {}.exe", o.pid)));
        assert_eq!(icons.len(), 64);
        let mut s = state(Page::Tray, 0);
        s.own_tray = true;
        s.rehearsal = true;
        assert_eq!(
            frame(&s, 1280, 800).target(CARD + 7).unwrap().name,
            "Iconos de aplicaciones"
        );
        s.nav.push(Page::TrayIcons);
        for (w, h) in [(1280, 800), (800, 1280)] {
            for pad in [Pad::Ready, Pad::Missing] {
                s.pad = pad;
                s.area = Listing::Native(icons.clone(), Unshown::default());
                for at in [0, 5, 6, 59, 60, 63] {
                    s.nav.select(at);
                    let f = frame(&s, w, h);
                    check(&f, "native icons");
                    assert!(f.target(EXTRA).is_some());
                    for row in 0..s.nav.per_page() {
                        let label = f.target(CARD + row).map(|t| t.name.as_str());
                        assert_eq!(
                            label,
                            icons.get(s.nav.start() + row).map(|i| i.label.as_str())
                        );
                    }
                }
                s.area = Listing::Native(
                    Vec::new(),
                    Unshown {
                        hidden: 5,
                        pending: 0,
                    },
                );
                s.nav.clamp(s.items());
                let f = frame(&s, w, h);
                check(&f, "only hidden registrations");
                assert_eq!(s.items(), 1);
                assert!(f.target(CARD).is_some() && f.target(CARD + 1).is_none());
            }
        }
    }

    #[test]
    fn settings_expose_muted_audio_even_when_the_level_is_zero() {
        let mut s = state(Page::Controls, 0);
        for (volume, label) in [
            (Some((0, true)), "Volumen, 0 %, silenciado"),
            (Some((42, false)), "Volumen, 42 %"),
            (None, "Volumen no disponible"),
        ] {
            s.volume = volume;
            let f = frame(&s, 1280, 800);
            assert_eq!(f.target(CARD).unwrap().label(), label);
            assert_eq!(
                f.target(CARD + 2).unwrap().name,
                if volume.is_some_and(|(_, muted)| muted) {
                    "Activar sonido"
                } else {
                    "Silenciar sonido"
                }
            );
        }
    }

    #[test]
    fn mute_labels_fit_without_moving_the_other_controls() {
        let mut s = state(Page::Controls, 0);
        for (w, h) in [(800, 1280), (1280, 800), (2560, 1600), (1920, 1080)] {
            s.volume = Some((0, true));
            let muted = frame(&s, w, h);
            s.volume = Some((47, false));
            let active = frame(&s, w, h);
            for id in CARD + 2..=CARD + 6 {
                let area = muted.target(id).unwrap().area;
                assert_eq!(area, active.target(id).unwrap().area);
                for f in [&muted, &active] {
                    let name = &f.target(id).unwrap().name;
                    let u = f.unit as f32;
                    assert!(
                        measure(Semi, u * 0.215, name) <= area.w as f32 - 0.08 * u,
                        "{w} {name}"
                    );
                }
            }
        }
    }

    #[test]
    fn theme_button_announces_the_current_theme_even_after_the_notice_is_gone() {
        let mut s = state(Page::Options, 0);
        for i in 0..5 {
            let theme = crate::home::Theme::from_code(i);
            s.prefs.theme = theme;
            let f = frame(&s, 1280, 800);
            let name = &f.target(EXTRA).unwrap().name;
            assert!(name.contains("Vista previa") && name.ends_with(theme.name()));
        }
    }

    #[test]
    fn transfer_confirmations_keep_the_captured_source_and_current_destination_separate() {
        use crate::{
            files::{Listing, Operation},
            tasks::Request,
        };
        let mut s = state(Page::Confirm, 0);
        s.files.finish(Some(Listing::sample_documents()), None);
        assert!(s.files.enter(0));
        s.files.finish(Some(Listing::sample_documents()), None);
        let file = s.files.item(4).unwrap();
        let folder = s.files.item(0).unwrap();
        s.files.up();
        s.files.finish(Some(Listing::sample_documents()), None);
        assert!(s.files.enter(1));
        s.files.finish(Some(Listing::default()), None);
        for (operation, title, contents) in [
            (Operation::Copy(folder), "Copiar · Imágenes", true),
            (Operation::Copy(file.clone()), "Copiar · Notas.txt", false),
            (Operation::Move(file), "Mover · Notas.txt", false),
        ] {
            s.work.request = Some(Request::Change(operation));
            for (w, h) in SCREENS {
                let f = frame(&s, w, h);
                check(&f, "transfer confirmation");
                assert!(f.target(CARD).unwrap().name.starts_with("Cancelar · "));
                let action = &f.target(CARD + 1).unwrap().name;
                assert!(action.starts_with(title));
                assert!(
                    action.contains("Origen · Descargas / Imágenes · Destino · Descargas / Música")
                );
                assert_eq!(action.contains("Con todo su contenido"), contents);
            }
        }
    }

    #[test]
    fn opening_menus_and_confirmations_fit_every_screen() {
        use crate::{
            files::{Listing, Preview},
            tasks::Request,
        };
        let mut s = state(Page::Files, 0);
        assert!(s.files.enter(1));
        let mut listing = Listing::sample_documents();
        let mut setup = listing.entries[3].clone();
        for (i, name) in ["Instalar.exe", "Juego.lnk"].into_iter().enumerate() {
            setup = Listing::sample_documents_with_photo(name).entries[2].clone();
            listing.entries.insert(i, setup.clone());
        }
        drop(setup);
        s.files.finish(Some(listing), None);
        let labels = |s: &State, i| s.file_actions(Some(i)).unwrap().entries;
        assert_eq!(labels(&s, 4)[..2], [Task::Open, Task::OpenWith]);
        assert_eq!(labels(&s, 0)[..2], [Task::Open, Task::Reveal]);
        for (at, title, verb) in [
            (0, "Abrir programa", "Ejecutar"),
            (1, "Abrir acceso directo", "Abrir"),
            (4, "Abrir con…", "Elegir"),
        ] {
            let item = s.files.item(at).unwrap();
            let request = if at == 4 {
                Request::OpenWith(item)
            } else {
                let target = r"C:\Program Files (x86)\Steam\steam.exe -applaunch 730";
                Request::Open(item, (at == 1).then(|| target.into()))
            };
            let (heading, _, detail, action) = request.detail("Documentos");
            assert_eq!((&*heading, action), (title, verb));
            assert_eq!(
                confirmation_lines(Medium, 20.8, &detail, 406., 2).join(" "),
                detail
            );
            s.work.request = Some(request);
            s.nav.push(Page::Confirm);
            for (w, h) in SCREENS {
                let f = frame(&s, w, h);
                check(&f, title);
                assert!(f.target(CARD).unwrap().name.starts_with("Cancelar"));
                assert!(f.target(CARD + 1).unwrap().name.starts_with(verb));
            }
            s.nav.back();
        }
        s.work.menu = s.file_actions(Some(4));
        let all = s.work.menu.as_ref().unwrap().entries.len();
        s.nav.push(Page::Actions);
        for at in 0..all {
            s.nav.select(at);
            for (w, h) in SCREENS {
                check(&frame(&s, w, h), "file actions");
            }
        }
        // A short last page leaves the arrows where they were.
        assert!(all > Page::Actions.per_page());
        for (w, h) in SCREENS {
            let tall = |s: &mut State, at| {
                s.nav.select(at);
                frame(s, w, h).islands[0].face.h
            };
            assert_eq!(tall(&mut s, 0), tall(&mut s, all - 1), "{w}x{h}");
        }
        s.nav.back();
        // What a shortcut opens is read from end to end, or not opened.
        let words = |n: usize| format!(r"C:\Demo.exe {}", "--opcion=valor ".repeat(n));
        let most = (1..99).take_while(|&n| reads_whole(&words(n))).last();
        let (most, item) = (words(most.unwrap()), s.files.item(1).unwrap());
        assert!(most.len() > 200 && !reads_whole(&words(99)));
        s.work.request = Some(Request::Open(item, Some(most.trim().into())));
        s.nav.push(Page::Confirm);
        for (w, h) in SCREENS {
            check(&frame(&s, w, h), "a long shortcut");
        }
        for (w, h) in [(2560, 1600), (1600, 2560)] {
            let l = Layout::build(w, h, true);
            assert!(l.card as f32 >= SHEET * l.unit as f32 - 1., "{w}x{h}");
        }
        s.nav.back();
        // The longest thing a folder can say is not cut.
        let long = "Más de 912,4 GB · más de 1.203.200 archivos";
        s.work.menu = s.file_actions(Some(2));
        s.work.preview = Preview::Fact(long.into());
        s.nav.push(Page::Preview);
        for (w, h) in SCREENS {
            let f = frame(&s, w, h);
            check(&f, "folder information");
            assert!(f.target(CARD).unwrap().name.contains(long));
            let unit = f.unit as f32;
            let width = f.islands[0].face.w as f32 - 4. * PAD * unit;
            assert!(measure(Semi, unit * 0.29, long) <= width, "{w}x{h}");
        }
    }

    #[test]
    fn a_note_without_room_keeps_its_figure() {
        for (note, kept) in [
            ("8 elementos", "8"),
            ("Copiando · 64 %", "64 %"),
            ("Copia de seguridad", "Copia de seguridad"),
            ("", ""),
        ] {
            assert_eq!(figure(note), kept);
        }
    }

    #[test]
    fn confirmations_show_the_last_folder_and_extension_even_when_clipped() {
        for suffix in [" / Fotos de viaje", ".jpeg"] {
            let text = format!("Descargas / {}{suffix}", "Álbum".repeat(48));
            let lines = confirmation_lines(Semi, 22., &text, 406., 2);
            assert_eq!(lines.len(), 2);
            assert!(lines[0].starts_with("Descargas"));
            assert!(lines[1].ends_with(suffix));
            assert!(lines.iter().all(|l| measure(Semi, 22., l) <= 406.));
        }
    }

    #[test]
    fn refresh_announces_a_new_reading_even_in_the_same_minute() {
        use crate::shell_policy::{Policy, Report};
        let mut s = state(Page::DesktopStatus, 0);
        let report = Report::Observed {
            policy: Policy::Default,
            explorer: crate::rescue::Desktop::Ready,
            supervised: true,
            own_tray: false,
        };
        let stamp = Clock {
            hour: 9,
            minute: 5,
            ..Clock::default()
        };
        let button = |s: &State| frame(s, 1280, 800).target(EXTRA).unwrap().label();
        for n in 1..=2 {
            s.report = Report::Reading;
            assert!(button(&s).starts_with("Actualizar. "));
            assert!(button(&s).contains(Report::Reading.title()));
            assert!(!button(&s).contains("Lectura"));
            s.finish_reading(report, stamp);
            assert!(button(&s).contains(&format!("Lectura {n} · 09:05")));
        }
        s.finish_reading(Report::Unavailable, stamp);
        assert_eq!(s.readings, 2);
        assert!(!button(&s).contains("09:05"));
        assert!(button(&s).contains("Estado sin confirmar"));
    }

    #[test]
    fn opening_at_sign_in_says_how_it_is_and_what_a_press_does() {
        use crate::startup::Startup;
        let mut s = state(Page::DesktopStatus, 0);
        for (startup, state, action) in [
            (Startup::Unknown, "—", "Comprobar"),
            (Startup::Off, "no", "Cambiar"),
            (Startup::On, "sí", "Cambiar"),
            (Startup::Stopped, "Desactivado", "Abrir ajustes"),
            (Startup::Elsewhere, "Otra copia", "Cambiar"),
            (Startup::Taken, "Nombre ocupado", "Comprobar"),
        ] {
            s.startup = startup;
            assert_eq!(hints(&s)[0], ("A", action));
            for (w, h) in SCREENS {
                let f = frame(&s, w, h);
                let row = f.target(CARD).unwrap();
                assert_eq!(
                    row.label(),
                    format!("Abrir al iniciar sesión, {state}. {}", startup.note())
                );
                // Nothing of what goes under it is cut.
                let (u, room) = (f.unit as f32, row.area.w as f32 - 0.6 * f.unit as f32);
                let lines = wrap(Medium, u * 0.24, startup.note(), room, 2);
                assert_eq!(lines.join(" "), startup.note(), "{w}x{h}");
            }
        }
    }

    #[test]
    fn going_back_from_the_first_screen_closes_a_tab_only_if_there_is_another() {
        let mut s = state(Page::Files, 1);
        let way = |s: &State| {
            let f = frame(s, 1280, 800);
            (f.target(HEADER_BACK).unwrap().name.clone(), hints(s)[1].1)
        };
        assert_eq!(way(&s), ("Volver".into(), "Volver"));
        s.file_tabs.switch(&mut s.files, 1).unwrap();
        assert_eq!(way(&s), ("Cerrar pestaña".into(), "Cerrar pestaña"));
        assert!(s.files.enter(1));
        s.files
            .finish(Some(crate::files::Listing::sample_documents()), None);
        assert_eq!(way(&s), ("Volver".into(), "Volver"));
        for row in [None, Some(4)] {
            let entries = s.file_actions(row).unwrap().entries;
            assert_eq!(entries.last(), Some(&Task::CloseTab));
        }
        s.files.select();
        let entries = s.file_actions(None).unwrap().entries;
        assert!(!entries.contains(&Task::CloseTab));
        s.files.end_selection();
        assert_eq!(s.file_tabs.close(&mut s.files), Some(1));
        assert_eq!(way(&s), ("Volver".into(), "Volver"));
    }

    #[test]
    fn a_menu_does_not_offer_the_help_it_does_not_give() {
        let help = |page| hints(&state(page, 1)).contains(&("Y", "Ayuda"));
        assert!(help(Page::Windows) && help(Page::Controls));
        assert!(!help(Page::Actions));
        assert!(!help(Page::Appearance) && !help(Page::Controller));
    }

    #[test]
    fn light_mode_disables_real_dwm_slots_and_restores_the_original_setting() {
        let mut s = state(Page::Windows, 4);
        for enabled in [true, false] {
            s.prefs.previews = enabled;
            let saved = s.prefs.clone();
            let expected = frame(&s, 1280, 800).thumbs;
            assert_eq!(expected.is_empty(), !enabled);
            s.prefs.lightweight = true;
            assert!(s.prefs.reduced());
            assert!(frame(&s, 1280, 800).thumbs.is_empty());
            s.prefs.lightweight = false;
            assert_eq!(s.prefs, saved);
            assert_eq!(frame(&s, 1280, 800).thumbs, expected);
        }
    }

    #[test]
    fn remapped_hints_include_detail_views_but_exclude_text_entry() {
        let mut s = state(Page::Confirm, 0);
        s.prefs.profile.swap_banks = true;
        s.prefs.profile.swap_xy = true;
        s.work.prepare(
            crate::tasks::Request::Change(crate::files::Operation::CreateFolder("Fotos".into())),
            "Prueba",
        );
        assert!(hints(&s).contains(&("Y", "Detalles")));
        s.work.begin_review();
        assert!(hints(&s).contains(&("LB RB", "Leer")));
        s.nav.push(Page::Files);
        s.files
            .finish(Some(crate::files::Listing::sample_documents()), None);
        s.typing = true;
        s.keys = true;
        assert!(s.items() > 0);
        assert!(hints(&s).contains(&("LB RB", "Mover")));
    }

    #[test]
    fn matching_folder_names_keep_distinct_positions_after_switches() {
        let mut s = state(Page::Files, 0);
        assert_eq!(s.tab_names(), ["Carpetas", "Otra carpeta"]);
        for at in [0, 1, 0] {
            assert!(s.file_tabs.switch(&mut s.files, at).is_some());
            assert_eq!(s.tab_names(), ["1 · Carpetas", "2 · Carpetas"]);
            let f = frame(&s, 800, 1280);
            let destination = if s.file_tabs.second() { 1 } else { 2 };
            assert_eq!(
                f.target(FILE_TAB).unwrap().name,
                format!("Cambiar a la pestaña {destination} · Carpetas")
            );
        }
    }

    #[test]
    fn file_tabs_and_paste_have_disjoint_targets_and_safe_destinations() {
        use crate::files::{Listing, Operation};
        for (w, h) in SCREENS {
            for pad in [Pad::Ready, Pad::Missing] {
                let mut s = state(Page::Files, 1);
                s.rehearsal = true;
                s.pad = pad;
                let home = frame(&s, w, h);
                check(&home, "file roots");
                assert!(home.target(FILE_TAB).unwrap().name.contains("Otra carpeta"));
                assert!(s.files.enter(0));
                assert!(!s.can_switch_files());
                s.files.finish(Some(Listing::sample_documents()), None);
                s.work.transfer = Some(Operation::Copy(s.files.item(4).unwrap()));
                let source = frame(&s, w, h);
                assert!(source.target(PASTE_HERE).is_none());
                let menu = s.file_actions(Some(4)).unwrap();
                assert!(!menu.entries.contains(&Task::Reveal));
                assert!(!menu.entries.contains(&Task::Paste));
                assert!(
                    !s.file_actions(None)
                        .unwrap()
                        .entries
                        .contains(&Task::ShowFolder)
                );
                let at = s.file_tabs.switch(&mut s.files, 4).unwrap();
                s.nav.select(at);
                assert!(s.files.enter(1));
                assert!(frame(&s, w, h).target(FILE_TAB).is_none());
                s.files.finish(Some(Listing::sample_documents()), None);
                let dest = frame(&s, w, h);
                check(&dest, "both tabs and a transfer");
                let tab = dest.target(FILE_TAB).unwrap();
                assert!(tab.name.contains("Descargas"));
                assert!(tab.area.x < source.target(FILE_TAB).unwrap().area.x);
                let paste = dest.target(PASTE_HERE).unwrap();
                assert!(paste.name.contains("Notas.txt") && paste.name.contains("Documentos"));
                assert!(s.file_actions(None).unwrap().entries.contains(&Task::Paste));
                s.files.filter("notas", 0);
                assert!(s.paste_here().is_none());
                assert!(frame(&s, w, h).target(PASTE_HERE).is_none());
                s.files.filter("", 0);
                s.files.list.partial = true;
                assert!(s.paste_here().is_none());
                s.work.busy = true;
                assert!(!s.can_switch_files() && s.file_actions(None).is_none());
            }
        }
    }

    fn copying(s: &State, item: crate::files::Item, percent: u8) -> crate::tasks::Copying {
        crate::tasks::Copying {
            extracting: false,
            item,
            destination: s.files.location.clone(),
            stage: crate::files::CopyStage::Copying(percent),
            at: 0,
            of: 1,
        }
    }

    fn documents_with_a_copy() -> State {
        let mut s = State::default();
        s.nav.push(Page::Files);
        assert!(s.files.enter(1));
        s.files
            .finish(Some(crate::files::Listing::sample_documents()), None);
        s.copy = Some(copying(&s, s.files.item(0).unwrap(), 37));
        s
    }

    #[test]
    fn the_header_of_files_stays_still_on_the_way_into_a_folder() {
        let mut s = documents_with_a_copy();
        s.copy = None;
        let back = |s: &State, w, h| frame(s, w, h).target(HEADER_BACK).unwrap().area;
        for pad in [Pad::Ready, Pad::Missing] {
            s.pad = pad;
            for (w, h) in SCREENS {
                let inside = back(&s, w, h);
                let folder = std::mem::take(&mut s.files);
                assert!(s.files.home());
                assert_eq!(back(&s, w, h), inside, "{w}x{h}");
                s.files = folder;
            }
        }
    }

    #[test]
    fn only_a_running_copy_exposes_cancellation_and_the_reported_percent() {
        use crate::files::CopyStage;
        let mut s = documents_with_a_copy();
        s.nav.push(Page::Confirm);
        for (w, h) in SCREENS {
            for phase in [
                CopyStage::Preparing,
                CopyStage::Copying(37),
                CopyStage::Checking,
                CopyStage::Cancelling,
            ] {
                s.copy.as_mut().unwrap().stage = phase;
                let f = frame(&s, w, h);
                check(&f, "copying");
                assert!(f.target(CARD + 2).is_none());
                assert_eq!(f.target(HEADER_BACK).unwrap().name, "Volver");
                let running = phase != CopyStage::Cancelling;
                assert_eq!(s.items(), 2 * usize::from(running));
                assert_eq!(f.target(CARD + 1).is_some(), running);
                if running {
                    assert!(f.target(CARD).unwrap().name.starts_with("Volver"));
                    let label = f.target(CARD).unwrap().label();
                    assert!(!label.contains(". ."), "{label}");
                    assert_eq!(
                        label.contains(" %."),
                        matches!(phase, CopyStage::Copying(_))
                    );
                }
                assert_eq!(hints(&s).last(), Some(&("B", "Volver")));
                if phase == CopyStage::Copying(37) {
                    assert_eq!(s.nav.selected(), 0);
                    let label = f.target(CARD).unwrap().label();
                    assert!(label.contains("37 %") && label.starts_with("Volver"));
                    assert!(hints(&s).contains(&("A", "Elegir")));
                }
            }
        }
        // Another change waiting to be confirmed is not the progress screen.
        s.work.request = Some(crate::tasks::Request::Rehearse);
        assert!(!s.showing_copy() && !s.can_cancel_copy());
        assert_eq!(s.items(), 2);
    }

    #[test]
    fn an_extraction_says_so_from_the_question_to_the_end() {
        use crate::{
            files::{CopyStage, Listing},
            tasks::Request,
        };
        let mut s = state(Page::Files, 0);
        assert!(s.files.enter(1));
        let listing = Listing::sample_documents_with_photo("Viaje.zip");
        s.files.finish(Some(listing), None);
        let item = s.files.item(2).unwrap();
        let extract = s.files.extract(item.clone()).unwrap();
        for (w, h) in SCREENS {
            s.work.request = Some(Request::Change(extract.clone()));
            s.nav.push(Page::Confirm);
            let f = frame(&s, w, h);
            check(&f, "extraction confirmation");
            assert_eq!(
                f.target(CARD + 1).unwrap().name,
                "Extraer · Viaje.zip · En una carpeta nueva · Viaje"
            );
            s.work.request = None;
            s.copy = Some(crate::tasks::Copying {
                extracting: true,
                ..copying(&s, item.clone(), 37)
            });
            for (stage, doing) in [
                (CopyStage::Preparing, "Preparando extracción…"),
                (CopyStage::Copying(37), "Extrayendo"),
                (CopyStage::Checking, "Verificando extracción…"),
            ] {
                s.copy.as_mut().unwrap().stage = stage;
                let f = frame(&s, w, h);
                check(&f, "extracting");
                let label = f.target(CARD).unwrap().label();
                assert!(label.contains(doing), "{label}");
                assert!(!label.contains(". ."), "{label}");
                assert_eq!(f.target(CARD + 1).unwrap().name, "Cancelar extracción");
            }
            s.nav.back();
            let f = frame(&s, w, h);
            check(&f, "files while extracting");
            let label = f.target(EXTRA).unwrap().label();
            assert!(label.ends_with("Verificando extracción…"), "{label}");
            s.copy = None;
        }
    }

    #[test]
    fn files_shows_the_copy_and_leads_back_to_it_from_every_menu() {
        use crate::files::CopyStage;
        let mut s = documents_with_a_copy();
        assert!(!s.showing_copy());
        for index in [None, Some(0)] {
            let menu = s.file_actions(index).unwrap();
            assert_eq!(menu.entries[0], Task::CopyStatus);
        }
        for (w, h) in SCREENS {
            let f = frame(&s, w, h);
            check(&f, "files while copying");
            let actions = f.target(EXTRA).unwrap();
            assert!(actions.label().ends_with("Copiando · 37 %"));
            assert!(!actions.name.contains('%'));
        }
        let before = frame(&s, 1280, 800);
        s.copy.as_mut().unwrap().stage = CopyStage::Copying(38);
        let after = frame(&s, 1280, 800);
        assert!(after.same_commands(&before.targets));
        assert!(
            before
                .islands
                .iter()
                .zip(&after.islands)
                .any(|(a, b)| a.face != b.face)
        );
        s.copy = None;
        assert!(
            !s.file_actions(None)
                .unwrap()
                .entries
                .contains(&Task::CopyStatus)
        );
        assert!(
            !frame(&s, 1280, 800)
                .target(EXTRA)
                .unwrap()
                .label()
                .contains('%')
        );
    }

    #[test]
    fn a_filter_goes_on_to_the_folders_below_on_every_screen() {
        let mut s = documents_with_a_copy();
        s.copy = None;
        for (w, h) in SCREENS {
            for pad in [Pad::Ready, Pad::Missing] {
                s.pad = pad;
                // How many files there are, and whether a row follows them.
                for (query, typing, files, row) in [
                    ("", false, 6, false),
                    ("", true, 3, false),
                    ("i", false, 4, false),
                    ("i", true, 2, true),
                    ("costa", false, 1, false),
                    ("costa", true, 1, true),
                    ("xxx", false, 0, true),
                    ("xxx", true, 0, true),
                ] {
                    s.write(false);
                    s.nav.select(0);
                    s.files.filter(query, 0);
                    s.write(typing);
                    let what = format!("{w}x{h} {pad:?} {query} {typing}");
                    let rows = |f: &Frame| {
                        check(f, &what);
                        let names = (0..7).filter_map(|i| f.target(CARD + i));
                        let names: Vec<_> = names.map(|t| t.name.clone()).collect();
                        assert_eq!(names.len(), files + usize::from(row), "{what}");
                        let last = names.last().is_some_and(|name| name == BELOW);
                        assert_eq!(last, row, "{what}");
                        assert!(f.target(MORE + files).is_none(), "{what}");
                    };
                    let f = frame(&s, w, h);
                    rows(&f);
                    // Without the row there is a button, as soon as it has a text.
                    let button = !row && !query.is_empty();
                    assert_eq!(f.target(DEEPER).is_some(), button, "{what}");
                    if typing && f.islands.iter().all(|i| i.key != Key::Toast) {
                        // It is above the keyboard of Windows too.
                        let last = f.target(CARD + s.items() - 1).unwrap();
                        assert!(last.area.bottom() <= h / 2, "{what}");
                    }
                    if typing {
                        s.show_keyboard();
                        rows(&frame(&s, w, h));
                    }
                }
                s.write(false);
            }
        }
        s.pad = Pad::Ready;
        let mut says = |query: &str| {
            s.files.filter(query, 0);
            let keys = hints(&s).into_iter();
            keys.filter(|k| matches!(k.0, "A" | "B" | "X"))
                .map(|k| k.1)
                .collect::<Vec<_>>()
        };
        assert_eq!(says("costa"), ["Acciones", "Borrar", "Subcarpetas"]);
        assert_eq!(says("xxx"), ["Subcarpetas", "Borrar"]);
        s.files.list.entries.retain(|e| !e.directory);
        s.files.filter("xxx", 0);
        assert!(s.deeper_row().is_none() && s.items() == 0);
        assert!(hints(&s).contains(&("X", "Borrar")));
    }

    #[test]
    fn thousands_of_pages_are_still_counted_whole() {
        use crate::files::Listing;
        let mut s = documents_with_a_copy();
        s.copy = None;
        let entry = Listing::sample_documents().entries.remove(5);
        let gap = |s: &State, w, h| {
            let f = frame(s, w, h);
            check(&f, "pages");
            let [previous, next] = [PREV_PAGE, NEXT_PAGE].map(|id| f.target(id).unwrap().area);
            (next.x - previous.right(), f.unit as f32)
        };
        for (w, h) in SCREENS {
            let mut gaps = Vec::new();
            for count in [7, 60, 20_000] {
                let entries = vec![entry.clone(); count];
                let partial = false;
                s.files.finish(Some(Listing { entries, partial }), None);
                let (gap, unit) = gap(&s, w, h);
                let pages = count.div_ceil(Page::Files.per_page());
                let label = tabular(&format!("{pages}/{pages}"));
                assert!(gap as f32 > measure(Semi, 0.24 * unit, &label), "{w}x{h}");
                gaps.push(gap);
            }
            assert!(gaps[0] == gaps[1] && gaps[1] < gaps[2], "{gaps:?}");
        }
    }

    #[test]
    fn the_foot_of_a_folder_says_what_is_most_useful() {
        use crate::files::{Browser, Listing};
        let mut s = documents_with_a_copy();
        let says = |b: &Browser, transfer| foot(b, "Archivos / A", transfer).to_owned();
        assert_eq!(says(&s.files, None), "Archivos / A");
        assert_eq!(says(&s.files, Some("Copiar · B")), "Copiar · B");
        s.files.list.partial = true;
        assert!(says(&s.files, None).starts_with("Lista parcial"));
        s.files.filter("costa", 0);
        assert!(s.files.search(0));
        s.files.finish(Some(Listing::sample_found()), None);
        assert_eq!(says(&s.files, None), "Archivos / A");
        s.files.list.partial = true;
        assert!(says(&s.files, None).starts_with("Incompleta"));
        // The disk with Windows, and any other.
        for (drive, kept) in [(0, true), (1, false)] {
            let mut b = Browser::default();
            b.drives();
            b.finish(Some(Listing::sample_drives()), None);
            assert!(b.enter(drive));
            b.finish(Some(Listing::sample_documents()), None);
            let said = says(&b, Some("Copiar · B"));
            assert_eq!(said.starts_with("Solo lectura"), kept, "{said}");
        }
    }

    #[test]
    fn what_was_found_says_where_it_is_and_takes_no_changes() {
        use crate::files::{Listing, Operation};
        let mut s = documents_with_a_copy();
        s.copy = None;
        s.work.transfer = Some(Operation::Copy(s.files.item(4).unwrap()));
        let long = ["Fotos de la costa"; 12].join(" ");
        let mut folder = Listing::sample_documents_with_photo(&long)
            .entries
            .remove(2);
        folder.directory = true;
        s.files.finish(
            Some(Listing {
                entries: vec![folder],
                partial: false,
            }),
            None,
        );
        assert!(s.files.enter(0));
        s.files.finish(Some(Listing::sample_documents()), None);
        assert!(s.paste_here().is_some());
        s.files.filter("costa", 0);
        assert!(s.files.search(0));
        let partial = |mut list: Listing| {
            list.partial = true;
            list
        };
        for list in [
            None,
            Some(Listing::sample_found()),
            Some(partial(Listing::sample_found())),
            Some(Listing::default()),
            Some(partial(Listing::default())),
        ] {
            if list.is_some() {
                s.files.finish(list, None);
            }
            assert!(s.paste_here().is_none() && s.paste_in_empty_folder().is_none());
            let count = s.files.count();
            for (w, h) in SCREENS {
                for pad in [Pad::Ready, Pad::Missing] {
                    s.pad = pad;
                    let f = frame(&s, w, h);
                    check(&f, "found");
                    assert_eq!(f.target(HEADER_BACK).unwrap().name, "Volver");
                    assert!(f.target(DEEPER).is_none() && f.target(PASTE_HERE).is_none());
                    assert!(f.target(CARD + count).is_none());
                    assert_eq!(f.target(FIND).is_some(), count > 0);
                    if count > 0 {
                        assert_eq!(f.target(FIND).unwrap().name, "Filtrar los resultados");
                        // The whole name, however much of it fits.
                        let name = |i| f.target(CARD + i).unwrap().name.clone();
                        assert_eq!(name(0), "Costa norte, Viajes");
                        assert_eq!(name(1), format!("Costa norte.jpg, {long}"));
                        assert!(f.target(EXTRA).unwrap().name.contains("búsqueda"));
                    }
                }
            }
        }
        // From the other tab it is still known by its text.
        s.file_tabs.switch(&mut s.files, 0).unwrap();
        let f = frame(&s, 1280, 800);
        assert!(f.target(FILE_TAB).unwrap().name.ends_with("«costa»"));
        assert_eq!(s.file_tabs.other_is_search(), Some(true));
    }

    fn choosing() -> State {
        let mut s = documents_with_a_copy();
        s.copy = None;
        assert!(s.files.select() && s.files.toggle_mark(0) && s.files.toggle_mark(2));
        s
    }

    #[test]
    fn choosing_several_marks_rows_and_says_so() {
        let mut s = choosing();
        for (w, h) in SCREENS {
            for pad in [Pad::Ready, Pad::Missing] {
                s.pad = pad;
                let f = frame(&s, w, h);
                check(&f, "selecting");
                assert!(f.target(MORE).is_none() && f.target(PASTE_HERE).is_none());
                let name = |i| &f.target(CARD + i).unwrap().name;
                assert!(name(0).ends_with(", marcado"), "{}", name(0));
                assert!(name(1).ends_with(", sin marcar"));
                assert!(f.target(EXTRA).unwrap().name.contains("Acciones"));
                assert_eq!(f.target(HEADER_BACK).unwrap().name, "Terminar");
            }
            s.pad = Pad::Ready;
            assert_eq!(
                hints(&s)[..3],
                [("A", "Desmarcar"), ("B", "Terminar"), ("X", "Acciones")]
            );
            s.nav.select(1);
            assert_eq!(hints(&s)[0], ("A", "Marcar"));
            s.nav.select(0);
            // A search keeps the marks and the way to the actions.
            s.files.filter("notas", 0);
            let f = frame(&s, w, h);
            check(&f, "selecting in a search");
            assert!(f.target(EXTRA).unwrap().name.contains("Acciones"));
            assert_eq!(way_out(&s).1, "Borrar");
            s.files.filter("", 0);
        }
        // Nothing to paste while choosing.
        s.work.transfer = Some(crate::files::Operation::Copy(s.files.item(4).unwrap()));
        assert!(s.paste_here().is_none());
    }

    #[test]
    fn in_high_contrast_a_marked_row_looks_different() {
        let mut s = choosing();
        s.palette = Some(Palette::system(
            0xff00_0000,
            0xffff_ffff,
            0xffff_e434,
            0xff00_0000,
        ));
        let face = |s: &State| frame(s, 1280, 800).islands[0].face.clone();
        let marked = face(&s);
        s.files.toggle_mark(0);
        let bare = face(&s);
        let highlight = |f: &Image| f.px.iter().filter(|&&c| c == 0xffff_e434).count();
        assert!(highlight(&marked) > highlight(&bare) + 100);
    }

    #[test]
    fn the_count_of_a_selection_is_never_cut_in_a_folder_with_pages() {
        // Between the way back and the arrows, next to two more buttons.
        let (u, room) = (100., 274.);
        for count in [1, 28, 512] {
            let title = crate::tasks::selection_title(count);
            let (size, note) = heading(&title, "Documentos", room, u);
            assert!(measure(Display, size * u, &title) <= room, "{title} {size}");
            assert_eq!(note, "");
        }
        assert_eq!(
            heading("3 seleccionados", "Documentos", 480., u),
            (0.40, "Documentos")
        );
        let long = "Documentos de la casa y del viaje";
        assert_eq!(heading("Buscar", long, 380., u).1, long);
        let note = "Vacaciones · 14 elementos";
        assert_eq!(heading("Archivos", note, 260., u).1, "14");
    }

    #[test]
    fn the_screens_of_a_batch_fit_and_start_on_cancel() {
        use crate::{files::Operation, tasks::Request};
        let mut s = choosing();
        s.files.mark_all();
        let items = s.files.marked_items();
        s.work.menu = s.file_actions(Some(0));
        s.nav.push(Page::Actions);
        for (w, h) in SCREENS {
            let f = frame(&s, w, h);
            check(&f, "batch actions");
            assert_eq!(s.items(), 5);
        }
        s.nav.back();
        s.nav.push(Page::Confirm);
        for kind in [Operation::Copy, Operation::Move, Operation::Trash] {
            let steps = items.iter().cloned().map(kind).collect();
            s.work.request = Some(Request::Change(Operation::batch(steps).unwrap()));
            for (w, h) in SCREENS {
                let f = frame(&s, w, h);
                check(&f, "batch confirmation");
                assert_eq!(s.nav.selected(), 0);
                assert!(f.target(CARD).unwrap().name.starts_with("Cancelar · "));
                assert!(f.target(CARD + 1).unwrap().name.contains(" y 4 más"));
            }
        }
        s.work.request = None;
        let mut going = copying(&s, items[0].clone(), 37);
        (going.at, going.of) = (1, 5);
        s.copy = Some(going);
        for (w, h) in SCREENS {
            let f = frame(&s, w, h);
            check(&f, "batch copying");
            let read = f.target(CARD).unwrap().label();
            assert!(read.contains("5 elementos, 2 de 5") && read.contains("37 %"));
        }
    }

    #[test]
    fn choosing_keeps_a_running_copy_in_sight_and_names_the_folder() {
        use crate::tasks::{Command, Menu};
        let mut s = choosing();
        s.copy = documents_with_a_copy().copy;
        let menu = s.file_actions(None).unwrap();
        assert_eq!(menu.entries[0], Command::CopyStatus);
        let f = frame(&s, 1280, 800);
        check(&f, "selecting while copying");
        s.files.end_selection();
        assert!(s.files.select());
        let empty = Menu::files(&s.files, None, false).unwrap();
        assert_eq!(empty.title, s.files.title());
    }

    #[test]
    fn a_batch_is_pasted_elsewhere_but_never_into_one_of_its_folders() {
        use crate::{files::Listing, files::Operation};
        let mut s = choosing();
        let copies = s.files.marked_items().into_iter().map(Operation::Copy);
        s.work.transfer = Operation::batch(copies.collect());
        s.files.end_selection();
        let mut enter = |row, listing| {
            let source = std::mem::take(&mut s.files);
            assert!(s.files.enter(1) && s.files.finish(Some(listing), None) == 0);
            assert!(s.files.enter(row));
            s.files.finish(Some(Listing::default()), None);
            let offered = s.paste_in_empty_folder().is_some();
            s.files = source;
            offered
        };
        // «Imágenes» is marked, «Música» is not.
        assert!(!enter(0, Listing::sample_documents()));
        assert!(enter(1, Listing::sample_documents()));
    }

    #[test]
    fn what_stopped_a_batch_fits_its_notice() {
        let l = Layout::build(1280, 800, false);
        let max = (9. * l.unit as f32).min((l.w - 2 * l.margin) as f32 - 1.3 * l.unit as f32);
        for notice in [
            "Se copiaron 19.998 de 20.000. «Itinerario de dicie…sto.pdf»: Copia sin terminar. Revisa «Copia incompleta» en el destino.",
            "Se copiaron 19.998 de 20.000. «Itinerario de dicie…sto.pdf»: Pasa de 4 GB, y en esa unidad no caben archivos tan grandes.",
            "Se enviaron a la Papelera 19.998 de 20.000. «Itinerario de dicie…sto.pdf»: No cabe en la Papelera o está desactivada. No se borró.",
            "Se enviaron a la Papelera 19.998 de 20.000. «Itinerario de dicie…sto.pdf»: Acceso denegado. Comprueba los permisos o si está en uso.",
            "Se enviaron a la Papelera 19.998 de 20.000. «Itinerario de dicie…sto.pdf»: No se pudo confirmar. Comprueba la carpeta y la Papelera.",
        ] {
            let lines = wrap(Semi, 0.27 * l.unit as f32, notice, max, NOTICE);
            assert!(!lines.last().unwrap().ends_with('…'), "{lines:?}");
        }
    }

    #[test]
    fn a_reading_that_changes_by_itself_is_still_the_same_command() {
        use crate::files::{CopyStage, Listing};
        let keeps = |s: &mut State, what: &str, change: fn(&mut State)| {
            let before = frame(s, 1280, 800).targets;
            change(s);
            let after = frame(s, 1280, 800);
            assert_ne!(after.targets, before, "{what} is no longer read");
            assert!(after.same_commands(&before), "{what} takes the press away");
        };
        let mut s = state(Page::Windows, 2);
        keeps(&mut s, "clock", |s| s.clock.minute += 1);
        keeps(&mut s, "battery", |s| s.battery = Some((97, true)));
        s.nav.push(Page::Controls);
        keeps(&mut s, "volume", |s| s.volume = Some((65, false)));
        keeps(&mut s, "brightness", |s| s.brightness = Some(79));
        s.nav.push(Page::DesktopStatus);
        s.startup = crate::startup::Startup::Off;
        s.report = crate::shell_policy::Report::Reading;
        keeps(&mut s, "desktop report", |s| {
            s.finish_reading(crate::shell_policy::Report::Unavailable, Clock::default())
        });
        // A changed switch, unlike the independent report, would make the
        // pending press do the opposite of what was on screen.
        let before = frame(&s, 1280, 800).targets;
        s.startup = crate::startup::Startup::On;
        assert!(!frame(&s, 1280, 800).same_commands(&before));
        s.nav.push(Page::Tray);
        keeps(&mut s, "output", |s| s.tray.output = Some("USB".into()));
        s.nav.push(Page::Mixer);
        s.mixer = crate::mixer::Listing::demo();
        keeps(&mut s, "mixer", |s| {
            if let crate::mixer::Listing::Ready(channels) = &mut s.mixer {
                channels[0].level -= 1;
            }
        });

        let mut s = state(Page::Files, 0);
        assert!(s.files.enter(1));
        s.files.finish(Some(Listing::sample_documents()), None);
        let item = s.files.item(0).unwrap();
        s.copy = Some(copying(&s, item, 0));
        s.nav.push(Page::Confirm);
        s.copy.as_mut().unwrap().stage = CopyStage::Preparing;
        keeps(&mut s, "copy", |s| {
            s.copy.as_mut().unwrap().stage = CopyStage::Copying(8)
        });
        keeps(&mut s, "percent", |s| {
            s.copy.as_mut().unwrap().stage = CopyStage::Copying(9)
        });
        let before = frame(&s, 1280, 800).targets;
        s.copy.as_mut().unwrap().stage = CopyStage::Cancelling;
        assert!(!frame(&s, 1280, 800).same_commands(&before));
    }

    #[test]
    fn document_keyboard_keeps_exactly_one_text_suffix() {
        use crate::files::Operation;
        let mut s = State::default();
        s.nav.push(Page::Files);
        s.nav.push(Page::Name);
        s.work.begin_name(None);
        s.work.text_file = true;
        s.show_keyboard();
        let screen = frame(&s, 1280, 800);
        assert!(
            screen
                .target(crate::keyboard::TEXT)
                .unwrap()
                .name
                .contains("Nombre del documento")
        );
        for (typed, expected) in [
            ("Álbum", "Álbum.txt"),
            ("Ideas.TXT", "Ideas.TXT"),
            ("x.bat", "x.bat.txt"),
        ] {
            s.work.name = typed.into();
            assert!(
                matches!(s.work.named_operation(),Some(Operation::CreateText(s)) if s == expected)
            );
        }
    }

    #[test]
    fn file_window_does_not_jump_when_empty_loading_or_changing_density() {
        use crate::files::Listing;
        let mut s = state(Page::Files, 0);
        let bounds = |s: &mut State| {
            s.sync_file_layout();
            let f = frame(s, 2560, 1600);
            check(&f, "native file window");
            let r = f.islands[0].shape.bounds();
            assert_eq!(r, Rect::new(200, 97, 2160, 1320));
            f.target(HEADER_BACK).unwrap().area
        };
        s.pad = Pad::Ready;
        let back = bounds(&mut s);
        assert!(s.files.enter(1));
        assert_eq!(back, bounds(&mut s));
        for n in [0, 1, 6] {
            let mut list = Listing::sample_documents();
            list.entries.truncate(n);
            s.files.finish(Some(list), None);
            assert_eq!(back, bounds(&mut s));
        }
        s.nav.select(5);
        s.pad = Pad::Missing;
        assert_eq!(back, bounds(&mut s));
        assert_eq!((s.nav.selected(), s.nav.start()), (5, 5));
        s.nav.select(0);
        let f = frame(&s, 2560, 1600);
        for pos in 0..5 {
            let main = f.target(CARD + pos).unwrap().area;
            let dots = f.target(MORE + pos).unwrap().area;
            assert_eq!((main.h, dots.w, dots.h), (135, 135, 135));
            assert_eq!(dots.x - main.right(), 27);
            if pos > 0 {
                assert_eq!(main.y - f.target(CARD + pos - 1).unwrap().area.bottom(), 27);
            }
        }
        s.nav.select(5);
        s.prefs.density = Density::Six;
        assert_eq!(back, bounds(&mut s));
        assert_eq!((s.nav.selected(), s.nav.start()), (5, 0));
        s.prefs.compact_files = true;
        assert!(frame(&s, 2560, 1600).islands[0].shape.w < 1300.);
    }

    #[test]
    fn both_sides_of_the_file_window_have_distinct_commands_at_every_density() {
        use crate::files::{Listing, Operation};
        let mut s = state(Page::Files, 0);
        assert!(s.files.enter(1));
        s.files.finish(Some(Listing::sample_documents()), None);
        s.work.transfer = Some(Operation::Copy(s.files.item(2).unwrap()));
        s.file_tabs.split = true;
        assert_eq!(s.file_tabs.switch(&mut s.files, 2), Some(0));
        assert!(s.files.enter(0));
        s.files.finish(Some(Listing::sample_documents()), None);
        for (w, h) in SCREENS {
            for pad in [Pad::Ready, Pad::Missing] {
                for density in [Density::Auto, Density::Thumbs, Density::Six] {
                    s.pad = pad;
                    s.prefs.density = density;
                    s.sync_file_layout();
                    s.nav.select(3);
                    let f = frame(&s, w, h);
                    check(&f, &format!("dual {w} {h} {pad:?} {density:?}"));
                    assert!(f.target(FILE_TAB).unwrap().name.contains("Documentos"));
                    assert!(f.target(PASTE_HERE).unwrap().name.contains("Descargas"));
                    if w > h {
                        assert!(f.target(FILE_SPLIT).is_some());
                        let passive = f.target(FILE_OTHER).unwrap();
                        assert!(passive.area.right() <= f.target(CARD).unwrap().area.x);
                    } else {
                        assert!(f.target(FILE_OTHER).is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn file_order_and_accessible_names_survive_all_layouts() {
        for (w, h) in SCREENS {
            for pad in [Pad::Ready, Pad::Missing] {
                let mut s = state(Page::Files, 1);
                s.pad = pad;
                assert!(frame(&s, w, h).target(SORT).is_none());
                assert!(s.files.enter(1));
                s.files
                    .finish(Some(crate::files::Listing::sample_documents()), None);
                s.nav.select(3);
                for order in ["Nombre", "Recientes", "Tamaño"] {
                    let f = frame(&s, w, h);
                    check(&f, "file sort");
                    assert!(f.target(SORT).unwrap().name.contains(order));
                    let title = &f.target(CARD + s.nav.selected()).unwrap().name;
                    assert!(title.contains("presupuesto del viaje.pdf"));
                    let at = s.files.cycle_sort(s.nav.selected());
                    s.nav.select(at);
                }
                s.typing = true;
                assert!(frame(&s, w, h).target(SORT).is_none());
            }
        }
    }

    #[test]
    fn file_labels_preserve_both_ends() {
        for name in [
            "Álbum de fotos de mi viaje de diciembre.jpeg",
            "Acta final de la reunión técnica.pdf.exe",
        ] {
            let short = file_label(name, 20., 210.);
            assert!(short.starts_with(&name[..5]) && short.ends_with(&name[name.len() - 4..]));
            assert!(short.contains('…') && measure(Medium, 20., &short) <= 210.);
            assert_eq!(file_label(name, 20., 1024.), name);
        }
    }

    #[test]
    fn an_unavailable_folder_can_be_retried_without_offering_stale_actions() {
        let mut s = state(Page::Files, 0);
        assert!(s.files.enter(0));
        s.files
            .finish(Some(crate::files::Listing::sample_documents()), None);
        assert!(s.files.select());
        s.files.mark_all();
        s.files.pending();
        s.files.finish(None, None);
        assert!(!s.files.selecting());
        assert!(hints(&s).contains(&("X", "Actualizar")));
        for pad in [Pad::Ready, Pad::Missing] {
            s.pad = pad;
            for (w, h) in SCREENS {
                let f = frame(&s, w, h);
                check(&f, "retry unavailable folder");
                assert_eq!(f.target(EXTRA).unwrap().name, "Actualizar carpeta");
                assert!(
                    f.target(HEADER_BACK)
                        .unwrap()
                        .label()
                        .contains("Carpeta no disponible")
                );
                assert!(f.target(CARD).is_none());
                assert!(f.target(MORE).is_none());
                assert!(f.target(FIND).is_none());
            }
        }
        s.files.pending();
        assert!(frame(&s, 1280, 800).target(EXTRA).is_none());
        s.files
            .finish(Some(crate::files::Listing::sample_documents()), None);
        let f = frame(&s, 1280, 800);
        assert_eq!(f.target(EXTRA).unwrap().name, "Acciones de la carpeta");
        assert!(f.target(CARD).is_some());
        assert!(!s.files.selecting());
    }

    #[test]
    fn file_navigation_reads_the_current_row_without_replacing_the_command() {
        let mut s = state(Page::Files, 0);
        assert!(s.files.enter(1));
        s.files
            .finish(Some(crate::files::Listing::sample_documents()), None);
        let first = frame(&s, 1280, 800);
        s.nav.select(2);
        let next = frame(&s, 1280, 800);
        assert!(next.same_commands(&first.targets));
        for (f, index) in [(&first, 0), (&next, 2)] {
            let current: Vec<_> = f
                .targets
                .iter()
                .filter(|t| t.label().contains("Fila actual"))
                .map(|t| t.id)
                .collect();
            assert_eq!(current, [CARD + index]);
        }
        assert!(s.files.select());
        let marked = frame(&s, 1280, 800);
        let label = marked.target(CARD + 2).unwrap().label();
        assert!(
            label.contains("sin marcar") && label.contains("Fila actual"),
            "{label}"
        );
    }

    #[test]
    fn read_only_folders_advertise_the_same_limit_as_the_footer() {
        use crate::files::Listing;
        for (drive, kept) in [(0, true), (1, false)] {
            let mut s = state(Page::Files, 0);
            assert!(s.files.drives());
            s.files.finish(Some(Listing::sample_drives()), None);
            assert!(s.files.enter(drive));
            s.files.finish(Some(Listing::sample_documents()), None);
            let f = frame(&s, 1280, 800);
            let label = f.target(HEADER_BACK).unwrap().label();
            assert_eq!(
                label.contains("Solo lectura · Puedes copiar a tus carpetas"),
                kept,
                "{label}"
            );
            assert_eq!(f.target(HEADER_BACK).unwrap().name, "Volver");
        }
    }

    #[test]
    fn drive_actions_are_reachable_and_do_not_show_edit_controls() {
        for (w, h) in SCREENS {
            for pad in [Pad::Ready, Pad::Missing] {
                let mut s = state(Page::Files, 1);
                s.pad = pad;
                let root = frame(&s, w, h);
                check(&root, "six locations and drives");
                assert!(root.target(EXTRA).unwrap().name.contains("Unidades"));
                assert!(s.files.drives());
                s.files
                    .finish(Some(crate::files::Listing::sample_drives()), None);
                let drives = frame(&s, w, h);
                check(&drives, "drives");
                assert!(drives.target(EXTRA).unwrap().name.contains("Actualizar"));
                assert!(drives.target(MORE).is_none());
                assert!(drives.target(FIND).is_none());
                assert_eq!(
                    drives.target(CARD).unwrap().name,
                    "Disco local (C:), 320,0 GB libres de 511,0 GB"
                );
                assert_eq!(drives.target(CARD + 1).unwrap().name, "Extraíble (D:)");
            }
        }
    }
    #[test]
    fn voice_shortcut_is_opt_in_and_never_steals_the_keyboard_or_a_review() {
        for page in crate::panel::TABS.into_iter().chain([Page::Neo]) {
            let mut s = state(page, 1);
            assert!(!s.voice_shortcut());
            s.prefs.neo_r3 = true;
            assert!(s.voice_shortcut(), "{page:?}");
            s.keys = true;
            assert!(!s.voice_shortcut());
            s.keys = false;
            s.typing = true;
            assert!(!s.voice_shortcut());
            s.typing = false;
            s.prefs.no_pad = true;
            assert!(!s.voice_shortcut());
            s.prefs.no_pad = false;
            s.neo.review("Texto pendiente", 100);
            assert!(!s.voice_shortcut());
        }
        for page in [
            Page::PadTest,
            Page::Settings,
            Page::Files,
            Page::Confirm,
            Page::Cleanup,
            Page::Controller,
            Page::CleanConfirm,
            Page::Actions,
            Page::Name,
        ] {
            let mut s = state(Page::Controls, 1);
            s.nav.push(page);
            s.prefs.neo_r3 = true;
            assert!(!s.voice_shortcut(), "{page:?}");
        }
    }

    #[test]
    fn neo_never_exposes_text_in_control_names_and_every_phase_has_an_exit() {
        use crate::neo::{Issue, Phase};
        for pad in [Pad::Ready, Pad::Missing] {
            for (w, h) in SCREENS {
                let mut s = state(Page::Controls, 1);
                s.nav.push(Page::Neo);
                s.pad = pad;
                s.neo.linked = true;
                let check_step = |s: &State, phase| {
                    assert_eq!(s.neo.phase(), phase);
                    let f = frame(s, w, h);
                    check(&f, &format!("Neo {phase:?} {w}x{h} {pad:?}"));
                    assert!(f.target(HEADER_BACK).is_some());
                    assert!(f.targets.iter().all(|t| !t.name.contains("Privado")));
                    assert!((0..s.items()).all(|i| f.target(CARD + i).is_some()));
                    assert_eq!(f.target(CARD + s.items()), None);
                    assert!(!hints(s).iter().any(|&(key, _)| key == "Y"));
                };
                check_step(&s, Phase::Idle);
                s.prefs.neo_r3 = true;
                s.nav.select(3);
                check_step(&s, Phase::Idle);
                s.neo.linked = false;
                check_step(&s, Phase::Idle);
                s.nav.select(0);
                s.neo.linked = true;
                s.neo.choose();
                check_step(&s, Phase::Choose);
                assert!(s.neo.begin(1));
                check_step(&s, Phase::Conversation);
                s.neo.caption = format!("Privado{}", "W".repeat(113));
                for call in [crate::neo::Call::Waiting, crate::neo::Call::Speaking] {
                    s.neo.call = call;
                    check_step(&s, Phase::Conversation);
                }
                s.neo.clear();
                assert!(s.neo.caption.is_empty());
                s.neo.listen().unwrap();
                check_step(&s, Phase::Listening);
                s.neo.review(&format!("Privado{}", "W".repeat(113)), 1);
                check_step(&s, Phase::Review);
                s.show_keyboard();
                let typing = frame(&s, w, h);
                check(&typing, "Neo keyboard");
                assert!(typing.target(CARD).is_none());
                assert!(typing.targets.iter().all(|t| !t.name.contains("Privado")));
                assert!(typing.target(crate::keyboard::SYSTEM).is_none());
                s.write(false);
                let (id, _) = s.neo.submit(501).unwrap();
                check_step(&s, Phase::Pending);
                s.neo.receive(id, 700, Ok("Privado ".repeat(100)));
                check_step(&s, Phase::Speaking);
                s.neo.step(false);
                s.neo.stop_speaking(true);
                check_step(&s, Phase::Answer);
                s.neo.fail(Issue::Interrupted);
                check_step(&s, Phase::Failed);
            }
        }
    }

    #[test]
    fn rehearsal_has_one_exit_and_cannot_restart_itself() {
        let mut s = state(Page::Controls, 1);
        let regular = frame(&s, 1280, 800);
        assert_eq!(regular.target(CARD + 8).unwrap().name, "Hablar con Neo");
        assert!(
            regular
                .target(CARD + 9)
                .unwrap()
                .name
                .contains("Probar escritorio")
        );
        assert!(
            regular
                .target(CARD + 10)
                .unwrap()
                .name
                .contains("Salir del panel")
        );
        s.rehearsal = true;
        assert_eq!(s.items(), CONTROLS);
        for (w, h) in SCREENS {
            let frame = frame(&s, w, h);
            check(&frame, "rehearsal");
            assert!(
                frame
                    .target(CARD + 9)
                    .unwrap()
                    .name
                    .contains("Estado del escritorio")
            );
            assert_eq!(frame.target(CARD + 10).unwrap().name, "Salir o apagar");
        }
        s.work.menu = Some(crate::tasks::Menu::leave());
        s.nav.push(Page::Actions);
        for (w, h) in SCREENS {
            let frame = frame(&s, w, h);
            check(&frame, "leaving");
            let name = |at| &*frame.target(CARD + at).unwrap().name;
            assert_eq!(name(0), "Apagar o reiniciar…");
            assert_eq!(name(1), "Salir del escritorio, Ctrl + Mayús + F11");
            assert!(frame.target(CARD + 2).is_none());
        }
    }

    #[test]
    fn keyboard_and_confirmation_keep_their_own_targets() {
        for (w, h) in SCREENS {
            let mut s = state(Page::Name, 1);
            s.work.name = "Viaje".repeat(24);
            s.write(true);
            let input = frame(&s, w, h);
            check(&input, "naming");
            assert!(input.target(CARD).unwrap().area.bottom() <= h / 2);
            s.write(false);
            s.nav.push(Page::Confirm);
            s.work.request = Some(crate::tasks::Request::Rehearse);
            let ready = frame(&s, w, h);
            check(&ready, "confirmation");
            assert!(
                ready
                    .target(CARD + s.nav.selected())
                    .unwrap()
                    .name
                    .starts_with("Cancelar")
            );
            s.work.busy = true;
            assert_eq!(s.items(), 0);
            let waiting = frame(&s, w, h);
            assert!(waiting.target(CARD).is_none() && waiting.target(CARD + 1).is_none());
        }
    }

    /// Goes through every page on a third of the screens.
    fn walk(part: usize) {
        for (w, h) in SCREENS.into_iter().skip(part).step_by(3) {
            for pad in [Pad::Ready, Pad::Missing] {
                for page in PAGES {
                    let mut s = state(page, 9);
                    s.pad = pad;
                    let count = s.items();
                    for at in [0, count / 2, count - 1] {
                        s.nav.select(at);
                        s.notice = if at == count / 2 {
                            "Se copiaron 19.998 de 20.000. «Itinerario de diciembre…pdf» supera el límite de 4 GB de esta unidad.".into()
                        } else {
                            String::new()
                        };
                        let f = frame(&s, w, h);
                        let what = format!("{w}x{h} {page:?} {pad:?} {at}");
                        check(&f, &what);
                        let shown = (count - s.nav.start()).min(page.per_page());
                        assert!((0..shown).all(|i| f.target(CARD + i).is_some()), "{what}");
                        assert!(f.target(CARD + shown).is_none(), "{what}");
                        assert!(f.focus.is_some(), "{what}");
                        let sides = [BACK, ACCEPT, PREV, NEXT];
                        assert!(sides.iter().all(|&i| f.target(i).is_some() == s.touch()));
                    }
                }
            }
        }
    }
    // Apart so that they run at the same time.
    #[test]
    fn every_page_fits_and_can_be_touched() {
        walk(0);
    }
    #[test]
    fn every_page_fits_and_can_be_touched_too() {
        walk(1);
    }
    #[test]
    fn every_page_fits_and_can_be_touched_as_well() {
        walk(2);
    }

    #[test]
    fn a_crowded_dock_stays_clear_of_the_thumb_buttons() {
        for (w, h) in SCREENS {
            for n in [9, 10, 38, 140] {
                for page in [Page::Windows, Page::Apps, Page::Music, Page::Help] {
                    let mut s = state(page, n);
                    s.pad = Pad::Missing;
                    check(&frame(&s, w, h), &format!("{w}x{h} {page:?} {n}"));
                }
            }
        }
    }

    #[test]
    fn unusual_content_still_fits() {
        let long = "Una canción cuyo título no se acaba nunca, en directo desde un sitio lejano";
        for (w, h) in [(2560, 1600), (800, 1280), (640, 480)] {
            for n in 0..=13 {
                for previews in [false, true] {
                    let mut s = state(Page::Windows, n);
                    s.prefs.previews = previews;
                    s.notice = long.into();
                    let f = frame(&s, w, h);
                    check(&f, &format!("{w}x{h} {n} windows"));
                    let bare = f.thumbs.len();
                    assert!(if previews {
                        bare <= n.min(6)
                    } else {
                        bare == 0
                    });
                    assert_eq!(f.focus.is_some(), n > 0);
                }
            }
            for (title, artist, art) in [
                (long, long, None),
                ("", "", None),
                ("夜に駆ける", "🔥", Some(0xff10_10ff)),
                ("A", "", Some(0xff00_0000)),
            ] {
                let mut s = state(Page::Music, 3);
                s.song = Some(song(title, artist, art));
                (s.volume, s.battery, s.brightness) = (None, None, None);
                check(&frame(&s, w, h), title);
                s.song = None;
                check(&frame(&s, w, h), "silence");
            }
            for page in [Page::Library, Page::Edit] {
                let mut s = state(page, 0);
                (s.query, s.filtered) = (long.into(), vec![]);
                let f = frame(&s, w, h);
                check(&f, "no match");
                assert!(f.focus.is_none() && f.target(CARD).is_none());
            }
            let mut s = state(Page::Apps, 0);
            (s.favorites, s.catalog) = (vec![], vec![]);
            check(&frame(&s, w, h), "nothing installed");
        }
    }

    #[test]
    fn keyboard_field_and_clear_button_follow_edits_and_voice_privacy() {
        use crate::keyboard::{self as kb, Cap};
        let mut s = state(Page::Library, 0);
        s.show_keyboard();
        let build = |s: &State| frame(s, 1280, 800);
        let empty = build(&s);
        assert!(empty.target(kb::TEXT).unwrap().name.contains("campo vacío"));
        assert!(empty.target(kb::CLEAR).is_none());
        s.board.as_mut().unwrap().apply(Cap::Char('ñ'));
        let filled = build(&s);
        check(&filled, "keyboard with text");
        assert!(filled.target(kb::TEXT).unwrap().name.contains('ñ'));
        assert_eq!(filled.target(kb::CLEAR).unwrap().name, "Borrar texto");
        s.board.as_mut().unwrap().press(kb::CLEAR);
        let cleared = build(&s);
        assert!(cleared.target(kb::RESTORE).is_some());
        assert!(cleared.target(kb::CLEAR).is_none());
        let b = s.board.as_mut().unwrap();
        b.press(kb::RESTORE);
        b.apply(Cap::Voice);
        b.recognized(Ok("frase de prueba".into()));
        let review = build(&s);
        assert!(review.target(kb::TEXT).is_none());
        assert!(
            review
                .targets
                .iter()
                .all(|t| !t.name.contains("frase de prueba"))
        );
    }

    #[test]
    fn typing_and_dictation_fit_every_panel_and_offer_only_safe_targets() {
        use crate::keyboard::{self as kb, Cap, Voice};
        for page in [Page::Library, Page::Files, Page::Name] {
            let mut s = state(page, 2);
            if page == Page::Files {
                assert!(s.files.enter(0));
                s.files
                    .finish(Some(crate::files::Listing::sample_documents()), None);
            }
            s.show_keyboard();
            assert!(s.typing && !s.keys && s.board.is_some());
            for (w, h) in SCREENS {
                for pad in [Pad::Ready, Pad::Missing] {
                    s.pad = pad;
                    let what = format!("keyboard {page:?} {w}x{h} {pad:?}");
                    let f = frame(&s, w, h);
                    check(&f, &what);
                    for i in 0..kb::COUNT {
                        assert!(f.target(kb::FIRST + i).is_some());
                    }
                    for id in [kb::CLOSE, kb::SYSTEM, kb::FIRST + kb::MICROPHONE] {
                        assert!(f.target(id).is_some());
                    }
                    assert_eq!(f.target(CARD).is_some(), page != Page::Name);
                    s.board.as_mut().unwrap().apply(Cap::Voice);
                    let f = frame(&s, w, h);
                    check(&f, &what);
                    assert_eq!(f.targets.len(), 1);
                    assert!(f.target(kb::DISCARD).is_some());
                    let phrase = if page == Page::Name {
                        "Á".repeat(120)
                    } else {
                        "música".into()
                    };
                    s.board.as_mut().unwrap().recognized(Ok(phrase));
                    let f = frame(&s, w, h);
                    check(&f, &what);
                    assert_eq!(f.targets.len(), 2);
                    assert!(f.target(kb::ACCEPT).is_some() && f.target(kb::DISCARD).is_some());
                    s.board.as_mut().unwrap().voice = Voice::Idle;
                }
            }
        }
    }

    #[test]
    fn key_names_announce_layers_and_voice_state_without_revealing_the_phrase() {
        use crate::keyboard::{self as kb, Cap, Failure, Field, Keyboard, Voice};
        let p = state(Page::Apps, 1).colors();
        let mut b = Keyboard::new(Field::External, "");
        let label = |board: &Keyboard, id| {
            keyboard_ui::floating(board, 1280, 800, &p, false)
                .targets
                .into_iter()
                .find(|t| t.id == id)
                .unwrap()
                .name
        };
        assert_eq!(label(&b, kb::FIRST + 20), "Mayúsculas, desactivadas");
        b.apply(Cap::Shift);
        assert_eq!(label(&b, kb::FIRST + 20), "Mayúsculas, activadas");
        b.apply(Cap::Accent);
        assert_eq!(label(&b, kb::FIRST + 28), "Vocales con tilde, activadas");
        b.apply(Cap::Voice);
        assert!(label(&b, kb::DISCARD).contains("Preparando"));
        b.voice = Voice::Listening;
        let name = label(&b, kb::DISCARD);
        assert!(name.contains("Escuchando"));
        b.seconds_left = 1;
        assert_eq!(label(&b, kb::DISCARD), name);
        b.voice = Voice::Review("private text".into());
        for id in [kb::ACCEPT, kb::DISCARD] {
            let name = label(&b, id);
            assert!(name.contains("revisión") && !name.contains("private text"));
        }
        b.voice = Voice::Failed(Failure::Silence);
        assert!(label(&b, kb::FIRST + kb::MICROPHONE).contains(Failure::Silence.label()));
    }

    #[test]
    fn floating_keys_are_inside_the_surface_and_match_real_taps() {
        use crate::keyboard::{self as kb, Field, Keyboard, Voice};
        let mut b = Keyboard::new(Field::External, "");
        let p = state(Page::Apps, 1).colors();
        for (w, h) in SCREENS {
            for voice in [
                Voice::Idle,
                Voice::Listening,
                Voice::Review("corazón".into()),
            ] {
                b.voice = voice;
                let face = keyboard_ui::floating(&b, w, h, &p, true);
                let image = face.surface(None, &p);
                assert!(image.w <= w as usize && image.h <= h as usize);
                assert_eq!(image.px[0], 0);
                assert_eq!(face.hit(-1, -1), None);
                assert_eq!(
                    face.targets.len(),
                    match b.voice {
                        Voice::Idle => kb::COUNT + 3,
                        Voice::Review(_) => 2,
                        _ => 1,
                    }
                );
                for (i, t) in face.targets.iter().enumerate() {
                    let r = t.area;
                    assert_eq!(face.hit(r.x + r.w / 2, r.y + r.h / 2), Some(t.id));
                    assert_eq!(
                        r.intersect(Rect::new(0, 0, image.w as i32, image.h as i32)),
                        r
                    );
                    assert!(
                        face.targets[..i]
                            .iter()
                            .all(|o| o.id != t.id && o.area.intersect(r).w == 0)
                    );
                }
            }
        }
    }

    #[test]
    fn keyboard_edits_reach_each_field_without_changing_the_action() {
        use crate::keyboard::{Cap, Effect};
        for page in [Page::Library, Page::Files, Page::Name] {
            let mut s = state(page, 1);
            if page == Page::Files {
                s.files.enter(0);
                s.files
                    .finish(Some(crate::files::Listing::sample_documents()), None);
            }
            s.show_keyboard();
            let board = s.board.as_mut().unwrap();
            assert_eq!(board.apply(Cap::Char('ú')), Effect::Edit);
            s.edit_text();
            assert_eq!(s.nav.page(), page);
            let value = match page {
                Page::Library => &s.query,
                Page::Files => &s.files.query,
                _ => &s.work.name,
            };
            assert!(value.ends_with('ú'));
            assert!(s.work.request.is_none());
            s.write(false);
            assert!(s.board.is_none() && !s.typing && !s.keys);
        }
    }

    #[test]
    fn library_grid_hit_targets_match_each_page_in_both_orientations() {
        let mut s = state(Page::Apps, 1);
        s.search("");
        s.catalog[8].name = "A very long title with accents — Aplicación".repeat(4);
        for (w, h) in SCREENS {
            for pad in [Pad::Ready, Pad::Missing] {
                s.pad = pad;
                for at in [8, 9, s.items() - 1] {
                    s.nav.select(at);
                    let f = frame(&s, w, h);
                    check(&f, &format!("grid {w}x{h} {pad:?} {at}"));
                    assert!(f.focus.is_some());
                    assert!(s.nav.grid());
                    assert_eq!(s.nav.start(), at / 9 * 9);
                    let shown = (s.items() - s.nav.start()).min(9);
                    for i in 0..shown {
                        let index = s.app_at(s.nav.start() + i).unwrap();
                        assert_eq!(f.target(CARD + i).unwrap().name, s.catalog[index].name);
                    }
                    assert!(f.target(CARD + shown).is_none());
                }
            }
        }
    }

    #[test]
    fn library_promotion_is_available_only_when_it_would_move_or_reveal_the_app() {
        let mut s = state(Page::Apps, 1);
        s.search("");
        s.organize(Page::Visibility);
        s.nav.select(0);
        let first = s.app_at(0).unwrap();
        let f = frame(&s, 1280, 800);
        assert!(f.target(MORE).is_none());
        assert!(f.target(MORE + 1).is_some());
        assert!(!hints(&s).contains(&("Y", "Primero")));
        assert!(!s.promote(0));
        assert_eq!(s.draft.as_ref(), Some(&s.library));
        s.draft.as_mut().unwrap().toggle(&s.catalog[first]);
        assert!(hints(&s).contains(&("Y", "Primero")));
        assert!(frame(&s, 1280, 800).target(MORE).is_some());
        assert!(s.promote(0));
        assert!(s.draft.as_ref().unwrap().visible(&s.catalog[first]));
        assert!(!s.promote(0));
        s.nav.select(s.nav.per_page());
        assert!(s.nav.start() > 0);
        assert!(frame(&s, 1280, 800).target(MORE).is_some());
    }

    #[test]
    fn promoting_an_alias_preserves_the_specific_selection() {
        let mut s = state(Page::Apps, 1);
        let mut alias = s.catalog[2].clone();
        alias.name.push_str(" (alternate)");
        let index = s.catalog.len();
        s.catalog.push(alias);
        s.search("");
        s.organize(Page::Visibility);
        let at = s.filtered.iter().position(|&i| i == index).unwrap();
        assert!(s.promote(at));
        assert_eq!(s.app_at(s.nav.selected()), Some(index));
        assert!(s.commit_library(|_| true));
        assert_eq!(s.app_at(s.nav.selected()), Some(index));
    }

    #[test]
    fn library_drafts_are_recoverable_even_when_every_item_is_hidden() {
        let mut s = state(Page::Apps, 1);
        let favorites = s.favorites.clone();
        s.search("");
        s.nav.select(10);
        let focus = s.app_at(10);
        s.organize(Page::Visibility);
        assert!(s.nav.editing());
        assert!(s.promote(10));
        assert_eq!(s.app_at(0), focus);
        s.finish_organization();
        assert_eq!(s.nav.selected(), 10);
        assert!(s.draft.is_none());
        s.organize(Page::Visibility);
        let draft = s.draft.as_mut().unwrap();
        for app in &s.catalog {
            if draft.visible(app) {
                draft.toggle(app);
            }
        }
        assert!(!s.commit_library(|_| false));
        assert_eq!(s.nav.page(), Page::Visibility);
        assert!(!s.library.has_hidden());
        let f = frame(&s, 1280, 800);
        assert!(f.target(CARD).unwrap().name.starts_with("Mostrar "));
        assert!(s.commit_library(|_| true));
        assert_eq!(s.items(), 0);
        let empty = frame(&s, 1280, 800);
        check(&empty, "hidden");
        assert_eq!(empty.target(EXTRA).unwrap().name, "Personalizar biblioteca");
        assert!(empty.target(CARD).is_none());
        s.nav.push(Page::LibraryOptions);
        let menu = frame(&s, 1280, 800);
        assert_eq!(s.items(), 5);
        assert_eq!(
            menu.target(CARD + 4).unwrap().name,
            "Mostrar todas las apps"
        );
        s.nav.back();
        s.organize(Page::Visibility);
        s.draft.as_mut().unwrap().show_all();
        assert!(s.commit_library(|_| true));
        assert_eq!(s.items(), s.catalog.len());
        assert_eq!(s.favorites, favorites);
        assert_eq!(s.nav.back(), crate::panel::Effect::Stay);
        assert_eq!(s.nav.page(), Page::Apps);
    }

    #[test]
    fn search_editor_and_reordering_follow_the_same_app_across_views() {
        let mut s = state(Page::Apps, 1);
        s.search("");
        s.nav.select(11);
        let app = s.app_at(11).unwrap();
        s.library.list = true;
        s.library.order = crate::library::Order::Name;
        s.search("");
        assert_eq!(s.nav.per_page(), 7);
        assert_eq!(s.app_at(s.nav.selected()), Some(app));
        s.organize(Page::Edit);
        assert_eq!(s.app_at(s.nav.selected()), Some(app));
        s.finish_organization();
        s.library.list = false;
        s.search("ste");
        assert!(!s.nav.grid());
        let top = s.app_at(0).unwrap();
        s.search("");
        assert_eq!(s.nav.per_page(), 9);
        assert_eq!(s.app_at(s.nav.selected()), Some(top));
        s.write(true);
        assert!(!s.nav.grid());
        s.write(false);
        assert!(s.nav.grid());
    }

    #[test]
    fn the_chosen_application_is_still_chosen_when_others_come_and_go() {
        let all = launch::sample();
        let some: Vec<_> = all.iter().filter(|a| a.known()).cloned().collect();
        let place = |apps: &[App], name| apps.iter().position(|a| a.name == name).unwrap();
        let chosen = |s: &State| {
            let app = s.app_at(s.nav.selected());
            app.map(|i| s.catalog[i].name.clone())
        };
        let mut s = state(Page::Library, 0);
        for (catalog, name) in [
            (&some, "Pantalla"),
            (&all, "Pantalla"),
            (&some, "Pantalla"),
            (&all, "Spotify"),
        ] {
            s.set_catalog(catalog.clone(), vec![0]);
            assert_eq!(s.items(), catalog.len());
            if name == "Spotify" {
                s.nav.select(0);
                while chosen(&s).unwrap() != name {
                    s.nav.step(true, catalog.len());
                }
            } else if chosen(&s).unwrap() != name {
                s.nav.select(place(&some, name));
            }
            assert_eq!(chosen(&s).unwrap(), name);
        }
        // It is gone: whatever took its place is in the list.
        s.set_catalog(some.clone(), vec![0]);
        s.nav.clamp(s.items());
        assert!(chosen(&s).is_some());

        let spotify = place(&all, "Spotify");
        let mut s = state(Page::Apps, 0);
        (s.catalog, s.favorites) = (some.clone(), vec![0, 1]);
        s.nav.select(1);
        s.set_catalog(all.clone(), vec![0, spotify, 1]);
        assert_eq!((s.nav.selected(), chosen(&s).unwrap()), (2, "Edge".into()));
        // The row that opens the whole list has no application.
        s.nav.select(3);
        s.set_catalog(some.clone(), vec![0]);
        assert_eq!((s.nav.selected(), chosen(&s)), (1, None));
        // Pushed out of the few in sight, it leaves its place to the best one.
        let mut s = state(Page::Library, 0);
        s.catalog = some.clone();
        s.search("t");
        s.write(true);
        s.nav.select(2);
        let before = chosen(&s);
        s.set_catalog(all.clone(), vec![0]);
        let mut hidden = s.filtered.iter().skip(3).map(|&i| &s.catalog[i].name);
        assert!(hidden.any(|name| Some(name) == before.as_ref()));
        assert_eq!(s.nav.selected(), 0);
        // On any other page the selection is about something else.
        let mut s = state(Page::Windows, 4);
        s.nav.select(1);
        s.set_catalog(all, vec![1, spotify, 0]);
        assert_eq!(s.nav.selected(), 1);
    }

    #[test]
    fn setup_controls_fit_hit_regions_and_match_the_current_step() {
        use crate::onboarding::{Command, Equipment, Guide, Scan, Sound, Step};
        let mut g = Guide::default();
        let test = |g: &Guide, tag: &str| {
            for (w, h) in SCREENS {
                let f = g.frame(DARK, w, h);
                let what = format!("{tag} {w}×{h}");
                check(&f, &what);
                assert!(f.focus.is_some(), "{what}");
                assert_eq!(f.targets.len(), g.commands().len(), "{what}");
                for (i, c) in g.commands().iter().enumerate() {
                    let t = f.target(CARD + i).unwrap();
                    assert_eq!(t.name, c.label(), "{what}");
                    assert!(t.area.h as f32 >= 0.76 * f.unit as f32, "{what}");
                }
                assert!(
                    f.announcement
                        .as_ref()
                        .is_some_and(|(_, text)| !text.trim().is_empty())
                );
                if g.sound == Sound::Review {
                    assert!(!f.announcement.unwrap().1.contains("privado"));
                }
            }
        };
        test(&g, "welcome");
        g.command(Command::Check);
        test(&g, "checking");
        g.scanned(Some(Equipment::default()));
        test(&g, "invalid");
        g.command(Command::Retry);
        test(&g, "retry");
        g.scanned(None);
        test(&g, "failed retry");
        g.command(Command::Retry);
        g.scanned(Some(Equipment {
            package: true,
            ..Default::default()
        }));
        assert!(matches!(g.scan, Scan::Ready(_)));
        test(&g, "equipment");
        g.command(Command::Next);
        test(&g, "controls");
        g.command(Command::Remember);
        for sound in [
            Sound::Idle,
            Sound::Listening,
            Sound::Speaking,
            Sound::Linking,
            Sound::Review,
            Sound::Heard,
        ] {
            g.sound = sound;
            g.phrase = "privado ".repeat(15);
            test(&g, "sound");
        }
        g.sound = Sound::Idle;
        g.command(Command::Next);
        assert_eq!(g.step, Step::Summary);
        test(&g, "summary");
    }

    #[test]
    fn practice_fits_every_screen_and_answers_every_touch() {
        for (w, h) in SCREENS {
            for tab in [Tab::Pad, Tab::Reach, Tab::Guide] {
                let practice = || {
                    let mut p = Practice::default();
                    p.tab = tab;
                    p
                };
                let f = practice().frame(None, w, h);
                check(&f, &format!("{w}x{h} {tab:?}"));
                for t in &f.targets {
                    let mut p = practice();
                    let leaves = p.press(t.id);
                    assert_eq!(leaves, t.name == "Salir", "{t:?}");
                }
            }
        }
    }

    #[test]
    fn favorite_order_has_distinct_accessible_buttons_and_no_implicit_save() {
        for (w, h) in SCREENS {
            let mut s = state(Page::Edit, 0);
            s.editor = FavoriteEditor::begin(&s.favorites);
            s.filtered = vec![2, 0, 7, 5, 6, 3, 4, 1];
            assert!(hints(&s).contains(&("Y", "Primero")));
            let first = frame(&s, w, h);
            check(&first, "Favorite order");
            let name = &s.catalog[2].name;
            assert_eq!(
                first.target(MORE).unwrap().name,
                format!("Mover {name} al primer puesto")
            );
            assert!(first.target(MORE + 1).is_none());
            assert!(first.target(MORE + 2).is_none());
            assert!(first.target(CARD).unwrap().name.ends_with("favorito 3"));
            assert!(!s.promote(2));
            assert!(!s.promote(usize::MAX));
            assert!(s.promote(0));
            assert!(!hints(&s).contains(&("Y", "Primero")));
            s.pad = Pad::Missing;
            let next = frame(&s, w, h);
            check(&next, "Touch after promotion");
            assert!(next.target(MORE).is_none());
            assert!(next.target(MORE + 1).is_some());
            assert!(next.target(CARD).unwrap().name.ends_with("favorito 1"));
            assert_eq!(s.editor.items(), [2, 0, 1, 3, 4, 5]);
            assert!(s.promote(7));
            assert_eq!(s.nav.start(), 7);
            assert_eq!(s.editor.items(), [1, 2, 0, 3, 4, 5]);
            s.nav.back();
            assert!(!s.promote(0));
            assert_eq!(s.favorites, [0, 1, 2, 3, 4, 5]);
        }
    }

    #[test]
    fn the_legend_only_offers_what_works() {
        let offers = |page, at, key: &str| {
            let mut s = state(page, 4);
            s.nav.select(at);
            hints(&s).iter().any(|h| h.0 == key)
        };
        for (i, topic) in HELP.iter().enumerate() {
            assert_eq!(offers(Page::Help, i, "A"), topic.link.is_some());
        }
        assert!(offers(Page::Library, 0, "LT RT"));
        assert!(!offers(Page::Windows, 0, "LT RT"));
        assert!(!offers(Page::Edit, 0, "LB RB"));
        assert!(!hints(&state(Page::Windows, 0)).iter().any(|h| h.0 == "A"));
        let mut s = state(Page::Library, 0);
        assert!(hints(&s).contains(&("Y", "Buscar")));
        // The touch keyboard has its own use for the other buttons.
        s.write(true);
        let keys = |s: &State| hints(s).iter().map(|h| h.0).collect::<Vec<_>>();
        assert_eq!(keys(&s), ["Menú", "LB RB", "B"]);
        s.search("steamy");
        assert_eq!(keys(&s), ["B"]);
        // It was asked for and has not come.
        (s.typing, s.keys) = (true, false);
        s.search("e");
        assert_eq!(keys(&s), ["A", "B", "Y", "LB RB"]);
    }

    #[test]
    fn the_volume_stays_chosen_when_the_music_starts_or_ends() {
        for (playing, silent, again) in [(0, 0, 0), (2, 0, 0), (3, 0, 0), (5, 2, 5), (6, 3, 6)] {
            let mut s = state(Page::Music, 1);
            s.nav.select(playing);
            let song = s.song.clone();
            // Another song changes nothing.
            s.set_song(song.clone());
            assert_eq!(s.nav.selected(), playing);
            s.set_song(None);
            assert_eq!(s.nav.selected(), silent);
            s.set_song(song);
            assert_eq!(s.nav.selected(), again);
        }
        let mut s = state(Page::Library, 1);
        s.nav.select(5);
        s.set_song(None);
        assert_eq!(s.nav.selected(), 5);
    }

    #[test]
    fn extensions_are_cut_off_however_they_are_written() {
        for (exe, name) in [
            ("Code.exe", "Code"),
            ("SETUP.EXE", "SETUP"),
            ("T3 Code", "T3 Code"),
            (".exe", ".exe"),
            ("ñ.ex", "ñ.ex"),
            ("€", "€"),
            ("", ""),
        ] {
            assert_eq!(stem(exe), name);
        }
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn battery_readings_leave_the_same_space_for_other_tabs() {
        let mut s = state(Page::Files, 0);
        for (w, h) in SCREENS {
            let at = |s: &State| {
                frame(s, w, h)
                    .targets
                    .into_iter()
                    .filter(|t| (TAB..SORT).contains(&t.id))
                    .map(|t| (t.id, t.area))
                    .collect::<Vec<_>>()
            };
            s.battery = Some((100, false));
            let base = at(&s);
            for level in [1, 9, 10, 87, 99] {
                s.battery = Some((level, true));
                assert_eq!(at(&s), base);
            }
        }
    }

    #[test]
    fn theme_accents_are_legible_and_respect_system_colours() {
        let mut s = state(Page::Files, 0);
        let mut accents = Vec::new();
        for code in 1..=4 {
            s.prefs.theme = crate::home::Theme::from_code(code);
            let p = s.colors();
            assert!(!accents.contains(&p.blue));
            accents.push(p.blue);
            assert!(contrast(p.blue, p.inner) >= 4.5);
            assert!(contrast(p.on_blue, p.blue) >= 4.5);
        }
        let system = Palette::system(0xff00_0000, 0xffff_ffff, 0xffff_e434, 0xff00_0000);
        s.palette = Some(system);
        assert_eq!(s.colors(), system);
    }

    #[test]
    fn text_stands_out_on_every_colour() {
        let p = DARK;
        for (text, ground) in [
            (p.text, p.island),
            (p.text, p.inner),
            (p.text, p.button),
            (p.text, p.red),
            (p.dim, p.island),
            (p.dim, p.inner),
            (p.dim, p.button),
            (p.on_blue, p.blue),
            (p.island, p.go),
        ] {
            let c = contrast(text, ground);
            assert!(c >= 4.5, "{text:x} on {ground:x}: {c}");
        }
        for glyph in [p.blue, p.green, p.red] {
            assert!(contrast(glyph, p.inner) >= 3.);
        }
        // Covers of any hue, dull or vivid, and the ones without colour.
        for hue in 0..36 {
            for (s, l) in [(1., 0.5), (0.4, 0.2), (0.5, 0.9), (0.02, 0.5)] {
                let art = Image::new(8, 8, from_hsl(hue as f32 / 36., s, l));
                let tint = tint(&art);
                let c = Ink::new(&p, tint);
                assert!(contrast(c.ink, tint) >= 7., "{tint:x}");
                assert!(contrast(c.soft, tint) >= 4.5, "{tint:x}");
            }
        }
        assert!(contrast(Ink::new(&p, CORAL).soft, CORAL) >= 4.5);
    }

    /// Most of a control is ground, and something on it stands out.
    fn visible(f: &Frame, what: &str) {
        for t in &f.targets {
            let a = t.area.inset(t.area.h / 8);
            let holds = |i: &&Island| i.shape.bounds().intersect(a) == a;
            let home = f.islands.iter().find(holds).unwrap();
            let (x, y) = (a.x - home.shape.x as i32, a.y - home.shape.y as i32);
            let mut seen = HashMap::new();
            for y in y..y + a.h {
                let from = y as usize * home.face.w + x as usize;
                for &p in &home.face.px[from..from + a.w as usize] {
                    *seen.entry(p).or_insert(0) += 1;
                }
            }
            let ground = *seen.iter().max_by_key(|e| e.1).unwrap().0;
            let far = seen.iter().filter(|e| contrast(*e.0, ground) >= 3.);
            let shown = far.map(|e| e.1).sum::<i32>();
            assert!(shown * 200 > a.w * a.h, "{what}: {}", t.name);
        }
    }

    #[test]
    fn what_can_be_pressed_can_be_seen() {
        let theme = Palette::system(0xff00_0000, 0xffff_ffff, 0xff1a_ebff, 0xff00_0000);
        for palette in [None, Some(theme)] {
            for page in PAGES {
                for muted in [false, true] {
                    let mut s = state(page, 4);
                    (s.palette, s.pad) = (palette, Pad::Missing);
                    s.volume = Some((64, muted));
                    let controls = &mut s.song.as_mut().unwrap().playing.controls;
                    (controls.previous, controls.next) = (true, true);
                    let what = format!("{page:?} {} {muted}", palette.is_some());
                    visible(&frame(&s, 1280, 800), &what);
                }
            }
            for tab in [Tab::Pad, Tab::Reach, Tab::Guide] {
                let mut p = Practice::default();
                p.tab = tab;
                visible(&p.frame(palette, 1280, 800), &format!("{tab:?}"));
            }
        }
    }

    #[test]
    fn a_search_can_be_cleared_or_left() {
        let mut s = state(Page::Library, 0);
        s.pad = Pad::Missing;
        let says = |s: &State, id| {
            let f = frame(s, 2560, 1600);
            f.target(id).map_or(String::new(), |t| t.name.clone())
        };
        for (query, typing, back, extra, find) in [
            ("", false, "Volver", "Personalizar biblioteca", "Buscar"),
            ("", true, "Cerrar", "Cerrar el teclado", ""),
            ("a", true, "Cerrar", "Borrar la búsqueda", ""),
            ("a", false, "Borrar", "Borrar la búsqueda", "Buscar"),
        ] {
            s.search(query);
            s.typing = typing;
            assert_eq!(says(&s, HEADER_BACK), "Volver");
            assert_eq!((&*says(&s, BACK), &*says(&s, EXTRA)), (back, extra));
            assert_eq!(says(&s, FIND), find);
        }
    }

    #[test]
    fn a_search_leaves_the_bottom_free_for_the_touch_keyboard() {
        for (w, h) in SCREENS {
            for pad in [Pad::Ready, Pad::Missing, Pad::Held("la cruceta")] {
                for (query, typing, rows) in [
                    ("", true, 3),
                    ("e", true, 3),
                    ("edge", true, 1),
                    ("steamy", true, 0),
                    ("e", false, 7),
                    ("edge", false, 1),
                    ("steamy", false, 0),
                ] {
                    let mut s = state(Page::Library, 0);
                    s.search(query);
                    s.write(typing);
                    s.pad = pad;
                    let f = frame(&s, w, h);
                    let what = format!("{w}x{h} {pad:?} {query} {typing}");
                    check(&f, &what);
                    let shown = (0..7).filter_map(|i| f.target(CARD + i));
                    let ends: Vec<_> = shown.map(|t| t.area.bottom()).collect();
                    assert_eq!(ends.len(), rows, "{what}");
                    // What can be chosen is in the half that stays in sight. A
                    // notice takes some of it, but not for long.
                    let quiet = f.islands.iter().all(|i| i.key != Key::Toast);
                    let sure = if typing && quiet {
                        rows
                    } else {
                        usize::from(typing)
                    };
                    assert!(ends.iter().take(sure).all(|&y| y <= h / 2), "{what}");
                    let back = f.target(BACK).map_or(0, |t| t.area.y);
                    assert!(!typing || back < h / 2, "{what} {back}");
                    if !typing {
                        assert!(f.islands[0].shape.bounds().bottom() > h / 2, "{what}");
                    }
                    if (w, h) == (2560, 1600) && typing && quiet {
                        let card = f.islands[0].shape.bounds();
                        assert!(card.bottom() < h / 2, "{what} {card:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_touch_keyboard_takes_the_pad_and_gives_it_back() {
        let mut s = state(Page::Library, 0);
        s.nav.select(9);
        s.write(true);
        assert!(s.typing && s.keys);
        assert_eq!((s.nav.selected(), s.items()), (0, 3));
        s.search("t");
        assert!(s.filtered.len() > 3);
        s.nav.select(2);
        // Asked for again, or found on the screen, it changes nothing.
        s.write(true);
        let found = s.app_at(2);
        assert_eq!((s.nav.selected(), s.items()), (2, 3));
        s.write(false);
        assert!(!s.typing && !s.keys);
        assert_eq!(s.app_at(s.nav.selected()), found);
        assert_eq!(s.items(), s.filtered.len());
        // With its text gone, what is seen starts from the top.
        s.write(true);
        s.nav.select(2);
        s.search("");
        assert_eq!((s.nav.selected(), s.items()), (0, 3));
    }

    #[test]
    fn what_a_search_finds_is_still_chosen_without_it() {
        let mut s = state(Page::Apps, 0);
        s.nav.select(3);
        s.search("");
        assert_eq!((s.nav.page(), s.nav.selected()), (Page::Library, 0));
        s.search("te");
        assert!(s.items() > 2 && s.items() < s.catalog.len());
        s.nav.select(2);
        let found = s.app_at(2);
        s.search("");
        assert_eq!(s.app_at(s.nav.selected()), found);
        assert_eq!(s.items(), s.catalog.len());
        // Each new letter starts from the best match.
        s.search("t");
        assert_eq!(s.nav.selected(), 0);
        // Left with a text and opened again, the list is whole and at its start.
        s.nav.select(1);
        s.nav.tab(1);
        s.search("");
        assert_eq!((s.nav.selected(), s.items()), (0, s.catalog.len()));
        assert!(s.query.is_empty());
    }

    #[test]
    fn a_touch_near_an_island_is_not_for_the_desktop() {
        let f = frame(&state(Page::Windows, 4), 2560, 1600);
        assert!(f.outside(1280, 60));
        let card = f.islands[0].shape.bounds();
        assert!(!f.outside(card.x + 200, card.y + 200));
        assert!(!f.outside(card.x + 200, card.y - f.unit / 10));
        assert!(f.outside(card.x + 200, card.y - f.unit / 2));
    }
}
