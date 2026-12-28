//! Turns input into actions on the desktop, and what is known into frames.
#[path = "onboarding.rs"]
mod assistant;
use super::{
    INPUT_TIMER, NEWS, SESSION, VERIFY_TIMER,
    icons::{self, Icons, Source},
    keyboard,
    view::View,
    voice,
    win::*,
};
use legion_panel::{
    area, audio, brightness,
    canvas::legible,
    desktop::{self, Window},
    files::{
        Browser, Change, Changes, CopyProgress, CopyStage, Item, Listing, Location, NO_BIN,
        Operation, Preview, thousands,
    },
    input::{Action, Input, Press},
    keyboard::{self as kb, Cap},
    launch::{self, App, FavoriteEditor},
    maintenance::{self, Scan},
    media::{self, Command, Watch},
    mixer,
    neo::{self, Issue, Phase},
    neo_link,
    panel::{
        CONTROLS, Deadline, Effect, Guard, MUSIC, PAD_SETTING, Page, is_game_client,
        move_origin_last,
    },
    startup::{self, Startup},
    tasks::{Command as Task, Copying, Menu, Request, Target as Subject},
    tray,
    ui::*,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
    time::Duration,
};
use windows_sys::Win32::System::Power::{
    ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};

struct TileArea {
    work: [i32; 4],
    monitor: [i32; 4],
    zoomed: bool,
}

/// Keep fixed-size, minimized and borderless fullscreen windows out.
fn tile_area(hwnd: HWND) -> Option<TileArea> {
    // SAFETY: all handles are queried synchronously and may go stale.
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let zoomed = IsZoomed(hwnd) != 0;
        if style & WS_THICKFRAME == 0
            || (zoomed && style & WS_CAPTION != WS_CAPTION)
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
            || IsIconic(hwnd) != 0
        {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL), &mut info) == 0 {
            return None;
        }
        let r = info.rcWork;
        let m = info.rcMonitor;
        Some(TileArea {
            work: [r.left, r.top, r.right, r.bottom],
            monitor: [m.left, m.top, m.right, m.bottom],
            zoomed,
        })
    }
}

fn place_half(hwnd: HWND, side: desktop::Half, area: TileArea) -> bool {
    // A restore followed immediately by SetWindowPos races a foreign message
    // queue. Ask for the new restored bounds and state in one asynchronous
    // request. No wait, retry, input simulation or taskbar changes.
    unsafe {
        if area.zoomed {
            let Some([left, top, right, bottom]) = side.workspace(area.work, area.monitor) else {
                return false;
            };
            let mut placement = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..WINDOWPLACEMENT::default()
            };
            if GetWindowPlacement(hwnd, &mut placement) == 0
                || placement.showCmd != SW_SHOWMAXIMIZED as u32
            {
                return false;
            }
            placement.flags = WPF_ASYNCWINDOWPLACEMENT;
            placement.showCmd = SW_SHOWNORMAL as u32;
            placement.rcNormalPosition = RECT {
                left,
                top,
                right,
                bottom,
            };
            SetWindowPlacement(hwnd, &placement) != 0
        } else {
            let Some([x, y, width, height]) = side.bounds(area.work) else {
                return false;
            };
            SetWindowPos(
                hwnd,
                null_mut(),
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | SWP_NOOWNERZORDER,
            ) != 0
        }
    }
}

/// How long something has to be held on the pad to say so.
const HELD: u64 = 700;
/// Older than this, what was playing is not worth remembering.
const RECENT: u64 = 300_000;
/// The touch keyboard that has not come out by then is not going to.
const PATIENCE: u64 = 900;
const UNCHECKED: &str = "Comprueba el destino antes de volver a intentarlo.";
const CHOOSE_DESTINATION: &str = "Elige el destino en la otra pestaña y pulsa «Pegar aquí».";
const TOO_DEEP: &str = "Se alcanzó el límite de carpetas. Vuelve al nivel anterior.";
const NO_LIGHT: &str = "El brillo no se puede cambiar desde aquí. Prueba en «Pantalla».";
/// The last row of the settings.
const LEAVE: usize = CONTROLS - 1;
/// Readings of the brightness before giving it up on a page.
const LIGHT_TRIES: u8 = 3;

/// Asks Windows not to suspend while this thread works. The screen may go off.
struct Awake;
impl Awake {
    fn begin() -> Self {
        // SAFETY: only changes the flags of the calling thread.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self
    }
}
impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: as above, on the same thread.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

/// One slow call on its own thread. It loses its permission when the panel stops
/// being in front, when nobody waits for it and after a few seconds. A copy only
/// loses it when cancelled or when the flight app opens.
pub(super) struct Job<T> {
    cancel: Arc<AtomicBool>,
    receiver: Receiver<T>,
    pub(super) deadline: Deadline,
    limit: Option<u64>,
    /// When a batch last moved on: its limit counts from there.
    beat: Option<Arc<AtomicU64>>,
}

impl<T: Send + 'static> Job<T> {
    fn start(
        owner: HWND,
        session: usize,
        work: impl FnOnce(&dyn Fn() -> bool) -> T + Send + 'static,
    ) -> Option<Self> {
        Self::start_for(owner, session, Deadline::TIMEOUT_MS, work)
    }
    pub(super) fn start_for(
        owner: HWND,
        session: usize,
        limit: u64,
        work: impl FnOnce(&dyn Fn() -> bool) -> T + Send + 'static,
    ) -> Option<Self> {
        Self::start_beating(owner, session, limit, None, work)
    }
    fn start_beating(
        owner: HWND,
        session: usize,
        limit: u64,
        beat: Option<Arc<AtomicU64>>,
        work: impl FnOnce(&dyn Fn() -> bool) -> T + Send + 'static,
    ) -> Option<Self> {
        let owner = owner as isize;
        Self::spawn(session, Some(limit), beat, move |current| {
            work(&|| {
                current()
                    && desktop::allowed()
                    && unsafe {
                        GetForegroundWindow() as isize == owner && IsIconic(owner as HWND) == 0
                    }
                    && current()
            })
        })
    }
    /// Without a window, a session or a time limit, and keeping Windows awake.
    fn background(work: impl FnOnce(&dyn Fn() -> bool) -> T + Send + 'static) -> Option<Self> {
        Self::spawn(SESSION.id(), None, None, move |current| {
            let _awake = Awake::begin();
            // A cancellation can arrive while the process list is being read.
            work(&|| current() && desktop::allowed() && current())
        })
    }
    fn spawn(
        session: usize,
        limit: Option<u64>,
        beat: Option<Arc<AtomicU64>>,
        work: impl FnOnce(&dyn Fn() -> bool) -> T + Send + 'static,
    ) -> Option<Self> {
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let token = Arc::clone(&cancel);
        let deadline = Deadline {
            started: now(),
            session,
        };
        let beats = beat.clone();
        std::thread::Builder::new()
            .name("system-control".into())
            .spawn(move || {
                let current = || {
                    !token.load(Ordering::Acquire)
                        && limit.is_none_or(|limit| {
                            since(deadline, &beats).within(&SESSION, now(), limit)
                        })
                };
                let _ = sender.send(work(&current));
            })
            .ok()?;
        Some(Self {
            cancel,
            receiver,
            deadline,
            limit,
            beat,
        })
    }
    /// Some once it is over: its result, or None if it never came.
    pub(super) fn poll(&self) -> Option<Option<T>> {
        // A follow-up job (e.g. listing a folder after a rename) may have
        // started *after* this frame's timestamp. Sample the clock here so
        // its first poll cannot look like a backwards clock and cancel it.
        match self.receiver.try_recv() {
            Err(mpsc::TryRecvError::Empty)
                if self.limit.is_none_or(|limit| {
                    since(self.deadline, &self.beat).within(&SESSION, now(), limit)
                }) =>
            {
                None
            }
            result => Some(result.ok()),
        }
    }
}
fn since(mut deadline: Deadline, beat: &Option<Arc<AtomicU64>>) -> Deadline {
    if let Some(beat) = beat {
        deadline.started = beat.load(Ordering::Acquire);
    }
    deadline
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release)
    }
}

struct NeoQuery {
    id: u64,
    stop: Arc<AtomicBool>,
    job: Job<Result<String, Issue>>,
}

/// The copy at work and what it was asked to do.
struct Transfer {
    job: Job<Result<Change, &'static str>>,
    progress: Arc<CopyProgress>,
    operation: Operation,
}

