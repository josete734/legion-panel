//! Local folders and explicitly selected, already mapped SMB drives.
//! Explicit operations use captured entries, never paths provided by the UI.
use crate::{
    icons,
    launch::{Folder, known_folder},
};
use std::{
    cell::{Cell, OnceCell},
    cmp::Reverse,
    collections::{HashMap, VecDeque},
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, Instant, SystemTime},
};

#[path = "file_ids.rs"]
mod ids;
#[path = "file_ops.rs"]
mod ops;
pub(crate) use ops::summary;
pub use ops::{
    Change, CopyProgress, CopyStage, Item, NO_BIN, Opening, Operation, Preview, Stop, Undo,
    thousands, valid_name,
};
#[cfg(windows)]
pub(crate) use ops::{discard, identity, link_fields, lock_chain, rename};

/// How many of a folder are listed, and how many results a search shows.
const LIMIT: usize = 20_000;
const DEPTH: usize = 24;
/// A slow card shows what it has given by then, before the reading is given up.
const LISTING: Duration = Duration::from_secs(3);
/// A search stops here and shows what it has found so far.
const SEARCHING: Duration = Duration::from_secs(8);
/// How long a disk that was asleep may take to answer.
const WAKING: Duration = Duration::from_secs(20);
// The only types with their own icon. They are also the documents that can be opened.
const IMAGES: &[&str] = &[
    "png", "jpg", "jpeg", "heic", "webp", "gif", "bmp", "svg", "tif", "tiff", "avif",
];
const VIDEOS: &[&str] = &["mp4", "mkv", "mov", "webm", "avi", "m4v", "wmv"];
const AUDIO: &[&str] = &["mp3", "wav", "flac", "m4a", "ogg", "opus", "aac", "wma"];
const DOCUMENTS: &[&str] = &[
    "pdf", "txt", "md", "csv", "log", "json", "xml", "ini", "rtf", "doc", "docx", "odt", "xls",
    "xlsx", "ods", "ppt", "pptx", "odp", "epub", "html", "htm", "zip", "7z", "rar", "tar", "gz",
];
pub(crate) const ROOTS: [(Folder, &str, char); 6] = [
    (Folder::Downloads, "Descargas", icons::DOWNLOAD),
    (Folder::Documents, "Documentos", icons::FILE_TEXT),
    (Folder::Desktop, "Escritorio", icons::MONITOR),
    (Folder::Pictures, "Imágenes", icons::IMAGE),
    (Folder::Videos, "Vídeos", icons::PLAY),
    (Folder::Music, "Música", icons::MUSIC),
];

#[derive(Clone, Debug)]
enum Source {
    Ordinary,
    Drives,
    Drive(Arc<Volume>),
    /// A level that is not a folder: what has this text below the one before.
    Search(Arc<str>),
    /// Something from there, with the folder it is in, that was found likewise.
    /// None when that is the one searched.
    Found(Option<Arc<Entry>>),
}

/// A drive letter is only a display hint. The mount manager name and file
/// system serial must still match before using the selection.
#[derive(Clone, PartialEq, Eq)]
struct Volume {
    letter: u8,
    removable: bool,
    network: bool,
    /// The one with Windows.
    system: bool,
    guid_path: PathBuf,
    serial: u32,
}

impl std::fmt::Debug for Volume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Volume")
            .field("letter", &char::from(self.letter))
            .field("removable", &self.removable)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    name: OsString,
    source: Source,
    // A name and timestamps can belong to a replacement. Real listings
    // also remember the volume and the file identifier from enumeration.
    id: Option<ops::Identity>,
    created: Option<SystemTime>,
    modified: Option<SystemTime>,
    pub directory: bool,
    pub bytes: u64,
    pub glyph: char,
    /// Free and total bytes of a drive. Not part of what identifies it.
    space: Option<(u64, u64)>,
}
impl Entry {
    fn folder(name: &str, glyph: char, source: Source) -> Self {
        Self {
            name: name.into(),
            source,
            id: None,
            created: None,
            modified: None,
            glyph,
            directory: true,
            bytes: 0,
            space: None,
        }
    }
    /// Where a search found it, unless it is in the folder searched.
    fn above(&self) -> Option<&Self> {
        match &self.source {
            Source::Found(folder) => folder.as_deref(),
            _ => None,
        }
    }
    /// Also in the same place: a search finds the same name more than once.
    fn same(&self, other: &Self) -> bool {
        self.name == other.name
            && self.id == other.id
            && match (self.above(), other.above()) {
                (Some(here), Some(there)) => here.same(there),
                (here, there) => here.is_none() && there.is_none(),
            }
    }
    /// Every word of a normalized text, in any order.
    fn matches(&self, text: &str) -> bool {
        let name = crate::launch::normalize(&self.label());
        matches_normalized(&name, text)
    }
    /// Only a fixed type token ever reaches the icon worker. No filename,
    /// location, shortcut, thumbnail or arbitrary extension goes to the shell.
    pub fn icon_type(&self) -> Option<&'static str> {
        if self.directory {
            return Some("folder");
        }
        let ext = Path::new(&self.name).extension()?.to_str()?;
        [IMAGES, VIDEOS, AUDIO, DOCUMENTS]
            .into_iter()
            .flatten()
            .copied()
            .find(|ty| ext.eq_ignore_ascii_case(ty))
    }

    pub fn label(&self) -> String {
        self.name
            .to_string_lossy()
            .chars()
            .map(|c| match c {
                '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '�',
                c if c.is_control() => '�',
                c => c,
            })
            .collect()
    }
    pub fn size(&self) -> String {
        size_text(self.bytes)
    }
    pub fn space(&self) -> Option<String> {
        let (free, total) = self.space?;
        Some(format!(
            "{} libres de {}",
            size_text(free),
            size_text(total)
        ))
    }
}

pub fn size_text(n: u64) -> String {
    match n {
        0..=999 => format!("{n} B"),
        1000..=999_999 => format!("{} kB", n / 1000),
        1_000_000..=999_999_999 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.1} GB", n as f64 / 1e9),
    }
    .replace('.', ",")
}

/// Day and hour of a moment here, as the clock on the wall had them then.
#[cfg(windows)]
fn local(time: SystemTime) -> Option<[String; 2]> {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    };
    // Windows counts from 1601.
    let start = SystemTime::UNIX_EPOCH - std::time::Duration::from_secs(11_644_473_600);
    let ticks = u64::try_from(time.duration_since(start).ok()?.as_nanos() / 100).ok()?;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: every structure is ours, and no time zone means the current one.
    let known = unsafe {
        FileTimeToSystemTime(&file, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) != 0
    };
    known.then(|| {
        [
            format!("{:02}/{:02}/{:04}", here.wDay, here.wMonth, here.wYear),
            format!("{}:{:02}", here.wHour, here.wMinute),
        ]
    })
}

/// Drawings and tests away from Windows have no time zone.
#[cfg(not(windows))]
fn local(time: SystemTime) -> Option<[String; 2]> {
    let secs = time.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    // Years here start in March, so that a leap day is the last one.
    let days = secs / 86_400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (day, month) = (day - (153 * month + 2) / 5 + 1, (month + 2) % 12 + 1);
    let year = era * 400 + year + u64::from(month <= 2);
    Some([
        format!("{day:02}/{month:02}/{year:04}"),
        format!("{}:{:02}", secs / 3600 % 24, secs / 60 % 60),
    ])
}

/// The moment when the clock on the wall had this: year, month, day, hour,
/// minute and second.
#[cfg(windows)]
fn moment([year, month, day, hour, minute, second]: [u16; 6]) -> Option<SystemTime> {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime},
    };
    let here = SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        wSecond: second,
        ..Default::default()
    };
    let (mut utc, mut file) = (SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: every structure is ours, and no time zone means the current one.
    let known = unsafe {
        TzSpecificLocalTimeToSystemTime(std::ptr::null(), &here, &mut utc) != 0
            && SystemTimeToFileTime(&utc, &mut file) != 0
    };
    let ticks = u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime);
    let start = SystemTime::UNIX_EPOCH - Duration::from_secs(11_644_473_600);
    known.then(|| start.checked_add(Duration::from_secs(ticks / 10_000_000)))?
}

#[cfg(not(windows))]
fn moment(here: [u16; 6]) -> Option<SystemTime> {
    let [year, month, day, hour, minute, second] = here.map(u64::from);
    let valid = (1..=12).contains(&month) && (1..=31).contains(&day);
    if year < 1970 || !valid || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // The other way round than above.
    let (year, month) = (year - u64::from(month < 3), (month + 9) % 12);
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    let secs = (days - 719_468) * 86_400 + hour * 3600 + minute * 60 + second;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs))
}

#[derive(Clone, Debug, Default)]
pub struct Location {
    // Each level remembers the cursor in its parent, including the root card.
    stack: Vec<(Entry, usize)>,
    // Keep an item tied to its original known folder when navigating elsewhere.
    root: Option<PathBuf>,
    // Resolving a shell folder happens on the worker, after the UI has
    // cloned Location. Share the first observed identity with that UI.
    root_id: Arc<OnceLock<ops::Identity>>,
}

impl Location {
    /// The folders down to this one. Those that were found stand for the way to
    /// them, and searches for nothing.
    fn folders(&self) -> Vec<&Entry> {
        fn add<'a>(entry: &'a Entry, way: &mut Vec<&'a Entry>) {
            if let Some(folder) = entry.above() {
                add(folder, way);
            }
            way.push(entry);
        }
        let mut way = Vec::new();
        for (entry, _) in &self.stack {
            if !matches!(entry.source, Source::Search(_)) {
                add(entry, &mut way);
            }
        }
        way
    }
    fn depth(&self) -> usize {
        self.folders().len()
    }
    /// The text searched, when this is what was found and not a folder.
    fn searched(&self) -> Option<&str> {
        match &self.stack.last()?.0.source {
            Source::Search(text) => Some(text),
            _ => None,
        }
    }
    pub fn same_folder(&self, other: &Self) -> bool {
        let names = |l: &Self| {
            let folders = l.folders().into_iter();
            folders.map(|e| (e.name.clone(), e.id)).collect::<Vec<_>>()
        };
        self.searched().is_none()
            && other.searched().is_none()
            && self.root == other.root
            && self.root_id.get() == other.root_id.get()
            // Another card may have taken the letter.
            && self.drive() == other.drive()
            && names(self) == names(other)
    }
    /// How long it may take to read it, or to change something there.
    pub fn time_limit(&self) -> u64 {
        use crate::panel::Deadline;
        let answer = if self.stays() {
            Deadline::TIMEOUT_MS
        } else {
            WAKING.as_millis() as u64
        };
        let search = self.searched().map_or(0, |_| SEARCHING.as_millis() as u64);
        answer + search
    }
    /// The disk with Windows and the folders of the user neither leave nor fall
    /// asleep. Windows takes for fixed some of those that do.
    fn stays(&self) -> bool {
        self.drive().map_or(!self.on_drives(), |drive| drive.system)
    }
}

#[derive(Default, Debug)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub partial: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Name,
    Recent,
    Size,
}

impl Sort {
    fn apply(self, entries: &mut [Entry]) {
        entries.sort_by_cached_key(|e| {
            // Directory metadata length does not represent its contents.
            let modified = if self == Self::Recent {
                e.modified
            } else {
                None
            };
            let size = if self == Self::Size && !e.directory {
                e.bytes
            } else {
                0
            };
            (
                !e.directory,
                Reverse(modified),
                Reverse(size),
                e.label().to_lowercase(),
                e.name.clone(),
            )
        });
    }
}

/// By name, with the entry that was marked, so that a reread only keeps the
/// same one.
type Marks = HashMap<OsString, Entry>;

/// A bounded, display-only hint for the other pane. No Entry, Item or path
/// can be obtained from it. Switching sides always starts a fresh read.
#[derive(Debug)]
pub struct Glance {
    pub trail: String,
    pub filtered: bool,
    pub rows: Vec<GlanceRow>,
}

#[derive(Debug)]
pub struct GlanceRow {
    pub title: String,
    pub glyph: char,
    pub detail: String,
    pub selected: bool,
    pub marked: bool,
}

impl Glance {
    fn capture(current: &Browser, index: usize) -> Self {
        let start = index
            .saturating_sub(2)
            .min(current.count().saturating_sub(6));
        let rows = (start..current.count().min(start + 6))
            .filter_map(|i| {
                let e = current.at(i)?;
                Some(GlanceRow {
                    title: e.label(),
                    glyph: e.glyph,
                    detail: current.detail(e),
                    selected: i == index,
                    marked: current.is_marked(e),
                })
            })
            .collect();
        Self {
            trail: current.trail(),
            filtered: !current.query.is_empty(),
            rows,
        }
    }
}

/// Discard the full listing on departure. Keep only the navigation data
/// and the small, non-actionable preview.
#[derive(Debug)]
struct Bookmark {
    glance: Glance,
    location: Location,
    sort: Sort,
    focus: Focus,
    marks: Option<Marks>,
}

#[derive(Debug)]
struct Focus {
    entry: Option<Entry>,
    index: usize,
    query: String,
}

impl Bookmark {
    fn leave(current: &mut Browser, index: usize) -> Self {
        let mut left = std::mem::take(current);
        // Left while it was being read, it still has a row to go back to.
        let focus = match left.restore.take() {
            Some(focus) => focus,
            None => left.focus(index),
        };
        Self {
            glance: Glance::capture(&left, index),
            location: left.location,
            sort: left.sort,
            focus,
            marks: left.marks,
        }
    }
    /// The caller starts a read if it is in a folder.
    fn arrive(self, current: &mut Browser) -> usize {
        current.sort = self.sort;
        current.location = self.location;
        if current.home() {
            return self.focus.index.min(current.count().saturating_sub(1));
        }
        current.pending();
        current.restore = Some(self.focus);
        current.marks = self.marks;
        0
    }
}

#[derive(Default, Debug)]
pub struct Tabs {
    pub split: bool,
    other: Option<Bookmark>,
    second: bool,
    /// The tab on show, while Files is not open.
    parked: Option<Bookmark>,
}

impl Tabs {
    pub fn glance(&self) -> Option<&Glance> {
        self.other.as_ref().map(|b| &b.glance)
    }

    /// Give each slot a distinct range of scenes even when depth, page,
    /// sort and title match. Reversing the change also reverses the motion.
    pub fn scene(&self, active: &Browser, start: usize) -> usize {
        usize::from(self.second) * (DEPTH + 1) * 3 * (LIMIT + 1) + active.scene_index(start)
    }

