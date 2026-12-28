//! Navigation is independent of window handles and devices. Each list owns a snapshot.
use crate::input::Action;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub enum Page {
    #[default]
    Windows,
    Apps,
    Music,
    Controls,
    Tray,
    TrayIcons,
    Mixer,
    Help,
    Library,
    LibraryOptions,
    LibraryOrder,
    Visibility,
    Edit,
    Replace,
    Matches,
    Game,
    Options,
    Dock,
    DesktopStatus,
    Files,
    Actions,
    Preview,
    Name,
    Confirm,
    Settings,
    Appearance,
    FileSettings,
    Controller,
    Touch,
    PadTest,
    Maintenance,
    Cleanup,
    CleanConfirm,
    Neo,
}

fn rows_of(n: usize, count: usize) -> Vec<usize> {
    (0..count).step_by(n).map(|i| n.min(count - i)).collect()
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Self::Windows => "Ventanas",
            Self::Apps => "Favoritos",
            Self::Music => "Música",
            Self::Controls => "Ajustes",
            Self::Tray => "Bandeja del sistema",
            Self::TrayIcons => "Iconos de Windows",
            Self::Mixer => "Mezclador de volumen",
            Self::Help => "Mandos y ayuda",
            Self::Library => "Biblioteca",
            Self::LibraryOptions => "Personalizar",
            Self::LibraryOrder => "Ordenar por",
            Self::Visibility => "Organizar",
            Self::Edit => "Editar favoritos",
            Self::Replace => "¿Cuál sustituyes?",
            Self::Matches => "Elige la ventana",
            Self::Game => "Antes de jugar",
            Self::Options => "Panel y barra",
            Self::Settings => "Preferencias",
            Self::Appearance => "Apariencia",
            Self::FileSettings => "Vista de archivos",
            Self::Controller => "Mando",
            Self::Touch => "Controles táctiles",
            Self::PadTest => "Probar el mando",
            Self::Maintenance => "Espacio y rendimiento",
            Self::Neo => "Hablar con Neo",
            Self::Cleanup => "Temporales del panel",
            Self::CleanConfirm => "Confirmar limpieza",
            Self::Dock => "Barra de escritorio",
            Self::DesktopStatus => "Estado del escritorio",
            Self::Files => "Archivos",
            Self::Actions => "Acciones",
            Self::Preview => "Vista previa",
            Self::Name => "Nombre",
            Self::Confirm => "Confirmar",
        }
    }

    pub fn tab(self) -> usize {
        match self {
            Self::Windows => 0,
            Self::Apps
            | Self::Files
            | Self::Actions
            | Self::Preview
            | Self::Name
            | Self::Confirm
            | Self::Library
            | Self::LibraryOptions
            | Self::LibraryOrder
            | Self::Visibility
            | Self::Edit
            | Self::Replace
            | Self::Matches
            | Self::Game => 1,
            Self::Music => 2,
            Self::Controls
            | Self::Settings
            | Self::Appearance
            | Self::FileSettings
            | Self::Controller
            | Self::Touch
            | Self::PadTest
            | Self::Maintenance
            | Self::Neo
            | Self::Cleanup
            | Self::CleanConfirm
            | Self::Options
            | Self::Dock
            | Self::DesktopStatus
            | Self::Tray
            | Self::TrayIcons
            | Self::Mixer => 3,
            Self::Help => 4,
        }
    }

    /// Items on one screen of the page.
    pub fn per_page(self) -> usize {
        match self {
            Self::Windows | Self::Matches | Self::Replace | Self::Files => 6,
            Self::Library | Self::Edit | Self::Visibility => 7,
            Self::Actions | Self::TrayIcons | Self::Mixer => 6,
            Self::Help => 4,
            // The rest always fit whole.
            _ => 16,
        }
    }

    /// How many items sit side by side in each row, top to bottom.
    pub fn rows(self, count: usize) -> Vec<usize> {
        match self {
            Self::Windows | Self::Matches | Self::Game | Self::Confirm => rows_of(2, count),
            Self::Replace => rows_of(3, count),
            // Two full-width actions follow the favorites.
            Self::Apps => [
                rows_of(3, count.saturating_sub(2)),
                rows_of(1, count.min(2)),
            ]
            .concat(),
            // Play, both skips and the volume row, which is all there is in silence.
            Self::Music if count == MUSIC => vec![1, 2, 4],
            Self::Music => rows_of(4, count),
            Self::Controls if count == CONTROLS => vec![1, 1, 5, 2, 1, 1],
            Self::Tray if count == TRAY => vec![2, 2, 1, 1, 1, 1, 1],
            Self::Appearance if count == 11 => vec![5, 1, 1, 1, 1, 2],
            Self::PadTest | Self::CleanConfirm => rows_of(2, count),
            Self::Cleanup if count == 5 => vec![1, 1, 1, 2],
            _ => vec![1; count],
        }
    }

    /// Rows whose value changes sideways.
    pub fn slides(self, index: usize) -> bool {
        match self {
            Self::Controls => index < 2,
            Self::Tray => matches!(index, 4 | 5),
            Self::Mixer => true,
            Self::Options => matches!(index, 5 | 6),
            Self::Appearance => (5..9).contains(&index),
            Self::FileSettings | Self::Controller | Self::Touch => index < 4,
            _ => false,
        }
    }
}