/// Any other change of files at work.
type Underway = (Operation, Job<Result<Change, &'static str>>);

/// A press can supersede an automatic reading, never an unfinished change.
struct StartupJob {
    changing: bool,
    job: Job<Result<Startup, &'static str>>,
}

/// One optional, short read per settled cursor. The only possible output
/// is a count. Never retain a handle to an inactive volume.
struct FolderHint {
    at: usize,
    due: u64,
    job: Option<Job<Option<String>>>,
    attempted: bool,
}

/// What is said of one of those once it is done.
fn saved(operation: &Operation) -> String {
    let several = operation.steps().len() > 1;
    let n = thousands(operation.steps().len());
    match operation.kind() {
        Operation::Move(_) if several => format!("Se movieron {n} elementos."),
        Operation::Move(_) => "Elemento movido.".into(),
        Operation::Trash(_) if several => {
            format!("{n} elementos en la Papelera. Puedes deshacerlo desde Acciones.")
        }
        Operation::Trash(_) => "En la Papelera. Puedes deshacerlo desde Acciones.".into(),
        Operation::Rename(..) => "Nombre cambiado.".into(),
        Operation::Undo(t) if t.count() > 1 => "Cambios deshechos.".into(),
        Operation::Undo(_) => "Cambio deshecho.".into(),
        Operation::CreateText(_) => "Documento creado.".into(),
        Operation::CreateFolder(_) => "Carpeta creada.".into(),
        _ => "Cambios guardados.".into(),
    }
}

/// How a copy went, kept until there is a panel to say it on.
struct Finished {
    operation: Operation,
    folder: Location,
    result: Result<Change, &'static str>,
}

pub(super) struct Shell {
    hwnd: HWND,
    pub view: View,
    pub exit: bool,
    pub start_rehearsal: bool,
    pub keyboard_key: bool,
    pub welcome_requested: bool,
    assistant: Option<assistant::Assistant>,
    hotkey: bool,
    visible: bool,
    session: usize,
    w: i32,
    h: i32,
    s: State,
    guard: Guard,
    origin: Option<Window>,
    from_home: bool,
    pub return_home: bool,
    running: Vec<Window>,
    running_front: isize,
    next_tasks: u64,
    next_signals: u64,
    maintenance: Option<Job<Option<maintenance::Report>>>,
    meter: maintenance::windows::Meter,
    next_meter: u64,
    details: Option<Job<tray::Details>>,
    channels: Option<Job<mixer::Listing>>,
    adjusting: Option<Job<Option<mixer::Channel>>>,
    adjustments: mixer::Queue,
    next_details: u64,
    area: Option<Job<(area::Listing, usize)>>,
    area_after: u64,
    tray_host: Option<legion_panel::native_area::Host>,
    supervisor: Option<u32>,
    status: Option<Job<legion_panel::shell_policy::Report>>,
    startup: Option<StartupJob>,
    icon_action: Option<Job<bool>>,
    verify: Option<Window>,
    input: Input,
    slot: Option<usize>,
    held_since: Option<u64>,
    chord_held: bool,
    /// A press on the desktop behind that waits for its release.
    leaving: bool,
    icons: Icons,
    /// In the order of the catalog.
    sources: Vec<[Option<Source>; 2]>,
    /// The catalog that is being read.
    apps: Option<Receiver<Vec<App>>>,
    news: bool,
    music: Option<Watch>,
    player: Option<Job<bool>>,
    /// Waits for the one in progress.
    command: Option<Command>,
    light: Option<Job<Option<u8>>>,
    /// Asked for while a reading or another change was in progress.
    dimming: i32,
    /// What is in progress is a change, and not just a reading.
    changing: bool,
    light_tries: u8,
    next_light: u64,
    folder: Option<Job<(Option<Listing>, Option<Changes>)>>,
    hint: Option<FolderHint>,
    /// What tells that the folder on show has changed, and when it did: the
    /// first time since it was read, and the last one.
    changes: Option<Changes>,
    changed: Option<(u64, u64)>,
    /// The row of Files, for when it is no longer on show.
    file_at: usize,
    preview: Option<Job<Preview>>,
    copy: Option<Transfer>,
    finished: Option<Finished>,
    /// Where the last copy went and the name to land on, until it is reread.
    reread: Option<(Location, Option<(String, usize)>)>,
    change: Option<Underway>,
    /// The one that hiding the panel cut short, to say how far it got.
    stopped: Option<Underway>,
    confirm_after: u64,
    cursor: Option<(String, usize)>,
    opened: u64,
    closed: u64,
    launched: u64,
    expires: u64,
    /// When the touch keyboard was asked for, until it is known to be there.
    asked: Option<u64>,
    dictation: Option<voice::Session>,
    neo_mic: Option<voice::Session>,
    neo_voice: Option<Job<bool>>,
    neo_query: Option<NeoQuery>,
    neo_call: Option<voice::Conversation>,
    /// It was on the screen the last time that was looked at.
    out: bool,
    next_look: u64,
    next_scan: u64,
    next_check: u64,
    next_update: u64,
    next_second: u64,
    wheel_delta: i32,
}

impl Shell {
    pub fn new(hwnd: HWND, hotkey: bool) -> Self {
        // The rest is read once open.
        let catalog = launch::catalog(vec![]);
        let library = legion_panel::library::Library::load();
        let favorites = launch::load_favorites(&catalog);
        let prefs = load_preferences();
        let mut file_tabs = legion_panel::files::Tabs::default();
        file_tabs.split = prefs.start_split && !prefs.compact_files;
        Self {
            hwnd,
            view: View::new(hwnd),
            exit: false,
            start_rehearsal: false,
            keyboard_key: false,
            welcome_requested: false,
            assistant: None,
            hotkey,
            visible: false,
            session: SESSION.id(),
            w: 0,
            h: 0,
            sources: sources(&catalog),
            apps: None,
            s: State {
                filtered: library.items(&catalog, &favorites, "", false),
                favorites,
                library,
                catalog,
                prefs,
                file_tabs,
                ..State::default()
            },
            guard: Guard::default(),
            origin: None,
            from_home: false,
            return_home: false,
            running: Vec::new(),
            running_front: 0,
            next_tasks: 0,
            next_signals: 0,
            maintenance: None,
            meter: Default::default(),
            next_meter: 0,
            details: None,
            channels: None,
            adjusting: None,
            adjustments: mixer::Queue::default(),
            next_details: 0,
            area: None,
            area_after: 0,
            tray_host: None,
            supervisor: None,
            status: None,
            startup: None,
            icon_action: None,
            verify: None,
            input: Input::default(),
            slot: None,
            held_since: None,
            chord_held: true,
            leaving: false,
            icons: Icons::new(hwnd, NEWS),
            news: false,
            music: None,
            player: None,
            command: None,
            light: None,
            dimming: 0,
            changing: false,
            light_tries: 0,
            next_light: 0,
            folder: None,
            hint: None,
            preview: None,
            copy: None,
            finished: None,
            reread: None,
            change: None,
            stopped: None,
            changes: None,
            changed: None,
            file_at: 0,
            confirm_after: 0,
            cursor: None,
            opened: 0,
            closed: 0,
            launched: 0,
            expires: 0,
            asked: None,
            dictation: None,
            neo_mic: None,
            neo_voice: None,
            neo_query: None,
            neo_call: None,
            out: false,
            next_look: 0,
            next_scan: 0,
            next_check: 0,
            next_update: 0,
            next_second: 0,
            wheel_delta: 0,
        }
    }
    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn editing(&self) -> bool {
        self.s.nav.editing()
    }
    pub fn searching(&self) -> bool {
        matches!(self.s.nav.page(), Page::Library | Page::Name)
            || self.s.nav.page() == Page::Neo && self.s.board.is_some()
            || self.s.nav.page() == Page::Files && self.s.files.searchable()
    }
    pub fn active(&self) -> bool {
        self.visible
            && SESSION.valid(self.session)
            && unsafe {
                GetForegroundWindow() == self.hwnd
                    && IsWindowVisible(self.hwnd) != 0
                    && IsIconic(self.hwnd) == 0
            }
    }
    fn permitted(&mut self) -> bool {
        if self.exit || !desktop::allowed() {
            self.exit = true;
            self.hide();
            return false;
        }
        true
    }
    fn may_write(&self) -> bool {
        !self.exit && desktop::allowed() && self.active()
    }

    fn rearm_pad(&mut self) {
        self.input.rearm();
        (self.held_since, self.next_scan) = (None, 0);
    }
    fn reset_pad(&mut self) {
        self.input.reset();
        (self.slot, self.held_since, self.next_scan) = (None, None, 0);
    }
    /// One look, so that the first picture already counts on it.
    fn find_pad(&mut self) {
        self.s.pad = if self.s.prefs.no_pad {
            Pad::Off
        } else if read_pad(None).iter().any(Option::is_some) {
            Pad::Ready
        } else {
            Pad::Missing
        };
    }
    pub fn devices_changed(&mut self) {
        self.s.diagnostic = Default::default();
        self.rearm_pad();
        self.next_update = 0;
        self.next_details = 0;
    }

    /// True if there is something different to show.
    fn poll_status(&mut self) -> bool {
        self.next_update = now()
            + if self.s.prefs.lightweight
                && !matches!(
                    self.s.nav.page(),
                    Page::Tray | Page::Controls | Page::Music | Page::Mixer
                )
            {
                7500
            } else {
                3000
            };
        let s = &mut self.s;
        let new = (clock(), battery(), online(), audio::read());
        let old = (s.clock, s.battery, s.online, s.volume);
        (s.clock, s.battery, s.online, s.volume) = new;
        new != old
    }

    pub fn relayout(&mut self) {
        let Some(size) = self.view.place(self.hwnd, false) else {
            self.exit = true;
            return;
        };
        if size != (self.w, self.h) {
            (self.w, self.h) = size;
            self.rearm_pad();
        }
        self.s.palette = system_palette();
        if self.from_home
            && self.s.palette.is_none()
            && !self.s.prefs.solid
            && !self.view.has_desktop()
        {
            self.view.home_background(self.s.prefs.theme, None);
        }
        self.render();
    }

    fn refresh_windows(&mut self) {
        self.s.windows = desktop::list(self.hwnd as isize);
        if let Some(origin) = &self.origin {
            move_origin_last(&mut self.s.windows, |w| {
                w.hwnd == origin.hwnd && w.pid == origin.pid
            });
        }
        self.s.matches.clear();
        self.dress();
    }

    /// True if there are other applications than before.
    fn take_apps(&mut self) -> bool {
        let Some(apps) = &self.apps else { return false };
        // Only a live page can still refer to the old catalog. Hiding the
        // overlay discards its draft, even if navigation still names it.
        if self.visible
            && (self.editing()
                || matches!(self.s.nav.page(), Page::Game | Page::Matches | Page::Help))
        {
            return false;
        }
        let read = match apps.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            read => read.ok(),
        };
        self.apps = None;
        let read = read.map(|mut apps| {
            if self.s.rehearsal {
                launch::for_desktop(&mut apps);
            }
            apps
        });
        let Some(catalog) = read.filter(|new| *new != self.s.catalog) else {
            return false;
        };
        self.sources = sources(&catalog);
        let favorites = launch::load_favorites(&catalog);
        self.s.set_catalog(catalog, favorites);
        true
    }

    /// The shell worker runs in request order. Keep the queue short even when
    /// Start has hundreds of entries, and try the exe only after a failed lookup.
    fn request_apps(&mut self) {
        let s = &self.s;
        let mut request = |i: usize| {
            let Some(sources) = self.sources.get(i) else {
                return;
            };
            for source in sources.iter().flatten() {
                match self.icons.get(source) {
                    Some(found) if found.icon.is_none() => continue,
                    Some(_) => break,
                    None => {
                        self.icons.ask(source);
                        break;
                    }
                }
            }
        };
        if self.visible {
            let start = s.nav.start();
            match s.nav.page() {
                Page::Library | Page::Edit | Page::Replace | Page::Visibility => {
                    for i in start..s.items().min(start + s.nav.per_page()) {
                        if let Some(app) = s.app_at(i) {
                            request(app);
                        }
                    }
                }
                Page::Mixer => {
                    for channel in s.mixer.channels().iter().skip(start).take(s.nav.per_page()) {
                        if let Some(app) = channel.catalog_icon(&s.catalog) {
                            request(app);
                        }
                    }
                }
                Page::TrayIcons => {
                    if let area::Listing::Ready(entries) = &s.area {
                        for entry in entries.iter().skip(start).take(s.nav.per_page()) {
                            if let Some(app) = entry.catalog_icon(&s.catalog) {
                                request(app);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        for &app in &s.favorites {
            request(app);
        }
    }

    /// Names and icons as far as they are known. The missing ones are asked for.
    fn dress(&mut self) {
        self.request_apps();
        fn look(icons: &mut Icons, source: &Source) -> Look {
            icons.ask(source);
            icons.get(source).map_or_else(Look::default, |found| Look {
                name: found.name.as_deref().map_or("", stem).into(),
                icon: found.icon.clone(),
            })
        }
        let (icons, s) = (&mut self.icons, &mut self.s);
        let window = |w: &Window| {
            let (hwnd, pid) = (w.hwnd, w.pid);
            look(icons, &Source::Window { hwnd, pid })
        };
        s.looks = s.windows.iter().map(window).collect();
        let app = |sources: &[Option<Source>; 2]| {
            sources
                .iter()
                .flatten()
                .find_map(|source| icons.get(source)?.icon.clone())
        };
        s.icons = self.sources.iter().map(app).collect();
        if !self.visible {
            return;
        }
        let Some(playing) = s.song.take().map(|song| song.playing) else {
            return;
        };
        let known = &playing.app;
        let source = Source::Item(format!(r"shell:AppsFolder\{known}"));
        let mut player = look(icons, &source);
        if player.icon.is_none()
            && let Some(i) = s
                .windows
                .iter()
                .position(|w| w.exe.eq_ignore_ascii_case(known))
        {
            player = s.looks[i].clone();
        }
        if !legible(&player.name) {
            player.name = player_name(known).into();
        }
        s.song = Some(Song::new(playing, player));
    }

    /// An icon or the music has something new. It waits for the islands to stop,
    /// because a whole new picture in the middle of a move would be noticed.
    pub fn news(&mut self) {
        self.news |= self.icons.poll();
        if let Some(watch) = &mut self.music
            && watch.poll()
        {
            // The same player keeps its name and icon until they are asked again.
            let old = self.s.song.as_ref();
            let song = watch.now().map(|playing| {
                let same = old.filter(|old| old.playing.app == playing.app);
                let player = same.map_or_else(Look::default, |old| old.player.clone());
                Song::new(playing.clone(), player)
            });
            self.s.set_song(song);
            self.news = true;
        }
    }

    pub fn home_state(&self) -> &State {
        &self.s
    }

    pub fn pins(&self) -> Vec<(usize, std::rc::Rc<legion_panel::canvas::Image>)> {
        self.s
            .favorites
            .iter()
            .take(3)
            .filter_map(|&i| self.s.icons.get(i)?.clone().map(|icon| (i, icon)))
            .collect()
    }

    // Both the standalone bar and the rehearsal can be visible before
    // Windows returns Start's catalog. Defer updates during gestures.
    pub fn refresh_pins(&mut self, strip: Option<&legion_panel::dock::Strip>) -> bool {
        if self.visible {
            return false;
        }
        let before = self.icons.signals;
        let mut changed = self.take_apps() | std::mem::take(&mut self.news);
        if self.icons.poll() || changed {
            self.dress();
            changed = true;
        }
        changed |= self.icons.signals != before;
        let Some(strip) = strip else {
            return changed;
        };
        let time = now();
        if time >= self.next_signals {
            self.icons.ask(&Source::Signals);
            self.next_signals = time + if self.s.prefs.lightweight { 7500 } else { 3000 };
        }
        if !self.s.rehearsal {
            return changed;
        }
        if time >= self.next_tasks {
            self.icons.ask(&Source::Running);
            self.next_tasks = time + if self.s.prefs.lightweight { 3000 } else { 1500 };
        }
        let front = unsafe { GetForegroundWindow() } as isize;
        if let Some(mut tasks) = self.icons.take_running() {
            // A narrow or rotated bar may hide the pins. Keep those apps
            // eligible as running shortcuts when no pin can reach them.
            let pinned: Vec<_> = strip
                .pins
                .iter()
                .filter_map(|&id| Some(self.s.catalog.get(id)?.exe.clone()))
                .collect();
            tasks.retain(|w| !self.game_window(w));
            self.s.home_open = legion_panel::home::usage(&self.s, &tasks);
            let next = legion_panel::running::ordered_for_foreground(
                &self.running,
                tasks,
                &pinned,
                3,
                front,
            );
            let key = |w: &Window| (w.hwnd, w.pid);
            changed |= self.running.iter().map(key).ne(next.iter().map(key));
            self.running = next;
            self.icons.keep_tasks(&self.running);
            for w in &self.running {
                let (hwnd, pid) = key(w);
                self.icons.ask(&Source::Task { hwnd, pid });
            }
        }
        self.update_front() || changed
    }

    pub fn update_front(&mut self) -> bool {
        let front = unsafe { GetForegroundWindow() } as isize;
        std::mem::replace(&mut self.running_front, front) != front
    }

    pub fn running_items(
        &self,
    ) -> impl Iterator<Item = (String, legion_panel::dock::Running)> + '_ {
        self.running.iter().enumerate().map(|(index, w)| {
            let (hwnd, pid) = (w.hwnd, w.pid);
            let icon = self
                .icons
                .get(&Source::Task { hwnd, pid })
                .and_then(|f| f.icon.clone());
            let name = self
                .s
                .catalog
                .iter()
                .find(|app| app.exe.eq_ignore_ascii_case(&w.exe))
                .map_or_else(|| stem(&w.exe), |app| app.name.as_str());
            let mut label = name.to_string();
            let favorite = self.s.favorites.iter().take(3).copied().find(|&id| {
                self.s.icons.get(id).is_some_and(Option::is_some)
                    && self.s.catalog.get(id).is_some_and(|app| {
                        !app.exe.is_empty() && app.exe.eq_ignore_ascii_case(&w.exe)
                    })
            });
            if self
                .running
                .iter()
                .filter(|other| other.exe.eq_ignore_ascii_case(&w.exe))
                .count()
                > 1
            {
                let ordinal = self.running[..=index]
                    .iter()
                    .filter(|other| other.exe.eq_ignore_ascii_case(&w.exe))
                    .count();
                label.push_str(&format!(" · {ordinal}"));
            }
            (
                label,
                legion_panel::dock::Running {
                    icon,
                    active: self.running_front == hwnd,
                    favorite,
                },
            )
        })
    }

    pub fn forget_tasks(&mut self) {
        self.s.home_open = [false; 4];
        self.running.clear();
        self.running_front = 0;
        self.icons.forget_windows();
        self.ask_again();
    }

    /// Retiring the worker also drops unfinished icon requests. Reissue them
    /// on the first idle dock tick, even if Start returns no changes.
    fn ask_again(&mut self) {
        (self.next_signals, self.next_tasks) = (0, 0);
        self.news = self.dock_enabled();
    }

    pub fn signals(&self) -> tray::Signals {
        self.icons.signals
    }

    pub(super) fn game_window(&self, w: &Window) -> bool {
        is_game_client(&w.exe)
            || self
                .s
                .catalog
                .iter()
                .any(|a| a.game && a.exe.eq_ignore_ascii_case(&w.exe))
    }

    fn focus_shortcut(&mut self, w: &Window, front: HWND) -> bool {
        if self.game_window(w) || !super::available_session() {
            return false;
        }
        if desktop::is_foreground(w) {
            return true;
        }
        let current = || {
            super::available_session()
                && unsafe { GetForegroundWindow() == front }
                && desktop::allowed()
        };
        if !desktop::activate(w, current) {
            return false;
        }
        self.verify = Some(Window {
            title: String::new(),
            ..w.clone()
        });
        unsafe {
            SetTimer(self.hwnd, VERIFY_TIMER, 300, None);
        }
        true
    }
    pub fn shortcut(
        &mut self,
        action: legion_panel::dock::Shortcut,
        home: Option<&mut super::home::Home>,
    ) {
        use legion_panel::dock::Shortcut;
        match action {
            Shortcut::Open(page) => self.open_at(Some(page), home),
            Shortcut::Search => {
                self.open_at(Some(Page::Library), home);
                if self.active() && self.s.nav.page() == Page::Library {
                    self.typing(true);
                    self.render();
                }
            }
            Shortcut::Keyboard => (), // Owned by the non-activating window.
            Shortcut::Running(index) => {
                if self.s.rehearsal
                    && !self.visible
                    && self.permitted()
                    && let Some(w) = self.running.get(index).cloned()
                {
                    // A stale task never launches a replacement or activates
                    // the next app occupying the same slot.
                    self.focus_shortcut(&w, unsafe { GetForegroundWindow() });
                    self.next_tasks = 0;
                }
            }
            Shortcut::Favorite(i) => {
                let Some(app) = self.s.catalog.get(i).cloned() else {
                    return;
                };
                if !self.s.favorites.contains(&i) || self.visible || !self.permitted() {
                    return;
                }
                // Go directly to a single existing window without showing a flash
                // of the panel. Disambiguation and game confirmation use the full UI.
                let front = unsafe { GetForegroundWindow() };
                let still_here = || unsafe { GetForegroundWindow() == front } && desktop::allowed();
                if !app.game && !app.exe.is_empty() {
                    let found: Vec<_> = desktop::running()
                        .into_iter()
                        .filter(|w| w.exe.eq_ignore_ascii_case(&app.exe))
                        .collect();
                    if let [w] = found.as_slice()
                        && self.focus_shortcut(w, front)
                    {
                        return;
                    }
                }
                if !still_here() {
                    return;
                }
                self.open_at(Some(Page::Apps), home);
                if !self.active() {
                    return;
                }
                // Catalog updates may reorder favorites while the panel opens.
                if let Some((position, &index)) = self
                    .s
                    .favorites
                    .iter()
                    .enumerate()
                    .find(|&(_, &j)| self.s.catalog[j] == app)
                {
                    self.s.nav.select(position);
                    self.run_app(index, false);
                    self.render();
                } else {
                    self.tell("Los favoritos han cambiado. Elige la aplicación.");
                    self.render();
                }
            }
            Shortcut::Fold | Shortcut::Home => (),
        }
    }

    pub fn dock_enabled(&self) -> bool {
        self.s.prefs.dock
    }
    pub fn take_tray_alert(&mut self, allowed: bool) -> Option<String> {
        let reader = self.tray_host.as_ref()?.reader()?;
        let source = reader.take_alert()?;
        if !allowed || !desktop::allowed() {
            return None;
        }
        let message = format!("Nuevo aviso de {source}");
        if !self.visible {
            return Some(message);
        }
        if self.active()
            && self.s.notice.is_empty()
            && !self.s.work.busy
            && matches!(
                self.s.nav.page(),
                Page::Tray | Page::TrayIcons | Page::Library | Page::Windows
            )
        {
            self.tell(&message);
            self.render();
        }
        None
    }
    pub fn pad_enabled(&self) -> bool {
        !self.s.prefs.no_pad
    }
    pub fn rehearsing(&self) -> bool {
        self.s.rehearsal
    }
    pub fn show_home(&mut self, home: &mut super::home::Home) {
        if !self.permitted() || self.s.work.busy {
            return;
        }
        if !self.exit && super::available_session() {
            home.summon();
        }
        if self.visible {
            self.hide();
        }
    }
    pub fn dock_reserved(&self) -> bool {
        self.s.prefs.reserved
    }
    pub fn dock_label(&self, index: usize) -> Option<String> {
        self.s.catalog.get(index).map(|app| app.name.clone())
    }
    pub fn dock_failed(&mut self) {
        if self.s.rehearsal {
            // Return to the supervisor if both the reserved and the
            // floating bar failed. A hidden panel is not a desktop.
            self.exit = true;
            return;
        }
        self.s.prefs.dock = false;
        self.tell("Barra no disponible. El panel sigue funcionando con su atajo.");
    }
    pub fn open(&mut self) {
        self.open_at(None, None);
    }
    pub fn open_desktop(&mut self, guardian: &legion_panel::rescue::windows::Guardian) {
        self.s.rehearsal = true;
        self.supervisor = Some(guardian.pid());
        self.tray_host = legion_panel::native_area::Host::start(guardian, self.hwnd as isize);
        self.s.own_tray = self.tray_host.is_some();
        launch::for_desktop(&mut self.s.catalog);
        self.s.filtered = self
            .s
            .library
            .items(&self.s.catalog, &self.s.favorites, "", false);
        self.sources = sources(&self.s.catalog);
        self.s.prefs.dock = true;
        // Only Explorer hands out places for bars.
        self.s.prefs.reserved &= explorer();
        // Without the mark Explorer takes the panel for a full screen
        // application, and raises its taskbar each time that it closes.
        unsafe { SetPropW(self.hwnd, w!("NonRudeHWND"), 1 as HANDLE) };
        // The desktop is the first page. Populate the dock without opening
        // an overlay, taking a screenshot or stealing its input focus.
        self.dress();
        self.icons.settle(Duration::from_millis(40));
        self.dress();
        self.apps = icons::applications();
    }
    pub fn open_at(&mut self, page: Option<Page>, home: Option<&mut super::home::Home>) {
        if self.active() || !self.permitted() {
            return;
        }
        let was_visible = self.visible;
        self.hide();
        if was_visible {
            // Out of the screen before it is copied.
            unsafe { DwmFlush() };
        }
        self.session = SESSION.id();
        let source = unsafe { GetForegroundWindow() };
        self.from_home = self.s.rehearsal
            && !source.is_null()
            && unsafe {
                let mut pid = 0;
                GetWindowThreadProcessId(source, &mut pid);
                pid == std::process::id()
            };
        self.origin = desktop::foreground();
        if now().saturating_sub(self.closed) > RECENT {
            self.s.song = None;
        }
        self.refresh_windows();
        self.s.nav.reopen();
        if let Some(page) = page {
            self.s.nav.tab(page.tab());
            self.s.nav.select(0);
            if page == Page::Actions {
                // How to leave, that hangs from its row in the settings.
                self.s.nav.tab(Page::Controls.tab());
                self.s.nav.select(LEAVE);
                self.control(LEAVE);
            } else if page == Page::Neo {
                self.open_neo();
            } else if page == Page::Files {
                self.files(None);
            } else if page == Page::Library {
                self.s.nav.select(self.s.favorites.len());
                self.s.search("");
            } else if page == Page::Tray {
                self.s.nav.push(Page::Tray);
            }
            if self.from_home {
                self.s.nav.from_home_shortcut();
            }
        } else if self.s.windows.is_empty() {
            self.s.nav.tab(1)
        }
        // Some may have been installed or removed since the last time.
        self.take_apps();
        self.apps = self.apps.take().or_else(icons::applications);
        self.s.palette = system_palette();
        let desktop = !self.s.prefs.solid && self.s.palette.is_none();
        let Some(size) = self.view.place(source, desktop && !self.from_home) else {
            self.exit = true;
            return;
        };
        (self.w, self.h) = size;
        if desktop && self.from_home {
            let frame = home.and_then(|h| h.artwork(source, size));
            self.view.home_background(self.s.prefs.theme, frame);
        }
        self.visible = true;
        self.chord_held = true;
        self.next_check = now() + 400;
        self.poll_status();
        self.find_pad();
        if std::mem::take(&mut self.welcome_requested) {
            self.start_assistant();
        }
        if !self.hotkey {
            self.tell("Atajo ocupado. Abre el panel desde su acceso directo.");
        } else if let Some(window) = self.verify.take()
            && !desktop::is_foreground(&window)
        {
            self.tell("No se pudo confirmar el cambio. Usa Win + Tab si hace falta.");
        }
        // Icons seen before are back at once. New ones can come later.
        self.icons.settle(Duration::from_millis(40));
        self.dress();
        self.news = false;
        self.poll_copy();
        self.render();
        // Window enumeration can take time. Do not steal focus from
        // another app if the user moved on while the panel was loading.
        if !self.permitted() {
            return;
        }
        let session = self.session;
        if !SESSION.valid(session) || unsafe { GetForegroundWindow() } != source {
            self.hide();
            return;
        }
        self.view.reveal(source, || SESSION.valid(session));
        if unsafe { SetTimer(self.hwnd, INPUT_TIMER, 16, None) } == 0 {
            self.exit = true
        }
        if !self.active() {
            self.hide();
            // The desktop shortcut remains the recovery path.
            if !self.hotkey {
                self.exit = true;
            }
            return;
        }
        // Only now, in front, is it allowed to.
        if self.s.files.loading {
            self.read_folder(None);
        }
        self.opened = now();
        self.look_for_keyboard(self.opened);
        let owner = self.hwnd as isize;
        self.music = Watch::start(
            // SAFETY: posting passes no pointers; a stale handle only fails.
            move || unsafe {
                PostMessageW(owner as HWND, NEWS, 0, 0);
            },
            move || SESSION.valid(session),
        );
    }

    /// Before leaving. Windows forgets that the keyboard has to go if another
    /// window comes forward meanwhile, so this waits for it. That is an instant
    /// while messages are attended, and a fifth of a second otherwise. If it was
    /// still on its way nothing tells when it is done, but it takes the same.
    fn cancel_jobs(&mut self) {
        self.clear_neo();
        self.clear_hint();
        self.clear_tray();
        (self.light, self.player, self.command) = (None, None, None);
        (self.dimming, self.changing) = (0, false);
        (self.light_tries, self.next_light) = (0, 0);
        let (began, typing) = (now(), self.s.typing && self.s.board.is_none());
        self.typing(false);
        let mut msg = MSG::default();
        while typing && now() < began + 400 && (now() < began + 60 || keyboard::shown()) {
            match next(&mut msg, true) {
                Some(true) => dispatch(&msg),
                Some(false) => std::thread::sleep(Duration::from_millis(4)),
                // Closed from outside: the main loop will not see that message.
                None => {
                    self.exit = true;
                    break;
                }
            }
        }
    }
    pub fn hide(&mut self) {
        self.assistant = None;
        self.leave_maintenance();
        self.s.discard_settings();
        if self.visible {
            SESSION.invalidate();
            self.closed = now();
        }
        self.cancel_jobs();
        self.status = None;
        self.startup = None;
        self.music = None;
        self.preview = None;
        // Only leaving the program ends a copy, with the same grace.
        if self.exit
            && let Some(transfer) = self.copy.take()
        {
            transfer.job.cancel.store(true, Ordering::Release);
            let _ = transfer
                .job
                .receiver
                .recv_timeout(Duration::from_millis(500));
            self.s.copy = None;
        }
        if let Some((operation, job)) = self.change.take() {
            job.cancel.store(true, Ordering::Release);
            // Give CopyFileEx a chance to remove its incomplete destination
            // before Windows tears down the process on an external close.
            if self.exit {
                let _ = job.receiver.recv_timeout(Duration::from_millis(500));
            } else {
                // Its selection ends here: by the time it is told, the one on
                // show may be another.
                if matches!(operation.kind(), Operation::Trash(_)) {
                    self.s.files.end_selection();
                }
                self.stopped = Some((operation, job));
            }
        }
        self.leave_files();
        self.visible = false;
        unsafe {
            KillTimer(self.hwnd, INPUT_TIMER);
            KillTimer(self.hwnd, VERIFY_TIMER);
            ShowWindow(self.hwnd, SW_HIDE);
        }
        self.view.clear();
        // The bar comes back with what it knew, and asks for the rest at once.
        self.icons.retire();
        if self.s.prefs.lightweight {
            self.trim_images();
        }
        if self.s.volume.is_some() {
            self.icons.signals.sound = self.s.volume;
        }
        self.ask_again();
        (self.leaving, self.out) = (false, false);
        self.origin = None;
        self.from_home = false;
        self.guard = Guard::default();
        let s = &mut self.s;
        s.game = None;
        s.draft = None;
        s.file_icons.clear();
        s.editor = FavoriteEditor::default();
        s.volume = None;
        s.windows.clear();
        s.looks.clear();
        s.matches.clear();
        s.query.clear();
        s.filtered = s.library.items(&s.catalog, &s.favorites, "", false);
        s.notice.clear();
        self.reset_pad();
        self.wheel_delta = 0;
    }

    fn transfer(&mut self, w: Window) {
        if !self.permitted() || !self.active() {
            return;
        }
        if !desktop::valid(&w) {
            self.stale();
            return;
        }
        self.cancel_jobs();
        let requested = desktop::activate(&w, || self.active());
        if !self.permitted() {
            return;
        }
        if !requested && self.active() {
            self.tell("Windows no dio acceso. Usa Win + Tab o sal del panel.");
            self.render();
            return;
        }
        self.hide();
        self.verify = Some(Window {
            title: String::new(),
            ..w
        });
        unsafe {
            SetTimer(self.hwnd, VERIFY_TIMER, 300, None);
        }
    }
    pub fn verify(&mut self) {
        unsafe {
            KillTimer(self.hwnd, VERIFY_TIMER);
        }
        if let Some(w) = &self.verify
            && desktop::is_foreground(w)
        {
            self.verify = None
        }
    }
    pub fn back_to_origin(&mut self) {
        if !self.active() || !self.permitted() {
            return;
        }
        if self.from_home {
            // Complete the hand-off in the message loop with Home available.
            self.return_home = true;
            return;
        }
        if let Some(w) = self.origin.clone().filter(desktop::valid) {
            self.transfer(w);
            // Back must always provide a way out if Windows denies foreground.
            if self.visible {
                self.hide();
            }
        } else {
            self.hide()
        }
    }
    fn stale(&mut self) {
        self.refresh_windows();
        self.s.nav.reopen();
        self.tell("Esa ventana ya no está disponible. Lista actualizada.");
        self.render()
    }
    fn tell(&mut self, s: &str) {
        self.s.notice = s.into();
        self.expires = now() + 3700;
    }

    fn sound(&mut self, by: Option<i8>) {
        if self.assistant.is_some()
            || self.s.board.is_some()
            || !matches!(self.s.nav.page(), Page::Music | Page::Controls | Page::Tray)
            || !self.view.card_ready()
        {
            return;
        }
        let permitted = || self.assistant.is_none() && self.may_write();
        self.s.volume = match by {
            Some(by) => audio::step(by, permitted),
            None => audio::toggle(permitted),
        };
        if self.s.volume.is_none() {
            self.tell("Sin salida de sonido. Elige una en «Sonido».")
        }
    }

    /// Shows the new level at once. The changes that come meanwhile go together.
    fn dim(&mut self, by: i32) {
        if let Some(level) = self.s.brightness.map(i32::from) {
            let goal = (level + by).clamp(0, 100);
            self.dimming += goal - level;
            self.s.brightness = Some(goal as u8);
        } else {
            // Not known yet. It counts from the level that comes.
            self.dimming = (self.dimming + by).clamp(-100, 100);
        }
        self.send_light();
    }
    /// The pages with the level read it once in front. Windows can take its time
    /// to answer, or still be busy with the reading of a moment ago.
    fn watch_light(&mut self, time: u64) {
        if !matches!(self.s.nav.page(), Page::Controls | Page::Tray) {
            (self.light_tries, self.next_light) = (0, 0);
        } else if self.light.is_none() && self.light_tries < LIGHT_TRIES && time >= self.next_light
        {
            self.light_tries += 1;
            self.next_light = time + 1000;
            self.send_light();
        }
    }
    /// Without a change it only reads the level.
    fn send_light(&mut self) {
        if self.light.is_none() {
            let by = std::mem::take(&mut self.dimming) as i8;
            self.changing = by != 0;
            self.light = Job::start(self.hwnd, self.session, move |permitted| {
                brightness::change(by, permitted)
            });
        }
    }

    fn play(&mut self, command: Command) {
        let Some(song) = &self.s.song else { return };
        let controls = song.playing.controls;
        let possible = match command {
            Command::Toggle => controls.play_pause,
            Command::Next => controls.next,
            Command::Previous => controls.previous,
        };
        if !possible {
            self.tell("Este reproductor no lo permite ahora.");
        } else if self.player.is_some() {
            self.command = Some(command);
        } else {
            self.player = Job::start(self.hwnd, self.session, move |permitted| {
                media::send(command, permitted)
            });
        }
    }

    /// The folder on show can change from outside. It is read again once that
    /// settles, and every two seconds if it does not. A copy of the panel tells
    /// when it ends, and what it is writing meanwhile is of no use to anyone.
    fn clear_hint(&mut self) {
        self.s.folder_hint = None;
        self.hint = None;
    }

    fn plan_hint(&mut self) {
        if self.s.prefs.lightweight
            || !self.s.prefs.folder_hints
            || !self.s.file_window()
            || self.s.pad != Pad::Ready
            || self.s.files.loading
            || self.folder.is_some()
            || self.s.files.selecting()
            || self.s.copy.is_some()
            || self.s.work.busy
            || !self.s.files.query.is_empty()
            || self.s.files.home()
        {
            self.clear_hint();
            return;
        }
        let at = self.s.nav.selected();
        if self.hint.as_ref().is_none_or(|h| h.at != at) {
            self.clear_hint();
            if self.s.files.at(at).is_some_and(|e| e.directory) {
                self.hint = Some(FolderHint {
                    at,
                    due: now() + 320,
                    job: None,
                    attempted: false,
                });
            }
        }
    }

    fn poll_hint(&mut self, time: u64) -> bool {
        let Some(hint) = self.hint.as_mut() else {
            return false;
        };
        if self.changed.is_some() || self.folder.is_some() || hint.at != self.s.nav.selected() {
            self.clear_hint();
            return false;
        }
        if !hint.attempted && time >= hint.due && !self.view.moving() {
            hint.attempted = true;
            if let Some(candidate) = self.s.files.hint_candidate(hint.at) {
                hint.job = Job::start_for(self.hwnd, self.session, 700, move |permitted| {
                    candidate.folder_hint(permitted)
                });
            }
        }
        if let Some(result) = hint.job.as_ref().and_then(Job::poll) {
            hint.job = None;
            if let Some(text) = result.flatten() {
                self.s.folder_hint = Some((hint.at, text));
                return true;
            }
        }
        false
    }

    fn follow_folder(&mut self) {
        let time = now();
        if self.changes.as_ref().is_some_and(Changes::any) {
            let first = self.changed.map_or(time, |(first, _)| first);
            self.changed = Some((first, time));
        }
        let settled = |(first, last)| time >= last + 400 || time >= first + 2000;
        if (self.changed.is_some_and(settled) || self.changes.as_ref().is_some_and(Changes::renew))
            && self.s.nav.page() == Page::Files
            && !self.s.files.loading
            && self.folder.is_none()
            && !self.s.typing
            && !self.s.work.busy
            && !matches!(&self.s.copy, Some(copy) if copy.destination.same_folder(&self.s.files.location))
        {
            // A notification is an open handle. Drop it before the worker
            // checks whether the directory still exists.
            self.changes = None;
            self.folder = self.start_reading();
            self.changed = self.folder.is_none().then_some((time, time));
        }
    }

    fn replace_listing(&mut self, listing: Listing) {
        // Even a new file under the old name can draw identically. An
        // empty watchdog renewal, however, has no entries to retarget.
        if !listing.entries.is_empty() || !self.s.files.list.entries.is_empty() {
            self.view.invalidate_commands();
            self.rearm_pad();
        }
        let at = self.s.nav.selected();
        self.s.nav.select(self.s.files.refresh(listing, at));
    }

    fn finish_jobs(&mut self) -> bool {
        self.follow_folder();
        let change = self.change.as_ref().and_then(|(_, job)| job.poll());
        let completed = change.is_some() | self.poll_copy();
        if let Some(result) = change
            && let Some((operation, _)) = self.change.take()
        {
            self.s.work.busy = false;
            let deleted = matches!(operation.kind(), Operation::Trash(_));
            let unknown = if deleted {
                "Comprueba la Papelera antes de volver a intentarlo."
            } else {
                UNCHECKED
            };
            let mut beside = match self.s.work.menu.as_ref().map(|menu| &menu.target) {
                Some(&Subject::Entry(_, at)) if deleted => self.s.files.beside(at),
                _ => None,
            };
            self.leave_actions();
            // Back on the list, the cursor is where it was left.
            if deleted && self.s.files.selecting() {
                beside = self.s.files.beside_marked(self.s.nav.selected());
            }
            match result {
                Some(Ok(Change {
                    name,
                    undo,
                    stop: None,
                })) => {
                    self.s.work.undo = undo;
                    if matches!(operation.kind(), Operation::Move(_)) {
                        self.s.work.transfer = None;
                    }
                    self.s.files.end_selection();
                    self.tell(&saved(&operation));
                    self.read_folder(Some((beside.unwrap_or(name), 0)));
                }
                Some(Ok(Change {
                    name,
                    undo,
                    stop: Some(stop),
                })) => {
                    // It would hide that the rest can be undone.
                    if stop.done > 0 {
                        self.s.files.end_selection();
                    }
                    self.s.keep_partial(&operation, undo, stop.done);
                    self.tell(&stop.notice);
                    self.read_folder((!name.is_empty()).then_some((name, 0)));
                }
                other => {
                    // Some of a batch undoing may be back already: its
                    // receipt would fail at the first of those for good.
                    if other.is_none() && matches!(&operation, Operation::Undo(t) if t.count() > 1)
                    {
                        self.s.work.undo = None;
                    }
                    self.tell(other.and_then(Result::err).unwrap_or(unknown));
                    self.read_folder(None);
                }
            }
        }
        let interrupted = self.visible && self.report_stopped();
        // Said on a tick, not while opening: a shortcut that hides the panel
        // at once would swallow it.
        let reported = self.report_copy() | self.reread_copy();
        let light = self.light.as_ref().and_then(Job::poll);
        let player = self.player.as_ref().and_then(Job::poll);
        let listing = self
            .folder
            .as_ref()
            .filter(|_| self.s.nav.page() == Page::Files)
            // Nothing moves on its own under a finger.
            .filter(|_| self.s.files.loading || unsafe { GetCapture() }.is_null())
            .and_then(Job::poll);
        let preview = self.preview.as_ref().and_then(Job::poll);
        let status = self.status.as_ref().and_then(Job::poll);
        if let Some(result) = status {
            self.status = None;
            if self.s.nav.page() == Page::DesktopStatus {
                self.s.finish_reading(
                    result.unwrap_or(legion_panel::shell_policy::Report::Unavailable),
                    clock(),
                );
            }
        }
        let startup = self.startup.as_ref().and_then(|pending| pending.job.poll());
        if let Some(result) = startup {
            let changing = self.startup.take().is_some_and(|pending| pending.changing);
            match result.unwrap_or(Err(startup::UNREAD)) {
                Ok(startup) => self.s.startup = startup,
                Err(why) => {
                    // What was on show may no longer be so.
                    self.s.startup = Startup::Unknown;
                    if changing || self.s.nav.page() == Page::DesktopStatus {
                        self.tell(why);
                    }
                }
            }
        }
        let any = completed
            || interrupted
            || reported
            || startup.is_some()
            || status.is_some()
            || preview.is_some()
            || listing.is_some()
            || light.is_some()
            || player.is_some();
        if let Some(result) = preview {
            self.preview = None;
            if self.s.nav.page() == Page::Preview {
                // What never answered keeps the rest of its facts.
                let lost = match self.s.work.preview {
                    Preview::Fact(_) => Preview::Info,
                    _ => Preview::Unavailable,
                };
                self.s.work.preview = result.unwrap_or(lost);
            }
        }
        if let Some(result) = listing {
            self.clear_hint();
            self.folder = None;
            let (listing, changes) = result.unwrap_or_default();
            let at = self.s.nav.selected();
            if self.s.files.loading {
                let at = self.s.files.finish(listing, self.cursor.take());
                self.s.nav.select(at);
                self.rearm_pad();
                self.changes = changes;
            } else if let Some(listing) = listing {
                self.replace_listing(listing);
                self.changes = changes;
            } else {
                // The folder is gone, or slow. Either way it has to be seen.
                self.read_folder(self.s.files.at(at).map(|entry| (entry.label(), at)));
            }
        }
        if let Some(result) = light {
            self.light = None;
            let asked = std::mem::take(&mut self.changing) || self.dimming != 0;
            if let Some(level) = result.flatten() {
                self.light_tries = LIGHT_TRIES;
                let goal = i32::from(level) + self.dimming;
                self.s.brightness = Some(goal.clamp(0, 100) as u8);
                if self.dimming != 0 {
                    self.send_light();
                }
            } else {
                self.dimming = 0;
                // A reading fails in silence: nobody asked for it.
                if asked {
                    self.tell(NO_LIGHT)
                }
                if asked || self.light_tries >= LIGHT_TRIES {
                    self.s.brightness = None;
                }
            }
        }
        if let Some(result) = player {
            self.player = None;
            if result != Some(true) {
                self.tell("El reproductor no respondió.")
            }
            if let Some(watch) = &self.music {
                watch.nudge();
            }
            if let Some(command) = self.command.take() {
                self.play(command)
            }
        }
        any
    }

    fn report_stopped(&mut self) -> bool {
        // Not Job::poll: hiding ended its session, and it may still be at work.
        let result = match self
            .stopped
            .as_ref()
            .map(|(_, job)| job.receiver.try_recv())
        {
            None | Some(Err(mpsc::TryRecvError::Empty)) => return false,
            Some(result) => result.unwrap_or(Err(UNCHECKED)),
        };
        let Some((operation, _)) = self.stopped.take() else {
            return false;
        };
        match result {
            Ok(Change { undo, stop, .. }) => {
                let done = stop.as_ref().map_or(1, |stop| stop.done);
                self.s.keep_partial(&operation, undo, done);
                self.tell(&stop.map_or_else(|| saved(&operation), |stop| stop.notice));
            }
            Err(why) => self.tell(why),
        }
        true
    }

    /// Takes what the copy has to say, on screen or not. True if it changed.
    pub fn poll_copy(&mut self) -> bool {
        let Some(transfer) = &self.copy else {
            return false;
        };
        let Some(result) = transfer.job.poll() else {
            let next = (transfer.progress.current(), transfer.progress.at());
            let going = self.s.copy.as_mut();
            return going
                .filter(|copy| copy.stage != CopyStage::Cancelling)
                .is_some_and(|copy| {
                    let before = (copy.stage, copy.at);
                    (copy.stage, copy.at) = next;
                    before != next
                });
        };
        if let (Some(transfer), Some(copy)) = (self.copy.take(), self.s.copy.take()) {
            self.finished = Some(Finished {
                operation: transfer.operation,
                folder: copy.destination,
                result: result.unwrap_or(Err(UNCHECKED)),
            });
        }
        true
    }

    /// Says how the last copy went.
    fn report_copy(&mut self) -> bool {
        if !self.visible {
            return false;
        }
        let Some(done) = self.finished.take() else {
            return false;
        };
        if self.s.nav.page() == Page::Confirm
            && self.s.work.request.is_none()
            && self.s.copy.is_none()
        {
            self.leave_actions();
        }
        let copied = matches!(done.operation.kind(), Operation::Copy(_));
        let extracted = matches!(done.operation, Operation::Extract(..));
        let n = done.operation.steps().len();
        let name = match done.result {
            Ok(Change {
                name, stop: None, ..
            }) => {
                if n > 1 {
                    self.tell(&format!("Se copiaron {} elementos.", thousands(n)));
                } else {
                    self.tell(if copied {
                        "Copia completada."
                    } else if extracted {
                        "Extracción completada."
                    } else {
                        "Duplicado creado."
                    });
                }
                self.s.work.undo = None;
                Some((name, 0))
            }
            Ok(Change {
                name,
                stop: Some(stop),
                ..
            }) => {
                self.tell(&stop.notice);
                if stop.done > 0 {
                    self.s.work.undo = None;
                }
                // What is left is ready to paste, unless something else is.
                if self.s.work.transfer.is_none() {
                    let left = done.operation.steps()[stop.done..].to_vec();
                    self.s.work.transfer = Operation::batch(left);
                }
                (!name.is_empty()).then_some((name, 0))
            }
            Err(error) => {
                self.tell(error);
                // Ready to paste again, unless something else is by now.
                if copied && self.s.work.transfer.is_none() {
                    self.s.work.transfer = Some(done.operation);
                }
                None
            }
        };
        self.reread = Some((done.folder, name));
        true
    }

    /// The folder of a finished copy is read again if it is the one on screen,
    /// also under a menu or a preview. Whoever is elsewhere stays there.
    fn reread_copy(&mut self) -> bool {
        if self.s.nav.page() != Page::Files {
            return false;
        }
        let Some((folder, name)) = self.reread.take() else {
            return false;
        };
        let shown = !self.s.typing
            && self.s.files.query.is_empty()
            && self.s.files.location.same_folder(&folder);
        if shown {
            // A rejected or cancelled transfer has no new item to select.
            // Keep the row the user is on now, even after leaving progress.
            let restore = name.or_else(|| {
                let at = self.s.nav.selected();
                self.s.files.at(at).map(|row| (row.label(), at))
            });
            self.read_folder(restore);
        }
        shown
    }

    pub fn copy_percent(&self) -> Option<u8> {
        self.s.copy.as_ref().map(|copy| copy.stage.percent())
    }

    fn start_copy(&mut self, operation: Operation, item: Item) {
        let destination = self.s.files.location.clone();
        let progress = Arc::new(CopyProgress::default());
        let (location, worker) = (destination.clone(), Arc::clone(&progress));
        let wanted = operation.clone();
        let Some(job) =
            Job::background(move |permit| location.change_with_progress(wanted, permit, &worker))
        else {
            return self.tell("No se pudo iniciar la operación.");
        };
        // The pending paste is under way. The others leave it alone.
        if matches!(operation.kind(), Operation::Copy(_)) {
            self.s.work.transfer = None;
        }
        self.s.copy = Some(Copying {
            extracting: matches!(operation, Operation::Extract(..)),
            item,
            destination,
            stage: CopyStage::Preparing,
            at: 0,
            of: operation.steps().len(),
        });
        self.copy = Some(Transfer {
            job,
            progress,
            operation,
        });
        self.show_copy();
    }

    fn show_copy(&mut self) {
        self.leave_actions();
        self.s.nav.push(Page::Confirm);
        self.s.nav.select(0);
        // Nor can the press that led here cancel it.
        self.confirm_after = now() + 350;
        self.rearm_pad();
    }

    /// True, and said, while leaving would cut a copy short.
    fn copy_holds_exit(&mut self) -> bool {
        self.poll_copy();
        let held = self.s.copy.as_ref().map(Copying::what);
        if let Some(what) = held {
            self.tell(&format!(
                "Hay una {what} en curso. Espera o cancélala antes."
            ));
        }
        held.is_some()
    }

    /// Leaving by choice. Closing from outside does not come through here.
    pub fn quit(&mut self) {
        if !self.copy_holds_exit() {
            self.exit = true;
        } else {
            if !self.active() {
                self.open();
                self.copy_holds_exit();
            }
            self.render();
        }
    }

    pub fn reload(&mut self) {
        if self.s.work.busy || !self.active() {
            return;
        }
        match self.s.nav.page() {
            Page::Mixer => self.read_mixer(),
            Page::DesktopStatus => self.read_status(),
            Page::Windows => {
                self.refresh_windows();
                self.s.nav.select(0);
            }
            Page::Files if !self.s.files.home() && !self.s.files.loading => {
                self.typing(false);
                let i = self.s.nav.selected();
                self.read_folder(self.s.files.at(i).map(|item| (item.label(), i)));
            }
            _ => return,
        }
        self.render();
    }
    /// The shortcut, with the panel already open.
    pub fn turn_to_files(&mut self) {
        if self.active() && !self.s.work.busy && self.s.nav.page() != Page::Files {
            self.typing(false);
            self.s.nav.tab(Page::Files.tab());
            self.files(None);
            self.render();
        }
    }
    /// In one of the folders of the first screen, or as it was left.
    fn files(&mut self, root: Option<usize>) {
        self.leave_files();
        let mut at = self.s.file_tabs.resume(&mut self.s.files);
        if let Some(root) = root {
            self.s.files = Browser::default();
            self.s.files.enter(root);
            at = root;
        }
        self.s.nav.push(Page::Files);
        self.s.nav.select(at);
        if self.visible && self.s.files.loading {
            self.read_folder(None);
        }
    }
    /// Without its listing, that would be old by the time it is back.
    fn leave_files(&mut self) {
        self.unfollow();
        self.s.file_tabs.park(&mut self.s.files, self.file_at);
        self.s.work.close();
    }
    fn unfollow(&mut self) {
        self.clear_hint();
        self.folder = None;
        self.cursor = None;
        self.changes = None;
        self.changed = None;
    }
    fn start_reading(&self) -> Option<Job<(Option<Listing>, Option<Changes>)>> {
        let location = self.s.files.location.clone();
        let limit = location.time_limit();
        Job::start_for(self.hwnd, self.session, limit, move |permit| {
            location.follow(permit)
        })
    }
    fn read_folder(&mut self, restore: Option<(String, usize)>) {
        self.s.nav.select(0);
        if !self.s.files.loading {
            self.s.files.pending();
        }
        self.unfollow();
        self.cursor = restore;
        self.folder = self.start_reading();
        if self.folder.is_none() {
            self.s.files.finish(None, None);
        }
    }
    /// What was typed in a folder, also in those below it.
    fn search_below(&mut self) {
        let at = self.s.nav.selected();
        self.typing(false);
        if self.s.files.search(at) {
            self.read_folder(None);
        } else {
            self.tell(TOO_DEEP);
        }
    }
    /// To the other tab, that is left alone if this one closes.
    fn switch_files(&mut self, close: bool) {
        if !self.s.can_switch_files() {
            return;
        }
        let (tabs, files) = (&mut self.s.file_tabs, &mut self.s.files);
        let there = if close {
            tabs.close(files)
        } else {
            tabs.switch(files, self.s.nav.selected())
        };
        let Some(at) = there else {
            return;
        };
        self.unfollow();
        self.s.notice.clear();
        self.s.nav.select(at);
        if !self.s.files.home() {
            self.read_folder(None);
        }
        self.rearm_pad();
    }

    fn split_files(&mut self) {
        if !self.s.file_window() || !self.s.can_switch_files() {
            return;
        }
        self.s.file_tabs.split = !self.s.file_tabs.split;
        if self.s.file_tabs.split && self.h > self.w {
            self.tell("Gira la pantalla para ver ambas carpetas.");
        }
        self.rearm_pad();
    }

    fn parent_folder(&mut self) {
        if self.s.closes_tab() {
            return self.switch_files(true);
        }
        self.unfollow();
        if let Some(cursor) = self.s.files.up() {
            if self.s.files.home() {
                self.s.nav.select(cursor.1);
            } else {
                self.read_folder(Some(cursor))
            }
        } else if self.s.nav.back() == Effect::Return {
            self.back_to_origin();
        }
    }
    fn explore(&mut self, index: Option<usize>) {
        if self.s.rehearsal {
            return;
        }
        let Some(target) = self.s.files.selection(index) else {
            return;
        };
        self.cancel_jobs();
        if target.show(|| self.may_write()) {
            self.hide()
        } else if self.active() {
            self.tell("El elemento ya no está disponible. Vuelve y entra de nuevo.");
        }
    }

    fn open_menu(&mut self, menu: Menu) {
        self.typing(false);
        self.s.notice.clear();
        self.s.work.menu = Some(menu);
        self.s.nav.push(Page::Actions);
        self.rearm_pad();
    }
    fn file_menu(&mut self, index: Option<usize>) {
        if let Some(menu) = self.s.file_actions(index) {
            if let Some(i) = index {
                self.s.nav.select(i)
            }
            self.open_menu(menu);
        }
    }
    fn step_preview(&mut self, forward: bool) {
        if self.preview.is_some() || !self.view.card_ready() {
            return;
        }
        let Some(next) = self.s.preview_neighbours()[usize::from(forward)] else {
            return;
        };
        // Recreate the same snapshot and navigation stack as opening the
        // item directly. Back now lands on the last explicitly viewed item.
        self.leave_actions();
        let Some(menu) = self.s.file_actions(Some(next)) else {
            return;
        };
        let Some(action) = menu.entries.iter().position(|&e| e == Task::Inspect) else {
            return;
        };
        self.s.nav.select(next);
        self.open_menu(menu);
        self.task(action);
    }
    fn window_menu(&mut self, i: usize) {
        let Some(w) = self.s.windows.get(i).cloned() else {
            return;
        };
        if !desktop::valid(&w) {
            return self.stale();
        }
        self.s.nav.select(i);
        let hwnd = w.hwnd as HWND;
        // SAFETY: query only. The handle is validated again on execution.
        let (maximized, minimized) = unsafe { (IsZoomed(hwnd) != 0, IsIconic(hwnd) != 0) };
        let game = self.game_window(&w);
        self.open_menu(
            Menu::window(w, self.s.window_name(i).into(), maximized, minimized, game)
                .with_halves(tile_area(hwnd).map(|area| area.work)),
        );
    }
    fn leave_actions(&mut self) {
        self.preview = None;
        self.typing(false);
        while self.s.nav.nested()
            && matches!(
                self.s.nav.page(),
                Page::Actions | Page::Name | Page::Confirm | Page::Preview
            )
        {
            if self.s.nav.back() == Effect::Return {
                // Straight from Home: there is nothing under it.
                self.s.work.close();
                return self.back_to_origin();
            }
        }
        self.s.work.close();
        self.rearm_pad();
    }
    fn prepare(&mut self, request: Request) {
        self.typing(false);
        self.s.work.prepare(request, &self.s.files.trail());
        // No release or delayed click from the source button can confirm.
        self.confirm_after = now() + 350;
        self.s.nav.push(Page::Confirm);
        self.rearm_pad();
    }
    fn alternative_ready(&self) -> bool {
        use legion_panel::{
            rescue::windows as rescue,
            shell_policy::{self, Policy},
        };
        self.s.rehearsal
            && self.may_write()
            && self
                .supervisor
                .and_then(rescue::Guardian::attach)
                .is_some_and(|g| g.alive())
            && shell_policy::configuration() == Policy::Package
            && self.tray_host.as_ref().and_then(|h| h.reader()).is_some()
            && rescue::recovery_permitted()
    }
    fn power_menu(&mut self, action: Option<launch::PowerAction>) {
        self.s.work.menu = Some(Menu::power(action));
        self.s.nav.select(0);
        self.confirm_after = now() + 700;
        self.rearm_pad();
    }

    fn task(&mut self, index: usize) {
        let Some(menu) = &self.s.work.menu else {
            return;
        };
        let Some(&cmd) = menu.entries.get(index) else {
            return;
        };
        let target = menu.target.clone();
        match (cmd, target) {
            (Task::Back, _) => self.leave_actions(),
            (Task::IconSelect | Task::IconMenu | Task::IconWindows, Subject::TrayIcon(icon)) => {
                if now() < self.confirm_after || !self.alternative_ready() {
                    return;
                }
                let Some(reader) = self.tray_host.as_ref().and_then(|h| h.reader()) else {
                    return;
                };
                if !reader.current(&icon) {
                    self.leave_actions();
                    return self.refresh_stale_icon("El icono cambió. Vuelve a elegirlo.");
                }
                if cmd == Task::IconWindows {
                    self.leave_actions();
                    self.show_icon_windows(&icon);
                    return;
                }
                let mut point = POINT::default();
                if unsafe { GetCursorPos(&mut point) } != 0
                    && reader.activate(&icon, cmd == Task::IconMenu, (point.x, point.y), || {
                        self.alternative_ready()
                    })
                {
                    self.hide();
                } else {
                    self.leave_actions();
                    self.refresh_stale_icon("La aplicación no admite esta acción.");
                }
            }
            (
                Task::Minimize | Task::Maximize | Task::Restore | Task::Place(_),
                Subject::Window(w),
            ) => self.manage_window(cmd, &w),
            (Task::Activate, Subject::Window(w)) => {
                self.leave_actions();
                self.choose_window(w)
            }
            (Task::Close, Subject::Window(w)) => self.prepare(Request::Close(w)),
            (Task::Refresh, Subject::Window(_)) => {
                self.leave_actions();
                self.refresh_windows();
                self.s.nav.select(0);
            }
            (Task::Select, target) => {
                self.leave_actions();
                if self.s.files.select()
                    && let Subject::Entry(_, at) = target
                {
                    self.s.files.toggle_mark(at);
                }
            }
            (Task::SelectAll, Subject::Marked(_)) => {
                self.leave_actions();
                self.s.files.mark_all();
            }
            (Task::EndSelection, Subject::Marked(_)) => {
                self.leave_actions();
                self.s.files.end_selection();
            }
            (Task::Trash, Subject::Marked(items)) => {
                if let Some(op) =
                    Operation::batch(items.into_iter().map(Operation::Trash).collect())
                {
                    self.prepare(Request::Change(op));
                }
            }
            (Task::Copy | Task::Move, Subject::Marked(items)) => {
                self.leave_actions();
                self.s.files.end_selection();
                let kind = if cmd == Task::Copy {
                    Operation::Copy
                } else {
                    Operation::Move
                };
                self.s.work.transfer = Operation::batch(items.into_iter().map(kind).collect());
                self.tell(CHOOSE_DESTINATION);
            }
            (Task::Sort, Subject::Directory | Subject::Entry(..)) => {
                self.leave_actions();
                self.sort_files();
            }
            (Task::Refresh, Subject::Directory) => {
                self.leave_actions();
                self.read_folder(None);
            }
            (Task::Inspect | Task::Info, Subject::Entry(item, _)) => {
                self.s.work.preview = if let Some(pending) = item.pending_preview() {
                    self.preview =
                        Job::start_for(self.hwnd, self.session, 4000, move |permitted| {
                            item.preview(permitted)
                        });
                    if self.preview.is_some() {
                        pending
                    } else {
                        Preview::Unavailable
                    }
                } else {
                    Preview::Info
                };
                self.s.nav.push(Page::Preview);
                self.rearm_pad();
            }
            (Task::ShowFolder, Subject::Directory) => self.explore(None),
            (Task::Open, Subject::Entry(item, _)) if item.can_open() => match item.leads_to() {
                Ok(target) => self.prepare(Request::Open(item, target)),
                Err(why) => self.tell(why),
            },
            (Task::OpenWith, Subject::Entry(item, _)) if item.can_open_with() => {
                self.prepare(Request::OpenWith(item))
            }
            (Task::Reveal, Subject::Entry(_, at)) => self.explore(Some(at)),
            (Task::Locate, Subject::Entry(_, at)) => {
                self.leave_actions();
                if let Some(row) = self.s.files.locate(at) {
                    self.read_folder(Some(row));
                } else {
                    self.tell(TOO_DEEP);
                }
            }
            (Task::Undo, Subject::Directory | Subject::Entry(..)) => {
                if let Some(ticket) = self.s.work.undo.clone() {
                    self.prepare(Request::Change(Operation::Undo(ticket)));
                }
            }
            (Task::NewFolder | Task::NewText, _) | (Task::Rename, Subject::Entry(..)) => {
                let rename = match &menu.target {
                    Subject::Entry(item, _) if cmd == Task::Rename => Some(item.clone()),
                    _ => None,
                };
                self.s.work.begin_name(rename);
                self.s.work.text_file = cmd == Task::NewText;
                self.s.nav.push(Page::Name);
                self.typing(true);
            }
            (Task::Duplicate, Subject::Entry(item, _)) => {
                if let Some(op) = self.s.files.duplicate(item) {
                    self.prepare(Request::Change(op));
                } else {
                    self.tell("No hay un nombre libre para la copia. Revisa la carpeta.");
                }
            }
            (Task::Extract, Subject::Entry(item, _)) => {
                if let Some(op) = self.s.files.extract(item) {
                    self.prepare(Request::Change(op));
                } else {
                    self.tell("No hay un nombre libre para la carpeta nueva.");
                }
            }
            (Task::Trash, Subject::Entry(item, _)) => {
                self.prepare(Request::Change(Operation::Trash(item)))
            }
            (Task::Copy | Task::Move, Subject::Entry(item, _)) => {
                self.leave_actions();
                self.s.work.transfer = Some(if cmd == Task::Copy {
                    Operation::Copy(item)
                } else {
                    Operation::Move(item)
                });
                self.tell(CHOOSE_DESTINATION);
            }
            (Task::CopyStatus, _) if self.s.copy.is_some() => self.show_copy(),
            // It ended with the menu open: the notice has already said how.
            (Task::CopyStatus, _) => self.leave_actions(),
            (Task::OnePane | Task::TwoPanes, _) => {
                self.leave_actions();
                if self.s.file_tabs.split != (cmd == Task::TwoPanes) {
                    self.split_files();
                }
            }
            (Task::CloseTab, _) => {
                self.leave_actions();
                self.switch_files(true);
            }
            (Task::Leave, _) => self.quit(),
            (Task::Power, _) if self.copy_holds_exit() => (),
            (Task::Power, Subject::Desktop) if self.alternative_ready() => self.power_menu(None),
            (Task::TurnOff | Task::Restart, Subject::Desktop) => {
                if now() >= self.confirm_after
                    && !self.copy_holds_exit()
                    && self.alternative_ready()
                {
                    self.power_menu(Some(if cmd == Task::Restart {
                        launch::PowerAction::Restart
                    } else {
                        launch::PowerAction::TurnOff
                    }));
                }
            }
            (Task::ConfirmPower, Subject::ConfirmPower(action)) => {
                if now() < self.confirm_after || self.copy_holds_exit() || self.s.work.busy {
                    return;
                }
                self.s.nav.select(0);
                self.confirm_after = u64::MAX;
                if action.request(|| {
                    self.alternative_ready()
                        && self.copy.is_none()
                        && self.change.is_none()
                        && self.stopped.is_none()
                }) {
                    self.hide();
                } else {
                    self.leave_actions();
                    self.tell("Windows no pudo completar la solicitud.");
                }
            }
            (Task::Power, _) => {
                if launch::end_session(|| self.may_write()) {
                    self.hide();
                } else if self.permitted() && self.active() {
                    self.tell("Windows no pudo abrir su diálogo de apagado.");
                }
            }
            (Task::CancelTransfer, _) => {
                self.s.work.transfer = None;
                self.leave_actions();
                self.tell("Transferencia cancelada.");
            }
            (Task::Paste, _) => {
                if let Some(op) = self.s.work.transfer.clone() {
                    self.prepare(Request::Change(op));
                }
            }
            _ => (),
        }
    }
    fn manage_window(&mut self, cmd: Task, w: &Window) {
        if !self.may_write() || !desktop::valid(w) {
            return self.stale();
        }
        let hwnd = w.hwnd as HWND;
        // SAFETY: same window, PID and executable as at selection. Ask the
        // application to handle close/save itself, never terminate a process.
        let sent = unsafe {
            match cmd {
                Task::Place(side) if !self.game_window(w) => {
                    let Some(area) = tile_area(hwnd) else {
                        return self.stale();
                    };
                    if !self.may_write() || !desktop::valid(w) {
                        return self.stale();
                    }
                    i32::from(place_half(hwnd, side, area))
                }
                Task::Close => PostMessageW(hwnd, WM_CLOSE, 0, 0),
                Task::Minimize => ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE),
                Task::Maximize => ShowWindowAsync(hwnd, SW_MAXIMIZE),
                Task::Restore => ShowWindowAsync(hwnd, SW_RESTORE),
                _ => 0,
            }
        };
        if sent != 0 {
            self.hide()
        } else {
            self.tell("Windows no pudo cambiar esa ventana.")
        }
    }
    fn confirm_task(&mut self, index: usize) {
        if index == 0 {
            return self.leave_actions();
        }
        if self.s.work.request.is_none() {
            return self.cancel_copy();
        }
        if now() < self.confirm_after || !self.may_write() || self.s.work.busy {
            return;
        }
        if self.s.work.intercept_confirmation() {
            self.s.nav.select(0);
            self.confirm_after = now() + 350;
            self.rearm_pad();
            return;
        }
        let Some(request) = self.s.work.request.clone() else {
            return;
        };
        let reviewed = match &request {
            Request::Open(_, to) => to.as_deref(),
            _ => None,
        };
        match request {
            Request::Rehearse => {
                if self.copy_holds_exit() {
                    return;
                }
                self.start_rehearsal = !self.s.rehearsal;
                self.exit = true;
            }
            Request::Open(ref item, _) | Request::OpenWith(ref item) => {
                let choose = matches!(request, Request::OpenWith(_));
                let game =
                    reviewed.is_some_and(|to| launch::is_game_link(&to.to_ascii_lowercase()));
                if game && !self.s.rehearsal && self.copy_holds_exit() {
                    return;
                }
                self.cancel_jobs();
                if item.open(choose, reviewed, || self.may_write()) {
                    self.hide();
                    if game {
                        self.leave_for_game();
                    }
                } else {
                    self.tell("No se pudo abrir. Comprueba el archivo y su aplicación.")
                }
            }
            Request::Close(w) => self.manage_window(Task::Close, &w),
            Request::Change(operation) => {
                // One change of files at a time. What was prepared stays.
                if let Some(what) = self.s.copy.as_ref().map(Copying::what) {
                    return self.tell(&format!("Espera a que termine la {what} en curso."));
                }
                // Cut by hiding the panel, but still busy with one item.
                if self.stopped.is_some() {
                    return self.tell("Espera a que termine el cambio anterior.");
                }
                if let Some(item) = operation.copy_source().cloned() {
                    return self.start_copy(operation, item);
                }
                let location = self.s.files.location.clone();
                let limit = operation.time_limit().max(location.time_limit());
                // Each item of a batch gets that long, not all of them together.
                let beat = Arc::new(AtomicU64::new(now()));
                let moved = Arc::clone(&beat);
                let progress = CopyProgress::ticking(move || moved.store(now(), Ordering::Release));
                let wanted = operation.clone();
                self.change =
                    Job::start_beating(self.hwnd, self.session, limit, Some(beat), move |permit| {
                        location.change_with_progress(wanted, permit, &progress)
                    })
                    .map(|job| (operation, job));
                self.s.work.busy = self.change.is_some();
                if !self.s.work.busy {
                    self.tell("No se pudo iniciar la operación.")
                }
            }
        }
    }

    fn personalize(&mut self, i: usize) {
        use legion_panel::library::Order;
        self.s.notice.clear();
        let choosing = self.s.nav.page() == Page::LibraryOrder;
        let mut next = self.s.library.clone();
        if choosing {
            next.order = Order::ALL[i];
        } else if i == 0 {
            next.list = !next.list;
        } else if i == 1 {
            self.s.nav.push(Page::LibraryOrder);
            self.s.nav.select(self.s.library.order as usize);
            return;
        } else {
            self.s.nav.back();
            self.s
                .organize(if i == 3 { Page::Edit } else { Page::Visibility });
            if i == 4
                && let Some(draft) = &mut self.s.draft
            {
                draft.show_all();
                self.tell("Todas visibles. Guarda para aplicar el cambio.");
            }
            return;
        }
        if !self.may_write() || !next.save() {
            return self.tell("No se pudo guardar la preferencia.");
        }
        self.s.library = next;
        if choosing {
            self.s.nav.back();
        }
        self.s.nav.back();
        self.library();
    }
    fn end_organization(&mut self, save: bool) {
        if !save {
            self.s.finish_organization();
            self.tell("Cambios descartados.");
        } else if self.may_write() && self.s.commit_library(legion_panel::library::Library::save) {
            self.tell("Biblioteca guardada.");
        } else {
            self.tell("No se pudo guardar. Prueba otra vez o descarta los cambios.");
        }
    }
    fn end_edit(&mut self, save: bool) {
        if save {
            let allowed = self.may_write();
            let s = &mut self.s;
            let write = |items: &[usize]| launch::save_favorites(&s.catalog, items);
            if !allowed || !s.editor.commit(&mut s.favorites, write) {
                return self.tell("No se pudo guardar. Prueba otra vez o descarta los cambios.");
            }
        }
        self.s.finish_organization();
        self.tell(if save {
            "Favoritos guardados."
        } else {
            "Cambios descartados."
        });
    }
    fn cancel_replacement(&mut self) {
        self.s.editor.cancel_replace();
        self.s.nav.back();
        self.s.notice.clear();
    }
    fn edit_hint(&mut self) {
        self.tell(
            if matches!(self.s.nav.page(), Page::LibraryOptions | Page::LibraryOrder) {
                "Elige una opción o vuelve a la biblioteca."
            } else if self.s.nav.page() == Page::Replace {
                "Elige cuál sustituir o cancela."
            } else if self.s.touch() {
                "Guarda con el botón de arriba o descarta los cambios."
            } else {
                if self.s.prefs.profile.swap_xy {
                    "Y guarda y B descarta los cambios."
                } else {
                    "X guarda y B descarta los cambios."
                }
            },
        );
    }
    fn promote(&mut self, row: usize) {
        if self.s.promote(row) {
            self.tell("En primer lugar. Guarda para aplicar el cambio.");
        } else {
            self.edit_hint();
        }
    }
    fn library(&mut self) {
        self.s.search("");
        self.dress();
    }
    /// The panel owns its keyboard. Only the explicit Windows option needs
    /// CoreInputView, and only that keyboard must be dismissed on the way out.
    fn typing(&mut self, on: bool) {
        self.dictation = None;
        self.asked = None;
        if on {
            if self.out || self.s.keys {
                keyboard::ask(false, false);
            }
            self.out = false;
            self.s.show_keyboard();
        } else if self.s.typing {
            if self.s.board.is_none() {
                keyboard::ask(false, false);
            }
            self.s.write(false);
        }
    }

    fn board_action(&mut self, effect: kb::Effect) {
        match effect {
            kb::Effect::Edit => self.s.edit_text(),
            kb::Effect::Close => self.typing(false),
            kb::Effect::Done if self.s.nav.page() == Page::Neo => {
                let Some(board) = self.s.board.as_ref() else {
                    return;
                };
                let text = board.text.clone();
                self.typing(false);
                self.s.neo.review(&text, now());
                self.s.nav.select(0);
                self.rearm_pad();
            }
            kb::Effect::Done if self.s.nav.page() == Page::Name => {
                // Keep the text and caret editable if Windows rejects a name.
                if self.s.work.named_operation().is_some() {
                    self.typing(false);
                    self.choose(0);
                } else {
                    self.tell("Elige otro nombre válido.");
                }
            }
            kb::Effect::Done if self.s.deeper_row() == Some(self.s.nav.selected()) => {
                self.search_below()
            }
            kb::Effect::Done => self.typing(false),
            kb::Effect::Result(forward) if !matches!(self.s.nav.page(), Page::Name | Page::Neo) => {
                self.s.nav.step(forward, self.s.items());
            }
            kb::Effect::System if self.s.nav.page() != Page::Neo => {
                self.dictation = None;
                self.s.write(true);
                self.out = false;
                self.asked = Some(now());
                keyboard::ask(true, !self.s.touch());
            }
            kb::Effect::StartVoice => {
                if let Some(board) = self.s.board.as_mut() {
                    self.dictation = voice::start(self.hwnd, board);
                }
            }
            kb::Effect::StopVoice => self.dictation = None,
            _ => {}
        }
        self.render();
    }

    pub fn find(&mut self) {
        if self.s.work.busy || !self.active() || !self.permitted() {
            return;
        }
        match self.s.nav.page() {
            Page::Apps | Page::Windows => self.library(),
            Page::Library => (),
            Page::Files if self.s.files.searchable() => (),
            _ => return,
        }
        if !self.s.typing {
            self.typing(true);
        }
        self.board_edit(kb::EditKey::SelectAll);
    }

    pub fn board_edit(&mut self, key: kb::EditKey) {
        if self.s.work.busy || !self.active() || !self.permitted() {
            return;
        }
        if let Some(board) = &mut self.s.board {
            let effect = board.edit(key);
            self.rearm_pad();
            self.board_action(effect);
        }
    }

    pub fn toggle_keyboard(&mut self) {
        if matches!(self.s.nav.page(), Page::Windows | Page::Apps) {
            self.find();
            return;
        }
        if self.active() && self.permitted() && self.searching() && !self.s.work.busy {
            self.typing(!self.s.typing);
            self.rearm_pad();
            self.render();
        }
    }

    /// It can also be brought out with the pad and put away with its own button.
    /// True if that changes something.
    fn look_for_keyboard(&mut self, t: u64) -> bool {
        self.next_look = t + 150;
        if self.s.board.is_some() {
            return false;
        }
        let out = keyboard::shown();
        if !self.searching() {
            // Left out by another application, it covers the islands.
            if out {
                keyboard::ask(false, false);
            }
            return false;
        }
        if std::mem::replace(&mut self.out, out) != out {
            self.asked = None;
            if self.s.keys != out {
                self.s.write(out);
                self.rearm_pad();
                return true;
            }
        } else if self.asked.is_some_and(|since| t >= since + PATIENCE) {
            self.asked = None;
            self.s.show_keyboard();
            self.tell("El teclado de Windows no está disponible.");
            return true;
        }
        false
    }

    fn run_app(&mut self, index: usize, ready: bool) {
        let Some(app) = self.s.catalog.get(index) else {
            return;
        };
        if self.s.rehearsal && app.opens_browser() {
            let root = app.file_root();
            self.typing(false);
            self.files(root);
            return;
        }
        if app.game && !ready {
            self.s.game = Some(Game::App(index));
            self.s.nav.push(Page::Game);
            self.guard.show_game_prompt(now());
            return;
        }
        let game = app.game;
        let found: Vec<_> = self
            .s
            .windows
            .iter()
            .enumerate()
            .filter(|(_, w)| {
                !app.exe.is_empty() && w.exe.eq_ignore_ascii_case(&app.exe) && desktop::valid(w)
            })
            .map(|(i, _)| i)
            .collect();
        if found.len() > 1 && !game {
            self.s.matches = found;
            self.s.nav.push(Page::Matches);
            return;
        }
        let existing = found.first().map(|&i| self.s.windows[i].clone());
        if !self.permitted() || !self.active() {
            return;
        }
        if let Some(window) = existing {
            self.transfer(window);
            if game {
                self.leave_for_game();
            }
            return;
        }
        if now().saturating_sub(self.launched) < 1100 {
            self.tell("Espera a que se abra la aplicación.");
            return;
        }
        self.cancel_jobs();
        if launch::launch(&self.s.catalog[index], || self.may_write()) {
            self.launched = now();
            self.hide();
            if game {
                self.leave_for_game();
            }
        } else if self.permitted() && self.active() {
            self.tell("No se pudo abrir la aplicación.");
        }
    }
    /// The panel frees everything for a game. The desktop has nowhere to go:
    /// it only waits behind, with its bar hidden and the controller released.
    fn leave_for_game(&mut self) {
        self.exit |= !self.visible && !self.s.rehearsal;
    }
    fn choose_window(&mut self, w: Window) {
        if self.game_window(&w) {
            self.s.game = Some(Game::Window(w));
            self.s.nav.push(Page::Game);
            self.guard.show_game_prompt(now());
        } else {
            self.transfer(w)
        }
    }
    fn setting(&mut self, section: &str) {
        self.cancel_jobs();
        if launch::open_settings(section, || self.may_write())
            || section == "storagerecommendations"
                && launch::open_settings("storagesense", || self.may_write())
        {
            self.hide();
        } else if self.permitted() && self.active() {
            self.tell("Windows no pudo abrir estos ajustes.");
        }
    }

    fn leave_maintenance(&mut self) {
        self.maintenance = None;
        self.s.maintenance = Default::default();
        self.meter = Default::default();
        self.next_meter = 0;
    }

    fn review_space(&mut self, delete: bool) {
        if self.maintenance.is_some() {
            return;
        }
        let m = &mut self.s.maintenance;
        let review = if delete {
            if m.summary().is_none()
                || self.s.nav.page() != Page::CleanConfirm
                || now() < self.confirm_after
            {
                return;
            }
            if self.copy.is_some() || self.change.is_some() {
                self.tell("Termina la operación de archivos antes de limpiar.");
                return;
            }
            let Scan::Ready(r) = std::mem::replace(&mut m.scan, Scan::Cleaning) else {
                return;
            };
            self.s.nav.back();
            self.s.nav.back();
            self.rearm_pad();
            Some((r, self.s.maintenance.selected))
        } else {
            m.scan = Scan::Reading;
            None
        };
        self.s.maintenance.selected = 0;
        self.maintenance = Job::start(self.hwnd, self.session, move |permitted| {
            maintenance::windows::execute(review, permitted)
        });
        if self.maintenance.is_none() {
            self.s.maintenance.scan = Scan::Failed
        }
    }

    fn poll_maintenance(&mut self, t: u64) -> bool {
        if self.s.nav.page() != Page::Maintenance {
            return false;
        }
        let mut changed = false;
        if let Some(result) = self.maintenance.as_ref().and_then(Job::poll) {
            self.maintenance = None;
            self.s.maintenance.scan = result.flatten().map_or(Scan::Failed, Scan::Ready);
            changed = true;
        }
        if t >= self.next_meter {
            self.next_meter = t + 2000;
            let usage = self.meter.sample(t);
            changed |= self.s.maintenance.usage != usage;
            self.s.maintenance.usage = usage;
        }
        changed
    }

    fn trim_images(&mut self) -> usize {
        let pins = &self.s.favorites;
        for (i, icon) in self.s.icons.iter_mut().enumerate() {
            if !pins.contains(&i) {
                *icon = None;
            }
        }
        self.s.file_icons.clear();
        legion_panel::canvas::forget_glyphs();
        self.icons.compact(&self.sources, pins)
    }

    fn maintenance_option(&mut self, i: usize) {
        match i {
            0 => {
                self.s.prefs.lightweight = !self.s.prefs.lightweight;
                (self.next_update, self.next_signals, self.next_tasks) = (0, 0, 0);
                if self.s.prefs.lightweight {
                    let removed = self.trim_images();
                    match removed {
                        0 => self.tell("Modo ligero activo. Tus archivos se conservan."),
                        1 => self.tell("Modo ligero activo. Se retiró un icono de la caché."),
                        n => self.tell(&format!(
                            "Modo ligero activo. Se retiraron {n} iconos de la caché."
                        )),
                    }
                } else {
                    self.tell("Se ha restaurado tu configuración.");
                }
                self.save();
            }
            1 if self
                .s
                .maintenance
                .report()
                .is_some_and(|r| r.selected(7).count > 0) =>
            {
                self.s.maintenance.selected = 0;
                self.s.nav.push(Page::Cleanup);
            }
            1 => self.tell(&self.s.maintenance.status()),
            2 => self.setting("storagerecommendations"),
            3 => self.review_space(false),
            _ => {}
        }
    }

    fn slider_hint(&mut self) {
        self.tell(if self.s.touch() {
            "Toca + o − para cambiarlo."
        } else {
            "Cámbialo con izquierda y derecha."
        });
    }
    fn clear_mixer(&mut self) {
        self.channels = None;
        self.adjusting = None;
        self.adjustments = Default::default();
        self.s.mixer = mixer::Listing::Loading;
    }

    fn read_mixer(&mut self) {
        if self.adjusting.is_some() || self.channels.is_some() || !self.active() {
            return;
        }
        self.s.nav.select(0);
        self.s.mixer = mixer::Listing::Loading;
        self.channels = Job::start(self.hwnd, self.session, mixer::list);
        if self.channels.is_none() {
            self.s.mixer = mixer::Listing::Unavailable;
        }
    }

    fn change_channel(&mut self, index: usize, change: mixer::Change) {
        let Some(row) = self.s.mixer.at(index) else {
            return self.read_mixer();
        };
        if !self.adjustments.push(row, change) {
            self.tell("Espera a que termine el ajuste de volumen.");
            return;
        }
        self.send_adjustment();
    }

    fn send_adjustment(&mut self) {
        if self.adjusting.is_some() || !self.active() {
            return;
        }
        let Some((channel, change)) = self.adjustments.pop() else {
            return;
        };
        self.adjusting = Job::start(self.hwnd, self.session, move |ok| {
            mixer::change(&channel, change, ok)
        });
        if self.adjusting.is_none() {
            self.adjustments = Default::default();
            self.tell("No se pudo ajustar el volumen de la aplicación.");
        }
    }

    fn update_mixer(&mut self) -> bool {
        if self.channels.is_none() && self.s.mixer == mixer::Listing::Loading {
            self.read_mixer();
        }
        if let Some(result) = self.channels.as_ref().and_then(Job::poll) {
            self.channels = None;
            self.s.mixer = result.unwrap_or(mixer::Listing::Unavailable);
            self.s.nav.select(0);
            self.rearm_pad();
            self.dress();
            return true;
        }
        if let Some(result) = self.adjusting.as_ref().and_then(Job::poll) {
            self.adjusting = None;
            if result
                .flatten()
                .is_some_and(|row| self.s.mixer.update(&row))
            {
                self.send_adjustment();
            } else {
                self.adjustments = Default::default();
                self.tell("La sesión de audio cambió o no respondió. Actualiza la lista.");
            }
            return true;
        }
        false
    }

    fn clear_tray(&mut self) {
        self.area_after = 0;
        self.clear_mixer();
        self.details = None;
        self.area = None;
        self.icon_action = None;
        self.next_details = 0;
        self.s.tray = tray::Details::default();
        self.s.area = area::Listing::Loading;
    }

    // Enumerate on entry, explicit refresh or one rejected activation.
    // Never poll a changing Explorer tree under the user's finger.
    fn read_area(&mut self) {
        if self.icon_action.is_some() || self.area.is_some() || !self.active() {
            return;
        }
        let selection = self.s.area.selection(self.s.nav.selected());
        self.s.nav.select(0);
        let reader = self.tray_host.as_ref().and_then(|host| host.reader());
        self.s.own_tray = reader.is_some();
        self.area = Job::start(self.hwnd, self.session, move |permitted| {
            let listing = if let Some(reader) = reader {
                reader.read(permitted)
            } else {
                area::read(permitted)
            };
            let position = listing.position(selection);
            (listing, position)
        });
        self.s.area = if self.area.is_some() {
            area::Listing::Loading
        } else {
            area::Listing::Unavailable
        };
    }

    fn show_icon_windows(&mut self, icon: &legion_panel::tray_host::Notification) {
        self.refresh_windows();
        let windows: Vec<_> = self
            .s
            .windows
            .iter()
            .enumerate()
            .filter(|(_, w)| icon.matches(w) && desktop::valid(w))
            .map(|(i, _)| i)
            .collect();
        match windows.as_slice() {
            [] => self.tell("La aplicación no tiene una ventana abierta."),
            [at] => self.choose_window(self.s.windows[*at].clone()),
            _ => {
                self.s.matches = windows;
                self.s.nav.push(Page::Matches);
            }
        }
    }

    fn choose_icon(&mut self, i: usize) {
        if self.icon_action.is_some()
            || self.area.is_some()
            || now() < self.area_after
            || !self.may_write()
        {
            return;
        }
        match &self.s.area {
            area::Listing::Native(icons, _) => {
                if icons.is_empty() {
                    return self.read_area();
                }
                let Some(icon) = icons.get(i).cloned() else {
                    return;
                };
                if !self.may_write()
                    || !self
                        .tray_host
                        .as_ref()
                        .and_then(|host| host.reader())
                        .is_some_and(|reader| reader.current(&icon))
                {
                    self.refresh_stale_icon("El icono cambió. Vuelve a elegirlo.");
                    return;
                }
                if icon.interactive {
                    self.refresh_windows();
                    let windows = self
                        .s
                        .windows
                        .iter()
                        .any(|w| icon.matches(w) && desktop::valid(w));
                    self.confirm_after = now() + 350;
                    self.open_menu(Menu::tray_icon(icon, windows));
                } else {
                    self.show_icon_windows(&icon);
                }
            }
            area::Listing::Ready(icons) if icons.is_empty() => self.setting("taskbar"),
            area::Listing::Ready(icons) => {
                let Some(entry) = icons.get(i).cloned() else {
                    return;
                };
                self.icon_action = Job::start(self.hwnd, self.session, move |permitted| {
                    area::invoke(&entry, permitted)
                });
                if self.icon_action.is_none() {
                    self.refresh_stale_icon("No se pudo consultar la bandeja de Windows.");
                }
            }
            area::Listing::NoExplorer | area::Listing::Unavailable => self.read_area(),
            _ => (),
        }
    }

    fn refresh_stale_icon(&mut self, message: &str) {
        // A provider can finish after the deadline. Forget the pressed
        // control and only read the area again, never replay the action.
        self.rearm_pad();
        if self.active() {
            self.read_area();
            self.tell(message);
        } else {
            self.s.area = area::Listing::Loading;
        }
    }

    fn update_tray(&mut self, t: u64) -> bool {
        match self.s.nav.page() {
            Page::Mixer => return self.update_mixer(),
            Page::Tray => {
                if let Some(result) = self.details.as_ref().and_then(Job::poll) {
                    self.details = None;
                    let sample = result.unwrap_or_default();
                    let changed = self.s.tray != sample;
                    self.s.tray = sample;
                    return changed;
                }
                if t >= self.next_details && self.details.is_none() {
                    self.next_details = t + 5000;
                    self.details = Job::start(self.hwnd, self.session, tray::details);
                }
            }
            Page::TrayIcons => {
                if self.area.is_none() && self.s.area == area::Listing::Loading {
                    self.read_area();
                }
                if let Some(result) = self.area.as_ref().and_then(Job::poll) {
                    self.area = None;
                    let (listing, index) = result.unwrap_or((area::Listing::Unavailable, 0));
                    self.s.area = listing;
                    self.s.nav.select(index);
                    self.area_after = now() + 350;
                    self.rearm_pad();
                    return true;
                }
                if let Some(result) = self.icon_action.as_ref().and_then(Job::poll) {
                    self.icon_action = None;
                    if result == Some(true) {
                        self.hide();
                    } else {
                        self.refresh_stale_icon("Comprueba la aplicación antes de repetir.");
                    }
                    return true;
                }
            }
            _ => (),
        }
        false
    }

    fn tray_control(&mut self, i: usize) {
        match i {
            0 => self.setting(if self.s.tray.link == legion_panel::network::Link::WiFi {
                "network-wifi"
            } else {
                "network-status"
            }),
            1 => self.setting("bluetooth"),
            2 => self.setting("battery"),
            3 => self.setting("sound"),
            4 => self.sound(None),
            5 => self.setting("display"),
            6 => {
                self.s.nav.push(Page::Mixer);
                self.read_mixer();
            }
            7 => {
                self.s.nav.push(Page::TrayIcons);
                self.read_area();
            }
            8 => self.setting("notifications"),
            _ => (),
        }
    }

    fn read_status(&mut self) {
        use legion_panel::shell_policy::{Report, report};
        if !self.active() || self.s.nav.page() != Page::DesktopStatus {
            return;
        }
        self.read_startup(None);
        if self.status.is_some() {
            return;
        }
        self.status = self.supervisor.and_then(|pid| {
            Job::start_for(self.hwnd, self.session, 4000, move |permitted| {
                report(pid, permitted)
            })
        });
        self.s.report = if self.status.is_some() {
            Report::Reading
        } else {
            Report::Unavailable
        };
    }

    /// Given what was on show when it was pressed, it also changes it. A press
    /// does not wait for a reading: it looks again before touching anything.
    fn read_startup(&mut self, seen: Option<Startup>) {
        let changing = matches!(seen, Some(Startup::On | Startup::Off | Startup::Elsewhere));
        if let Some(pending) = &self.startup
            && (pending.changing || !changing)
        {
            return;
        }
        self.startup = Job::start(self.hwnd, self.session, move |permitted| {
            startup::settle(seen, permitted)
        })
        .map(|job| StartupJob { job, changing });
        if self.startup.is_none() {
            self.s.startup = Startup::Unknown;
            self.tell(startup::UNREAD);
        }
    }

    fn open_neo(&mut self) {
        self.clear_neo();
        self.s.neo.linked = neo_link::linked();
        self.s.neo.read_aloud = self.s.prefs.neo_read_aloud;
        self.s.nav.push(Page::Neo);
        self.rearm_pad();
    }

    fn clear_neo(&mut self) {
        self.neo_call = None;
        self.neo_mic = None;
        self.neo_voice = None;
        self.neo_query = None;
        self.s.neo.clear();
    }

    fn neo_speak(&mut self) {
        if self.s.neo.phase() == Phase::Speaking {
            self.neo_voice = voice::speak(self.hwnd, self.s.neo.answer());
            if self.neo_voice.is_none() {
                self.s.neo.stop_speaking(true);
            }
        }
    }

    fn stop_neo(&mut self) {
        match self.s.neo.phase() {
            Phase::Speaking => {
                self.neo_voice = None;
                self.s.neo.stop_speaking(false);
            }
            Phase::Pending => {
                self.s.neo.stop_waiting();
                if let Some(q) = &self.neo_query {
                    q.stop.store(true, Ordering::Release);
                } else {
                    self.s.neo.fail(Issue::Cancelled);
                }
            }
            Phase::Idle => {
                if self.s.nav.back() == Effect::Return {
                    return self.back_to_origin();
                }
            }
            _ => self.clear_neo(),
        }
        if self.s.nav.page() == Page::Neo {
            self.s.nav.select(0);
        }
        self.rearm_pad();
    }

    fn neo_action(&mut self, index: usize) {
        if index >= self.s.neo.controls() {
            return;
        }
        match (self.s.neo.phase(), index) {
            (Phase::Conversation, 1) if self.s.neo.call == neo::Call::Speaking => {
                if let Some(call) = &self.neo_call {
                    call.skip();
                }
            }
            (Phase::Idle, 0) if self.s.neo.linked => self.s.neo.choose(),
            (Phase::Choose, 0 | 1) => {
                if !self.active() || !self.s.neo.begin(now()) {
                    return;
                }
                self.neo_call = voice::Conversation::start(self.hwnd, index == 1);
                if self.neo_call.is_none() {
                    self.s.neo.fail(Issue::Unavailable);
                }
            }
            (Phase::Idle, 0 | 4) => {
                if let Some(board) = self.s.neo.listen() {
                    self.neo_mic = voice::start(self.hwnd, board);
                    self.s.neo.finish_listening(now());
                }
            }
            (Phase::Idle | Phase::Review, 1) => self.typing(true),
            (Phase::Idle, 2) => {
                self.s.neo.read_aloud = !self.s.neo.read_aloud;
                self.s.prefs.neo_read_aloud = self.s.neo.read_aloud;
                self.save();
                return;
            }
            (Phase::Idle, 3) => {
                self.s.prefs.neo_r3 ^= true;
                self.rearm_pad();
                self.save();
                return;
            }
            (Phase::Review, 2) if !self.s.neo.linked => {
                if !self.s.neo.local_reading(now()) {
                    return;
                }
                self.neo_speak();
            }
            (Phase::Review, 2) => {
                let Some((id, question)) = self.s.neo.submit(now()) else {
                    return;
                };
                let stop = Arc::new(AtomicBool::new(false));
                let signal = Arc::clone(&stop);
                let job = Job::start_for(self.hwnd, self.session, neo::WAIT_MS, move |permitted| {
                    neo_link::ask(&question, permitted, &|| signal.load(Ordering::Acquire))
                });
                if let Some(job) = job {
                    self.neo_query = Some(NeoQuery { id, stop, job });
                } else {
                    self.s.neo.fail(Issue::Unavailable);
                }
            }
            (Phase::Answer, 0) => {
                if self.s.neo.replay() {
                    self.neo_speak();
                }
            }
            (Phase::Answer | Phase::Speaking, 1) if self.s.neo.controls() == 3 => {
                self.s.neo.step(true);
                return;
            }
            (Phase::Answer | Phase::Speaking, 1 | 2) => self.clear_neo(),
            (Phase::Failed, 1) => {
                self.clear_neo();
                self.typing(true);
            }
            _ => return self.stop_neo(),
        }
        self.s.nav.select(0);
        self.rearm_pad();
    }

    fn poll_neo(&mut self) -> bool {
        if self.s.nav.page() != Page::Neo {
            return false;
        }
        if let Some(call) = &self.neo_call {
            let old = self.s.neo.call;
            if let Some(result) = call.poll(&mut self.s.neo.call, &mut self.s.neo.caption) {
                self.clear_neo();
                if let Err(issue) = result
                    && issue != Issue::Cancelled
                {
                    self.s.neo.fail(issue);
                }
                self.s.nav.select(0);
                self.rearm_pad();
                return true;
            }
            if old == neo::Call::Speaking && self.s.neo.call != old {
                self.s.nav.select(0);
                self.rearm_pad();
            }
            return self.s.neo.progress(now()) || old != self.s.neo.call;
        }
        let changed = voice::poll(&mut self.neo_mic, self.s.neo.capture.as_mut());
        if self.s.neo.finish_listening(now()) {
            self.s.nav.select(0);
            self.rearm_pad();
            return true;
        }
        if let Some((id, result)) = self
            .neo_query
            .as_ref()
            .and_then(|q| Some((q.id, q.job.poll()?)))
        {
            self.neo_query = None;
            if self
                .s
                .neo
                .receive(id, now(), result.unwrap_or(Err(Issue::Timeout)))
            {
                self.s.nav.select(0);
                self.rearm_pad();
                self.neo_speak();
                return true;
            }
        }
        if let Some(result) = self.neo_voice.as_ref().and_then(Job::poll) {
            self.neo_voice = None;
            self.s.neo.stop_speaking(result != Some(true));
            self.rearm_pad();
            return true;
        }
        changed || self.s.neo.progress(now())
    }

    fn control(&mut self, i: usize) {
        match i {
            2 => self.sound(None),
            3 => self.setting("network-wifi"),
            4 => self.setting("bluetooth"),
            5 => self.setting("display"),
            6 => self.setting("sound"),
            7 => self.s.nav.push(Page::Settings),
            8 => self.open_neo(),
            9 if !self.s.rehearsal => self.prepare(Request::Rehearse),
            9 => {
                self.s.nav.push(Page::DesktopStatus);
                self.read_status();
            }
            LEAVE if self.s.rehearsal => self.open_menu(Menu::leave()),
            LEAVE => self.quit(),
            _ => self.slider_hint(),
        }
    }
    fn save(&mut self) {
        let mut prefs = self.s.prefs.clone();
        if self.s.rehearsal {
            // The desktop always has its bar. It is no choice for the panel.
            let saved = load_preferences();
            prefs.dock = saved.dock;
            if !explorer() {
                prefs.reserved = saved.reserved;
            }
        }
        if !save_preferences(&prefs) {
            self.tell("Cambio activo solo durante esta sesión.")
        }
    }
    fn option(&mut self, i: usize) {
        let prefs = &mut self.s.prefs;
        match i {
            PAD_SETTING => {
                prefs.no_pad = !prefs.no_pad;
                if prefs.no_pad {
                    self.tell("El mando ya no mueve el panel. Aquí mismo puedes recuperarlo.");
                }
                self.reset_pad();
                self.find_pad();
            }
            1 => {
                prefs.solid = !prefs.solid;
                if !prefs.solid && self.s.palette.is_none() && self.from_home {
                    self.view.home_background(prefs.theme, None);
                } else if !prefs.solid && self.s.palette.is_none() && !self.view.has_desktop() {
                    self.tell("Lo verás la próxima vez que abras el panel.");
                }
            }
            2 => prefs.previews = !prefs.previews,
            3 if self.s.rehearsal => prefs.taskbar = !prefs.taskbar,
            3 => prefs.dock = !prefs.dock,
            4 => return self.s.nav.push(Page::Dock),
            _ => return self.slider_hint(),
        }
        self.save()
    }
    fn adjust(&mut self, i: usize, by: i32) {
        self.s.nav.select(i);
        if matches!(
            self.s.nav.page(),
            Page::Appearance | Page::Controller | Page::Touch | Page::FileSettings
        ) {
            if self.s.change_setting(i, by) {
                self.save()
            }
            return;
        }
        let prefs = &mut self.s.prefs;
        match (self.s.nav.page(), i) {
            (Page::Mixer, _) => self.change_channel(i, mixer::Change::Step(5 * by as i8)),
            (Page::Controls, 0) | (Page::Tray, 4) => self.sound(Some(5 * by as i8)),
            (Page::Controls, 1) | (Page::Tray, 5) => self.dim(5 * by),
            (Page::Options, 5 | 6) => {
                let side = if i == 5 {
                    &mut prefs.left
                } else {
                    &mut prefs.right
                };
                *side = (*side - by).clamp(-2, 2);
                self.save()
            }
            _ => {}
        }
    }

    fn choose(&mut self, i: usize) {
        let count = self.s.items();
        if i >= count {
            return;
        }
        let page = self.s.nav.page();
        if page == Page::Game && i == 1 && !self.s.rehearsal && self.copy_holds_exit() {
            return;
        }
        if page == Page::Game && i == 1 && !self.guard.can_start_game(now()) {
            self.tell("Confirma de nuevo para abrir el juego.");
            return;
        }
        self.s.nav.select(i);
        match page {
            Page::Windows | Page::Matches => {
                if let Some(w) = self.s.window_at(i) {
                    self.choose_window(self.s.windows[w].clone())
                }
            }
            Page::Files if self.s.deeper_row() == Some(i) => self.search_below(),
            // While choosing, nothing opens, folders neither.
            Page::Files if self.s.files.selecting() => self.toggle_mark(i),
            Page::Files if self.s.files.at(i).is_some_and(|e| e.directory) => {
                self.typing(false);
                if self.s.files.enter(i) {
                    self.read_folder(None);
                } else {
                    self.tell(TOO_DEEP);
                }
            }
            Page::Files => {
                if let Some(op) = self.s.paste_in_empty_folder() {
                    self.prepare(Request::Change(op.clone()));
                } else {
                    self.file_menu(Some(i));
                }
            }
            Page::Actions => self.task(i),
            Page::Preview => self.leave_actions(),
            Page::Confirm => self.confirm_task(i),
            Page::Name => {
                if let Some(op) = self.s.work.named_operation() {
                    self.prepare(Request::Change(op));
                } else {
                    self.tell("Elige otro nombre válido.");
                }
            }
            Page::Apps if i == self.s.favorites.len() + 1 => self.files(None),
            Page::Apps | Page::Library => match self.s.app_at(i) {
                Some(app) => self.run_app(app, false),
                None => self.library(),
            },
            Page::LibraryOptions | Page::LibraryOrder => self.personalize(i),
            Page::Visibility => {
                if let Some(index) = self.s.app_at(i)
                    && let Some(draft) = &mut self.s.draft
                {
                    draft.toggle(&self.s.catalog[index]);
                    self.s.notice.clear();
                }
            }
            Page::Edit => {
                if let Some(app) = self.s.app_at(i) {
                    self.s.editor.toggle(app);
                    self.s.notice.clear();
                    if self.s.editor.candidate().is_some() {
                        self.s.nav.push(Page::Replace);
                        self.guard.show_replacement(now());
                    }
                }
            }
            Page::Replace => {
                if self.guard.can_replace(now()) && self.s.editor.replace(i) {
                    self.s.nav.back();
                    self.tell("Sustitución preparada. Falta guardar.");
                }
            }
            // In silence only the volume row is left.
            Page::Music => match i + MUSIC - count {
                0 => self.play(Command::Toggle),
                1 => self.play(Command::Previous),
                2 => self.play(Command::Next),
                3 => self.sound(None),
                4 => self.sound(Some(-5)),
                5 => self.sound(Some(5)),
                _ => self.setting("sound"),
            },
            Page::Controls => self.control(i),
            Page::DesktopStatus if self.s.startup == Startup::Stopped => {
                self.setting("startupapps")
            }
            Page::DesktopStatus => self.read_startup(Some(self.s.startup)),
            Page::Tray => self.tray_control(i),
            Page::Mixer => self.change_channel(i, mixer::Change::Toggle),
            Page::TrayIcons => self.choose_icon(i),
            Page::Options => self.option(i),
            Page::Settings if i == legion_panel::settings::HUB.len() => self.start_assistant(),
            Page::Settings if legion_panel::settings::HUB[i].0 == Page::Neo => self.open_neo(),
            Page::Settings => self.s.settings_page(legion_panel::settings::HUB[i].0),
            Page::Neo => self.neo_action(i),
            Page::Maintenance => self.maintenance_option(i),
            Page::Cleanup if i < 3 => self.s.maintenance.toggle(i),
            Page::Cleanup if i == 3 => {
                self.s.nav.back();
            }
            Page::Cleanup if self.s.maintenance.summary().is_some() => {
                self.s.nav.push(Page::CleanConfirm);
                self.confirm_after = now() + 500;
                self.rearm_pad();
            }
            Page::Cleanup => self.tell("Elige al menos un grupo para continuar."),
            Page::CleanConfirm if i == 0 => {
                self.s.nav.back();
            }
            Page::CleanConfirm => self.review_space(true),
            Page::Appearance if i == 9 => {
                self.s.discard_settings();
                self.s.nav.back();
            }
            Page::Controller if i == 4 || i == 6 && self.s.required_control().is_some() => {
                if self.s.prefs.no_pad {
                    self.tell("Activa «Leer el mando» en Panel y barra.");
                    return;
                }
                self.s.settings_page(Page::PadTest);
                self.s.nav.select(1);
                self.rearm_pad();
            }
            Page::Controller if i == 5 => self.s.reset_trial(),
            Page::Appearance | Page::Controller if i == count - 1 => {
                if self.s.apply_settings() {
                    self.s.nav.back();
                    if page == Page::Appearance
                        && self.from_home
                        && self.s.palette.is_none()
                        && !self.s.prefs.solid
                    {
                        self.view.home_background(self.s.prefs.theme, None);
                    }
                    self.rearm_pad();
                    self.tell("Cambios aplicados.");
                    self.save();
                }
            }
            Page::Appearance | Page::Controller | Page::FileSettings | Page::Touch => {
                if page == Page::Touch && i >= 2 {
                    self.slider_hint()
                } else {
                    self.adjust(i, 1)
                }
            }
            Page::PadTest if i == 0 => self.s.diagnostic = Default::default(),
            Page::PadTest => self.leave_test(),
            Page::Dock => {
                if i == 0 {
                    self.s.prefs.reserved = !self.s.prefs.reserved;
                } else {
                    self.s.prefs.modules.toggle(i - 1);
                }
                self.save();
            }
            Page::Help => {
                if let Some(link) = HELP[i].link {
                    self.s.nav.tab(link.tab());
                    if link == Page::Files {
                        self.files(None)
                    } else {
                        self.s.nav.push(link);
                    }
                }
            }
            Page::Game if i == 0 => {
                self.s.nav.back();
            }
            Page::Game => {
                match self.s.game.take() {
                    Some(Game::App(index)) => self.run_app(index, true),
                    Some(Game::Window(w)) => {
                        self.transfer(w);
                        self.leave_for_game();
                    }
                    None => {}
                }
                if self.visible && self.s.nav.page() == Page::Game {
                    self.s.nav.back();
                }
            }
        }
    }

    /// What X and the round button of the header do.
    fn context(&mut self) {
        match self.s.nav.page() {
            Page::Confirm if !self.s.work.reviewing() && self.s.work.review.is_some() => {
                self.s.work.begin_review();
                self.s.nav.select(0);
                self.confirm_after = now() + 350;
                self.rearm_pad();
            }
            Page::Controls => self.s.nav.push(Page::Tray),
            Page::Tray => {
                self.next_details = 0;
                self.next_update = 0;
            }
            Page::TrayIcons => self.read_area(),
            Page::Mixer => self.read_mixer(),
            Page::DesktopStatus => self.read_status(),
            Page::Dock => {
                self.s.prefs.modules = Default::default();
                self.tell("Accesos de la barra restablecidos.");
                self.save();
            }
            Page::Options => self.s.settings_page(Page::Appearance),
            Page::Maintenance => self.review_space(false),
            Page::Appearance | Page::Controller => self.s.reset_selection(),
            Page::Windows if !self.s.windows.is_empty() => self.window_menu(self.s.nav.selected()),
            Page::Windows => {
                self.refresh_windows();
                self.s.nav.select(0);
                self.tell("Lista actualizada.");
            }
            Page::Library if !self.s.query.is_empty() => self.library(),
            Page::Library if self.s.typing => self.typing(false),
            Page::Library => self.s.nav.push(Page::LibraryOptions),
            Page::Visibility => self.end_organization(true),
            Page::Apps => self.library(),
            Page::Files if self.s.files.home() => {
                if self.s.files.drives() {
                    self.read_folder(None);
                }
            }
            Page::Files if self.s.files.is_drive_list() || self.s.files.failed => self.reload(),
            Page::Files if self.s.files.selecting() && !self.s.typing => self.file_menu(None),
            Page::Files if self.s.files.deeper() => self.search_below(),
            Page::Files if !self.s.files.query.is_empty() => self.filter_files(""),
            Page::Files if self.s.typing => self.typing(false),
            Page::Files if !self.s.files.failed => self.file_menu(
                self.s
                    .files
                    .at(self.s.nav.selected())
                    .map(|_| self.s.nav.selected()),
            ),
            Page::Name => self.s.work.name.clear(),
            Page::Edit => self.end_edit(true),
            _ => {}
        }
    }
    fn cancel_copy(&mut self) {
        if !self.s.can_cancel_copy()
            || now() < self.confirm_after
            || !self.active()
            || !self.view.card_ready()
        {
            return;
        }
        if let (Some(transfer), Some(copy)) = (&self.copy, &mut self.s.copy) {
            // Keep the receiver until the worker reports the real outcome.
            transfer.job.cancel.store(true, Ordering::Release);
            copy.stage = CopyStage::Cancelling;
            self.rearm_pad();
            self.render();
        }
    }

    fn leave_test(&mut self) {
        self.s.nav.back();
        self.rearm_pad();
    }

    fn act(&mut self, a: Action) {
        if self.s.work.busy {
            return;
        }
        if !self.permitted() || !self.active() {
            return;
        }
        if let Some(board) = self.s.board.as_mut() {
            let effect = board.pad(a);
            self.board_action(effect);
            return;
        }
        let page = self.s.nav.page();
        match a {
            Action::Back if page == Page::Neo => self.stop_neo(),
            Action::Left | Action::Right | Action::NextPage | Action::PrevPage
                if page == Page::Neo =>
            {
                self.s
                    .neo
                    .step(matches!(a, Action::Right | Action::NextPage));
            }
            Action::Help if page == Page::Neo => return,
            Action::Back if page == Page::PadTest => self.leave_test(),
            Action::Help if matches!(page, Page::Cleanup | Page::CleanConfirm) => return,
            Action::Help if matches!(page, Page::Appearance | Page::Controller | Page::PadTest) => {
                self.tell("Vuelve para salir sin guardar.");
            }
            Action::PrevPage | Action::NextPage
                if page == Page::Confirm && self.s.work.reviewing() =>
            {
                self.s.work.step_review(a == Action::NextPage);
                self.confirm_after = now() + 350;
            }
            Action::PrevPage | Action::NextPage | Action::Left | Action::Right
                if page == Page::Preview =>
            {
                self.step_preview(matches!(a, Action::NextPage | Action::Right));
            }
            Action::Back if page == Page::Name && self.s.typing => self.typing(false),
            Action::Back
                if matches!(
                    page,
                    Page::Confirm | Page::Name | Page::Actions | Page::Preview
                ) =>
            {
                self.leave_actions()
            }
            Action::Help if matches!(page, Page::Confirm | Page::Actions | Page::Preview) => return,
            Action::Help if matches!(page, Page::Edit | Page::Visibility) => {
                self.promote(self.s.nav.selected())
            }
            Action::PrevTab | Action::NextTab | Action::Help if self.editing() => self.edit_hint(),
            Action::Back if page == Page::Files && self.s.typing => self.typing(false),
            Action::Back if page == Page::Files && !self.s.files.query.is_empty() => {
                self.filter_files("")
            }
            Action::Back if page == Page::Files && self.s.files.selecting() => {
                self.s.files.end_selection()
            }
            Action::Back if page == Page::Files => self.parent_folder(),
            Action::Left | Action::Right if page == Page::Files && !self.s.typing => {
                if self.s.file_tabs.second() != (a == Action::Right) {
                    self.switch_files(false);
                }
            }
            Action::Back if page == Page::Edit => self.end_edit(false),
            Action::Back if page == Page::Visibility => self.end_organization(false),
            Action::Back if page == Page::Replace => self.cancel_replacement(),
            Action::Back if page == Page::Library && self.s.typing => self.typing(false),
            Action::Back if page == Page::Library && !self.s.query.is_empty() => self.library(),
            // The arrows of the touch keyboard, which has no others.
            Action::Left | Action::Right if self.s.typing => {
                let count = self.s.items();
                self.s.nav.step(a == Action::Right, count)
            }
            Action::Context => self.context(),
            _ => {
                let count = self.s.items();
                match self.s.nav.act(a, count) {
                    Effect::Return => self.back_to_origin(),
                    Effect::Choose(i) => self.choose(i),
                    Effect::Adjust(i, by) => self.adjust(i, by),
                    Effect::Context(_) => self.context(),
                    Effect::Stay => {}
                }
            }
        }
        self.render();
    }

    fn toggle_mark(&mut self, at: usize) {
        if !self.s.files.toggle_mark(at) {
            self.tell("Ese elemento no se puede seleccionar.");
        }
    }

    fn sort_files(&mut self) {
        if self.s.nav.page() == Page::Files && !self.s.typing && self.s.files.searchable() {
            let at = self.s.files.cycle_sort(self.s.nav.selected());
            self.s.nav.select(at);
            self.tell(&format!("Orden · {}", self.s.files.sort_label()));
        }
    }

    fn filter_files(&mut self, text: &str) {
        let at = self.s.files.filter(text, self.s.nav.selected());
        self.s.nav.select(if self.s.typing { 0 } else { at });
    }
    pub fn search(&mut self, c: char) {
        if !self.searching() || !self.permitted() || !self.active() {
            return;
        }
        if let Some(board) = self.s.board.as_mut() {
            let cap = if c == '\u{8}' {
                Cap::Erase
            } else {
                Cap::Char(c)
            };
            let effect = board.apply(cap);
            unsafe {
                SetFocus(self.hwnd);
            }
            self.board_action(effect);
            return;
        }
        if self.s.nav.page() == Page::Name {
            self.s.work.type_char(c);
            unsafe {
                SetFocus(self.hwnd);
            }
            self.render();
            return;
        }
        let files = self.s.nav.page() == Page::Files;
        let mut query = if files {
            self.s.files.query.clone()
        } else {
            self.s.query.clone()
        };
        if c == '\u{8}' {
            query.pop();
        } else if c == ' ' && query.is_empty() {
            // Y writes it on the touch keyboard, and Y is what brings it out.
            return;
        } else if query.chars().count() < 32 && !c.is_control() {
            query.push(c)
        } else {
            return;
        }
        unsafe {
            SetFocus(self.hwnd);
        }
        if files {
            self.filter_files(&query)
        } else {
            self.s.search(&query);
        }
        // With the pad of the keyboard, B may come right after a letter.
        if !self.s.keys {
            self.rearm_pad();
        }
        self.render();
    }
    /// Reuse the same commands as the menu and the same confirmation screen.
    /// No filesystem action consumes text or paths from the system clipboard.
    pub fn file_key(&mut self, v: u16, control: bool, shift: bool) -> bool {
        if !self.s.can_switch_files() || !self.active() || !self.view.card_ready() {
            return false;
        }
        let at = Some(self.s.nav.selected());
        let choosing = self.s.files.selecting();
        let mark = (control || choosing) && !shift && v == VK_SPACE;
        if mark || control && !shift && v == VK_A {
            if !self.permitted() || !self.s.files.select() {
                return true;
            }
            if mark {
                self.toggle_mark(self.s.nav.selected());
            } else {
                self.s.files.mark_all();
            }
            self.render();
            return true;
        }
        let (command, selection) = match (control, shift, v) {
            (false, false, VK_F6) if self.s.file_window() => {
                if self.permitted() {
                    self.split_files();
                    self.render();
                }
                return true;
            }
            (true, _, VK_TAB) | (true, false, VK_W) => {
                if !self.permitted() {
                    return true;
                }
                self.switch_files(v == VK_W);
                self.render();
                return true;
            }
            (true, false, VK_C) => (Task::Copy, at),
            (true, true, VK_D) => (Task::Duplicate, at),
            (true, false, VK_X) => (Task::Move, at),
            (true, false, VK_V) => (Task::Paste, None),
            (true, true, VK_N) => (Task::NewFolder, None),
            (true, false, VK_N) => (Task::NewText, None),
            (true, false, VK_Z) => (Task::Undo, None),
            (true, false, VK_I) | (false, false, VK_SPACE) => {
                let Some(item) = self.s.files.item(self.s.nav.selected()) else {
                    return false;
                };
                (
                    if item.previewable() {
                        Task::Inspect
                    } else {
                        Task::Info
                    },
                    at,
                )
            }
            (false, false, VK_F2)
                if self.s.files.item(self.s.nav.selected()).is_some()
                    && !self.s.files.read_only() =>
            {
                (Task::Rename, at)
            }
            (false, false, VK_DELETE) => (Task::Trash, at),
            _ => return false,
        };
        if !self.permitted() {
            return true;
        }
        let Some(menu) = self.s.file_actions(selection) else {
            return true;
        };
        if command == Task::Paste && !choosing && self.s.paste_here().is_none() {
            self.tell(if self.s.work.transfer.is_none() {
                "Copia o mueve un elemento dentro de Archivos."
            } else {
                "Elige otro destino para pegar en Archivos."
            });
        } else if let Some(i) = menu.entries.iter().position(|&entry| entry == command) {
            self.open_menu(menu);
            self.task(i);
        } else if command == Task::Trash && !self.s.files.has_bin() {
            self.tell(NO_BIN);
        }
        self.render();
        true
    }

    pub fn tab_focus(&mut self, reverse: bool) {
        self.rearm_pad();
        self.view.tab(reverse)
    }
    pub fn wheel(&mut self, delta: i16) {
        self.wheel_delta += i32::from(delta);
        if self.wheel_delta.abs() >= 120 {
            let action = if self.wheel_delta < 0 {
                Action::NextPage
            } else {
                Action::PrevPage
            };
            self.wheel_delta %= 120;
            self.page_by_touch(action);
        }
    }
    pub fn page_by_touch(&mut self, a: Action) {
        if self.s.board.is_some() {
            return;
        }
        if matches!(self.s.nav.page(), Page::Preview | Page::Neo) {
            return self.keyboard(a);
        }
        let start = self.s.nav.start();
        let size = self.s.nav.per_page();
        if (a == Action::PrevPage && start > 0)
            || (a == Action::NextPage && start + size < self.s.items())
        {
            self.keyboard(a)
        }
    }
    pub fn keyboard(&mut self, a: Action) {
        // Steam and some desktop profiles also generate keyboard events.
        // Escape is the only keyboard shortcut while testing the controller.
        if self.s.nav.page() == Page::PadTest && a != Action::Back {
            return;
        }
        self.rearm_pad();
        if self.guard.is_echo(a, now()) {
            return;
        }
        if a == Action::Confirm
            && let Some(id) = self.view.focused()
        {
            self.press(id, false);
            return;
        }
        unsafe {
            SetFocus(self.hwnd);
        }
        if let Some(board) = self.s.board.as_mut() {
            let effect = if board.voice.modal() {
                board.pad(a)
            } else {
                match a {
                    Action::Confirm => kb::Effect::Done,
                    Action::Left => board.apply(Cap::Left),
                    Action::Right => board.apply(Cap::Right),
                    Action::Up | Action::Down => kb::Effect::Result(a == Action::Down),
                    _ => board.pad(a),
                }
            };
            self.board_action(effect);
            return;
        }
        self.act(a)
    }
    pub fn click(&mut self, id: usize, h: isize, again: bool) {
        if self.view.owns(id, h) {
            self.rearm_pad();
            self.press(id, again)
        }
    }
    /// `again` is the second of two quick taps. It only counts where repeating
    /// makes sense: elsewhere it would land on whatever the first one opened.
    fn press(&mut self, id: usize, again: bool) {
        if self.s.work.busy {
            return;
        }
        if !self.permitted() || !self.active() {
            return;
        }
        if let Some(board) = self.s.board.as_mut() {
            if id >= kb::FIRST {
                let repeated = board.cap(id - kb::FIRST).is_some_and(Cap::repeats);
                if !repeated && (again || !self.guard.accepts(id as u64, now(), 210)) {
                    return;
                }
                unsafe {
                    SetFocus(self.hwnd);
                }
                let effect = board.press(id);
                self.board_action(effect);
            } else if !again
                && !board.voice.modal()
                && !matches!(board.field, kb::Field::Name | kb::Field::Question)
                && (CARD..CARD + self.s.items()).contains(&id)
                && self.guard.accepts(id as u64, now(), 210)
            {
                let index = id - CARD;
                // Keep the search in list mode while resolving the displayed
                // row. In particular an empty search may use a different order.
                self.s.nav.select(index);
                self.choose(index);
                self.render();
            }
            return;
        }
        if id >= kb::FIRST {
            return;
        }
        let action = match id {
            BACK | HEADER_BACK => Some(Action::Back),
            ACCEPT => Some(Action::Confirm),
            PREV_PAGE => Some(Action::PrevPage),
            NEXT_PAGE => Some(Action::NextPage),
            EXTRA => Some(Action::Context),
            _ => None,
        };
        let (count, start) = (self.s.items(), self.s.nav.start());
        let repeats = match id {
            MORE.. if matches!(self.s.nav.page(), Page::Edit | Page::Visibility) => false,
            PREV | NEXT | PREV_PAGE | NEXT_PAGE | LESS.. => true,
            // Skipping songs and changing the volume, but not pausing or muting.
            CARD..DEEPER => {
                let item = start + id - CARD + MUSIC - count.min(MUSIC);
                self.s.nav.page() == Page::Music && matches!(item, 1 | 2 | 4 | 5)
            }
            _ => false,
        };
        let time = now();
        let echo = action.or_else(|| (CARD..DEEPER).contains(&id).then_some(Action::Confirm));
        if again && !repeats
            || echo.is_some_and(|key| self.guard.is_echo(key, time))
            || !self
                .guard
                .accepts(id as u64, time, if repeats { 70 } else { 210 })
        {
            return;
        }
        unsafe {
            SetFocus(self.hwnd);
        }
        if let Some(action) = action {
            if id == EXTRA && self.s.nav.page() == Page::Windows {
                self.reload();
                return;
            }
            if id == EXTRA
                && self.s.nav.page() == Page::Files
                && !self.s.files.home()
                && !self.s.files.is_drive_list()
                && !self.s.files.failed
                && !self.s.typing
                && (self.s.files.query.is_empty() || self.s.files.selecting())
            {
                self.file_menu(None);
                self.render();
                return;
            }
            // X on the pad goes on to the folders below. Here it is a cross.
            if id == EXTRA && self.s.nav.page() == Page::Files && !self.s.files.query.is_empty() {
                self.filter_files("");
                self.render();
                return;
            }
            // As in any search box, the arrow leaves and the X clears.
            // While choosing it only steps back once.
            if id == HEADER_BACK && self.s.nav.page() == Page::Files && !self.s.files.selecting() {
                self.typing(false);
                self.filter_files("");
            }
            if id == HEADER_BACK && self.s.nav.page() == Page::Library {
                self.typing(false);
                self.s.query.clear();
            }
            return self.act(action);
        }
        match id {
            PREV | NEXT => self.s.nav.step(id == NEXT, count),
            SORT => self.sort_files(),
            TAB..SORT if self.editing() => self.edit_hint(),
            TAB..SORT => self.s.nav.tab(id - TAB),
            FIND => self.typing(true),
            FILES => self.files(None),
            FILE_TAB => self.switch_files(false),
            FILE_OTHER if self.s.file_window() => self.switch_files(false),
            FILE_SPLIT if self.s.file_window() => self.split_files(),
            FILE_EXIT if self.s.file_window() => {
                if self.s.nav.back() == Effect::Return {
                    self.back_to_origin();
                    return;
                }
                self.rearm_pad();
            }
            FILE_PLACE..FILE_SPLIT if self.s.file_window() => {
                if self.s.files.jump(id - FILE_PLACE) {
                    self.read_folder(None);
                    self.rearm_pad();
                }
            }
            DEEPER => self.search_below(),
            PASTE_HERE => {
                if let Some(op) = self.s.paste_here() {
                    self.prepare(Request::Change(op.clone()));
                }
            }
            CARD..DEEPER => self.choose(start + id - CARD),
            MORE.. if matches!(self.s.nav.page(), Page::Edit | Page::Visibility) => {
                self.promote(start + id - MORE)
            }
            MORE.. if self.s.nav.page() == Page::Files => self.file_menu(Some(start + id - MORE)),
            MORE.. if self.s.nav.page() == Page::Windows => self.window_menu(start + id - MORE),
            LESS..MORE => self.adjust(start + id - LESS, -1),
            MORE.. => self.adjust(start + id - MORE, 1),
            _ => {}
        }
        self.render();
    }
    /// A tap on the desktop behind closes the panel, like any menu.
    pub fn behind(&mut self, up: bool, point: isize) {
        if self.s.work.busy {
            self.leaving = false;
            return;
        }
        let hit = self.view.outside(point) && now().saturating_sub(self.opened) >= 350;
        if !up {
            // The pad can be set to move the mouse: that click is not a tap.
            let pads = if from_touch() {
                [None; 4]
            } else {
                read_pad(self.slot)
            };
            let held = |pad: &legion_panel::input::Sample| pad.held_control().is_some();
            self.leaving = hit && !pads.iter().flatten().any(held);
        } else if std::mem::take(&mut self.leaving) && hit {
            if self.editing() {
                self.edit_hint();
                self.render();
            } else {
                self.back_to_origin();
            }
        }
    }

    pub fn tick(&mut self) {
        if !self.visible {
            return;
        }
        if !self.active() {
            self.hide();
            return;
        }
        let t = now();
        if t >= self.next_check {
            if !self.permitted() {
                return;
            }
            self.next_check = t + 450;
        }
        let mut repaint = self.update_tray(t);
        repaint |= self.poll_maintenance(t);
        repaint |= self.poll_neo();
        self.watch_light(t);
        repaint |= voice::poll(&mut self.dictation, self.s.board.as_mut());
        if !self.visible {
            return;
        }
        repaint |= self.finish_jobs();
        repaint |= self.poll_hint(t);
        if !self.view.moving() && (self.take_apps() | std::mem::take(&mut self.news)) {
            self.dress();
            repaint = true;
        }
        if t >= self.next_update {
            repaint |= self.poll_status();
        }
        if t >= self.next_look && !self.view.moving() {
            repaint |= self.look_for_keyboard(t);
        }
        if !self.s.notice.is_empty() && t >= self.expires {
            self.s.notice.clear();
            repaint = true
        }
        if t >= self.next_second {
            self.next_second = t + 1000;
            // The position of the song moves on.
            let sounding = self.s.song.as_ref().is_some_and(Song::sounding);
            repaint |= sounding && self.s.nav.page() == Page::Music;
        }
        repaint |= self.poll_pad(t);
        if repaint {
            self.render()
        }
        self.view.tick();
    }

    /// True if what is known of the pad changed.
    fn poll_pad(&mut self, t: u64) -> bool {
        if !self.visible || self.s.prefs.no_pad {
            return false;
        }
        if self.chord_held {
            let pressed = |key: u16| unsafe { GetAsyncKeyState(key as i32) } < 0;
            if pressed(VK_CONTROL) || pressed(VK_SHIFT) || pressed(VK_F10) {
                return false;
            }
            self.chord_held = false;
        }
        if t < self.next_scan {
            return false;
        }
        let pads = read_pad(self.slot);
        // Only timestamp a sample after the driver call has actually returned.
        let sampled = now();
        if !self.active() {
            self.hide();
            return false;
        }
        if self.s.nav.page() == Page::PadTest {
            // This branch deliberately bypasses normal actions, even on a
            // button release. Never feed an unfinished trial back into Input.
            self.slot = pads.iter().position(Option::is_some);
            self.next_scan = sampled + if self.slot.is_none() { 600 } else { 1 };
            let raw = self.slot.and_then(|i| pads[i]).unwrap_or_default();
            let profile = self.s.trial();
            let d = &mut self.s.diagnostic;
            let old = (d.slot(), d.count(), d.held, d.recent, d.peaks);
            d.sample(sampled, self.slot, raw, profile);
            self.s.pad = if self.slot.is_some() {
                Pad::Ready
            } else {
                Pad::Missing
            };
            if d.long_back(sampled) {
                self.leave_test();
                return true;
            }
            return old != (d.slot(), d.count(), d.held, d.recent, d.peaks);
        }
        let profile = if self.s.board.is_some() || self.s.typing || self.s.nav.page() == Page::Neo {
            self.s.prefs.profile.reserved()
        } else {
            self.s.prefs.profile
        };
        self.input.configure(profile);
        let event = self
            .input
            .poll_panel(sampled, pads, self.s.voice_shortcut());
        self.slot = self.input.slot();
        self.next_scan = sampled + if self.slot.is_none() { 600 } else { 1 };
        if self.s.nav.page() == Page::Controller && self.s.diagnostic.slot() != self.slot {
            self.s.diagnostic = Default::default();
        }
        let held = self
            .slot
            .and_then(|i| profile.calibrated(pads[i]?).held_control());
        let waiting = held.filter(|_| !self.input.ready() && !self.s.keys);
        self.held_since = waiting.and(self.held_since.or(Some(sampled)));
        let long = self.held_since.is_some_and(|since| sampled - since > HELD);
        let pad = match waiting {
            _ if self.slot.is_none() => Pad::Missing,
            Some(control) if long => Pad::Held(control),
            _ => Pad::Ready,
        };
        let changed = std::mem::replace(&mut self.s.pad, pad) != pad;
        // The touch keyboard follows the pad as well: here B only closes it.
        let ours = |a: &Action| !self.s.keys || *a == Action::Back;
        let action = match event {
            Some(Press::Speak) => {
                if self.s.voice_shortcut() && self.may_write() {
                    if self.s.nav.page() != Page::Neo {
                        self.open_neo();
                    }
                    // Recheck after resolving the local pairing. A focus
                    // change must not let an old release start a recording.
                    if self.active() && self.s.voice_shortcut() {
                        // R3 always dictates one reviewed phrase. A live call
                        // requires its own separate, explicit choice.
                        self.neo_action(if self.s.neo.linked { 4 } else { 0 });
                    }
                    return true;
                }
                return changed;
            }
            Some(Press::Navigate(action)) if ours(&action) => action,
            _ => return changed,
        };
        unsafe {
            SetFocus(self.hwnd);
        }
        self.guard.record_pad(action, sampled);
        if action == Action::Help && self.searching() && self.s.board.is_none() {
            self.typing(true);
            self.render();
            return false;
        }
        if self.s.nav.accepts_pad(action) {
            self.act(action);
            return false;
        }
        self.tell("Desde el mando no se puede. Toca la opción o pulsa Intro.");
        true
    }

    fn render(&mut self) {
        if !self.visible || self.exit {
            return;
        }
        if let Some(assistant) = &self.assistant {
            let p = self
                .s
                .palette
                .unwrap_or_else(|| self.s.look().palette(self.s.clock.hour));
            self.view.reduced = self.s.look().reduced();
            self.view
                .show(assistant.guide.frame(p, self.w, self.h), self.s.prefs.solid);
            return;
        }
        self.request_apps();
        let page = self.s.nav.page();
        if page != Page::Neo && self.s.neo.phase() != Phase::Idle {
            self.clear_neo();
        }
        if page == Page::Maintenance && matches!(self.s.maintenance.scan, Scan::Idle) {
            self.review_space(false);
        } else if !matches!(page, Page::Maintenance | Page::Cleanup | Page::CleanConfirm)
            && !matches!(self.s.maintenance.scan, Scan::Idle)
        {
            self.leave_maintenance();
        }
        if self.s.pending_settings.is_some()
            && !matches!(
                self.s.nav.page(),
                Page::Appearance | Page::Controller | Page::PadTest
            )
        {
            self.s.discard_settings();
            self.rearm_pad();
        }
        self.s.sync_file_layout();
        if self.s.nav.page() == Page::Files && !self.s.files.home() && !self.s.files.is_drive_list()
        {
            let start = self.s.nav.start();
            for index in start..self.s.items().min(start + self.s.nav.per_page()) {
                if let Some(kind) = self.s.files.at(index).and_then(|entry| entry.icon_type()) {
                    let source = Source::FileType(kind);
                    self.icons.ask(&source);
                    if let Some(icon) = self.icons.get(&source).and_then(|f| f.icon.clone()) {
                        self.s.file_icons.insert(kind, icon);
                    }
                }
            }
        }
        if self.s.nav.page() != Page::DesktopStatus {
            self.status = None;
            self.s.report = legion_panel::shell_policy::Report::Reading;
        } else if self.status.is_none()
            && self.s.report == legion_panel::shell_policy::Report::Reading
        {
            // Help may interrupt a sample. Take two fresh readings on return.
            self.read_status();
        }
        if self.s.nav.page() != Page::Mixer {
            self.clear_mixer();
        }
        if self.s.nav.page() != Page::TrayIcons {
            self.area = None;
            self.area_after = 0;
            self.icon_action = None;
            self.s.area = area::Listing::Loading;
        }
        if self.s.nav.page() != Page::Tray {
            self.details = None;
            self.next_details = 0;
            self.s.tray = tray::Details::default();
        }
        if self.s.nav.page() != Page::Preview {
            self.preview = None;
            self.s.work.preview = Preview::Info;
        }
        if !matches!(
            self.s.nav.page(),
            Page::Files | Page::Help | Page::Actions | Page::Confirm | Page::Name | Page::Preview
        ) {
            self.leave_files();
        }
        if !self.searching() {
            self.typing(false);
            // Nobody looks at it from here: finding it on return is something new.
            self.out = false;
        }
        let count = self.s.items();
        self.s.nav.clamp(count);
        if self.s.nav.page() == Page::Files {
            self.file_at = self.s.nav.selected();
        }
        self.plan_hint();
        self.s.now = media::filetime_now();
        let frame = frame(&self.s, self.w, self.h);
        self.view.reduced = self.s.look().reduced();
        self.view.show(frame, self.s.prefs.solid);
    }
}

fn sources(catalog: &[App]) -> Vec<[Option<Source>; 2]> {
    let source = |app: &App| app.icon_sources().map(|key| key.map(Source::Item));
    catalog.iter().map(source).collect()
}

/// Something readable in the identifier of a player that Windows does not know.
fn player_name(app: &str) -> &str {
    let name = app.rsplit(['!', '\\', '/']).next().unwrap_or(app);
    let name = stem(name);
    if legible(name) { name } else { "Reproductor" }
}

/// Whether Windows has its own desktop up, and with it a taskbar.
fn explorer() -> bool {
    unsafe { !GetShellWindow().is_null() }
}

fn load_preferences() -> Preferences {
    legion_panel::profile::load_appearance()
        .as_deref()
        .map(parse_preferences)
        .unwrap_or_default()
}
fn parse_preferences(text: &str) -> Preferences {
    let mut p = Preferences::default();
    let mut words = text.split_whitespace();
    if words.next() != Some("v1") {
        return p;
    }
    for on in [&mut p.solid, &mut p.previews, &mut p.no_pad] {
        *on = words.next() == Some("1");
    }
    for side in [&mut p.left, &mut p.right] {
        let raise = words.next().and_then(|s| s.parse::<i32>().ok());
        *side = raise.unwrap_or(0).clamp(-2, 2);
    }
    p.dock = words.next() == Some("1");
    // Keep an existing floating strip floating. The first activation on
    // a new installation reserves its own space beside the native taskbar.
    p.reserved = words.next().map_or(!p.dock, |word| word == "1");
    p.theme = legion_panel::home::Theme::from_code(
        words
            .next()
            .and_then(|v| v.parse().ok())
            .unwrap_or_default(),
    );
    p.modules = words
        .next()
        .and_then(|v| v.parse().ok())
        .and_then(legion_panel::dock::Modules::from_code)
        .unwrap_or_default();
    p.taskbar = words.next() == Some("1");
    p.read_extension(words);
    p
}
fn format_preferences(p: &Preferences) -> String {
    format!(
        "v1 {} {} {} {} {} {} {} {} {} {} {}\n",
        p.solid as u8,
        p.previews as u8,
        p.no_pad as u8,
        p.left,
        p.right,
        p.dock as u8,
        p.reserved as u8,
        p.theme as u8,
        p.modules.code(),
        p.taskbar as u8,
        p.extension()
    )
}
fn save_preferences(p: &Preferences) -> bool {
    legion_panel::profile::save_appearance(&format_preferences(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use legion_panel::files::Stop;

    #[test]
    fn pending_sound_actions_do_not_change_the_reading_under_the_guide() {
        let mut shell = Shell::new(null_mut(), true);
        shell.s.nav.push(Page::Controls);
        let reading = Some((8, false));
        shell.s.volume = reading;
        shell.start_assistant();
        assert!(shell.assistant.is_some());
        for action in [Some(-5), Some(5), None] {
            shell.sound(action);
            assert_eq!(shell.s.volume, reading);
        }
    }

    #[test]
    fn trimming_inactive_images_keeps_pin_order_and_file_sessions() {
        let mut shell = Shell::new(null_mut(), false);
        let image = std::rc::Rc::new(legion_panel::canvas::Image::new(32, 32, 0xffaa_bbcc));
        shell.s.icons = vec![Some(image.clone()); shell.s.catalog.len()];
        shell.s.favorites = vec![2, 0];
        shell.s.file_icons.insert("pdf", image.clone());
        let pins = shell.pins();
        let saved = shell.s.prefs.clone();
        let page = shell.s.nav.page();
        shell.trim_images();
        assert_eq!(shell.pins(), pins);
        assert_eq!(shell.s.icons.iter().flatten().count(), 2);
        assert!(shell.s.file_icons.is_empty());
        assert_eq!(shell.s.favorites, [2, 0]);
        assert_eq!(shell.s.prefs, saved);
        assert_eq!(shell.s.nav.page(), page);
    }

    #[test]
    fn standalone_dock_collects_start_after_the_overlay_closes() {
        let mut shell = Shell::new(std::ptr::null_mut(), false);
        shell.s.prefs.dock = true;
        assert!(!shell.s.rehearsal);
        assert!(!shell.s.catalog.is_empty());
        let (sender, receiver) = mpsc::channel();
        shell.apps = Some(receiver);
        sender.send(Vec::new()).unwrap();
        shell.visible = true;
        assert!(!shell.refresh_pins(None));
        assert!(shell.apps.is_some());
        shell.visible = false;
        assert!(shell.refresh_pins(None));
        assert!(shell.apps.is_none() && shell.s.catalog.is_empty());
        assert!(!shell.refresh_pins(None));
    }

    #[test]
    fn retiring_the_icon_worker_refreshes_the_dock_once_without_a_new_catalog() {
        let mut shell = Shell::new(std::ptr::null_mut(), false);
        shell.s.prefs.dock = true;
        shell.s.favorites.clear();
        shell.forget_tasks();
        assert!(shell.refresh_pins(None));
        assert_eq!(shell.s.icons.len(), shell.s.catalog.len());
        assert!(!shell.refresh_pins(None));
    }

    #[test]
    fn a_favorite_becomes_reachable_as_soon_as_its_icon_arrives() {
        let mut shell = Shell::new(null_mut(), false);
        shell.s.catalog[0].exe = "T3 Code.exe".into();
        shell.s.favorites = vec![0];
        shell.s.icons = vec![None];
        shell.running.push(Window {
            hwnd: 1,
            pid: 7,
            exe: "t3 code.EXE".into(),
            title: String::new(),
        });
        let favorite = |shell: &Shell| shell.running_items().next().unwrap().1.favorite;
        assert_eq!(favorite(&shell), None);
        shell.s.icons[0] = Some(std::rc::Rc::new(legion_panel::canvas::Image::new(8, 8, 0)));
        assert_eq!(favorite(&shell), Some(0));
        shell.s.favorites.clear();
        assert_eq!(favorite(&shell), None);
    }

    #[test]
    fn closing_the_panel_keeps_what_the_bar_knew_and_a_lock_forgets_it() {
        let mut shell = Shell::new(std::ptr::null_mut(), false);
        shell.running.push(Window {
            hwnd: 1,
            pid: 7,
            exe: "Editor.exe".into(),
            title: String::new(),
        });
        shell.s.home_open[2] = true;
        shell.icons.signals.sound = Some((20, true));
        shell.s.volume = Some((55, false));
        shell.next_tasks = u64::MAX;
        shell.hide();
        assert_eq!(shell.running.len(), 1);
        assert!(shell.s.home_open[2] && shell.next_tasks == 0);
        assert_eq!(shell.signals().sound, Some((55, false)));
        shell.forget_tasks();
        assert!(shell.running.is_empty() && !shell.s.home_open[2]);
        assert_eq!(shell.signals().sound, None);
    }

    #[test]
    fn a_game_closes_the_panel_but_leaves_the_desktop_waiting() {
        let mut shell = Shell::new(std::ptr::null_mut(), false);
        shell.visible = true;
        shell.leave_for_game();
        assert!(!shell.exit);
        shell.visible = false;
        shell.s.rehearsal = true;
        shell.leave_for_game();
        assert!(!shell.exit);
        shell.s.rehearsal = false;
        shell.leave_for_game();
        assert!(shell.exit);
    }

    #[test]
    fn a_follow_up_job_is_polled_with_its_own_clock() {
        let (sender, receiver) = mpsc::channel();
        let job = Job {
            receiver,
            deadline: Deadline {
                session: SESSION.id(),
                started: now(),
            },
            cancel: Arc::new(AtomicBool::new(false)),
            limit: Some(Deadline::TIMEOUT_MS),
            beat: None,
        };
        // A frame timestamp taken before the follow-up starts would fail
        // the strict deadline. The pending read must instead stay alive.
        let earlier = job.deadline.started.wrapping_sub(1);
        assert!(!job.deadline.current(&SESSION, earlier));
        assert_eq!(job.poll(), None);
        sender.send(42).unwrap();
        assert_eq!(job.poll(), Some(Some(42)));
        drop(sender);
        assert_eq!(job.poll(), Some(None));
    }

    #[test]
    fn an_unknown_brightness_is_read_again_and_only_told_to_who_changes_it() {
        let mut shell = Shell::new(std::ptr::null_mut(), false);
        // Long gone: no job started here can reach the screen of anyone.
        shell.session = SESSION.id().wrapping_sub(1);
        let answer = |shell: &mut Shell, level: Option<u8>| {
            let (sender, receiver) = mpsc::channel();
            sender.send(level).unwrap();
            shell.light = Some(Job {
                receiver,
                deadline: Deadline {
                    session: shell.session,
                    started: 0,
                },
                cancel: Arc::default(),
                limit: None,
                beat: None,
            });
            shell.finish_jobs();
        };
        shell.s.brightness = Some(40);
        shell.s.nav.tab(3);
        shell.watch_light(5000);
        assert!(shell.light.is_some() && !shell.changing);
        answer(&mut shell, None);
        assert_eq!(shell.s.brightness, Some(40));
        shell.watch_light(5999);
        assert!(shell.light.is_none());
        for time in [6000, 7000] {
            shell.watch_light(time);
            assert!(shell.light.is_some());
            answer(&mut shell, None);
        }
        // Three times is enough, and nobody asked.
        assert_eq!(shell.s.brightness, None);
        assert!(shell.s.notice.is_empty());
        shell.watch_light(9000);
        assert!(shell.light.is_none());
        // Touched before it is known: it counts from the level that comes.
        shell.send_light();
        shell.dim(5);
        shell.dim(5);
        assert_eq!(shell.dimming, 10);
        answer(&mut shell, Some(40));
        assert_eq!(shell.s.brightness, Some(50));
        assert!(shell.light.is_some() && shell.changing);
        answer(&mut shell, None);
        assert_eq!(shell.s.brightness, None);
        assert_eq!(shell.s.notice, NO_LIGHT);
        // Another page, or another visit, starts over.
        shell.s.nav.tab(0);
        shell.watch_light(9100);
        assert_eq!((shell.light_tries, shell.next_light), (0, 0));
    }

    /// A known folder stands for any item: nothing here touches it.
    fn any_item() -> Item {
        let mut files = Browser::default();
        let entries = vec![files.at(0).unwrap().clone()];
        assert!(files.enter(0));
        let partial = false;
        files.finish(Some(Listing { entries, partial }), None);
        files.item(0).unwrap()
    }

    fn copying(shell: &mut Shell) -> (mpsc::Sender<Result<Change, &'static str>>, Arc<AtomicBool>) {
        let files = Browser::default();
        let item = any_item();
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        shell.s.copy = Some(Copying {
            extracting: false,
            item: item.clone(),
            destination: files.location.clone(),
            stage: CopyStage::Preparing,
            at: 0,
            of: 1,
        });
        shell.copy = Some(Transfer {
            job: Job {
                receiver,
                cancel: Arc::clone(&cancel),
                // Long gone, in another session: a copy does not care.
                deadline: Deadline {
                    session: SESSION.id().wrapping_sub(1),
                    started: 0,
                },
                limit: None,
                beat: None,
            },
            progress: Arc::default(),
            operation: Operation::Copy(item),
        });
        (sender, cancel)
    }

    #[test]
    fn hiding_the_panel_keeps_the_copy_and_only_leaving_cancels_it() {
        let mut shell = Shell::new(std::ptr::null_mut(), false);
        let (_sender, cancel) = copying(&mut shell);
        shell.hide();
        assert!(!shell.poll_copy() && shell.copy.is_some() && shell.s.copy.is_some());
        assert!(!cancel.load(Ordering::Acquire));
        assert!(shell.copy_holds_exit() && !shell.exit);
        shell.exit = true;
        shell.hide();
        assert!(cancel.load(Ordering::Acquire));
        assert!(shell.copy.is_none() && shell.s.copy.is_none());
    }

    #[test]
    fn a_fresh_file_snapshot_cannot_inherit_a_held_button_or_a_queued_click() {
        use legion_panel::input::Sample;
        let mut shell = Shell::new(null_mut(), false);
        shell.files(None);
        assert!(shell.s.files.enter(1));
        shell.s.files.finish(Some(Browser::default().list), None);
        shell.s.nav.select(2);
        let pads = |buttons| {
            [
                Some(Sample {
                    buttons,
                    ..Default::default()
                }),
                None,
                None,
                None,
            ]
        };
        for (now, buttons) in [(0, 0), (150, 0), (180, 0x1000)] {
            assert_eq!(shell.input.poll(now, pads(buttons)), None);
        }
        assert!(shell.input.ready());
        let queued = super::super::view::generation();
        shell.replace_listing(Browser::default().list);
        assert_eq!(shell.s.nav.selected(), 2);
        assert_ne!(super::super::view::generation(), queued);
        assert!(!shell.input.ready());
        assert_eq!(shell.input.poll(200, pads(0)), None);
        assert_eq!(shell.input.poll(360, pads(0)), None);
        assert_eq!(shell.input.poll(390, pads(0x1000)), None);
        assert_eq!(shell.input.poll(430, pads(0)), Some(Action::Confirm));
    }

    #[test]
    fn files_waits_where_it_was_left_with_what_can_be_pasted() {
        let empty = || Listing {
            entries: vec![],
            partial: false,
        };
        let mut shell = Shell::new(std::ptr::null_mut(), false);
        shell.files(None);
        assert!(shell.s.files.home());
        assert!(shell.s.files.enter(1));
        shell.s.files.finish(Some(empty()), None);
        shell.s.work.transfer = Some(Operation::Copy(any_item()));
        shell.s.work.name = "a medias".into();
        shell.hide();
        // Opening the panel hides it first, once more.
        shell.hide();
        assert!(shell.s.files.home() && shell.s.work.name.is_empty());
        shell.files(None);
        assert_eq!(shell.s.files.title(), "Documentos");
        assert!(shell.s.work.transfer.is_some());
        // It is not in front yet: the reading would be refused.
        assert!(shell.s.files.loading && shell.folder.is_none());
        shell.hide();
        shell.files(Some(0));
        assert_eq!(shell.s.files.title(), "Descargas");
    }

    #[test]
    fn what_was_typed_is_looked_for_below_from_every_way_in() {
        let one = || {
            let entries = vec![Browser::default().at(0).unwrap().clone()];
            let partial = false;
            Some(Listing { entries, partial })
        };
        // In a folder with just another, that has the second of these names.
        let typed = |text: &str| {
            let mut shell = Shell::new(std::ptr::null_mut(), false);
            // Long gone: nothing started here can read a folder of anyone.
            shell.session = SESSION.id().wrapping_sub(1);
            shell.files(Some(1));
            shell.s.files.finish(one(), None);
            shell.s.files.filter(text, 0);
            shell
        };
        type Way = fn(&mut Shell);
        let ways: [(&str, Way); 4] = [
            ("zzz", |shell| shell.choose(0)),
            ("descargas", Shell::context),
            ("zzz", |shell| {
                shell.typing(true);
                shell.board_action(kb::Effect::Done);
            }),
            ("descargas", |shell| {
                shell.typing(true);
                shell.choose(1);
            }),
        ];
        for (at, (text, search)) in ways.into_iter().enumerate() {
            let mut shell = typed(text);
            search(&mut shell);
            assert!(shell.s.files.is_search() && shell.s.files.loading, "{at}");
            assert!(!shell.s.typing && shell.s.notice.is_empty(), "{at}");
            // It has longer than a folder.
            let limit = shell.folder.as_ref().unwrap().limit;
            assert_eq!(limit, Some(shell.s.files.location.time_limit()), "{at}");
            assert!(limit > Some(Deadline::TIMEOUT_MS), "{at}");
        }
        // On something that is here, the keyboard is only put away.
        let mut shell = typed("descargas");
        shell.typing(true);
        shell.board_action(kb::Effect::Done);
        assert!(!shell.s.typing && !shell.s.files.is_search());
        assert_eq!(shell.s.files.query, "descargas");
        // From what was found to its folder, that is read like any other.
        shell.context();
        shell.s.files.finish(one(), None);
        shell.file_menu(Some(0));
        let entries = &shell.s.work.menu.as_ref().unwrap().entries;
        let at = entries.iter().position(|&e| e == Task::Locate).unwrap();
        shell.task(at);
        assert_eq!(shell.s.nav.page(), Page::Files);
        assert!(!shell.s.files.is_search() && shell.s.files.loading);
        assert_eq!(shell.s.files.title(), "Documentos");
        assert_eq!(shell.cursor, Some(("Descargas".into(), 0)));
        let limit = shell.folder.as_ref().unwrap().limit;
        assert_eq!(limit, Some(Deadline::TIMEOUT_MS));
    }

    /// A change that hiding the panel leaves at work: its session is over.
    fn late<T>() -> (mpsc::Sender<T>, Job<T>) {
        let (sender, receiver) = mpsc::channel();
        let job = Job {
            receiver,
            cancel: Arc::default(),
            deadline: Deadline {
                session: SESSION.id().wrapping_sub(1),
                started: 0,
            },
            limit: Some(Deadline::TIMEOUT_MS),
            beat: None,
        };
        (sender, job)
    }

    #[test]
    fn a_refresh_or_a_second_press_never_cancels_a_change_at_sign_in() {
        let mut shell = Shell::new(null_mut(), false);
        shell.s.nav.push(Page::DesktopStatus);
        let (sender, job) = late();
        let cancelled = job.cancel.clone();
        shell.startup = Some(StartupJob {
            changing: true,
            job,
        });
        for request in [None, Some(Startup::Off), Some(Startup::On)] {
            shell.read_startup(request);
            assert!(!cancelled.load(Ordering::Acquire));
        }
        sender.send(Ok(Startup::On)).unwrap();
        assert!(shell.finish_jobs());
        assert_eq!(shell.s.startup, Startup::On);
        assert!(shell.startup.is_none());

        let (sender, job) = late();
        shell.startup = Some(StartupJob {
            changing: false,
            job,
        });
        sender.send(Err(startup::UNREAD)).unwrap();
        assert!(shell.finish_jobs());
        assert_eq!(shell.s.startup, Startup::Unknown);
        assert_eq!(shell.s.notice, startup::UNREAD);
    }

    #[test]
    fn a_deletion_cut_by_hiding_the_panel_takes_its_selection_with_it() {
        for (cut, kept) in [
            (Operation::Trash as fn(Item) -> Operation, false),
            (Operation::Move, true),
        ] {
            let mut shell = Shell::new(std::ptr::null_mut(), false);
            let entries = vec![shell.s.files.at(0).unwrap().clone()];
            let partial = false;
            assert!(shell.s.files.enter(0));
            shell
                .s
                .files
                .finish(Some(Listing { entries, partial }), None);
            assert!(shell.s.files.select() && shell.s.files.toggle_mark(0));
            let (_sender, job) = late();
            let two = Operation::batch(vec![cut(any_item()); 2]).unwrap();
            shell.change = Some((two, job));
            shell.hide();
            assert!(shell.stopped.is_some());
            shell.s.file_tabs.resume(&mut shell.s.files);
            assert_eq!(shell.s.files.selecting(), kept);
        }
    }

    #[test]
    fn a_batch_still_at_work_when_the_panel_reopens_is_told_later() {
        let two = || Operation::batch(vec![Operation::Move(any_item()); 2]).unwrap();
        // How it ended, what is said and whether it can still be pasted.
        let end = |done: usize| {
            let notice = format!("{done} de 2");
            let stop = (done < 2).then_some(Stop { done, notice });
            let (name, undo) = (String::new(), None);
            Ok(Change { name, undo, stop })
        };
        for (result, said, left) in [
            (end(2), "Se movieron 2 elementos.", false),
            (end(1), "1 de 2", false),
            (end(0), "0 de 2", true),
            (Err("No cabe."), "No cabe.", true),
        ] {
            let mut shell = Shell::new(std::ptr::null_mut(), false);
            let (sender, job) = late();
            let cancel = Arc::clone(&job.cancel);
            shell.s.work.transfer = Some(two());
            shell.change = Some((two(), job));
            shell.hide();
            assert!(cancel.load(Ordering::Acquire) && shell.change.is_none());
            assert!(!shell.report_stopped() && shell.stopped.is_some());
            sender.send(result).unwrap();
            assert!(shell.report_stopped() && shell.stopped.is_none());
            assert_eq!(shell.s.notice, said);
            assert_eq!(shell.s.work.transfer.is_some(), left, "{said}");
            assert!(!shell.report_stopped());
        }
    }

    #[test]
    fn a_copy_that_ends_out_of_sight_waits_to_be_told() {
        let mut shell = Shell::new(std::ptr::null_mut(), false);
        let (sender, _) = copying(&mut shell);
        sender.send(Err("Operación cancelada.")).unwrap();
        assert!(shell.poll_copy());
        shell.hide();
        assert!(!shell.report_copy() && shell.finished.is_some());
        assert!(shell.copy_percent().is_none() && !shell.copy_holds_exit());
        shell.visible = true;
        assert!(shell.report_copy());
        assert_eq!(shell.s.notice, "Operación cancelada.");
        assert!(!shell.report_copy());
    }

    #[test]
    fn a_rejected_extraction_keeps_the_current_row_after_a_reread() {
        let mut shell = Shell::new(std::ptr::null_mut(), false);
        shell.session = SESSION.id().wrapping_sub(1);
        // Use familiar names as stand-ins. No worker may open a real folder.
        let entries: Vec<_> = (0..3)
            .map(|i| shell.s.files.at(i).unwrap().clone())
            .collect();
        let mut list = Listing {
            entries,
            partial: false,
        };
        shell.files(Some(0));
        shell.s.files.finish(
            Some(Listing {
                entries: list.entries.clone(),
                partial: false,
            }),
            None,
        );
        shell.s.nav.select(1);
        shell.visible = true;
        shell.finished = Some(Finished {
            operation: Operation::Extract(shell.s.files.item(1).unwrap(), 1),
            folder: shell.s.files.location.clone(),
            result: Err("Tiene contraseña."),
        });
        shell.s.nav.push(Page::Confirm);
        shell.s.nav.select(0);
        assert!(shell.report_copy() && shell.reread_copy());
        assert_eq!(shell.s.notice, "Tiene contraseña.");
        list.entries.swap(1, 2);
        assert_eq!(shell.s.files.finish(Some(list), shell.cursor.take()), 2);
    }

    #[test]
    fn a_folder_under_a_preview_is_reread_on_the_way_back() {
        let mut shell = Shell::new(std::ptr::null_mut(), false);
        shell.visible = true;
        shell.s.nav.push(Page::Files);
        shell.s.nav.push(Page::Preview);
        shell.finished = Some(Finished {
            operation: Operation::CreateFolder(String::new()),
            folder: shell.s.files.location.clone(),
            result: Ok(Change {
                name: "Fotos".into(),
                undo: None,
                stop: None,
            }),
        });
        assert!(shell.report_copy() && !shell.reread_copy());
        shell.s.nav.back();
        assert!(shell.reread_copy() && shell.folder.is_some());
        assert_eq!(shell.cursor, Some(("Fotos".into(), 0)));
        assert!(!shell.reread_copy());
    }

    #[test]
    fn a_background_job_needs_no_window_and_releases_the_computer() {
        let job = Job::background(|permitted| {
            // SAFETY: flags of this thread only; returns the previous ones.
            let held = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            (
                permitted() == desktop::allowed(),
                held & ES_SYSTEM_REQUIRED != 0,
            )
        })
        .unwrap();
        assert_eq!(
            job.receiver.recv_timeout(Duration::from_secs(5)),
            Ok((true, true))
        );
        std::thread::spawn(|| {
            drop(Awake::begin());
            // SAFETY: as above.
            let after = unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
            assert_eq!(after & ES_SYSTEM_REQUIRED, 0);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn floating_bar_is_opt_in_and_old_settings_are_preserved() {
        let old = parse_preferences("v1 1 0 1 -1 2");
        assert!(!old.dock && old.solid && !old.previews && old.no_pad);
        assert_eq!((old.left, old.right), (-1, 2));
        assert!(parse_preferences("v1 1 0 1 -1 2 1").dock);
        assert!(!parse_preferences("v1 1 0 1 -1 2 1").reserved);
        assert!(parse_preferences("v1 1 0 1 -1 2 1 1").reserved);
        assert!(parse_preferences("").reserved);
        use legion_panel::home::Theme;
        assert_eq!(old.theme, Theme::Auto);
        assert_eq!(old.modules, Default::default());
        assert_eq!(parse_preferences("v1 1 0 1 -1 2 1 0 3 6").modules.code(), 6);
        assert_eq!(
            parse_preferences("v1 1 0 1 -1 2 1 0 3 192").modules,
            Default::default()
        );
        assert_eq!(parse_preferences("v1 1 0 1 -1 2 1 0 3").theme, Theme::Ember);
        assert_eq!(parse_preferences("v1 1 0 1 -1 2 1 0 99").theme, Theme::Auto);
        assert!(!parse_preferences("v1 1 0 1 -1 2 1 0 3 6").taskbar);
        let mut all = parse_preferences("v1 1 0 1 -1 2 1 0 3 6 1");
        assert!(all.taskbar);
        all.profile.swap_xy = true;
        all.style.surface = legion_panel::settings::Surface::Daylight;
        all.start_split = true;
        all.flip_sides = true;
        all.density = Density::Thumbs;
        assert_eq!(parse_preferences(&format_preferences(&all)), all);
        all.taskbar = false;
        assert_eq!(parse_preferences(&format_preferences(&all)), all);
        assert!(!parse_preferences("v1 0 1 0 0 0 0 0").reserved);
        assert!(!parse_preferences("").dock);
        assert!(!parse_preferences("v2 1 0 1 -1 2 1").dock);
    }
}