    pub fn second(&self) -> bool {
        self.second
    }
    pub fn has_other(&self) -> bool {
        self.other.is_some()
    }
    pub fn other_title(&self) -> Option<String> {
        self.other.as_ref().map(|b| {
            b.location
                .stack
                .last()
                .map_or_else(|| "Carpetas".into(), |(entry, _)| entry.label())
        })
    }
    /// Whether the other one, if there is one, shows what a search found.
    pub fn other_is_search(&self) -> Option<bool> {
        let other = self.other.as_ref();
        other.map(|b| b.location.searched().is_some())
    }

    /// The caller starts a read when the restored tab is in a folder.
    /// A loading tab must settle or go back before another tab can be used.
    pub fn switch(&mut self, current: &mut Browser, index: usize) -> Option<usize> {
        if current.loading {
            return None;
        }
        let next = self.other.replace(Bookmark::leave(current, index));
        self.second = !self.second;
        Some(next.map_or(0, |next| next.arrive(current)))
    }

    /// The tab on show goes, and the other one is left alone. The caller
    /// starts the read, as above.
    pub fn close(&mut self, current: &mut Browser) -> Option<usize> {
        let next = self.other.take()?;
        *current = Browser::default();
        self.second = false;
        Some(next.arrive(current))
    }

    /// Files closes. Closing it again changes nothing.
    pub fn park(&mut self, current: &mut Browser, index: usize) {
        if self.parked.is_none() {
            self.parked = Some(Bookmark::leave(current, index));
        }
    }
    /// Files opens where it was left. The caller starts the read, as above.
    pub fn resume(&mut self, current: &mut Browser) -> usize {
        self.parked.take().map_or(0, |next| next.arrive(current))
    }
}

fn matches_normalized(name: &str, text: &str) -> bool {
    text.split_whitespace().all(|word| name.contains(word))
}

#[derive(Debug)]
pub struct Browser {
    pub location: Location,
    pub list: Listing,
    pub loading: bool,
    pub failed: bool,
    pub query: String,
    results: Vec<usize>,
    /// Lazy and local to this exact order, never stored in a bookmark.
    normalized: Vec<String>,
    sort: Sort,
    restore: Option<Focus>,
    /// Set while several items are being chosen.
    marks: Option<Marks>,
}

impl Default for Browser {
    fn default() -> Self {
        let entries = ROOTS
            .map(|(_, name, glyph)| Entry::folder(name, glyph, Source::Ordinary))
            .into();
        Self {
            location: Location::default(),
            list: Listing {
                entries,
                partial: false,
            },
            loading: false,
            failed: false,
            query: String::new(),
            results: vec![],
            normalized: vec![],
            sort: Sort::Name,
            restore: None,
            marks: None,
        }
    }
}

impl Browser {
    pub fn selecting(&self) -> bool {
        self.marks.is_some()
    }
    /// True once several items can be chosen here. Not among what was found:
    /// marks go by name, and there may be two of the same.
    pub fn select(&mut self) -> bool {
        if !self.searchable() || self.failed || self.is_search() {
            return false;
        }
        self.marks.get_or_insert_default();
        true
    }
    pub fn end_selection(&mut self) {
        self.marks = None;
    }
    pub fn mark_count(&self) -> usize {
        self.marks.as_ref().map_or(0, HashMap::len)
    }
    pub(crate) fn is_marked(&self, entry: &Entry) -> bool {
        self.marks
            .as_ref()
            .is_some_and(|marks| marks.contains_key(&entry.name))
    }
    /// What no operation would accept is never marked.
    fn markable(entry: &Entry) -> bool {
        entry.name.to_str().is_some_and(valid_name)
    }
    /// False if that row cannot be chosen.
    pub fn toggle_mark(&mut self, at: usize) -> bool {
        let Some(entry) = self.index(at).and_then(|i| self.list.entries.get(i)) else {
            return false;
        };
        let Some(marks) = &mut self.marks else {
            return false;
        };
        if marks.remove(&entry.name).is_none() {
            if !Self::markable(entry) {
                return false;
            }
            marks.insert(entry.name.clone(), entry.clone());
        }
        true
    }
    /// Everything on show: with a search, its results.
    pub fn mark_all(&mut self) {
        let shown: Vec<_> = (0..self.count())
            .filter_map(|at| self.at(at))
            .filter(|entry| Self::markable(entry))
            .map(|entry| (entry.name.clone(), entry.clone()))
            .collect();
        if let Some(marks) = &mut self.marks {
            marks.extend(shown);
        }
    }
    /// The first unmarked row from the cursor on, or before it, to land on once
    /// the marked ones are gone.
    pub fn beside_marked(&self, at: usize) -> Option<String> {
        let kept = |&i: &usize| self.at(i).is_some_and(|e| !self.is_marked(e));
        (at..self.count())
            .find(kept)
            .or_else(|| (0..at).rev().find(kept))
            .and_then(|i| self.at(i))
            .map(Entry::label)
    }
    fn keep_marks(&mut self) {
        let Some(marks) = &mut self.marks else {
            return;
        };
        if self.failed || self.list.entries.is_empty() {
            self.marks = None;
            return;
        }
        // The date of a folder changes with what goes in or out of it.
        let same = |e: &Entry, was: &Entry| {
            (e.directory, e.created, e.id) == (was.directory, was.created, was.id)
                && (e.directory || (e.bytes, e.modified) == (was.bytes, was.modified))
        };
        let mut kept = HashMap::with_capacity(marks.len());
        for entry in &self.list.entries {
            if marks.get(&entry.name).is_some_and(|was| same(entry, was)) {
                kept.insert(entry.name.clone(), entry.clone());
            }
        }
        *marks = kept;
    }

    pub fn home(&self) -> bool {
        self.location.stack.is_empty()
    }

    /// The fixed shortcut that owns this location. Never resolve a label
    /// supplied by the UI or turn one into a filesystem path.
    pub fn root_index(&self) -> Option<usize> {
        let (entry, i) = self.location.stack.first()?;
        Some(if matches!(entry.source, Source::Drives) {
            ROOTS.len()
        } else {
            *i
        })
    }

    pub fn jump(&mut self, place: usize) -> bool {
        if self.loading || self.selecting() || place > ROOTS.len() {
            return false;
        }
        let mut next = Self::default();
        let changed = if place == ROOTS.len() {
            next.drives()
        } else {
            next.enter(place)
        };
        if changed {
            *self = next;
        }
        changed
    }
    /// Only this explicit action schedules discovery, via the usual read job.
    pub fn drives(&mut self) -> bool {
        if !self.home() {
            return false;
        }
        let entry = Entry::folder("Unidades", icons::LAYERS, Source::Drives);
        self.location.stack.push((entry, 0));
        self.pending();
        true
    }
    pub fn is_drive_list(&self) -> bool {
        self.location.is_drive_list()
    }
    /// One of the folders where the panel does not write.
    pub fn is_kept(&self) -> bool {
        self.location.read_only() && !self.is_drive_list()
    }
    pub fn network(&self) -> bool {
        self.location.network()
    }
    /// Whether what goes from here can come back.
    pub fn has_bin(&self) -> bool {
        self.location.has_bin()
    }
    /// It shows what was found below a folder.
    pub fn is_search(&self) -> bool {
        self.location.searched().is_some()
    }
    /// What was found is changed from its own folder.
    pub fn read_only(&self) -> bool {
        self.location.read_only() || self.is_search()
    }
    /// Whether there is something to look for in the folders of this one.
    pub fn deeper(&self) -> bool {
        !self.query.trim().is_empty()
            && !self.is_search()
            && !self.selecting()
            // In any order, the folders come first.
            && (self.list.partial || self.list.entries.first().is_some_and(|e| e.directory))
    }
    /// The same text here and in every folder below. The caller starts a read.
    pub fn search(&mut self, at: usize) -> bool {
        let text = self.query.trim();
        let level = Entry::folder(
            &format!("«{text}»"),
            icons::SEARCH,
            Source::Search(text.into()),
        );
        self.deeper() && self.go(level, self.index(at).unwrap_or(0))
    }
    /// To the folder of something that was found. The caller starts a read, and
    /// gives it back the row to go to. Going up returns to what was found.
    pub fn locate(&mut self, at: usize) -> Option<(String, usize)> {
        let entry = self.at(at).filter(|_| self.is_search())?;
        let row = (entry.label(), 0);
        if let Some(folder) = entry.above().cloned() {
            return self.go(folder, self.index(at)?).then_some(row);
        }
        self.location.stack.pop();
        self.pending();
        Some(row)
    }
    /// Where something on show really is.
    fn place(&self, entry: &Entry) -> Location {
        let mut location = self.location.clone();
        if self.is_search() {
            location.stack.pop();
            location
                .stack
                .extend(entry.above().map(|folder| (folder.clone(), 0)));
        }
        location
    }
    /// One more level, unless they are too many.
    fn go(&mut self, entry: Entry, from: usize) -> bool {
        self.location.stack.push((entry, from));
        if self.location.stack.len().max(self.location.depth()) > DEPTH {
            self.location.stack.pop();
            return false;
        }
        self.marks = None;
        self.pending();
        true
    }
    /// Even the last page of a parent precedes its first child.
    pub fn scene_index(&self, start: usize) -> usize {
        // Reordering also changes the identity behind a row. Animate it as
        // a new scene so a button cannot fire before its label has arrived.
        let order = if self.searchable() {
            self.sort as usize
        } else {
            0
        };
        (self.location.stack.len() * 3 + order) * (LIMIT + 1) + start
    }
    pub fn trail(&self) -> String {
        self.location.trail()
    }
    pub fn title(&self) -> String {
        self.location
            .stack
            .last()
            .map_or_else(|| "Archivos".into(), |(e, _)| e.label())
    }
    pub fn subtitle(&self) -> String {
        if self.home() {
            return "Carpetas".into();
        }
        if self.loading {
            let what = if self.is_search() {
                "Buscando…"
            } else {
                "Leyendo…"
            };
            return what.into();
        }
        if self.failed {
            return "Sin acceso".into();
        }
        let count = self.list.entries.len();
        let n = thousands(count);
        if self.list.partial {
            return format!("{n} · parcial");
        }
        if self.is_search() {
            return found(count);
        }
        if self.network() {
            return "Red · solo lectura".into();
        }
        if self.is_kept() {
            return "Solo lectura".into();
        }
        let what = match (self.is_drive_list(), count) {
            (true, 1) => "unidad",
            (true, _) => "unidades",
            (false, 1) => "elemento",
            (false, _) => "elementos",
        };
        format!("{n} {what}")
    }
    /// What a filter leaves, of a list that may not be whole.
    pub fn filtered(&self) -> String {
        let rest = if self.list.partial { " · parcial" } else { "" };
        found(self.count()) + rest
    }
    pub fn searchable(&self) -> bool {
        !self.home() && !self.is_drive_list() && !self.loading && !self.list.entries.is_empty()
    }
    pub fn sort_label(&self) -> &'static str {
        match self.sort {
            Sort::Name => "Nombre",
            Sort::Recent => "Recientes",
            Sort::Size => "Tamaño",
        }
    }
    pub fn detail(&self, entry: &Entry) -> String {
        if self.sort == Sort::Recent
            && let Some([day, hour]) = entry.modified.and_then(local)
        {
            let today = local(SystemTime::now()).is_some_and(|[now, _]| now == day);
            return if today { hour } else { day };
        }
        // Until its order is about something else, where each one is.
        if self.sort == Sort::Name && self.is_search() {
            let folder = entry.above().or(self.location.folders().last().copied());
            return folder.map_or_else(String::new, Entry::label);
        }
        if entry.directory {
            String::new()
        } else {
            entry.size()
        }
    }
    pub fn cycle_sort(&mut self, at: usize) -> usize {
        if !self.searchable() {
            return at;
        }
        let current = self.at(at).cloned();
        self.sort = match self.sort {
            Sort::Name => Sort::Recent,
            Sort::Recent => Sort::Size,
            Sort::Size => Sort::Name,
        };
        self.sort.apply(&mut self.list.entries);
        self.normalized.clear();
        self.rebuild_results();
        let Some(current) = current else { return 0 };
        (0..self.count())
            .find(|&i| self.at(i).is_some_and(|e| e.same(&current)))
            .unwrap_or(0)
    }
    pub fn count(&self) -> usize {
        if self.query.is_empty() {
            self.list.entries.len()
        } else {
            self.results.len()
        }
    }
    fn index(&self, at: usize) -> Option<usize> {
        if self.query.is_empty() {
            (at < self.list.entries.len()).then_some(at)
        } else {
            self.results.get(at).copied()
        }
    }
    pub fn at(&self, at: usize) -> Option<&Entry> {
        self.list.entries.get(self.index(at)?)
    }
    /// A filter applies only to the current snapshot, never to the filesystem.
    pub fn filter(&mut self, text: &str, at: usize) -> usize {
        if !self.searchable() {
            return 0;
        }
        let current = self.index(at).unwrap_or(0);
        self.query = text.into();
        self.rebuild_results();
        if text.is_empty() { current } else { 0 }
    }
    fn rebuild_results(&mut self) {
        self.results.clear();
        if self.query.is_empty() {
            return;
        }
        let query = crate::launch::normalize(&self.query);
        if self.normalized.len() != self.list.entries.len() {
            self.normalized = self
                .list
                .entries
                .iter()
                .map(|e| crate::launch::normalize(&e.label()))
                .collect();
        }
        let words: Vec<_> = query.split_whitespace().collect();
        for (i, name) in self.normalized.iter().enumerate() {
            if words.iter().all(|word| name.contains(word)) {
                self.results.push(i)
            }
        }
    }

    /// Only for an opt-in hint under a settled cursor. Never probe a drive
    /// list, a recursive search, a partial transfer or an editable selection.
    pub fn hint_candidate(&self, at: usize) -> Option<Location> {
        if self.home()
            || self.loading
            || self.failed
            || self.location.on_drives()
            || self.is_search()
            || self.selecting()
            || !self.query.is_empty()
            || self.location.stack.len() >= DEPTH
            || self
                .location
                .stack
                .iter()
                .any(|(e, _)| !matches!(e.source, Source::Ordinary) || !hint_name(e))
        {
            return None;
        }
        let entry = self
            .at(at)
            .filter(|e| hint_name(e) && e.created.is_some())?;
        let mut next = self.location.clone();
        next.stack.push((entry.clone(), at));
        Some(next)
    }

    pub fn enter(&mut self, i: usize) -> bool {
        let Some(i) = self.index(i) else { return false };
        let Some(entry) = self.list.entries.get(i).filter(|e| e.directory) else {
            return false;
        };
        if self.is_drive_list() != matches!(entry.source, Source::Drive(_)) {
            return false;
        }
        let entry = entry.clone();
        if self.home() || self.is_drive_list() {
            self.location.root_id = Default::default();
        }
        if self.home() {
            // KF_FLAG_DONT_VERIFY. Only the worker accesses the filesystem.
            self.location.root = ROOTS.get(i).and_then(|r| known_folder(r.0));
        }
        self.go(entry, i)
    }
    /// Reset the visible snapshot before refreshing the current folder.
    pub fn pending(&mut self) {
        if self.home() {
            return;
        }
        self.results.clear();
        self.query.clear();
        self.list = Listing::default();
        self.normalized = Vec::new();
        self.restore = None;
        self.loading = true;
        self.failed = false;
    }
    /// Reread on return. Restore the selected name, even if the order changed.
    pub fn up(&mut self) -> Option<(String, usize)> {
        let (entry, i) = self.location.stack.pop()?;
        self.marks = None;
        if self.home() {
            *self = Self {
                sort: self.sort,
                ..Self::default()
            };
        } else {
            self.pending()
        }
        // What was on that row may have been something in the folder left.
        let name = if self.is_search() {
            String::new()
        } else {
            entry.label()
        };
        Some((name, i))
    }
    fn focus(&self, index: usize) -> Focus {
        Focus {
            entry: self.at(index).cloned(),
            index,
            query: self.query.clone(),
        }
    }
    /// The same folder, read again without leaving it.
    pub fn refresh(&mut self, listing: Listing, index: usize) -> usize {
        self.restore = Some(self.focus(index));
        self.finish(Some(listing), None)
    }
    pub fn finish(&mut self, listing: Option<Listing>, cursor: Option<(String, usize)>) -> usize {
        self.results.clear();
        self.query.clear();
        self.failed = listing.is_none();
        let returning = std::mem::take(&mut self.loading) && self.restore.is_some();
        self.list = listing.unwrap_or_default();
        self.normalized = Vec::new();
        let marked = self.mark_count();
        self.keep_marks();
        // Nothing is left here of what was being chosen.
        if returning && marked > 0 && self.mark_count() == 0 {
            self.end_selection();
        }
        // The worker already supplies ordinary listings in name order.
        if self.sort != Sort::Name && self.searchable() {
            self.sort.apply(&mut self.list.entries);
        }
        if let Some(focus) = self.restore.take() {
            if self.searchable() {
                self.query = focus.query;
                self.rebuild_results();
            }
            return (0..self.count())
                .find(|&at| {
                    let was = focus.entry.as_ref();
                    self.at(at)
                        .is_some_and(|e| was.is_some_and(|was| e.same(was)))
                })
                .unwrap_or_else(|| focus.index.min(self.count().saturating_sub(1)));
        }
        cursor.map_or(0, |(name, i)| {
            let entries = &self.list.entries;
            let named = |at: &usize| entries.get(*at).is_some_and(|e| e.label() == name);
            // It may not be the only one with that name among what was found.
            Some(i)
                .filter(named)
                .or_else(|| (0..entries.len()).find(named))
                .unwrap_or(i.min(entries.len().saturating_sub(1)))
        })
    }
    /// What takes the place of a row that is about to go: the next one on
    /// screen, or the previous one at the end.
    pub fn beside(&self, at: usize) -> Option<String> {
        self.at(at + 1)
            .or_else(|| self.at(at.checked_sub(1)?))
            .map(Entry::label)
    }
    /// The file name always comes from a directory entry, never from display text.
    pub fn selection(&self, index: Option<usize>) -> Option<Selection> {
        if self.home() || self.is_drive_list() || self.loading || self.failed {
            return None;
        }
        let Some(i) = index else {
            return Some(Selection {
                location: self.location.clone(),
                child: None,
            });
        };
        let entry = self.at(i).filter(|e| !e.directory)?;
        Some(Selection {
            location: self.place(entry),
            child: Some(entry.name.clone()),
        })
    }
}