pub const MUSIC: usize = 7;
pub const CONTROLS: usize = 11;
pub const TRAY: usize = 9;
pub const OPTIONS: usize = 7;
/// The switch for reading the pad, on the options page.
pub const PAD_SETTING: usize = 0;
pub const TABS: [Page; 5] = [
    Page::Windows,
    Page::Apps,
    Page::Music,
    Page::Controls,
    Page::Help,
];

#[derive(Default, Debug)]
pub struct Nav {
    grid: bool,
    thumb_files: bool,
    page: Page,
    selected: usize,
    last: [usize; 5],
    parents: Vec<(Page, usize)>,
    from_home: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Stay,
    Return,
    Choose(usize),
    Context(usize),
    Adjust(usize, i32),
}

impl Nav {
    pub fn page(&self) -> Page {
        self.page
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn grid(&self) -> bool {
        self.page == Page::Library && self.grid
    }
    pub fn set_grid(&mut self, grid: bool) {
        self.grid = grid;
    }
    pub fn per_page(&self) -> usize {
        if self.grid() {
            9
        } else if self.page == Page::Files && self.thumb_files {
            5
        } else {
            self.page.per_page()
        }
    }
    /// Changing the density never changes the identity of the selected row.
    pub fn set_thumb_files(&mut self, large: bool) {
        self.thumb_files = large;
    }
    /// First item of the screen that holds the selection.
    pub fn start(&self) -> usize {
        self.selected - self.selected % self.per_page()
    }
    pub fn clamp(&mut self, count: usize) {
        self.selected = self.selected.min(count.saturating_sub(1))
    }
    pub fn select(&mut self, index: usize) {
        self.selected = index;
    }
    pub fn editing(&self) -> bool {
        matches!(
            self.page,
            Page::Edit
                | Page::Replace
                | Page::Visibility
                | Page::LibraryOptions
                | Page::LibraryOrder
        )
    }
    pub fn nested(&self) -> bool {
        !self.parents.is_empty()
    }
    /// The pill that is open. Help opens its own and keeps the way back.
    pub fn open_tab(&self) -> usize {
        match self.parents.first() {
            Some((root, _)) if self.page != Page::Help => root.tab(),
            _ => self.page.tab(),
        }
    }
    pub fn tab(&mut self, index: usize) {
        let (page, before) = self
            .parents
            .first()
            .copied()
            .unwrap_or((self.page, self.selected));
        self.last[page.tab()] = before;
        self.parents.clear();
        self.from_home = false;
        let index = index % TABS.len();
        self.page = TABS[index];
        // What there is to choose from there depends on whether music plays.
        self.selected = if self.page == Page::Music {
            0
        } else {
            self.last[index]
        };
    }
    pub fn push(&mut self, page: Page) {
        if page == self.page {
            return;
        }
        self.parents.push((self.page, self.selected));
        self.page = page;
        self.selected = 0;
    }
    /// Direct desktop shortcuts still need the tab and header of a nested
    /// page. The underlying tab wasn't visited, so Back should skip it.
    pub fn from_home_shortcut(&mut self) {
        self.from_home = self.parents.len() == 1;
    }
    pub fn back(&mut self) -> Effect {
        if self.from_home && self.parents.len() == 1 {
            return Effect::Return;
        }
        if let Some((page, index)) = self.parents.pop() {
            self.page = page;
            self.selected = index;
            Effect::Stay
        } else {
            Effect::Return
        }
    }
    pub fn reopen(&mut self) {
        self.tab(0);
        self.selected = 0;
    }
    /// Only a device that can turn pad polling back on may switch it off.
    pub fn accepts_pad(&self, action: Action) -> bool {
        !(action == Action::Confirm && self.page == Page::Options && self.selected == PAD_SETTING)
    }
    /// One item forwards or backwards in reading order, for the thumb arrows.
    pub fn step(&mut self, forward: bool, count: usize) {
        self.clamp(count);
        if count > 0 {
            self.selected = (self.selected + if forward { 1 } else { count - 1 }) % count;
        }
    }
    pub fn act(&mut self, action: Action, count: usize) -> Effect {
        use Action::*;
        let stale = self.selected >= count;
        self.clamp(count);
        if stale && matches!(action, Confirm | Context) {
            return Effect::Stay;
        }
        let shift = TABS.len() + self.open_tab();
        match action {
            PrevTab | NextTab | Help if self.editing() => {}
            Back => return self.back(),
            NextTab => self.tab(shift + 1),
            PrevTab => self.tab(shift - 1),
            Help if self.page != Page::Help => self.push(Page::Help),
            Help if self.nested() => return self.back(),
            Context => return Effect::Context(self.selected),
            Confirm if count > 0 => return Effect::Choose(self.selected),
            Left | Right if count > 0 && self.page.slides(self.selected) => {
                return Effect::Adjust(self.selected, if action == Left { -1 } else { 1 });
            }
            _ if count > 0 => self.walk(action, count),
            _ => {}
        }
        Effect::Stay
    }
    fn walk(&mut self, action: Action, count: usize) {
        use Action::*;
        // Avoid allocating and summing 20,000 single-column rows on each
        // repeat of a stick or a trigger.
        if self.page == Page::Files {
            let size = self.per_page();
            let pages = count.div_ceil(size);
            match action {
                Up | Down => self.step(action == Down, count),
                Left | Right | PrevPage | NextPage if pages > 1 => {
                    let delta = if matches!(action, Right | NextPage) {
                        1
                    } else {
                        pages - 1
                    };
                    let start = (self.selected / size + delta) % pages * size;
                    self.selected = (start + self.selected % size).min(count - 1);
                }
                _ => {}
            }
            return;
        }
        let rows = if self.grid() {
            rows_of(3, count)
        } else {
            self.page.rows(count)
        };
        let (mut row, mut first) = (0, 0);
        while first + rows[row] <= self.selected {
            first += rows[row];
            row += 1;
        }
        match action {
            // Alone in its row, sideways can only mean the next screen.
            PrevPage | NextPage | Left | Right
                if matches!(action, PrevPage | NextPage) || (!self.grid() && rows[row] == 1) =>
            {
                let per_page = self.per_page();
                let pages = count.div_ceil(per_page);
                if pages > 1 {
                    let forward = matches!(action, NextPage | Right);
                    let page = self.selected / per_page + if forward { 1 } else { pages - 1 };
                    let start = page % pages * per_page;
                    self.selected = (start + self.selected % per_page).min(count - 1);
                }
            }
            Left | Right => self.step(action == Right, count),
            Up | Down => {
                let next = (row + if action == Down { 1 } else { rows.len() - 1 }) % rows.len();
                let start: usize = rows[..next].iter().sum();
                self.selected = start + (self.selected - first).min(rows[next] - 1);
            }
            _ => {}
        }
    }
}

/// A lockout also covers the synthetic mouse event from the same finger or button.
#[derive(Default)]
pub struct Guard {
    last: Option<(u64, u64)>,
    last_pad: Option<(Action, u64)>,
    game_prompt: Option<u64>,
    replacing_at: Option<u64>,
}
impl Guard {
    // When the mouse/keyboard event arrives first the host already rearms XInput.
    // In the opposite order, filter the matching echo from a desktop mapping.
    pub fn record_pad(&mut self, action: Action, now: u64) {
        self.last_pad = Some((action, now));
    }
    pub fn is_echo(&self, action: Action, now: u64) -> bool {
        self.last_pad
            .is_some_and(|(previous, ts)| previous == action && now.saturating_sub(ts) < 150)
    }
    pub fn show_replacement(&mut self, now: u64) {
        self.replacing_at = Some(now);
    }
    pub fn can_replace(&self, now: u64) -> bool {
        self.replacing_at
            .is_some_and(|ts| now.saturating_sub(ts) >= 350)
    }
    pub fn show_game_prompt(&mut self, now: u64) {
        self.game_prompt = Some(now);
    }
    pub fn can_start_game(&self, now: u64) -> bool {
        self.game_prompt
            .is_some_and(|ts| now.saturating_sub(ts) >= 350)
    }