fn found(n: usize) -> String {
    match n {
        1 => "1 resultado".into(),
        n => format!("{} resultados", thousands(n)),
    }
}

fn hint_name(e: &Entry) -> bool {
    let name = e.label().to_lowercase();
    e.directory
        && Browser::markable(e)
        && !ops::is_incomplete(&e.name)
        && ![
            "icloud",
            "onedrive",
            "dropbox",
            "google drive",
            "nextcloud",
            "cometa",
            "ally-neo",
        ]
        .iter()
        .any(|part| name.contains(part))
}

#[cfg(windows)]
fn shown_attributes(attributes: u32) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
    };
    attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_REPARSE_POINT) == 0
}

fn ordinary(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if !shown_attributes(m.file_attributes()) {
            return false;
        }
    }
    m.is_dir() || m.is_file()
}

fn directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| ordinary(&m) && m.is_dir())
}

// QueryDosDevice is local. Reject SUBST and redirectors *before* probing the
// drive, including a network share mapped to a perfectly ordinary letter.
#[cfg(any(windows, test))]
pub(crate) fn disk_mapping(mapping: &str) -> bool {
    mapping
        .strip_prefix(r"\Device\HarddiskVolume")
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(any(windows, test))]
fn removable(kind: u32) -> Option<bool> {
    match kind {
        2 => Some(true),  // DRIVE_REMOVABLE
        3 => Some(false), // DRIVE_FIXED
        _ => None,
    }
}

// Only existing SMB mappings. QueryDosDevice returns the local redirector
// target. Do not query shares, prompt for credentials, or probe free space.
#[cfg(any(windows, test))]
fn mapped_share(letter: u8, target: &str) -> Option<Volume> {
    let tail = target
        .strip_prefix(r"\Device\LanmanRedirector\;")
        .or_else(|| target.strip_prefix(r"\Device\Mup\;LanmanRedirector\;"))?;
    let (device, path) = tail.split_once('\\')?;
    let (drive, token) = device.split_once(':')?;
    if drive.as_bytes() != [letter]
        || !(b'C'..=b'Z').contains(&letter)
        || token.is_empty()
        || token.len() > 32
        || !token.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let mut parts = path.split('\\');
    let server = parts.next()?;
    let share = parts.next()?;
    if !server.as_bytes().first()?.is_ascii_alphanumeric()
        || !server.as_bytes().last()?.is_ascii_alphanumeric()
        || !server
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
        || server.contains("..")
        || !valid_name(share)
        || share.ends_with('$')
        || !parts.all(valid_name)
    {
        return None;
    }
    Some(Volume {
        letter,
        removable: false,
        system: false,
        network: true,
        guid_path: PathBuf::from(format!(r"\\{path}\")),
        serial: 0,
    })
}

#[cfg(all(windows, not(test)))]
mod media {
    use super::*;
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Storage::FileSystem::{
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
            GetVolumeNameForVolumeMountPointW, QueryDosDeviceW,
        },
        System::SystemInformation::GetSystemWindowsDirectoryW,
    };

    // Both calls belong to kernel32. Keep this mode local to the thread
    // performing the query, restoring its exact flags even on early return.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetThreadErrorMode() -> u32;
        fn SetThreadErrorMode(mode: u32, previous: *mut u32) -> i32;
    }

    pub(super) struct Quiet(u32);
    impl Quiet {
        pub(super) fn begin() -> Option<Self> {
            const SEM_FAILCRITICALERRORS: u32 = 1;
            // SAFETY: do not show "insert a disk" for a card reader.
            unsafe {
                let old = GetThreadErrorMode();
                if SetThreadErrorMode(old | SEM_FAILCRITICALERRORS, null_mut()) != 0 {
                    Some(Self(old))
                } else {
                    None
                }
            }
        }
    }
    impl Drop for Quiet {
        fn drop(&mut self) {
            // SAFETY: this guard only lives within a synchronous function.
            unsafe {
                SetThreadErrorMode(self.0, null_mut());
            }
        }
    }

    pub(super) fn mask() -> u32 {
        // SAFETY: the OS returns a bit mask, no volume handles are opened.
        unsafe { GetLogicalDrives() }
    }

    /// Free for this user and total.
    pub(super) fn space(volume: &Volume) -> Option<(u64, u64)> {
        use std::os::windows::ffi::OsStrExt;
        let root: Vec<_> = volume
            .guid_path
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        let (mut free, mut total) = (0, 0);
        // SAFETY: the path is NUL-terminated and both outputs live across the call.
        let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, null_mut()) };
        (ok != 0).then_some((free, total))
    }

    pub(super) fn probe(letter: u8) -> Option<Volume> {
        if !(b'C'..=b'Z').contains(&letter) {
            return None;
        }
        let device = [letter as u16, b':' as u16, 0];
        let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
        let mut mapping = [0u16; 512];
        let mut guid = [0u16; 64];
        let mut windows = [0u16; 512];
        let mut serial = 0;
        // SAFETY: input strings include their terminators. Output lengths
        // count WCHARs. The volume label and filesystem name are not queried.
        unsafe {
            if QueryDosDeviceW(device.as_ptr(), mapping.as_mut_ptr(), mapping.len() as u32) == 0 {
                return None;
            }
            let end = mapping.iter().position(|&x| x == 0)?;
            let target = String::from_utf16(&mapping[..end]).ok()?;
            if !disk_mapping(&target) {
                return mapped_share(letter, &target);
            }
            let removable = removable(GetDriveTypeW(root.as_ptr()))?;
            if GetSystemWindowsDirectoryW(windows.as_mut_ptr(), windows.len() as u32) == 0
                || GetVolumeNameForVolumeMountPointW(
                    root.as_ptr(),
                    guid.as_mut_ptr(),
                    guid.len() as u32,
                ) == 0
                || GetVolumeInformationW(
                    guid.as_ptr(),
                    null_mut(),
                    0,
                    &mut serial,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    0,
                ) == 0
            {
                return None;
            }
            let end = guid.iter().position(|&x| x == 0)?;
            let name = String::from_utf16(&guid[..end]).ok()?;
            if !name.starts_with(r"\\?\Volume{") || !name.ends_with(r"}\") {
                return None;
            }
            Some(Volume {
                letter,
                removable,
                network: false,
                system: [letter, letter.to_ascii_lowercase()].contains(&(windows[0] as u8)),
                guid_path: name.into(),
                serial,
            })
        }
    }

    /// As the shell and the applications know it.
    pub(super) fn root(volume: &Volume) -> PathBuf {
        format!("{}:\\", char::from(volume.letter)).into()
    }
}

// Even if a test invokes a real read job, discovery never sees the host's
// devices. The tests below use only a supplied mask and simulated probes, or
// a folder of their own that says it is a drive.
#[cfg(any(not(windows), test))]
mod media {
    #[cfg(test)]
    type Plugged = Option<(super::Volume, std::path::PathBuf)>;
    #[cfg(test)]
    thread_local! {
        /// With its first level as the shell knows it.
        pub(super) static PLUGGED: std::cell::RefCell<Plugged> = const { std::cell::RefCell::new(None) };
    }

    pub(super) struct Quiet;
    impl Quiet {
        pub(super) fn begin() -> Option<Self> {
            Some(Self)
        }
    }
    pub(super) fn mask() -> u32 {
        0
    }
    pub(super) fn probe(_letter: u8) -> Option<super::Volume> {
        #[cfg(test)]
        if let Some((volume, _)) = PLUGGED.with_borrow(Clone::clone) {
            return (volume.letter == _letter).then_some(volume);
        }
        None
    }
    pub(super) fn root(volume: &super::Volume) -> std::path::PathBuf {
        #[cfg(test)]
        if let Some((_, root)) = PLUGGED.with_borrow(Clone::clone) {
            return root;
        }
        volume.guid_path.clone()
    }
    pub(super) fn space(_: &super::Volume) -> Option<(u64, u64)> {
        None
    }
}

fn drives(
    mask: u32,
    permitted: &dyn Fn() -> bool,
    probe: impl Fn(u8) -> Option<Volume>,
    space: impl Fn(&Volume) -> Option<(u64, u64)>,
) -> Option<Listing> {
    if mask == 0 {
        return None;
    }
    let mut list = Listing::default();
    for letter in b'C'..=b'Z' {
        if mask & (1 << (letter - b'A')) == 0 {
            continue;
        }
        if !permitted() {
            return None;
        }
        let Some(volume) = probe(letter) else {
            continue;
        };
        let (kind, icon) = if volume.network {
            ("Red", icons::LAYERS)
        } else if volume.removable {
            ("Extraíble", icons::PLUG)
        } else {
            ("Disco local", icons::LAYERS)
        };
        let title = format!("{kind} ({}:)", char::from(letter));
        list.entries.push(Entry {
            space: if volume.network { None } else { space(&volume) },
            ..Entry::folder(&title, icon, Source::Drive(Arc::new(volume)))
        });
    }
    permitted().then_some(list)
}

#[cfg(any(test, not(windows)))]
impl Volume {
    fn sample(letter: u8) -> Self {
        Self {
            letter,
            removable: letter == b'D',
            network: false,
            system: letter == b'C',
            guid_path: format!("fake-{letter}").into(),
            serial: u32::from(letter),
        }
    }
}

#[cfg(any(test, not(windows)))]
impl Listing {
    /// Fixed data for rendering, with no dependency on the user's shell folders.
    pub fn sample_documents() -> Self {
        Self::sample_documents_with_photo("Costa norte.jpg")
    }

    pub fn sample_documents_with_photo(photo: &str) -> Self {
        let entries = [
            ("Imágenes", icons::FOLDER, 0, 20),
            ("Música", icons::FOLDER, 0, 23),
            (photo, icons::IMAGE, 5_200_000, 19),
            (
                "Itinerario de diciembre y presupuesto del viaje.pdf",
                icons::FILE_TEXT,
                793_200,
                24,
            ),
            ("Notas.txt", icons::FILE_TEXT, 342, 22),
            ("Ruta en bici.mp4", icons::PLAY, 84_300_000, 21),
        ]
        .into_iter()
        .map(|(name, glyph, bytes, day)| Entry {
            modified: Some(
                SystemTime::UNIX_EPOCH
                    + std::time::Duration::from_secs(1_796_083_200 + day * 86_400),
            ),
            directory: glyph == icons::FOLDER,
            bytes,
            ..Entry::folder(name, glyph, Source::Ordinary)
        })
        .collect();
        Self {
            entries,
            partial: false,
        }
    }
    pub fn sample_photos() -> Self {
        let mut photos = Self::sample_documents_with_photo("Acantilado.jpg");
        photos.entries.truncate(3);
        photos.entries[0].name = "Favoritas".into();
        photos.entries[1].name = "Viajes".into();
        photos
    }
    /// What a search for «costa» finds under the documents of the other sample.
    pub fn sample_found() -> Self {
        let folder = |name: &str, above: Option<Entry>| Entry {
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_300_000)),
            ..Entry::folder(name, icons::FOLDER, Source::Found(above.map(Arc::new)))
        };
        let trips = folder("Viajes", None);
        let north = folder("Costa norte", Some(trips.clone()));
        let entries = [
            ("Costa norte", Some(trips.clone()), 0),
            ("Costa norte.jpg", None, 5_200_000),
            ("Costa norte.jpg", Some(north.clone()), 4_800_000),
            (
                "Mapa de la costa y paradas del segundo día.pdf",
                Some(north),
                1_940_000,
            ),
            (
                "Presupuesto costa.xlsx",
                Some(folder("Facturas", None)),
                48_200,
            ),
            ("Ruta por la costa.mp4", Some(trips), 212_000_000),
        ]
        .map(|(name, above, bytes)| Entry {
            directory: bytes == 0,
            bytes,
            glyph: match name.rsplit('.').next() {
                Some("jpg") => icons::IMAGE,
                Some("mp4") => icons::PLAY,
                Some("pdf" | "xlsx") => icons::FILE_TEXT,
                _ => icons::FOLDER,
            },
            ..folder(name, above)
        });
        Self {
            entries: entries.into(),
            partial: false,
        }
    }
    pub fn sample_drives() -> Self {
        // One drive with its space and one that does not say it.
        let space = |v: &Volume| (!v.removable).then_some((320_000_000_000, 511_000_000_000));
        drives(0b1100, &|| true, |l| Some(Volume::sample(l)), space).unwrap()
    }
}

impl Location {
    pub(crate) fn trail(&self) -> String {
        let folders = self.folders().into_iter();
        folders.map(Entry::label).collect::<Vec<_>>().join(" / ")
    }

    fn on_drives(&self) -> bool {
        matches!(
            self.stack.first().map(|(e, _)| &e.source),
            Some(Source::Drives)
        )
    }
    fn is_drive_list(&self) -> bool {
        self.on_drives() && self.stack.len() == 1
    }
    fn drive(&self) -> Option<&Volume> {
        match &self.stack.get(1)?.0.source {
            Source::Drive(drive) if self.on_drives() => Some(drive),
            _ => None,
        }
    }
    /// Where the panel does not write, even if Windows would allow it: the list
    /// of drives, the first level of the one with Windows, its programs and
    /// itself. Anywhere else, Windows has the last word.
    fn read_only(&self) -> bool {
        const KEPT: [&str; 3] = ["Windows", "Program Files", "Program Files (x86)"];
        let Some(drive) = self.drive() else {
            return self.on_drives();
        };
        drive.network
            || drive.system
                && match &self.folders()[2..] {
                    [] => true,
                    [first, rest @ ..] => {
                        let is = |name| first.name.eq_ignore_ascii_case(name);
                        KEPT.into_iter().any(is) || rest.is_empty() && is("Users")
                    }
                }
    }
    /// Windows gives no Recycle Bin to cards and sticks.
    fn has_bin(&self) -> bool {
        self.drive()
            .is_none_or(|drive| !drive.removable && !drive.network)
    }
    fn network(&self) -> bool {
        self.drive().is_some_and(|drive| drive.network)
    }

    fn mounted(&self, probe: impl FnOnce(u8) -> Option<Volume>) -> Option<&Volume> {
        let drive = self.drive()?;
        (probe(drive.letter)? == *drive).then_some(drive)
    }

    fn current(&self) -> bool {
        !self.on_drives() || self.mounted(media::probe).is_some()
    }

    // Shell APIs and associated applications expect a DOS path. Convert only
    // at dispatch, after the GUID, serial and kind have been checked again.
    fn shell_path(&self, path: PathBuf) -> Option<PathBuf> {
        if !self.on_drives() {
            return Some(path);
        }
        let drive = self.mounted(media::probe)?;
        if drive.network {
            return None;
        }
        let relative = path.strip_prefix(&drive.guid_path).ok()?;
        Some(media::root(drive).join(relative))
    }

    fn resolve(&self) -> Option<PathBuf> {
        let folders = self.folders();
        let (_, rest) = folders.split_first()?;
        if self.on_drives() {
            let _quiet = media::Quiet::begin()?;
            let drive = self.mounted(media::probe)?;
            // A GUID path does not start pointing at the next device to
            // receive this drive letter. Never join labels to build a root.
            return self.descend(drive.guid_path.clone(), &rest[1..]);
        }
        let path = self.root.clone()?;
        #[cfg(windows)]
        {
            use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW,
            };
            let mut parents: Vec<_> = path.ancestors().skip(1).collect();
            let root: Vec<_> = parents
                .pop()?
                .as_os_str()
                .encode_wide()
                .chain([0])
                .collect();
            // DRIVE_FIXED and DRIVE_REMOVABLE only. A drive letter may be a network mapping.
            if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3) {
                return None;
            }
            // A redirected known folder may itself be ordinary but reside
            // below a junction. Inspect each parent before descending into it.
            for parent in parents.into_iter().rev() {
                let m = fs::symlink_metadata(parent).ok()?;
                if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return None;
                }
            }
        }
        if !directory(&path) {
            return None;
        }
        self.descend(path, rest)
    }
    fn descend(&self, mut path: PathBuf, rest: &[&Entry]) -> Option<PathBuf> {
        let current = ids::directory(&path)?;
        if *self.root_id.get_or_init(|| current) != current {
            return None;
        }
        for entry in rest {
            if !entry.name.to_str().is_some_and(valid_name) {
                return None;
            }
            path.push(&entry.name);
            let m = fs::symlink_metadata(&path).ok()?;
            if !ordinary(&m)
                || !m.is_dir()
                || entry.created != m.created().ok()
                || entry.id? != ids::at(&path, &m)?
            {
                return None;
            }
        }
        Some(path)
    }
    /// The folder and what tells that it has changed, since before it is read.
    /// Nothing is held in what can be taken out, that has to be free to leave,
    /// nor in what is still being copied, that has to take its final name.
    #[cfg(windows)]
    pub fn follow(&self, permitted: &dyn Fn() -> bool) -> (Option<Listing>, Option<Changes>) {
        let unfinished = self.folders().iter().any(|e| ops::is_incomplete(&e.name));
        let follows = self.stays() && self.searched().is_none() && !unfinished;
        let folder = (permitted() && follows).then(|| self.resolve());
        let changes = folder.flatten().and_then(|path| Changes::watch(&path));
        let listing = self.read(permitted);
        let changes = changes.and_then(|mut changes| {
            if listing.as_ref()?.entries.is_empty() {
                changes.empty_since = Some(Instant::now());
            }
            Some(changes)
        });
        (listing, changes)
    }
    pub fn read(&self, permitted: &dyn Fn() -> bool) -> Option<Listing> {
        if !permitted() {
            return None;
        }
        let list = |path: PathBuf| match self.searched() {
            Some(text) => search(&path, text, DEPTH - self.depth(), SEARCHING, permitted),
            None => scan(&path, LISTING, permitted),
        };
        let _quiet = if self.on_drives() {
            Some(media::Quiet::begin()?)
        } else {
            None
        };
        if self.is_drive_list() {
            return drives(media::mask(), permitted, media::probe, media::space);
        }
        let path = self.resolve()?;
        let listing = list(path.clone())?;
        // A replacement or a card swap during the read invalidates the
        // entire snapshot, even if the new names and timestamps match.
        (permitted() && self.resolve()? == path).then_some(listing)
    }

    /// No file contents, no recursion. Reject redirected or cloud-backed
    /// ancestors *before* opening a directory, even for known shell folders.
    /// A count is never trusted for navigation or any subsequent operation.
    #[cfg(windows)]
    pub fn folder_hint(&self, permitted: &dyn Fn() -> bool) -> Option<String> {
        use std::{
            os::windows::fs::MetadataExt,
            path::{Component, Prefix},
        };
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_PINNED, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_UNPINNED,
        };
        let profile = PathBuf::from(std::env::var_os("USERPROFILE")?);
        let root = self.root.as_ref()?;
        let Component::Prefix(prefix) = root.components().next()? else {
            return None;
        };
        let Prefix::Disk(letter) = prefix.kind() else {
            return None;
        };
        if !permitted()
            || root.parent() != Some(&profile)
            || !root.is_absolute()
            || profile.parent()?
                != PathBuf::from(format!(r"{}\Users", std::env::var("SystemDrive").ok()?))
            || !media::probe(letter).is_some_and(|v| v.system && !v.removable)
        {
            return None;
        }
        let blocked = FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_UNPINNED
            | FILE_ATTRIBUTE_PINNED;
        let local = |m: &fs::Metadata| ordinary(m) && m.file_attributes() & blocked == 0;
        let mut path = root.clone();
        for parent in [profile.parent()?, &profile, root] {
            let m = fs::symlink_metadata(parent).ok()?;
            if !local(&m) || !m.is_dir() {
                return None;
            }
        }
        if *self.root_id.get()? != ids::directory(root)? {
            return None;
        }
        for (e, _) in self.stack.iter().skip(1) {
            if !permitted() || !hint_name(e) {
                return None;
            }
            path.push(&e.name);
            let m = fs::symlink_metadata(&path).ok()?;
            if !local(&m)
                || !m.is_dir()
                || e.created != m.created().ok()
                || e.id? != ids::at(&path, &m)?
            {
                return None;
            }
        }
        if !permitted() || self.stack.len() < 2 {
            return None;
        }
        let mut count = 0;
        let allowed = seldom(permitted);
        for (i, entry) in fs::read_dir(&path).ok()?.enumerate() {
            if !allowed() || i >= 32 {
                return None;
            }
            let e = entry.ok()?;
            if local(&e.metadata().ok()?) && e.file_name().to_str().is_some_and(valid_name) {
                count += 1;
                if count == 7 {
                    break;
                }
            }
        }
        permitted().then(|| match count {
            0 => "Sin elementos visibles".into(),
            1 => "1 elemento".into(),
            7 => "Más de 6 elementos".into(),
            _ => format!("{count} elementos"),
        })
    }
}

/// Tells whether a folder has changed since the last time it was asked.
#[cfg(windows)]
pub struct Changes {
    contents: Notification,
    parent: Option<Notification>,
    empty_since: Option<Instant>,
}

#[cfg(windows)]
impl Changes {
    fn watch(folder: &Path) -> Option<Self> {
        use windows_sys::Win32::Storage::FileSystem::*;
        // A notification on a folder covers its children, never the name
        // of the folder itself. No need to subscribe to the entire subtree.
        let parent = folder
            .parent()
            .and_then(|dir| Notification::open(dir, FILE_NOTIFY_CHANGE_DIR_NAME));
        let kinds = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        Some(Self {
            contents: Notification::open(folder, kinds)?,
            parent,
            empty_since: None,
        })
    }

    pub fn any(&self) -> bool {
        self.contents.signalled() || self.parent.as_ref().is_some_and(Notification::signalled)
    }

    /// An empty directory can be pending deletion with no change to its
    /// contents. Do not keep it alive indefinitely just by watching it.
    pub fn renew(&self) -> bool {
        self.empty_since
            .is_some_and(|start| start.elapsed() >= Duration::from_secs(4))
    }
}

#[cfg(windows)]
struct Notification(isize);

#[cfg(windows)]
impl Notification {
    fn open(folder: &Path, kinds: u32) -> Option<Self> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{
            Foundation::INVALID_HANDLE_VALUE, Storage::FileSystem::FindFirstChangeNotificationW,
        };
        let wide: Vec<_> = folder.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the path is NUL-terminated and only read during the call.
        let handle = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 0, kinds) };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        Some(Self(handle as isize))
    }
    fn signalled(&self) -> bool {
        use windows_sys::Win32::{
            Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
            Storage::FileSystem::FindNextChangeNotification,
            System::Threading::WaitForSingleObject,
        };
        let handle = self.0 as _;
        // SAFETY: ours until it is dropped. The next reading replaces it.
        unsafe {
            match WaitForSingleObject(handle, 0) {
                WAIT_TIMEOUT => false,
                WAIT_OBJECT_0 => {
                    FindNextChangeNotification(handle);
                    true
                }
                // A failed wait needs a fresh listing and a new handle too.
                _ => true,
            }
        }
    }
}

#[cfg(windows)]
impl Drop for Notification {
    fn drop(&mut self) {
        // SAFETY: opened by `open` and closed once.
        unsafe {
            windows_sys::Win32::Storage::FileSystem::FindCloseChangeNotification(self.0 as _)
        };
    }
}

/// Hands over what there is in a folder, until told to stop. True if that is not
/// all of it, and nothing if it cannot be read or permission is gone.
fn walk(
    path: &Path,
    expected: Option<ops::Identity>,
    permitted: &dyn Fn() -> bool,
    mut take: impl FnMut(Entry) -> bool,
) -> Option<bool> {
    #[cfg(windows)]
    if let Ok(result) = ids::enumerate(path, expected, permitted, &mut take) {
        return result;
    }
    walk_portable(path, expected, permitted, &mut take)
}

fn walk_portable(
    path: &Path,
    expected: Option<ops::Identity>,
    permitted: &dyn Fn() -> bool,
    take: &mut dyn FnMut(Entry) -> bool,
) -> Option<bool> {
    if expected.is_some() && ids::directory(path) != expected {
        return None;
    }
    let mut partial = false;
    for (i, item) in fs::read_dir(path).ok()?.enumerate() {
        if i % 128 == 0 && !permitted() {
            return None;
        }
        let Ok(item) = item else {
            partial = true;
            continue;
        };
        let Ok(meta) = item.metadata() else {
            partial = true;
            continue;
        };
        if !ordinary(&meta) {
            continue;
        }
        let Some(id) = ids::at(&item.path(), &meta) else {
            partial = true;
            continue;
        };
        let entry = Entry::from_disk(
            item.file_name(),
            id,
            meta.is_dir(),
            meta.len(),
            meta.created().ok(),
            meta.modified().ok(),
        );
        if !take(entry) {
            return Some(true);
        }
    }
    Some(partial)
}

impl Entry {
    fn from_disk(
        name: OsString,
        id: ops::Identity,
        directory: bool,
        bytes: u64,
        created: Option<SystemTime>,
        modified: Option<SystemTime>,
    ) -> Self {
        let glyph = if directory {
            icons::FOLDER
        } else {
            let ext = Path::new(&name)
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            let is = |types: &[&str]| types.contains(&ext.as_str());
            if is(IMAGES) {
                icons::IMAGE
            } else if is(VIDEOS) {
                icons::PLAY
            } else if is(AUDIO) {
                icons::MUSIC
            } else {
                icons::FILE_TEXT
            }
        };
        Self {
            name,
            source: Source::Ordinary,
            id: Some(id),
            created,
            modified,
            directory,
            bytes,
            glyph,
            space: None,
        }
    }
}