    pub fn accepts(&mut self, id: u64, now: u64, interval: u64) -> bool {
        if self
            .last
            .is_some_and(|(key, ts)| key == id && now.saturating_sub(ts) < interval)
        {
            return false;
        }
        self.last = Some((id, now));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    fn at(page: Page, selected: usize) -> Nav {
        Nav {
            page,
            selected,
            ..Nav::default()
        }
    }

    #[test]
    fn stale_selection_never_activates_missing_item() {
        let mut n = Nav::default();
        n.select(12);
        assert_eq!(n.act(Confirm, 0), Effect::Stay);
        assert_eq!(n.selected(), 0);
    }
    #[test]
    fn missing_selection_does_not_redirect_to_another_window() {
        let mut n = Nav::default();
        for action in [Confirm, Context] {
            n.select(2);
            assert_eq!(n.act(action, 2), Effect::Stay);
            assert_eq!(n.selected(), 1);
        }
        assert_eq!(n.act(Confirm, 2), Effect::Choose(1));
    }
    #[test]
    fn pad_cannot_disable_itself_and_can_still_leave_help() {
        let mut n = Nav::default();
        n.tab(3);
        n.select(7);
        n.push(Page::Options);
        assert_eq!(n.selected(), PAD_SETTING);
        assert!(!n.accepts_pad(Confirm));
        assert!(n.accepts_pad(Help));
        assert_eq!(n.act(Help, OPTIONS), Effect::Stay);
        assert_eq!((n.page(), n.open_tab()), (Page::Help, 4));
        assert!(n.accepts_pad(Back));
        assert_eq!(n.act(Back, 12), Effect::Stay);
        assert_eq!((n.page(), n.open_tab()), (Page::Options, 3));
        assert!(!n.accepts_pad(Confirm));
        n.act(Down, OPTIONS);
        assert!(n.accepts_pad(Confirm));
        n.act(Up, OPTIONS);
        assert_eq!(n.act(Confirm, OPTIONS), Effect::Choose(PAD_SETTING));
    }
    #[test]
    fn rows_hold_every_item_once_and_start_on_page_boundaries() {
        for page in [Page::Apps, Page::Music, Page::Options, Page::Game]
            .into_iter()
            .chain([Page::Windows, Page::Library, Page::Help, Page::Replace])
            .chain([Page::Controls, Page::Edit, Page::Matches])
        {
            // Pages without arrows never hold more than one screen.
            for count in 0..=if page.per_page() == 16 { 16 } else { 40 } {
                let rows = page.rows(count);
                assert_eq!(rows.iter().sum::<usize>(), count, "{page:?}");
                assert!(rows.iter().all(|&n| n > 0));
                let mut end = 0;
                for n in rows {
                    assert_eq!(end / page.per_page(), (end + n - 1) / page.per_page());
                    end += n;
                }
            }
        }
    }
    #[test]
    fn library_grid_keeps_partial_pages_and_single_last_tiles_reachable() {
        for count in 1..=64 {
            let mut n = at(Page::Library, 0);
            n.set_grid(true);
            for i in 0..count {
                assert_eq!((n.selected(), n.start()), (i, i / 9 * 9));
                n.act(Right, count);
            }
            assert_eq!(n.selected(), 0);
            n.act(Left, count);
            assert_eq!(n.selected(), count - 1);
        }
        let mut n = at(Page::Library, 1);
        n.set_grid(true);
        for (action, at) in [
            (NextPage, 10),
            (Down, 13),
            (Down, 15),
            (Up, 12),
            (PrevPage, 3),
        ] {
            n.act(action, 16);
            assert_eq!(n.selected(), at);
        }
        n.push(Page::Visibility);
        assert_eq!(n.per_page(), 7);
        n.back();
        assert_eq!(n.per_page(), 9);
    }

    #[test]
    fn partial_rows_and_wide_rows_are_reachable() {
        let mut n = at(Page::Apps, 2);
        for (action, expected) in [(Down, 3), (Down, 4), (Down, 5), (Down, 0), (Up, 5), (Up, 4)] {
            n.act(action, 6);
            assert_eq!(n.selected(), expected);
        }
        let mut n = at(Page::Music, 0);
        for (action, expected) in [
            (Down, 1),
            (Right, 2),
            (Down, 4),
            (Right, 5),
            (Up, 2),
            (Up, 0),
        ] {
            n.act(action, MUSIC);
            assert_eq!(n.selected(), expected);
        }
    }
    #[test]
    fn thumb_arrows_visit_everything_and_the_pad_reaches_every_control() {
        for page in [Page::Windows, Page::Apps, Page::Controls, Page::Library] {
            for count in 1..36 {
                let mut n = at(page, 0);
                for i in 0..count {
                    assert_eq!(n.selected(), i);
                    n.step(true, count);
                }
                assert_eq!(n.selected(), 0);
                n.step(false, count);
                assert_eq!(n.selected(), count - 1);
            }
        }
        for (page, count) in [
            (Page::Windows, 9),
            (Page::Apps, 7),
            (Page::Music, MUSIC),
            (Page::Controls, CONTROLS),
            (Page::Tray, TRAY),
            (Page::Mixer, 19),
            (Page::Dock, 7),
            (Page::TrayIcons, 13),
            (Page::Options, OPTIONS),
            (Page::Library, 17),
            (Page::Help, 11),
            (Page::Game, 2),
        ] {
            let mut seen = vec![false; count];
            let mut queue = vec![0];
            while let Some(i) = queue.pop() {
                if !std::mem::replace(&mut seen[i], true) {
                    for action in [Left, Right, Up, Down] {
                        let mut n = at(page, i);
                        n.act(action, count);
                        queue.push(n.selected());
                    }
                }
            }
            assert!(seen.iter().all(|&s| s), "{page:?} {seen:?}");
        }
    }
    #[test]
    fn sliders_change_in_place_and_lists_turn_the_page() {
        let mut n = at(Page::Controls, 1);
        assert_eq!(n.act(Left, CONTROLS), Effect::Adjust(1, -1));
        assert_eq!(n.act(Right, CONTROLS), Effect::Adjust(1, 1));
        assert_eq!(n.selected(), 1);
        let mut n = at(Page::Library, 2);
        assert_eq!(n.act(Right, 17), Effect::Stay);
        assert_eq!((n.selected(), n.start()), (9, 7));
        n.act(Right, 17);
        n.act(Right, 17);
        assert_eq!(n.selected(), 2);
    }
    #[test]
    fn desktop_shortcuts_return_home_without_skipping_real_navigation() {
        for page in [Page::Library, Page::Files, Page::Tray] {
            let mut n = Nav::default();
            n.tab(page.tab());
            n.push(page);
            n.from_home_shortcut();
            assert!(n.nested());
            n.select(2);
            n.push(Page::Help);
            assert_eq!(n.act(Back, 1), Effect::Stay);
            assert_eq!((n.page(), n.selected()), (page, 2));
            assert_eq!(n.act(Back, 3), Effect::Return);
            n.tab(1);
            n.push(Page::Library);
            assert_eq!(n.act(Back, 3), Effect::Stay);
            assert_eq!(n.page(), Page::Apps);
            n.reopen();
            assert_eq!(n.back(), Effect::Return);
        }
    }

    #[test]
    fn back_remembers_the_calling_tile() {
        let mut n = Nav::default();
        n.tab(1);
        n.select(4);
        n.push(Page::Library);
        n.select(8);
        n.push(Page::Matches);
        n.back();
        assert_eq!(n.selected(), 8);
        n.back();
        assert_eq!(n.selected(), 4);
        assert_eq!(n.back(), Effect::Return);
    }
    #[test]
    fn tab_resets_stack_and_open_resets_window() {
        let mut n = Nav::default();
        n.select(2);
        n.push(Page::Game);
        n.act(NextTab, 2);
        assert_eq!(n.page(), Page::Apps);
        assert_eq!(n.back(), Effect::Return);
        n.select(1);
        n.reopen();
        assert_eq!(n.selected(), 0);
        n.tab(1);
        assert_eq!(n.selected(), 1);
    }
    #[test]
    fn help_opens_its_own_pill_and_shoulders_move_from_there() {
        let mut n = Nav::default();
        n.act(Help, 3);
        assert_eq!((n.page(), n.open_tab()), (Page::Help, 4));
        n.act(NextTab, 11);
        assert_eq!(n.page(), Page::Windows);
        n.act(PrevTab, 3);
        assert_eq!((n.page(), n.nested()), (Page::Help, false));
        // At the root there is nothing to go back to, and Y must not close the panel.
        assert_eq!(n.act(Help, 11), Effect::Stay);
        assert_eq!(n.page(), Page::Help);
    }
    #[test]
    fn desktop_mapping_cannot_duplicate_pad_confirmation() {
        let mut guard = Guard::default();
        assert!(!guard.is_echo(Confirm, 100));
        guard.record_pad(Confirm, 100);
        assert!(guard.is_echo(Confirm, 125));
        assert!(!guard.is_echo(Back, 126));
        assert!(guard.is_echo(Confirm, 249));
        assert!(!guard.is_echo(Confirm, 250));
    }
    #[test]
    fn double_tap_cannot_accept_a_new_game_prompt() {
        let mut guard = Guard::default();
        assert!(!guard.can_start_game(1000));
        guard.show_game_prompt(1000);
        assert!(!guard.can_start_game(999));
        assert!(!guard.can_start_game(1349));
        assert!(guard.can_start_game(1350));
        guard.show_game_prompt(1351);
        assert!(!guard.can_start_game(1500));
    }
    #[test]
    fn double_activation_is_rejected() {
        let mut g = Guard::default();
        assert!(g.accepts(1, 112, 400));
        assert!(!g.accepts(1, 240, 400));
        assert!(g.accepts(1, 512, 400));
    }
}

/// Client windows can have a different image from the initial launcher.
pub fn is_game_client(exe: &str) -> bool {
    [
        "Playnite.DesktopApp.exe",
        "Playnite.FullscreenApp.exe",
        "steam.exe",
        "steamwebhelper.exe",
        "XboxPcApp.exe",
        "XboxApp.exe",
        "GamingApp.exe",
        "Battle.net.exe",
        "Battle.net Launcher.exe",
    ]
    .iter()
    .any(|name| name.eq_ignore_ascii_case(exe))
}

/// Keep the caller out of the list's first slot without merging sibling windows.
pub fn move_origin_last<T>(items: &mut Vec<T>, matches: impl Fn(&T) -> bool) {
    if let Some(i) = items.iter().position(matches) {
        let item = items.remove(i);
        items.push(item);
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;
    #[test]
    fn games_are_detected_even_when_already_open() {
        assert!(is_game_client("steamWebHelper.exe"));
        assert!(is_game_client("PLAYNITE.FULLSCREENAPP.EXE"));
        assert!(is_game_client("XboxPcApp.exe"));
        assert!(is_game_client("battle.net.exe"));
        assert!(!is_game_client("steam-notes.exe"));
    }
    #[test]
    fn repeated_toggle_preserves_both_browser_windows() {
        let mut windows = vec!["edge-1", "t3", "edge-2"];
        move_origin_last(&mut windows, |&w| w == "edge-1");
        assert_eq!(windows, ["t3", "edge-2", "edge-1"]);
        let mut next = vec!["t3", "edge-1", "edge-2"];
        move_origin_last(&mut next, |&w| w == "t3");
        assert_eq!(next, ["edge-1", "edge-2", "t3"]);
    }
}

/// Synchronous window notifications invalidate a session before the queued
/// deactivation message runs. Old commands stay invalid even after refocus.
#[derive(Default)]
pub struct Session(std::sync::atomic::AtomicUsize);

impl Session {
    pub const fn new() -> Self {
        Self(std::sync::atomic::AtomicUsize::new(0))
    }
    pub fn id(&self) -> usize {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn invalidate(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
    pub fn valid(&self, id: usize) -> bool {
        self.id() == id
    }
}

/// Independent of the paint timer. The worker must recheck immediately before a write.
#[derive(Clone, Copy)]
pub struct Deadline {
    pub session: usize,
    pub started: u64,
}
impl Deadline {
    pub const TIMEOUT_MS: u64 = 4000;
    pub const TRASH_MS: u64 = 120_000;
    pub fn current(self, session: &Session, now: u64) -> bool {
        self.within(session, now, Self::TIMEOUT_MS)
    }
    pub fn within(self, session: &Session, now: u64, limit: u64) -> bool {
        session.valid(self.session) && now.checked_sub(self.started).is_some_and(|t| t < limit)
    }
}

#[cfg(test)]
mod focus_tests {
    use super::*;
    #[test]
    fn refocus_cannot_resurrect_stale_work() {
        let session = Session::new();
        let first = Deadline {
            session: session.id(),
            started: 50,
        };
        assert!(first.current(&session, 60));
        session.invalidate();
        let second = Deadline {
            session: session.id(),
            started: 80,
        };
        assert!(!first.current(&session, 90));
        assert!(second.current(&session, 90));
        session.invalidate();
        assert!(!second.current(&session, 95));
    }
    #[test]
    fn worker_does_not_depend_on_the_ui_timer_to_expire() {
        let session = Session::new();
        let job = Deadline {
            session: session.id(),
            started: 100,
        };
        assert!(!job.current(&session, 99));
        assert!(job.current(&session, 4099));
        assert!(!job.current(&session, 4100));
        assert!(job.within(&session, 4100, Deadline::TRASH_MS));
        assert!(!job.within(&session, 120100, Deadline::TRASH_MS));
        session.invalidate();
        assert!(!job.within(&session, 4101, Deadline::TRASH_MS));
        assert!(!job.current(&session, u64::MAX));
    }
}