/// The time counts from the first answer: the disk may have had to wake up.
fn scan(path: &Path, budget: Duration, permitted: &dyn Fn() -> bool) -> Option<Listing> {
    let start = OnceCell::new();
    let mut list = Listing::default();
    let cut = walk(path, None, &seldom(permitted), |entry| {
        let spent = start.get_or_init(Instant::now).elapsed() >= budget;
        let room = list.entries.len() < LIMIT && !spent;
        if room && Browser::markable(&entry) {
            list.entries.push(entry);
        } else {
            list.partial = true;
        }
        room
    })?;
    list.partial |= cut;
    Sort::Name.apply(&mut list.entries);
    Some(list)
}

/// Permission includes a process scan. For what asks for it all the time.
fn seldom(permitted: &dyn Fn() -> bool) -> impl Fn() -> bool {
    // What a test answers may change with every question.
    let pause = if cfg!(test) { 0 } else { 20 };
    every(Duration::from_millis(pause), permitted)
}

/// A yes is good for that long, and a no only once.
fn every(pause: Duration, permitted: &dyn Fn() -> bool) -> impl Fn() -> bool {
    let asked = Cell::new(None::<Instant>);
    move || {
        let recent = |t: Instant| t.elapsed() < pause;
        if asked.get().is_some_and(recent) {
            return true;
        }
        let allowed = permitted();
        asked.set(allowed.then(Instant::now));
        allowed
    }
}

/// What has the text in a folder and in those below, down to `room` levels. The
/// nearest go first, so that a search cut short only misses the farthest.
fn search(
    root: &Path,
    text: &str,
    room: usize,
    budget: Duration,
    permitted: &dyn Fn() -> bool,
) -> Option<Listing> {
    let start = OnceCell::new();
    let allowed = seldom(permitted);
    // As in `scan`, the time counts from the first answer.
    let go_on = || allowed() && start.get_or_init(Instant::now).elapsed() < budget;
    let text = crate::launch::normalize(text);
    let mut list = Listing::default();
    let mut pending = VecDeque::from([(root.to_path_buf(), None::<Arc<Entry>>, 0)]);
    while let Some((path, folder, depth)) = pending.pop_front() {
        let read = walk(&path, folder.as_ref().and_then(|f| f.id), &go_on, |entry| {
            let entry = Entry {
                source: Source::Found(folder.clone()),
                ..entry
            };
            let (shown, wanted) = (Browser::markable(&entry), entry.matches(&text));
            let below = shown && entry.directory;
            if below && depth < room {
                let path = path.join(&entry.name);
                pending.push_back((path, Some(Arc::new(entry.clone())), depth + 1));
            }
            // Of what cannot be shown, what was looked for is missed, and what
            // a folder has. Those with a dot are left out on purpose.
            let dotted = entry.name.as_encoded_bytes().starts_with(b".");
            list.partial |= if shown {
                below && depth >= room
            } else {
                wanted || entry.directory && !dotted
            };
            if wanted && shown {
                list.entries.push(entry);
            }
            list.entries.len() < LIMIT
        });
        if read.is_none() && folder.is_none() && go_on() {
            return None;
        }
        list.partial |= read.unwrap_or(true);
        if list.entries.len() >= LIMIT || !go_on() {
            break;
        }
    }
    list.partial |= !pending.is_empty();
    if !permitted() {
        return None;
    }
    Sort::Name.apply(&mut list.entries);
    Some(list)
}

pub struct Selection {
    location: Location,
    child: Option<OsString>,
}

impl Selection {
    #[cfg(windows)]
    pub fn show(&self, permitted: impl Fn() -> bool) -> bool {
        use std::{os::windows::ffi::OsStrExt, ptr::null};
        use windows_sys::{
            Win32::UI::{
                Input::KeyboardAndMouse::GetActiveWindow,
                Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
            core::w,
        };
        let Some(_quiet) = media::Quiet::begin() else {
            return false;
        };
        let Some(mut path) = self.location.resolve() else {
            return false;
        };
        if let Some(name) = &self.child {
            path.push(name);
            if !fs::symlink_metadata(&path).is_ok_and(|m| ordinary(&m) && m.is_file()) {
                return false;
            }
        }
        let Some(path) = self.location.shell_path(path) else {
            return false;
        };
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        if !permitted() {
            return false;
        }
        // SAFETY: NUL terminated absolute local path. For a file the shell
        // selects exactly the item identified by the PIDL, with no open verb.
        unsafe {
            if self.child.is_none() {
                return ShellExecuteW(
                    GetActiveWindow(),
                    w!("explore"),
                    wide.as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                ) as isize
                    > 32;
            }
            let item = ILCreateFromPathW(wide.as_ptr());
            if item.is_null() {
                return false;
            }
            let ok = self.location.current()
                && permitted()
                && SHOpenFolderAndSelectItems(item, 0, null(), 0) >= 0;
            ILFree(item);
            ok
        }
    }
    pub fn is_file(&self) -> bool {
        self.child.is_some() && !self.location.stack.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn entry(name: &str, directory: bool) -> Entry {
        Entry {
            name: name.into(),
            source: Source::Ordinary,
            id: None,
            created: None,
            modified: None,
            directory,
            bytes: 1024,
            glyph: icons::FILE_TEXT,
            space: None,
        }
    }
    #[test]
    fn preview_neighbours_follow_the_filter_and_skip_other_kinds_without_wrapping() {
        let mut b = Browser::default();
        assert!(b.enter(0));
        let mut entries = vec![
            entry("Album.jpg", true),
            entry("Costa.jpg", false),
            entry("Amanecer.TXT", false),
            entry("Costa sin datos.png", false),
            entry("Cima.JPEG", false),
            entry("Costa grande.jpg", false),
            entry("Costa azul.png", false),
            entry("Notas.md", false),
        ];
        entries[3].bytes = 0;
        entries[5].bytes = 16_777_217;
        b.finish(
            Some(Listing {
                entries,
                partial: false,
            }),
            None,
        );
        assert_eq!(b.preview_neighbours(0), [None, None]);
        assert_eq!(b.preview_neighbours(1), [None, Some(4)]);
        assert_eq!(b.preview_neighbours(2), [None, Some(7)]);
        assert_eq!(b.preview_neighbours(4), [Some(1), Some(6)]);
        assert_eq!(b.preview_neighbours(6), [Some(4), None]);
        assert_eq!(b.preview_neighbours(7), [Some(2), None]);
        b.filter("costa", 1);
        assert_eq!(b.preview_neighbours(0), [None, Some(3)]);
        assert_eq!(b.preview_neighbours(3), [Some(0), None]);
        assert_eq!(b.preview_neighbours(usize::MAX), [None, None]);
        b.pending();
        assert_eq!(b.preview_neighbours(0), [None, None]);
    }
    fn sample() -> Listing {
        Listing {
            entries: vec![entry("A", true), entry("B", true), entry("demo.exe", false)],
            partial: false,
        }
    }
    #[test]
    fn file_icons_only_expose_a_fixed_type_token() {
        assert_eq!(entry("Private 2026.PdF", false).icon_type(), Some("pdf"));
        assert_eq!(entry("Album.zip", true).icon_type(), Some("folder"));
        for name in [
            ".pdf",
            "A.pdf.exe",
            "x.lnk",
            "file.unknown",
            "name",
            "x.pdf:url",
            "other.url",
            "x.ico",
        ] {
            assert_eq!(entry(name, false).icon_type(), None);
        }
    }

    #[test]
    fn accept_only_local_disk_mappings_and_types() {
        assert!(disk_mapping(r"\Device\HarddiskVolume12"));
        for mapping in [
            r"\Device\HarddiskVolume",
            r"\Device\HarddiskVolume3\folder",
            r"\Device\LanmanRedirector\server\folder",
            r"\Device\Mup\server\share",
            r"\Device\CdRom0",
            r"\??\C:\folder",
        ] {
            assert!(!disk_mapping(mapping));
        }
        assert_eq!(removable(2), Some(true));
        assert_eq!(removable(3), Some(false));
        for kind in [0, 1, 4, 5, 6, 42] {
            assert_eq!(removable(kind), None);
        }
    }

    #[test]
    fn mapped_smb_is_explicit_read_only_and_cannot_retarget_a_selection() {
        let target = r"\Device\LanmanRedirector\;Z:000000000001aabb\server\Art\Docs";
        let mapped = mapped_share(b'Z', target).unwrap();
        assert_eq!(mapped.guid_path, Path::new(r"\\server\Art\Docs\"));
        assert!(mapped_share(b'Y', target).is_none());
        for bad in [
            r"..",
            r"folder\..\sub",
            r"ipc$",
            r"c$",
            r"hello:zone",
            r"a\\b",
            r"bad/part",
        ] {
            assert!(
                mapped_share(b'Z', &target.replace(r"Art\Docs", bad)).is_none(),
                "{bad}"
            );
        }
        let list = drives(
            1 << 25,
            &|| true,
            |_| Some(mapped.clone()),
            |_| panic!("probed remote"),
        )
        .unwrap();
        assert_eq!(list.entries[0].label(), "Red (Z:)");
        assert!(!format!("{list:?}").contains("server"));
        let mut b = Browser::default();
        assert!(b.drives());
        b.finish(Some(list), None);
        assert!(b.enter(0) && b.network() && b.read_only() && !b.has_bin());
        assert!(b.location.mounted(|_| Some(mapped.clone())).is_some());
        assert!(
            b.location
                .mounted(|_| mapped_share(b'Z', &target.replace("server", "other")))
                .is_none()
        );
    }

    #[test]
    fn drive_discovery_skips_floppies_unassigned_letters_and_empty_slots() {
        let checked = std::cell::RefCell::new(Vec::new());
        let probe = |letter| {
            checked.borrow_mut().push(letter);
            (letter != b'E').then(|| Volume::sample(letter))
        };
        let mask = 0b11111 | (1 << 25);
        let none = |_: &Volume| None;
        assert!(drives(0, &|| true, probe, none).is_none());
        assert!(drives(mask, &|| false, probe, none).is_none());
        assert!(checked.borrow().is_empty());
        let list = drives(mask, &|| true, probe, none).unwrap();
        assert_eq!(&*checked.borrow(), b"CDEZ");
        assert_eq!(
            list.entries.iter().map(Entry::label).collect::<Vec<_>>(),
            ["Disco local (C:)", "Extraíble (D:)", "Disco local (Z:)"]
        );
        assert!(!format!("{list:?}").contains("fake-"));
        assert!(list.entries.iter().all(|e| e.space().is_none()));
        let empty = drives(mask, &|| true, |_| None, none).unwrap();
        assert!(empty.entries.is_empty());
    }

    #[test]
    fn free_space_is_shown_but_never_identifies_a_drive() {
        let mut b = Browser::default();
        b.drives();
        b.finish(Some(Listing::sample_drives()), None);
        assert_eq!(
            b.at(0).unwrap().space().as_deref(),
            Some("320,0 GB libres de 511,0 GB")
        );
        assert_eq!(b.at(1).unwrap().space(), None);
        // However much it changes, the drive is still the one that was chosen.
        assert!(b.enter(0));
        let location = b.location;
        assert!(location.mounted(|l| Some(Volume::sample(l))).is_some());
    }

    #[test]
    fn switching_locations_keeps_sort_filter_and_focus_but_never_a_stale_row() {
        let (mut b, mut tabs) = (Browser::default(), Tabs::default());
        assert!(b.enter(1));
        assert_eq!(tabs.switch(&mut b, 0), None);
        b.finish(Some(Listing::sample_documents()), None);
        b.cycle_sort(0);
        b.filter("notas", 0);
        assert_eq!(b.at(0).unwrap().label(), "Notas.txt");
        assert_eq!(tabs.switch(&mut b, 0), Some(0));
        assert!(tabs.second() && b.home());
        assert_eq!(tabs.other_title().as_deref(), Some("Documentos"));
        assert_eq!(b.sort_label(), "Nombre");
        assert!(b.enter(0));
        b.finish(Some(Listing::default()), None);
        assert_eq!(tabs.switch(&mut b, 0), Some(0));
        assert!(b.loading && b.at(0).is_none() && b.item(0).is_none());
        assert_eq!(b.title(), "Documentos");
        assert_eq!(b.finish(Some(Listing::sample_documents()), None), 0);
        assert_eq!((b.sort_label(), b.query.as_str()), ("Recientes", "notas"));
        assert_eq!(b.at(0).unwrap().label(), "Notas.txt");
        assert_eq!(tabs.other_title().as_deref(), Some("Descargas"));
        tabs.switch(&mut b, 0).unwrap();
        b.finish(None, None);
        assert!(b.failed && b.item(0).is_none());
        tabs.switch(&mut b, 0).unwrap();
        b.up().unwrap();
        assert!(b.home() && b.query.is_empty() && !b.loading);
    }

    #[test]
    fn a_tab_keeps_what_was_marked_while_it_is_still_the_same() {
        let (mut b, mut tabs) = (Browser::default(), Tabs::default());
        let read = |b: &mut Browser, gone: usize| {
            let mut listing = Listing::sample_documents();
            listing.entries.drain(..gone);
            b.finish(Some(listing), None);
        };
        assert!(b.enter(1));
        read(&mut b, 0);
        assert!(b.select() && b.toggle_mark(0) && b.toggle_mark(1));
        let second = b.at(1).unwrap().label();
        tabs.switch(&mut b, 0).unwrap();
        assert!(!b.selecting());
        tabs.switch(&mut b, 0).unwrap();
        // Closing Files on the way changes nothing.
        tabs.park(&mut b, 0);
        tabs.resume(&mut b);
        read(&mut b, 1);
        assert_eq!(b.marked_items().len(), 1);
        assert_eq!(b.marked_items()[0].label(), second);
        // A selection that is still empty is not over. One that lost it all is.
        assert!(b.toggle_mark(0) && b.selecting());
        tabs.park(&mut b, 0);
        tabs.resume(&mut b);
        read(&mut b, 1);
        assert!(b.selecting() && b.mark_count() == 0);
        assert!(b.toggle_mark(0));
        tabs.park(&mut b, 0);
        tabs.resume(&mut b);
        read(&mut b, 2);
        assert!(!b.selecting() && b.count() > 0);
    }

    #[test]
    fn a_marked_folder_stays_so_when_something_goes_into_it() {
        let mut b = Browser::default();
        assert!(b.enter(1));
        b.finish(Some(Listing::sample_documents()), None);
        let [folder, file] =
            [true, false].map(|kind| (0..b.count()).find(|&i| b.at(i).unwrap().directory == kind));
        assert!(b.select() && b.toggle_mark(folder.unwrap()) && b.toggle_mark(file.unwrap()));
        let marked = b.at(folder.unwrap()).unwrap().label();
        let mut listing = Listing::sample_documents();
        for entry in &mut listing.entries {
            entry.modified = Some(SystemTime::now());
        }
        b.refresh(listing, 0);
        // The file is another one now.
        let kept: Vec<_> = b.marked_items().iter().map(Item::label).collect();
        assert_eq!(kept, [marked]);
    }

    #[test]
    fn closing_a_tab_leaves_the_other_one_where_it_was() {
        let (mut b, mut tabs) = (Browser::default(), Tabs::default());
        assert_eq!(tabs.close(&mut b), None);
        assert!(b.enter(1));
        b.finish(Some(Listing::sample_documents()), None);
        assert_eq!(tabs.close(&mut b), None);
        assert_eq!(b.title(), "Documentos");
        let row = b.count() - 1;
        let name = b.at(row).unwrap().label();
        tabs.switch(&mut b, row).unwrap();
        assert!(b.enter(0));
        b.finish(Some(Listing::sample_documents()), None);
        assert!(b.select() && b.toggle_mark(0));
        b.filter("notas", 0);
        assert_eq!(tabs.close(&mut b), Some(0));
        assert!(!tabs.second() && !tabs.has_other());
        assert!(b.loading && !b.selecting());
        let at = b.finish(Some(Listing::sample_documents()), None);
        assert_eq!((b.title().as_str(), b.query.as_str()), ("Documentos", ""));
        assert_eq!(b.at(at).unwrap().label(), name);
        // Also from the first tab, whose place the other one takes.
        tabs.switch(&mut b, at).unwrap();
        tabs.switch(&mut b, 3).unwrap();
        assert_eq!(tabs.close(&mut b), Some(3));
        assert!(b.home() && !b.loading && !tabs.second());
    }

    #[test]
    fn files_opens_as_it_was_left() {
        let (mut b, mut tabs) = (Browser::default(), Tabs::default());
        assert!(b.enter(1));
        b.finish(Some(Listing::sample_documents()), None);
        b.cycle_sort(0);
        tabs.switch(&mut b, 0).unwrap();
        assert!(b.enter(0));
        b.finish(Some(Listing::sample_documents()), None);
        b.filter("notas", 0);
        tabs.park(&mut b, 0);
        // The listing does not stay, and closing again does not forget.
        assert!(b.home() && b.query.is_empty() && !b.loading);
        tabs.park(&mut b, 3);
        assert_eq!(tabs.resume(&mut b), 0);
        assert!(b.loading && b.count() == 0 && tabs.second());
        assert_eq!(b.title(), "Descargas");
        // Closed before the reading ends, it still knows where it was.
        tabs.park(&mut b, 0);
        tabs.resume(&mut b);
        b.finish(Some(Listing::sample_documents()), None);
        assert_eq!(b.query, "notas");
        assert_eq!(b.at(0).unwrap().label(), "Notas.txt");
        assert_eq!(tabs.other_title().as_deref(), Some("Documentos"));
        b.up().unwrap();
        tabs.park(&mut b, 4);
        assert_eq!(tabs.resume(&mut b), 4);
        assert!(b.home() && !b.loading);
        // The first time there is nothing to go back to.
        assert_eq!(Tabs::default().resume(&mut Browser::default()), 0);
    }

    #[test]
    fn a_folder_read_again_on_its_own_keeps_the_row_the_filter_and_the_order() {
        let mut b = Browser::default();
        assert!(b.enter(1));
        b.finish(Some(Listing::sample_documents()), None);
        b.cycle_sort(0);
        let row = |b: &Browser, name| (0..b.count()).find(|&i| b.at(i).unwrap().label() == name);
        let at = row(&b, "Notas.txt").unwrap();
        let mut more = Listing::sample_documents();
        more.entries.push(Entry {
            modified: Some(UNIX_EPOCH + Duration::from_secs(1_900_000_000)),
            ..entry("Nuevo.txt", false)
        });
        assert_eq!(b.refresh(more, at), at + 1);
        assert_eq!(b.at(at + 1).unwrap().label(), "Notas.txt");
        assert_eq!(b.sort_label(), "Recientes");
        b.filter("n", 0);
        let at = row(&b, "Nuevo.txt").unwrap();
        // The row goes, and the next one takes its place.
        let next = b.at(at + 1).unwrap().label();
        assert_eq!(b.refresh(Listing::sample_documents(), at), at);
        assert_eq!((b.query.as_str(), b.at(at).unwrap().label()), ("n", next));
        assert_eq!(b.refresh(Listing::default(), at), 0);
        assert!(!b.loading && !b.failed && b.query.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn windows_tells_when_the_folder_changes_and_lets_it_go() {
        let parent =
            std::env::temp_dir().join(format!("legion-panel-watch-{}", std::process::id()));
        fs::create_dir(&parent).unwrap();
        let folder = parent.join("dentro");
        fs::create_dir(&folder).unwrap();
        let changes = Changes::watch(&folder).unwrap();
        let soon = || {
            (0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                changes.any()
            })
        };
        assert!(!changes.any());
        fs::write(folder.join("uno.txt"), "uno").unwrap();
        assert!(soon());
        while soon() {}
        fs::rename(folder.join("uno.txt"), folder.join("dos.txt")).unwrap();
        assert!(soon());
        fs::remove_file(folder.join("dos.txt")).unwrap();
        fs::remove_dir(&folder).unwrap();
        assert!(soon());
        // As in the panel, release the old notifications before looking again.
        drop(changes);
        assert!(!folder.exists());
        assert!(Changes::watch(&folder).is_none());
        fs::remove_dir(parent).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn an_empty_folder_pending_removal_can_go_on_the_next_reading() {
        let parent =
            std::env::temp_dir().join(format!("legion-panel-empty-{}", std::process::id()));
        fs::create_dir(&parent).unwrap();
        let folder = parent.join("empty");
        fs::create_dir(&folder).unwrap();
        let mut changes = Changes::watch(&folder).unwrap();
        changes.empty_since = Some(Instant::now());
        assert!(!changes.renew());
        fs::remove_dir(&folder).unwrap();
        changes.empty_since = Some(Instant::now() - Duration::from_secs(5));
        assert!(changes.renew());
        drop(changes);
        assert!(!folder.exists());
        fs::remove_dir(parent).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn moving_the_open_folder_is_a_change_even_if_its_contents_stay_the_same() {
        let parent =
            std::env::temp_dir().join(format!("legion-panel-rename-{}", std::process::id()));
        let before = parent.join("uno");
        let after = parent.join("dos");
        fs::create_dir(&parent).unwrap();
        fs::create_dir(&before).unwrap();
        let changes = Changes::watch(&before).unwrap();
        assert!(!changes.any());
        assert!(!changes.renew());
        fs::rename(&before, &after).unwrap();
        let noticed = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            changes.any()
        });
        drop(changes);
        fs::remove_dir(&after).unwrap();
        fs::remove_dir(parent).unwrap();
        assert!(noticed);
    }

    #[test]
    fn tab_cursor_tracks_reordered_entries_and_a_failed_read_can_be_left() {
        let (mut b, mut tabs) = (Browser::default(), Tabs::default());
        assert!(b.enter(2));
        b.finish(Some(Listing::sample_documents()), None);
        tabs.switch(&mut b, 4).unwrap();
        assert_eq!(tabs.switch(&mut b, 3), Some(0));
        let mut changed = Listing::sample_documents();
        changed.entries.remove(0);
        let at = b.finish(Some(changed), None);
        assert_eq!(at, 3);
        assert_eq!(b.at(at).unwrap().label(), "Notas.txt");
        assert_eq!(tabs.switch(&mut b, at), Some(3));
        assert!(b.drives());
        b.finish(None, None);
        assert_eq!(tabs.switch(&mut b, 0), Some(0));
        b.finish(Some(Listing::default()), None);
        assert_eq!(b.count(), 0);
    }

    #[test]
    fn opening_drives_is_explicit_and_back_restores_the_card() {
        let mut b = Browser::default();
        assert!(b.home() && !b.read_only());
        assert_eq!(b.count(), 6);
        assert!(b.drives());
        assert!(b.is_drive_list() && b.loading && !b.is_kept());
        assert!(!b.drives());
        b.finish(Some(Listing::sample_drives()), None);
        assert!(b.read_only() && !b.searchable());
        assert_eq!(b.subtitle(), "2 unidades");
        assert!(b.item(0).is_none() && b.selection(None).is_none());
        let last = b.scene_index(LIMIT - 1);
        assert!(b.enter(1));
        assert!(b.scene_index(0) > last);
        assert!(!b.read_only() && !b.is_kept() && !b.is_drive_list());
        assert_eq!(b.trail(), "Unidades / Extraíble (D:)");
        b.finish(Some(sample()), None);
        assert_eq!(b.subtitle(), "3 elementos");
        b.list.partial = true;
        assert_eq!(b.subtitle(), "3 · parcial");
        assert!(b.searchable() && b.enter(0));
        assert!(!b.read_only());
        assert_eq!(b.trail(), "Unidades / Extraíble (D:) / A");
        b.up();
        let cursor = b.up();
        assert!(b.is_drive_list() && b.read_only());
        assert_eq!(b.finish(Some(Listing::sample_drives()), cursor), 1);
        // The one with Windows.
        assert!(b.enter(0));
        assert!(b.is_kept() && b.read_only());
        b.finish(Some(sample()), None);
        assert_eq!(b.subtitle(), "Solo lectura");
        b.up();
        b.up();
        assert!(b.home() && !b.read_only() && b.count() == 6);
    }

    /// Down a way of folders, from a drive of the sample.
    fn on_drive(drive: usize, way: &[&str]) -> Browser {
        let mut b = Browser::default();
        b.drives();
        b.finish(Some(Listing::sample_drives()), None);
        assert!(b.enter(drive));
        for name in way {
            let entries = vec![entry(name, true)];
            b.finish(
                Some(Listing {
                    entries,
                    partial: false,
                }),
                None,
            );
            assert!(b.enter(0));
        }
        b
    }

    #[test]
    fn only_what_belongs_to_windows_is_kept_from_changes() {
        for kept in [
            &[][..],
            &["Users"],
            &["Windows"],
            &["WINDOWS", "Temp"],
            &["Program Files", "App", "data"],
            &["Program Files (x86)"],
        ] {
            assert!(on_drive(0, kept).is_kept(), "{kept:?}");
            assert!(!on_drive(1, kept).read_only(), "{kept:?}");
        }
        for free in [
            &["Users", "Jose"][..],
            &["Juegos"],
            &["Juegos", "Windows"],
            &["Users", "Jose", "Program Files"],
            &["Windows.old"],
        ] {
            assert!(!on_drive(0, free).read_only(), "{free:?}");
        }
        assert!(on_drive(0, &["Juegos"]).has_bin());
        assert!(!on_drive(1, &["Juegos"]).has_bin());
        assert!(Browser::default().has_bin());
    }

    #[test]
    fn a_disk_that_was_asleep_is_given_time_to_wake_up() {
        use crate::panel::Deadline;
        let mut b = Browser::default();
        b.enter(0);
        for awake in [b, on_drive(0, &["Users"])] {
            assert_eq!(awake.location.time_limit(), Deadline::TIMEOUT_MS);
        }
        let mut disk = on_drive(1, &["A"]);
        let limit = disk.location.time_limit();
        assert!(limit > Deadline::TIMEOUT_MS);
        disk.up();
        disk.up();
        assert!(disk.is_drive_list() && disk.location.time_limit() == limit);
    }

    #[test]
    fn a_reused_letter_cannot_revalidate_a_saved_selection() {
        let mut b = Browser::default();
        b.drives();
        b.finish(Some(Listing::sample_drives()), None);
        assert!(b.enter(1));
        let location = b.location;
        let card = location.mounted(|l| Some(Volume::sample(l))).unwrap();
        assert_eq!(card.letter, b'D');
        assert!(location.mounted(|_| None).is_none());
        for replacement in [
            Volume {
                serial: 123,
                ..Volume::sample(b'D')
            },
            Volume {
                guid_path: "other".into(),
                ..Volume::sample(b'D')
            },
            Volume {
                removable: false,
                ..Volume::sample(b'D')
            },
        ] {
            let mut other = location.clone();
            other.stack[1].0.source = Source::Drive(Arc::new(replacement.clone()));
            assert!(location.same_folder(&location) && !location.same_folder(&other));
            assert!(location.mounted(|_| Some(replacement)).is_none());
        }
        // The test build has no access to the machine's drive probes.
        assert!(location.resolve().is_none());
        assert!(location.read(&|| true).is_none());
        assert!(!location.current());
    }

    #[test]
    fn folder_hints_exclude_other_volumes_and_non_local_or_uncertain_entries() {
        let mut b = Browser::default();
        assert!(b.hint_candidate(0).is_none());
        assert!(b.enter(0));
        let make = |name| Entry {
            created: Some(UNIX_EPOCH),
            ..entry(name, true)
        };
        let entries = vec![
            make("Viajes"),
            make("OneDrive - Trabajo"),
            make("Cometa"),
            make("Copia incompleta - f00"),
            make("Nube Nextcloud"),
            make(".."),
            entry("Sin fecha", true),
        ];
        b.finish(
            Some(Listing {
                entries,
                partial: false,
            }),
            None,
        );
        assert!(b.hint_candidate(0).is_some());
        assert!((1..b.count()).all(|at| b.hint_candidate(at).is_none()));
        b.filter("viajes", 0);
        assert!(b.hint_candidate(0).is_none());
        b.filter("", 0);
        assert!(b.select() && b.hint_candidate(0).is_none());
        for i in [0, 1] {
            let mut drive = on_drive(i, &[]);
            drive.finish(
                Some(Listing {
                    entries: vec![make("Viajes")],
                    partial: false,
                }),
                None,
            );
            assert!(drive.hint_candidate(0).is_none());
        }
    }

    #[test]
    fn cached_names_follow_filter_order_refresh_and_tab_lifetime() {
        let mut b = Browser::default();
        let mut tabs = Tabs::default();
        assert!(b.jump(1));
        assert_eq!(b.root_index(), Some(1));
        assert!(!b.jump(2));
        b.finish(Some(Listing::sample_documents()), None);
        assert!(b.normalized.is_empty());
        b.filter("musicA", 0);
        assert_eq!(b.at(0).unwrap().label(), "Música");
        let first = b.normalized[0].as_ptr();
        b.filter("norte costa", 0);
        assert_eq!(b.normalized[0].as_ptr(), first);
        let name = b.at(0).unwrap().label();
        for _ in 0..3 {
            assert_eq!(b.cycle_sort(0), 0);
            assert_eq!(b.at(0).unwrap().label(), name);
        }
        let mut other = Listing::sample_documents();
        other.entries.reverse();
        b.refresh(other, 0);
        assert_eq!(b.at(0).unwrap().label(), name);
        assert!(b.select() && b.toggle_mark(0));
        assert!(!b.jump(0));
        assert_eq!(tabs.switch(&mut b, 0), Some(0));
        let glance = tabs.glance().unwrap();
        assert_eq!(glance.rows.len(), 1);
        assert_eq!(glance.rows[0].title, name);
        assert!(glance.rows[0].marked && glance.filtered);
        assert!(b.normalized.is_empty() && b.home());
        tabs.switch(&mut b, 1).unwrap();
        assert!(b.loading && b.at(0).is_none() && b.normalized.is_empty());
        b.finish(Some(Listing::sample_documents_with_photo("new.png")), None);
        assert_eq!(b.count(), 0);
        assert_eq!(b.mark_count(), 0);
        b.pending();
        assert!(b.normalized.is_empty());
    }

    #[test]
    #[ignore = "measurement with a private temporary directory and synthetic desktop"]
    fn file_window_open_cost() {
        use crate::{
            canvas::Image,
            panel::Page,
            stage::{Desk, Ground, Stage},
            ui::{self, Pad, State},
        };
        // Empty files, no real folders, no captured desktop, and no driving
        // of a monitor. Keep the CPU time separate from the simulated ticks.
        const N: usize = 512;
        const RUNS: usize = 100;
        let parent = std::env::temp_dir().join(format!("legion-panel-cost-{}", std::process::id()));
        fs::create_dir(&parent).unwrap();
        let names = (0..N)
            .map(|i| parent.join(format!("Itinerario de Málaga {i:04}.txt")))
            .collect::<Vec<_>>();
        for path in &names {
            std::fs::File::create_new(path).unwrap();
        }
        let (w, h) = (2560, 1600);
        let desk = Desk::new(Image::new(w, h, 0xff17_3054), h - 96);
        let mut pixels = Image::new(w, h, 0);
        for (hz, light) in [(60, false), (144, false), (144, true)] {
            let mut rows = Vec::new();
            for attempt in 0..=RUNS {
                let mut s = State {
                    pad: Pad::Ready,
                    ..Default::default()
                };
                s.prefs.lightweight = light;
                s.nav.tab(Page::Files.tab());
                s.nav.push(Page::Files);
                assert!(s.files.enter(1));
                let start = Instant::now();
                let elapsed = || start.elapsed().as_secs_f64() * 1000.;
                let listing = scan(&parent, LISTING, &|| true).unwrap();
                let read = elapsed();
                assert!(!listing.partial && listing.entries.len() == N);
                s.files.finish(Some(listing), None);
                s.sync_file_layout();
                let selected = attempt % s.nav.per_page();
                s.nav.select(selected);
                let frame = ui::frame(&s, w, h);
                let mut stage = Stage::new(0., s.prefs.reduced());
                stage.aim(&frame, 0.);
                let built = elapsed();
                let target = frame.target(ui::CARD + selected).unwrap();
                assert!(target.name.contains(&format!("{selected:04}.txt")));
                let mut first = 0.;
                let mut tick = 0;
                loop {
                    let now = f64::from(tick) / f64::from(hz);
                    let regions = stage.draw(&mut pixels.canvas(), &Ground::Desktop(&desk), now);
                    std::hint::black_box(&pixels);
                    if tick == 0 {
                        assert!(!regions.is_empty());
                        first = elapsed();
                    }
                    let hit = stage.control_area(target.area, now);
                    if hit.w > 0 && hit.h > 0 {
                        break;
                    }
                    tick += 1;
                    assert!(tick <= hz, "file row never became interactive");
                }
                let draw_ms = elapsed() - built;
                if attempt == 0 {
                    println!(
                        "FILES simulated_hz={hz} light={light} first_scan={read:.2} first_build={:.2} first_frame={first:.2} first_hit_tick={tick}",
                        built - read
                    );
                } else {
                    rows.push([
                        read,
                        built - read,
                        first - built,
                        first,
                        draw_ms,
                        f64::from(tick) * 1000. / f64::from(hz),
                    ]);
                }
            }
            for (i, key) in [
                "scan",
                "build",
                "draw",
                "total_first",
                "draw_through_hit",
                "simulated_hit",
            ]
            .into_iter()
            .enumerate()
            {
                let mut values = rows.iter().map(|r| r[i]).collect::<Vec<_>>();
                values.sort_by(f64::total_cmp);
                println!(
                    "FILES simulated_hz={hz} light={light} samples={RUNS} {key}_ms median={:.2} p95={:.2} max={:.2}",
                    values[49], values[94], values[99]
                );
            }
        }
        for path in names {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(parent).unwrap();
    }

    #[test]
    fn hot_filter_matches_every_cold_query_in_a_full_listing() {
        use std::hint::black_box;
        let mut b = Browser::default();
        assert!(b.enter(1));
        let entries = (0..LIMIT)
            .map(|i| {
                let place = ["Málaga norte", "La Coruña", "Málaga sur"][i % 3];
                entry(&format!("{place} · Archivo de prueba {i:05}.pdf"), false)
            })
            .collect();
        b.finish(
            Some(Listing {
                entries,
                partial: false,
            }),
            None,
        );
        let start = Instant::now();
        b.filter("malaga norte", 0);
        let cold = start.elapsed();
        assert_eq!(b.count(), 6667);
        let mut times = Vec::new();
        for _ in 0..25 {
            let t = Instant::now();
            b.filter(black_box("malaga norte"), 0);
            times.push(t.elapsed());
            assert_eq!(black_box(b.count()), 6667);
        }
        times.sort();
        let bytes = b.normalized.capacity() * size_of::<String>()
            + b.normalized.iter().map(String::capacity).sum::<usize>();
        eprintln!(
            "20k names: cold {cold:?}, hot median {:?}, p95 {:?}, {bytes} bytes",
            times[12], times[23]
        );
        for query in [
            "a",
            "malaga norte",
            "norte málaga",
            "coruna",
            "ñ",
            "  ",
            "☕",
            "19876",
            ".pdf",
            "Archivo Sur",
        ] {
            let q = crate::launch::normalize(query);
            let expected: Vec<_> = b
                .list
                .entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| e.matches(&q).then_some(i))
                .collect();
            b.filter(query, 0);
            assert_eq!(b.results, expected);
        }
        let mut tabs = Tabs::default();
        tabs.switch(&mut b, 500).unwrap();
        let glance = tabs.glance().unwrap();
        assert_eq!(glance.rows.len(), 6);
        assert!(glance.rows.iter().any(|r| r.selected));
    }

    #[test]
    fn folder_transitions_preserve_direction_and_destination() {
        let mut b = Browser::default();
        assert!(b.enter(0));
        b.finish(Some(sample()), None);
        let last = b.scene_index(LIMIT - 1);
        assert!(b.enter(1));
        assert!(b.scene_index(0) > last);
        assert_eq!(b.trail(), "Descargas / B");
        b.up();
        assert_eq!(b.trail(), "Descargas");
        assert_eq!(b.scene_index(LIMIT - 1), last);
    }
    #[test]
    fn back_restores_by_name_even_when_the_parent_changed() {
        let mut b = Browser::default();
        assert_eq!(b.list.entries.len(), 6);
        assert!(b.up().is_none());
        assert!(!b.enter(6));
        assert!(b.enter(1));
        assert!(b.loading && b.selection(None).is_none());
        assert_eq!(b.title(), "Documentos");
        b.finish(Some(sample()), None);
        assert!(b.enter(1));
        let restore = b.up().unwrap();
        let mut changed = sample();
        changed.entries.remove(0);
        assert_eq!(b.finish(Some(changed), Some(restore)), 0);
        assert_eq!(b.up(), Some(("Documentos".into(), 1)));
        assert!(b.home() && !b.failed && !b.loading);
    }
    #[test]
    fn selecting_a_file_never_enters_it_or_interprets_its_label() {
        let mut b = Browser::default();
        assert!(b.selection(None).is_none());
        assert!(b.enter(0));
        b.finish(Some(sample()), None);
        assert!(!b.enter(2));
        assert!(b.selection(Some(0)).is_none());
        assert!(b.selection(Some(3)).is_none());
        assert!(b.selection(Some(2)).unwrap().is_file());
        assert!(!b.selection(None).unwrap().is_file());
        assert_eq!(entry("a\u{202e}exe.txt", false).label(), "a�exe.txt");
    }
    #[test]
    fn search_maps_to_the_original_entry_and_empty_matches_are_inert() {
        let mut b = Browser::default();
        b.enter(0);
        let mut list = sample();
        list.entries.push(entry("Álbum de 2026.jpg", false));
        b.finish(Some(list), None);
        b.filter("2026 album", 0);
        assert_eq!(b.count(), 1);
        assert_eq!(
            b.selection(Some(0)).unwrap().child.unwrap(),
            "Álbum de 2026.jpg"
        );
        assert_eq!(b.filter("", 0), 3);
        b.filter("nothing here", 0);
        assert!(b.at(0).is_none() && !b.enter(0) && b.selection(Some(0)).is_none());
        b.filter("b", 0);
        assert!(b.enter(0));
        assert!(b.query.is_empty());
        assert_eq!(b.up().unwrap(), ("B".into(), 1));
    }

    fn searching(text: &str) -> Browser {
        let mut b = Browser::default();
        b.enter(1);
        b.finish(Some(Listing::sample_documents()), None);
        b.filter(text, 0);
        assert!(b.search(0), "{text}");
        b
    }

    #[test]
    fn a_search_is_one_more_level_and_going_back_undoes_it() {
        let mut b = Browser::default();
        b.enter(1);
        assert!(!b.deeper() && !b.search(0));
        b.finish(Some(Listing::sample_documents()), None);
        // Nothing to look for yet.
        for text in ["", "  "] {
            b.filter(text, 0);
            assert!(!b.deeper() && !b.search(0));
        }
        b.filter(" ruta ", 0);
        let (before, row) = (b.scene_index(0), b.count() - 1);
        assert!(b.deeper() && b.search(row));
        assert!(b.scene_index(0) > before);
        assert!(b.is_search() && b.loading && b.query.is_empty());
        assert_eq!(
            (b.title(), b.subtitle()),
            ("«ruta»".into(), "Buscando…".into())
        );
        assert_eq!(b.location.searched(), Some("ruta"));
        // Only a search can take that long.
        let limit = b.location.time_limit();
        assert!(limit > SEARCHING.as_millis() as u64);
        b.finish(Some(Listing::sample_found()), None);
        assert_eq!((b.count(), b.subtitle()), (6, "6 resultados".into()));
        assert_eq!(b.trail(), "Documentos");
        // Read only, and what is found can be filtered but not searched.
        assert!(b.read_only() && !b.is_kept() && !b.select() && b.searchable());
        b.filter("mapa", 0);
        assert!(b.count() == 1 && !b.deeper() && !b.search(0));
        let row = b.up();
        assert!(!b.is_search() && !b.read_only() && b.loading);
        assert!(b.location.time_limit() < limit);
        let at = b.finish(Some(Listing::sample_documents()), row);
        assert_eq!(b.at(at).unwrap().label(), "Ruta en bici.mp4");
        assert!(b.query.is_empty());
        // Marks are of one folder, so choosing several does not go further.
        assert!(b.select());
        b.filter("ruta", 0);
        assert!(!b.deeper());
        b.end_selection();
        // Without folders there is nowhere to go on.
        let mut files = Listing::sample_documents();
        files.entries.retain(|e| !e.directory);
        b.finish(Some(files), None);
        b.filter("ruta", 0);
        assert!(!b.deeper());
        assert_eq!(b.filtered(), "1 resultado");
        b.list.partial = true;
        assert!(b.deeper());
        assert_eq!(b.filtered(), "1 resultado · parcial");
    }

    #[test]
    fn something_found_is_reached_through_its_folders() {
        let mut b = searching("costa");
        b.finish(Some(Listing::sample_found()), None);
        let place = |b: &Browser, at| b.item(at).unwrap().source_folder();
        assert_eq!(place(&b, 0), "Documentos / Viajes");
        assert_eq!(place(&b, 1), "Documentos");
        assert_eq!(place(&b, 2), "Documentos / Viajes / Costa norte");
        let detail = |b: &Browser, at| b.detail(b.at(at).unwrap());
        assert_eq!(detail(&b, 0), "Viajes");
        assert_eq!(detail(&b, 1), "Documentos");
        assert_eq!(detail(&b, 2), "Costa norte");
        let shown = b.selection(Some(2)).unwrap();
        assert_eq!(shown.location.trail(), "Documentos / Viajes / Costa norte");
        // Into a folder and back to what was found, on the same row.
        assert!(b.enter(0));
        assert_eq!(b.trail(), "Documentos / Viajes / Costa norte");
        assert!(!b.is_search() && !b.read_only() && b.location.depth() == 3);
        b.finish(Some(sample()), None);
        assert_eq!(place(&b, 2), "Documentos / Viajes / Costa norte");
        let row = b.up();
        assert!(b.is_search() && b.loading);
        assert_eq!(b.finish(Some(Listing::sample_found()), row), 0);
        // To the folder of a file, with the cursor on it.
        let row = b.locate(3).unwrap();
        assert!(row.0.starts_with("Mapa") && b.loading);
        assert_eq!(b.trail(), "Documentos / Viajes / Costa norte");
        assert!(b.location.same_folder(&{
            let mut walked = Browser::default();
            walked.enter(1);
            for name in ["Viajes", "Costa norte"] {
                let entries = vec![entry(name, true)];
                walked.finish(
                    Some(Listing {
                        entries,
                        partial: false,
                    }),
                    None,
                );
                assert!(walked.enter(0));
            }
            walked.location
        }));
        let row = b.up();
        assert_eq!(b.finish(Some(Listing::sample_found()), row), 3);
        // Also when a filter had left it on another row.
        let name = b.at(3).unwrap().label();
        b.filter("mapa", 0);
        assert_eq!(b.locate(0), Some((name, 0)));
        let row = b.up();
        assert_eq!(b.finish(Some(Listing::sample_found()), row), 3);
        // And that of what was in the folder searched, which is the way back.
        assert_eq!(b.locate(1).unwrap().0, "Costa norte.jpg");
        assert!(!b.is_search());
        assert_eq!(b.trail(), "Documentos");
        b.finish(Some(Listing::sample_documents()), None);
        assert!(b.locate(0).is_none());
    }

    #[test]
    fn two_of_the_same_name_are_never_taken_for_each_other() {
        let mut b = searching("costa");
        b.finish(Some(Listing::sample_found()), None);
        let far = |b: &Browser, at| {
            let item = b.item(at).unwrap();
            item.label() == "Costa norte.jpg" && item.source_folder().ends_with("Costa norte")
        };
        assert!(far(&b, 2) && !far(&b, 1));
        // Around every order and back, with what each one is about beside it.
        let by_date = b.cycle_sort(2);
        assert!(far(&b, by_date));
        assert_eq!(b.detail(b.at(by_date).unwrap()).len(), 10);
        let by_size = b.cycle_sort(by_date);
        assert!(far(&b, by_size));
        assert_eq!(b.detail(b.at(by_size).unwrap()), "4,8 MB");
        assert_eq!(b.cycle_sort(by_size), 2);
        // A tab searches again when it is back, and ends on the same one.
        let mut tabs = Tabs::default();
        tabs.switch(&mut b, 2).unwrap();
        assert_eq!(tabs.other_title().as_deref(), Some("«costa»"));
        tabs.switch(&mut b, 0).unwrap();
        assert!(b.is_search() && b.loading);
        assert_eq!(b.finish(Some(Listing::sample_found()), None), 2);
        // As does a refresh, that goes by name and place in the list.
        for at in [1, 2] {
            b.pending();
            let row = Some(("Costa norte.jpg".into(), at));
            assert_eq!(b.finish(Some(Listing::sample_found()), row), at);
        }
    }

    #[test]
    fn found_folders_count_as_many_levels_as_they_are_below() {
        // The first one is two folders below the one searched.
        for (levels, fits) in [(DEPTH - 2, true), (DEPTH - 1, false)] {
            let mut b = Browser::default();
            for _ in 0..levels {
                assert!(b.enter(0));
                b.finish(Some(sample()), None);
            }
            b.filter("a", 0);
            assert!(b.search(0));
            assert_eq!(b.location.depth(), levels);
            b.finish(Some(Listing::sample_found()), None);
            assert_eq!(b.enter(0), fits);
            assert_eq!(b.location.depth(), if fits { DEPTH } else { levels });
            assert_eq!(b.is_search(), !fits);
            // The scenes of one tab still end before those of the other.
            let second = Tabs {
                second: true,
                ..Tabs::default()
            };
            assert!(b.scene_index(LIMIT) < second.scene(&Browser::default(), 0));
        }
    }

    fn sortable() -> Listing {
        let mut list = sample();
        // Noon, so that it is the same day almost everywhere.
        let noon = UNIX_EPOCH + Duration::from_secs(43_200);
        list.entries[1].modified = Some(noon);
        list.entries[1].bytes = u64::MAX;
        list.entries[2].bytes = 10;
        list.entries[2].modified = Some(noon + Duration::from_secs(1));
        list.entries.push(entry("notes.txt", false));
        list.entries.push(entry("video.mp4", false));
        list.entries[4].modified = Some(noon + Duration::from_secs(2));
        list
    }

    #[test]
    fn cycling_sort_keeps_folders_first_and_the_same_selection() {
        let mut b = Browser::default();
        b.enter(0);
        b.finish(Some(sortable()), None);
        let labels = |b: &Browser| b.list.entries.iter().map(Entry::label).collect::<Vec<_>>();
        let original = labels(&b);
        assert_eq!(b.sort_label(), "Nombre");
        assert_eq!(b.cycle_sort(2), 3);
        assert_eq!(b.sort_label(), "Recientes");
        assert_eq!(labels(&b), ["B", "A", "video.mp4", "demo.exe", "notes.txt"]);
        assert_eq!(b.detail(b.at(0).unwrap()), "01/01/1970");
        assert_eq!(b.detail(b.at(1).unwrap()), "");
        assert_eq!(b.detail(b.at(2).unwrap()), "01/01/1970");
        assert_eq!(b.detail(b.at(4).unwrap()), "1 kB");
        b.list.entries[2].modified = Some(SystemTime::now());
        let today = b.detail(b.at(2).unwrap());
        assert!(today.len() <= 5 && today.contains(':'), "{today}");
        assert_eq!(b.cycle_sort(3), 4);
        assert_eq!(b.sort_label(), "Tamaño");
        assert_eq!(labels(&b), ["A", "B", "notes.txt", "video.mp4", "demo.exe"]);
        assert_eq!(b.detail(b.at(1).unwrap()), "");
        assert_eq!(b.detail(b.at(4).unwrap()), "10 B");
        assert_eq!(b.cycle_sort(4), 2);
        assert_eq!(b.sort_label(), "Nombre");
        assert_eq!(labels(&b), original);
    }

    #[test]
    fn sorting_rebuilds_filtered_indices_and_keeps_raw_names_distinct() {
        let mut b = Browser::default();
        b.enter(0);
        let mut list = sortable();
        // The labels of these synthetic names are identical.
        list.entries.push(entry("x\u{202e}.txt", false));
        list.entries.push(entry("x�.txt", false));
        b.finish(Some(list), None);
        b.filter("txt", 0);
        assert_eq!(b.cycle_sort(2), 2);
        assert_eq!(b.selection(Some(2)).unwrap().child.unwrap(), "x�.txt");
        b.filter("o", 2);
        assert_eq!(b.cycle_sort(0), 1);
        assert_eq!(b.query, "o");
        assert_eq!(b.count(), 3);
        assert_eq!(b.selection(Some(1)).unwrap().child.unwrap(), "video.mp4");
        assert_eq!(b.filter("", 1), 3);
        b.filter("absent", 3);
        assert_eq!(b.cycle_sort(0), 0);
        assert_eq!(b.count(), 0);
        assert!(b.at(0).is_none());
    }

    #[test]
    fn the_neighbour_of_a_row_is_the_one_on_screen() {
        let mut b = Browser::default();
        b.enter(0);
        b.finish(Some(sortable()), None);
        assert_eq!(b.beside(0).as_deref(), Some("B"));
        assert_eq!(b.beside(4).as_deref(), Some("notes.txt"));
        b.filter("o", 0);
        assert_eq!(b.beside(0).as_deref(), Some("notes.txt"));
        assert_eq!(b.beside(2).as_deref(), Some("notes.txt"));
        b.filter("txt", 0);
        assert_eq!(b.beside(0), None);
    }

    #[test]
    fn active_sort_survives_back_and_refresh_but_never_reorders_cards_or_drives() {
        let mut b = Browser::default();
        assert_eq!(b.cycle_sort(2), 2);
        assert_eq!(b.sort_label(), "Nombre");
        assert!(b.drives());
        b.finish(Some(Listing::sample_drives()), None);
        assert_eq!(b.cycle_sort(1), 1);
        assert!(b.enter(1));
        assert_eq!(b.cycle_sort(0), 0);
        assert_eq!(b.sort_label(), "Nombre");
        b.finish(Some(sortable()), None);
        assert_eq!(b.cycle_sort(0), 1);
        assert!(b.enter(1));
        let cursor = b.up();
        assert_eq!(b.finish(Some(sortable()), cursor), 1);
        assert_eq!(b.at(1).unwrap().label(), "A");
        b.pending();
        assert_eq!(b.finish(Some(sortable()), Some(("video.mp4".into(), 4))), 2);
        let cursor = b.up();
        let mut drives = Listing::sample_drives();
        drives.entries.reverse();
        assert_eq!(b.finish(Some(drives), cursor), 0);
        assert_eq!(b.at(0).unwrap().label(), "Extraíble (D:)");
        b.up();
        assert_eq!(b.at(0).unwrap().label(), "Descargas");
        assert_eq!(b.sort_label(), "Recientes");
    }

    #[test]
    fn a_date_is_the_one_on_the_wall() {
        let at = |secs| local(UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
        #[cfg(not(windows))]
        for (day, expected) in [
            (0, "01/01/1970"),
            (11_016, "29/02/2000"),
            (11_322, "31/12/2000"),
            (19_782, "29/02/2024"),
            (47_541, "01/03/2100"),
        ] {
            assert_eq!(at(day * 86_400 + 35_100), [expected, "9:45"]);
        }
        // Ten in the morning in summer and in winter is that day nearly
        // everywhere, and never half past something odd.
        #[cfg(windows)]
        for (utc, expected) in [(1_782_900_000, "01/07/2026"), (1_798_452_000, "28/12/2026")] {
            let [day, hour] = at(utc);
            assert_eq!(day, expected);
            assert!(
                [":00", ":30", ":45"].iter().any(|end| hour.ends_with(end)),
                "{hour}"
            );
        }
        assert_eq!(local(SystemTime::now()).unwrap()[0].len(), 10);
        // And the other way round.
        for (here, expected) in [
            ([1980, 1, 1, 0, 0, 0], ["01/01/1980", "0:00"]),
            ([2000, 2, 29, 9, 45, 59], ["29/02/2000", "9:45"]),
            ([2026, 7, 1, 23, 59, 58], ["01/07/2026", "23:59"]),
            ([2100, 3, 1, 12, 0, 0], ["01/03/2100", "12:00"]),
        ] {
            assert_eq!(moment(here).and_then(local).unwrap(), expected);
        }
        for wrong in [
            [2026, 0, 1, 0, 0, 0],
            [2026, 13, 1, 0, 0, 0],
            [2026, 1, 0, 0, 0, 0],
            [2026, 1, 1, 24, 0, 0],
            [2026, 1, 1, 0, 60, 0],
            [2026, 1, 1, 0, 0, 60],
        ] {
            assert_eq!(moment(wrong), None);
        }
    }

    #[test]
    fn a_no_is_never_remembered_as_a_yes() {
        let (asked, answer) = (Cell::new(0), Cell::new(true));
        let permitted = || {
            asked.set(asked.get() + 1);
            answer.get()
        };
        let allowed = every(Duration::from_millis(20), &permitted);
        assert!((0..1000).all(|_| allowed()));
        assert!(asked.get() < 100);
        answer.set(false);
        std::thread::sleep(Duration::from_millis(30));
        asked.set(0);
        assert!(!allowed() && !allowed());
        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn failures_and_depth_limits_are_reversible() {
        let mut b = Browser::default();
        for _ in 0..DEPTH {
            assert!(b.enter(0));
            b.finish(Some(sample()), None);
        }
        assert!(!b.enter(0));
        assert!(b.up().is_some());
        b.finish(None, None);
        assert!(b.failed && !b.loading && b.list.entries.is_empty());
        assert!(b.up().is_some());
    }
    #[test]
    fn metadata_only_scan_sorts_folders_first_and_can_be_cancelled() {
        let dir = std::env::temp_dir().join(format!("legion-panel-fixture-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a file & (1).jpg"), b"abc").unwrap();
        fs::create_dir(dir.join("Zeta")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, dir.join("loop")).unwrap();
        let result = scan(&dir, LISTING, &|| true);
        let stopped = scan(&dir, LISTING, &|| false);
        // The first answer of a disk that was asleep, and one that never ends.
        let waking = Cell::new(true);
        let wakes = || {
            if waking.replace(false) {
                std::thread::sleep(Duration::from_millis(400));
            }
            true
        };
        let budget = Duration::from_millis(300);
        let slow = scan(&dir, budget, &wakes).unwrap();
        waking.set(true);
        let found = search(&dir, "a", 0, budget, &wakes).unwrap();
        let cut = scan(&dir, Duration::ZERO, &|| true).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(!slow.partial && slow.entries.len() == 2);
        assert!(found.entries.len() == 2);
        assert!(cut.partial && cut.entries.is_empty());
        let list = result.unwrap();
        assert!(!list.partial);
        assert_eq!(list.entries.len(), 2);
        assert!(list.entries[0].directory);
        assert_eq!(list.entries[1].size(), "3 B");
        assert_eq!(list.entries[1].glyph, icons::IMAGE);
        assert!(stopped.is_none());
    }
    #[test]
    fn partial_folders_and_long_labels_fit_touch_and_pad() {
        use crate::{
            panel::Page,
            ui::{self, CARD, Pad},
        };
        let mut s = ui::State::default();
        s.nav.tab(1);
        s.nav.push(Page::Files);
        s.files.enter(0);
        let entries = (0..23)
            .map(|i| entry(&format!("{}-{i}.png", "abc".repeat(75)), false))
            .collect();
        s.files.finish(
            Some(Listing {
                entries,
                partial: true,
            }),
            None,
        );
        assert!(s.files.subtitle().contains("parcial"));
        for pad in [Pad::Ready, Pad::Missing] {
            s.pad = pad;
            for (w, h) in [(640, 480), (800, 1280), (1280, 800), (2560, 1600)] {
                for at in [0, 6, 22] {
                    s.nav.select(at);
                    let frame = ui::frame(&s, w, h);
                    assert!(frame.target(CARD + at % 6).is_some());
                    assert!(frame.focus.is_some());
                    assert!(frame.target(ui::EXTRA).is_some());
                }
            }
        }
    }

    #[test]
    fn search_keeps_a_touch_target_above_the_keyboard() {
        use crate::{
            panel::Page,
            ui::{self, CARD, HEADER_BACK, Pad},
        };
        let mut s = ui::State::default();
        s.nav.tab(1);
        s.nav.push(Page::Files);
        s.files.enter(0);
        let entries = (0..35)
            .map(|i| entry(&format!("demo {i}.png"), false))
            .collect();
        s.files.finish(
            Some(Listing {
                entries,
                partial: false,
            }),
            None,
        );
        s.files.filter("demo", 0);
        s.write(true);
        assert!(s.searching());
        assert_eq!(s.items(), 3);
        for (w, h) in crate::layout::SCREENS {
            for pad in [Pad::Ready, Pad::Missing] {
                s.pad = pad;
                let frame = ui::frame(&s, w, h);
                assert!(frame.target(HEADER_BACK).is_some());
                assert!(frame.target(CARD + 2).unwrap().area.bottom() <= h / 2);
                assert!(frame.target(CARD + 3).is_none());
            }
        }
        s.write(false);
        assert_eq!(s.items(), 35);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Read-only smoke check on the owner's machine, prints no paths or names"]
    fn known_folders_without_opening_explorer() {
        let mut available = 0;
        for i in 0..ROOTS.len() {
            let mut b = Browser::default();
            assert!(b.enter(i));
            if let Some(path) = b.location.resolve() {
                assert!(path.is_absolute() && directory(&path));
                available += 1;
            }
        }
        println!("Available local folders: {available}/6");
        assert!(available > 0);
    }
}
