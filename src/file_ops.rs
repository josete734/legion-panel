//! Operations on a selected item or the folder shown in the panel. None of the
//! public entry points accept a path or a command to execute.
use super::{Browser, Entry, Location};
use crate::launch::{OWN, known_folder};
#[path = "zip.rs"]
mod zip;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Debug)]
pub struct Item {
    parent: Location,
    entry: Entry,
}

/// Contents are transient. In particular they never become part of the list,
/// a Debug log, either tab's history or the accessibility name of a button.
#[derive(Default)]
pub enum Preview {
    #[default]
    Info,
    Loading,
    Unavailable,
    Text(String),
    Photo {
        image: std::sync::Arc<crate::canvas::Image>,
        width: u32,
        height: u32,
    },
    /// What a folder holds or where a shortcut leads, or that it is coming.
    Fact(String),
}

/// What «Abrir» does with a file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opening {
    Document,
    Program,
    Shortcut,
}

/// Never opened from here, not even by choosing an application.
const SCRIPTS: &[&str] = &[
    "appref-ms",
    "application",
    "appx",
    "appxbundle",
    "bat",
    "cmd",
    "com",
    "cpl",
    "hta",
    "jar",
    "js",
    "jse",
    "msc",
    "msix",
    "msixbundle",
    "msp",
    "pif",
    "ps1",
    "psm1",
    "py",
    "pyw",
    "reg",
    "scr",
    "settingcontent-ms",
    "vbe",
    "vbs",
    "ws",
    "wsc",
    "wsf",
    "wsh",
];
/// With options, any of these is one more script.
const INTERPRETERS: &[&str] = &[
    "cmd.exe",
    "conhost.exe",
    "cscript.exe",
    "msiexec.exe",
    "mshta.exe",
    "powershell.exe",
    "pwsh.exe",
    "regsvr32.exe",
    "rundll32.exe",
    "wscript.exe",
];
/// A folder that takes longer to count is given as «more than».
const COUNTING: Duration = Duration::from_secs(3);

const TEXT_BYTES: usize = 4096;
const PHOTO_BYTES: u64 = 16 << 20;

fn excerpt(bytes: &[u8], truncated: bool) -> Option<String> {
    let utf8 = match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(err) if truncated && err.error_len().is_none() => {
            std::str::from_utf8(&bytes[..err.valid_up_to()]).ok()?
        }
        _ => return None,
    };
    let text = utf8.strip_prefix('\u{feff}').unwrap_or(utf8);
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return None;
    }
    let text = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', "  ");
    Some(text.chars().filter(|c| !matches!(c,
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}' | '\u{feff}'
    )).collect())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreviewKind {
    Text,
    Photo,
}

/// Windows knows of more types that run code than the list does. It takes for
/// one of them whatever has no extension, as folders do not.
fn script(ext: &str) -> bool {
    #[cfg(windows)]
    if !ext.is_empty() {
        use windows_sys::Win32::UI::Shell::AssocIsDangerous;
        let dotted = os::wide(Path::new(&format!(".{ext}")));
        // SAFETY: the string is NUL-terminated and outlives the call.
        if unsafe { AssocIsDangerous(dotted.as_ptr()) } != 0 {
            return true;
        }
    }
    SCRIPTS.contains(&ext)
}

/// What a shortcut says that it opens, if it can be followed from here. It is
/// read before confirming, so nothing that cannot be shown gets through.
fn follow(url: bool, target: &str, options: &str) -> Option<String> {
    use crate::launch::{flight_app, is_game_link, local_path};
    // Keep the boundary of the two fields in what is reviewed. In a
    // local target a quote cannot itself be part of the name.
    let shown = if options.is_empty() {
        target.to_owned()
    } else {
        format!("\"{target}\" {options}")
    };
    let clear = crate::canvas::can_review(&shown) && crate::ui::reads_whole(&shown);
    if flight_app(&shown) || !clear {
        return None;
    }
    let low = target.to_lowercase();
    let allowed = if url {
        low.starts_with("https://") || low.starts_with("http://") || is_game_link(&low)
    } else {
        let file = low.rsplit('\\').next().unwrap_or_default();
        let ext = file.rsplit_once('.').map_or("", |(_, ext)| ext);
        let program = matches!(ext, "exe" | "msi");
        local_path(target)
            && (program || !script(ext))
            && (options.is_empty() || !(ext.is_empty() || INTERPRETERS.contains(&file)))
    };
    allowed.then_some(shown)
}

pub fn thousands(n: impl ToString) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

fn reparse(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    m.is_symlink()
}

/// Size and number of the files under a folder, hidden ones included. Links and
/// reparse points are never followed. Nothing if there is no honest figure.
fn count_folder(root: &Path, budget: Duration, permitted: &dyn Fn() -> bool) -> Option<String> {
    let start = Instant::now();
    // Permission includes a process scan, so it is not asked for every file.
    let mut asked = None::<Instant>;
    let (mut bytes, mut files, mut partial) = (0u64, 0u64, false);
    let mut pending = vec![root.to_path_buf()];
    // Whether time is up; nothing once permission is gone.
    let mut spent = || {
        let now = Instant::now();
        if now.duration_since(start) >= budget {
            return Some(true);
        }
        if asked.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(20)) {
            if !permitted() {
                return None;
            }
            asked = Some(now);
        }
        Some(false)
    };
    'walk: while let Some(folder) = pending.pop() {
        // Empty and unreadable folders never reach the check on entries.
        if spent()? {
            partial = true;
            break;
        }
        let Ok(entries) = fs::read_dir(folder) else {
            partial = true;
            continue;
        };
        for entry in entries {
            if spent()? {
                partial = true;
                break 'walk;
            }
            let Ok((path, m)) = entry.and_then(|e| Ok((e.path(), e.metadata()?))) else {
                partial = true;
                continue;
            };
            if reparse(&m) {
                continue;
            }
            if m.is_dir() {
                pending.push(path);
            } else {
                bytes = bytes.saturating_add(m.len());
                files += 1;
            }
        }
    }
    if !permitted() || (partial && files == 0) {
        return None;
    }
    let size = super::size_text(bytes);
    let noun = if files == 1 { "archivo" } else { "archivos" };
    let files = thousands(files);
    Some(if partial {
        format!("Más de {size} · más de {files} {noun}")
    } else {
        format!("{size} · {files} {noun}")
    })
}

fn preview_kind(entry: &Entry) -> Option<PreviewKind> {
    match entry.icon_type() {
        Some("txt" | "md") => Some(PreviewKind::Text),
        Some("png" | "jpg" | "jpeg") if (1..=PHOTO_BYTES).contains(&entry.bytes) => {
            Some(PreviewKind::Photo)
        }
        _ => None,
    }
}

impl Item {
    pub fn previewable(&self) -> bool {
        preview_kind(&self.entry).is_some()
    }

    pub fn details(&self) -> [(&'static str, String); 4] {
        let kind = if self.is_dir() {
            "Carpeta".to_owned()
        } else {
            let ty = match (self.opening(), self.entry.icon_type()) {
                (Some(Opening::Program), _) => "Programa".into(),
                (Some(Opening::Shortcut), _) => "Acceso directo".into(),
                (_, Some(ext)) => ext.to_uppercase(),
                (_, None) => "Archivo".into(),
            };
            format!("{} · {}", ty, self.entry.size())
        };
        let date = |time: Option<SystemTime>| {
            time.and_then(super::local)
                .map_or_else(|| "—".into(), |moment| moment.join(", "))
        };
        [
            ("Tipo", kind),
            ("Ubicación", self.source_folder()),
            ("Creación", date(self.entry.created)),
            ("Modificación", date(self.entry.modified)),
        ]
    }

    /// Explicit selection only. Read the verified handle directly. In
    /// particular, don't let an image decoder reopen a path or fetch a URI.
    pub fn preview(&self, permitted: &dyn Fn() -> bool) -> Preview {
        if self.is_dir() {
            return self.count(permitted).map_or(Preview::Info, Preview::Fact);
        }
        if let Ok(Some(to)) = self.leads_to() {
            return Preview::Fact(to);
        }
        if !self.previewable() {
            return Preview::Info;
        }
        self.read_preview(permitted).unwrap_or(Preview::Unavailable)
    }

    /// What shows while `preview` works, if it has anything to read.
    pub fn pending_preview(&self) -> Option<Preview> {
        if self.is_dir() {
            return Some(Preview::Fact("Calculando…".into()));
        }
        if self.opening() == Some(Opening::Shortcut) {
            return Some(Preview::Fact("Leyendo…".into()));
        }
        self.previewable().then_some(Preview::Loading)
    }

    fn count(&self, permitted: &dyn Fn() -> bool) -> Option<String> {
        if !permitted() {
            return None;
        }
        let _quiet = super::media::Quiet::begin()?;
        let (_parent, path, _folder) = self.locked(false).ok()?;
        count_folder(&path, COUNTING, permitted)
    }

    fn read_preview(&self, permitted: &dyn Fn() -> bool) -> Option<Preview> {
        use io::Read;
        if !permitted() {
            return None;
        }
        let (_parent, _path, mut file) = self.locked(false).ok()?;
        let text = matches!(self.entry.icon_type(), Some("txt" | "md"));
        let size = usize::try_from(self.entry.bytes).ok()?;
        let count = if text { size.min(TEXT_BYTES) } else { size };
        let mut bytes = vec![0u8; count];
        for chunk in bytes.chunks_mut(256 << 10) {
            if !permitted() {
                return None;
            }
            file.read_exact(chunk).ok()?;
        }
        if !permitted() {
            return None;
        }
        if text {
            return excerpt(&bytes, count < size).map(Preview::Text);
        }
        #[cfg(windows)]
        {
            let png = self.entry.icon_type() == Some("png");
            let (image, width, height) = crate::media::decode_photo(&bytes, png)?;
            permitted().then_some(Preview::Photo {
                image,
                width,
                height,
            })
        }
        #[cfg(not(windows))]
        None
    }
}

#[derive(Clone, Debug)]
pub enum Operation {
    CreateFolder(String),
    CreateText(String),
    Undo(Box<Undo>),
    Rename(Item, String),
    Copy(Item),
    Duplicate(Item, u16),
    /// To a new folder beside it.
    Extract(Item, u16),
    Move(Item),
    Trash(Item),
    /// Single copies, moves or deletions of one folder's items, run in order.
    /// Never fewer than two: `batch` keeps one as it is.
    Batch(Arc<[Operation]>),
}

impl Operation {
    pub fn batch(mut steps: Vec<Self>) -> Option<Self> {
        match steps.len() {
            0 | 1 => steps.pop(),
            _ => Some(Self::Batch(steps.into())),
        }
    }

    pub fn steps(&self) -> &[Self] {
        match self {
            Self::Batch(steps) => steps,
            one => std::slice::from_ref(one),
        }
    }

    /// What is done, to one or to all of them.
    pub fn kind(&self) -> &Self {
        &self.steps()[0]
    }

    /// How long each item may take.
    pub fn time_limit(&self) -> u64 {
        use crate::panel::Deadline;
        // The shell measures a whole folder before recycling or restoring it.
        match self.kind() {
            Self::Trash(_) | Self::Undo(_) => Deadline::TRASH_MS,
            _ => Deadline::TIMEOUT_MS,
        }
    }

    /// The item of a copy, move or deletion.
    pub(crate) fn item(&self) -> Option<&Item> {
        match self {
            Self::Copy(item) | Self::Move(item) | Self::Trash(item) => Some(item),
            _ => None,
        }
    }

    /// Of what goes on by itself, because it may take long.
    pub fn copy_source(&self) -> Option<&Item> {
        match self.kind() {
            Self::Copy(item) | Self::Duplicate(item, _) | Self::Extract(item, _) => Some(item),
            _ => None,
        }
    }
}

/// No paths or names cross from the worker into the status indicator.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CopyStage {
    #[default]
    Preparing,
    Copying(u8),
    Checking,
    Cancelling,
}

impl CopyStage {
    /// How far round the ring on the strip goes.
    pub fn percent(self) -> u8 {
        match self {
            Self::Copying(n) => n.min(99),
            Self::Checking => 99,
            Self::Preparing | Self::Cancelling => 0,
        }
    }
}

#[derive(Default)]
pub struct CopyProgress {
    /// The stage, the item of a batch at work and how many there are.
    state: std::sync::Mutex<(CopyStage, usize, usize)>,
    /// Called as a batch moves on, so that its time limit starts again.
    tick: Option<Box<dyn Fn() + Send + Sync>>,
}

impl CopyProgress {
    pub fn ticking(tick: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            tick: Some(Box::new(tick)),
            ..Self::default()
        }
    }
    fn state(&self) -> std::sync::MutexGuard<'_, (CopyStage, usize, usize)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn current(&self) -> CopyStage {
        self.state().0
    }
    /// From zero, the item of a batch at work.
    pub fn at(&self) -> usize {
        self.state().1
    }
    fn tick(&self) {
        if let Some(tick) = &self.tick {
            tick();
        }
    }
    fn step(&self, at: usize, of: usize) {
        {
            let mut state = self.state();
            (state.1, state.2) = (at, of);
            if at > 0 && state.0 != CopyStage::Preparing {
                state.0 = CopyStage::Copying((at * 100 / of) as u8);
            }
        }
        self.tick();
    }
    /// Each item of a batch gets an equal share of a single figure.
    fn publish(&self, next: CopyStage) {
        let mut state = self.state();
        let (_, at, of) = *state;
        let share =
            |percent: u8| CopyStage::Copying(((at * 100 + usize::from(percent)) / of) as u8);
        state.0 = match next {
            CopyStage::Copying(percent) if of > 1 => share(percent),
            CopyStage::Checking if at + 1 < of => share(99),
            next => next,
        };
    }
}

/// Short enough for a notice, keeping the end and its extension.
fn short(name: &str) -> String {
    let chars: Vec<_> = name.chars().collect();
    if chars.len() <= 28 {
        return name.into();
    }
    let (head, tail) = (&chars[..18], &chars[chars.len() - 8..]);
    head.iter().chain(&['…']).chain(tail).collect()
}

/// «y», or «e» before the sound of an «i»: «Costa e Itinerario».
fn and(next: &str) -> &'static str {
    let next = next.to_lowercase();
    let next = next.strip_prefix('h').unwrap_or(&next);
    if next.starts_with(['i', 'í']) && !next.starts_with("ie") {
        "e"
    } else {
        "y"
    }
}

/// The first names and how many more. There may be thousands, and this is asked
/// for with every frame.
pub(crate) fn summary(count: usize, name: impl Fn(usize) -> String) -> String {
    // Lines break between names, not inside one.
    let short = |at| short(&name(at)).replace(' ', "\u{a0}");
    match count {
        0 => String::new(),
        1 => name(0),
        2 => format!("{} {} {}", short(0), and(&name(1)), short(1)),
        3 => format!("{}, {} {} {}", short(0), short(1), and(&name(2)), short(2)),
        n => format!("{}, {} y {} más", short(0), short(1), thousands(n - 2)),
    }
}

/// Where a batch or its undoing stopped.
#[derive(Debug)]
pub struct Stop {
    /// How many were done before it.
    pub done: usize,
    pub notice: String,
}

/// What a batch says it did: to one, to several and to none.
type Verb = [&'static str; 3];
const COPIED: Verb = ["Se copió", "Se copiaron", "No se copió nada"];
const MOVED: Verb = ["Se movió", "Se movieron", "No se movió nada"];
const BINNED: Verb = [
    "Se envió a la Papelera",
    "Se enviaron a la Papelera",
    "No se envió nada a la Papelera",
];
const UNDONE: Verb = ["Se deshizo", "Se deshicieron", "No se deshizo nada"];

impl Stop {
    fn new(
        verb: Verb,
        done: usize,
        total: usize,
        name: String,
        why: &'static str,
        cancelled: bool,
    ) -> Self {
        let count = if done == 0 {
            verb[2].into()
        } else {
            let (done, total) = (thousands(done), thousands(total));
            format!("{} {done} de {total}", verb[usize::from(done != "1")])
        };
        // What became of that item is told even after cancelling.
        let unsure = why == UNCONFIRMED;
        let notice = if unsure && done == 0 {
            // That nothing was done is not known either.
            format!("«{}»: {why}", short(&name))
        } else if cancelled && !unsure {
            let left = if why == INCOMPLETE {
                " Revisa «Copia incompleta»."
            } else {
                ""
            };
            format!("Cancelado. {count}.{left}")
        } else {
            format!("{count}. «{}»: {why}", short(&name))
        };
        Self { done, notice }
    }
}

/// Weight nested files by byte count. Additional NTFS streams can make a
/// callback's byte count larger than the listed size. Never report success
/// until the caller has verified the tree and published its final name.
struct Counter<'a> {
    progress: &'a CopyProgress,
    total: u128,
    finished: u128,
}

impl<'a> Counter<'a> {
    fn new(total: u128, progress: &'a CopyProgress) -> Self {
        progress.publish(CopyStage::Copying(0));
        Self {
            total,
            finished: 0,
            progress,
        }
    }

    fn update(&self, done: u64) {
        let written = self.finished + u128::from(done);
        let percent = (written * 100 / self.total.max(1)).min(99) as u8;
        self.progress.publish(CopyStage::Copying(percent));
    }

    fn file(
        &mut self,
        bytes: u64,
        file: &fs::File,
        source: &Path,
        target: &Path,
        permitted: &dyn Fn() -> bool,
    ) -> CopyResult<()> {
        os::copy(file, source, target, permitted, &|done| {
            self.update(done.min(bytes))
        })
        .map_err(error)?;
        self.finished += u128::from(bytes);
        self.update(0);
        Ok(())
    }
}

/// A short-lived receipt, never written to disk. An inverse move is only
/// available in the destination where the operation was confirmed.
#[derive(Clone, Debug)]
pub struct Undo {
    current: Item,
    previous: Location,
    old_name: String,
    stamp: Stamp,
    from_id: Identity,
    to_id: Identity,
    /// Where the Recycle Bin keeps the item. Only for a deletion.
    bin: Option<PathBuf>,
    /// The rest of a batch, oldest first. This one is undone before them.
    earlier: Vec<Undo>,
}

#[derive(Debug)]
pub struct Change {
    pub name: String,
    pub undo: Option<Box<Undo>>,
    /// Only for a batch that did not finish.
    pub stop: Option<Stop>,
}

impl Change {
    fn done(name: String, undo: Option<Box<Undo>>) -> Self {
        Self {
            name,
            undo,
            stop: None,
        }
    }

    /// The receipts of a batch as one, to be undone from the last.
    fn receipt(mut done: Vec<Undo>) -> Option<Box<Undo>> {
        let mut last = done.pop()?;
        last.earlier = done;
        Some(Box::new(last))
    }
}

impl Undo {
    pub fn applies_to(&self, location: &Location) -> bool {
        !location.read_only() && self.current.parent.same_folder(location)
    }

    pub fn description(&self) -> (String, String) {
        let to = if self.bin.is_none() && self.from_id == self.to_id {
            format!("Nombre anterior · {}", self.old_name)
        } else {
            format!("Devolver a · {}", self.previous.trail())
        };
        let one = |at| self.earlier.get(at).unwrap_or(self).current.label();
        (summary(self.count(), one), to)
    }

    pub(crate) fn review_step(&self, index: usize) -> (&Item, String) {
        let step = self.earlier.get(index).unwrap_or(self);
        (&step.current, step.description().1)
    }

    /// How many items it puts back.
    pub fn count(&self) -> usize {
        1 + self.earlier.len()
    }

    /// Stops at the first that cannot be undone and keeps it with the rest.
    fn perform_all(
        mut self,
        location: &Location,
        permitted: &dyn Fn() -> bool,
        progress: &CopyProgress,
    ) -> CopyResult<Change> {
        if self.earlier.is_empty() {
            return self.perform(location, permitted);
        }
        let mut left = std::mem::take(&mut self.earlier);
        left.push(self);
        let total = left.len();
        let mut name = String::new();
        while let Some(next) = left.last() {
            let done = total - left.len();
            progress.step(done, total);
            match next.clone().perform(location, permitted) {
                Ok(change) => name = change.name,
                Err(why) => {
                    let failed = next.current.label();
                    let cancelled = why == CANCELLED || !permitted();
                    return Ok(Change {
                        name,
                        undo: Change::receipt(left),
                        stop: Some(Stop::new(UNDONE, done, total, failed, why, cancelled)),
                    });
                }
            }
            left.pop();
        }
        Ok(Change::done(name, None))
    }

    fn perform(self, location: &Location, permitted: &dyn Fn() -> bool) -> CopyResult<Change> {
        if !self.applies_to(location) || self.previous.read_only() || !valid_name(&self.old_name) {
            return Err(STALE);
        }
        if let Some(bin) = &self.bin {
            let dest = self.previous.locked()?;
            if dest.identity()? != self.from_id {
                return Err(STALE);
            }
            let target = dest.path.join(&self.old_name);
            available(&target)?;
            if available(bin).is_ok() {
                return Err(EMPTIED);
            }
            let target = self.previous.shell_path(target).ok_or(STALE)?;
            if !permitted() {
                return Err(CANCELLED);
            }
            restore(bin, &self.stamp, &target)?;
            return Ok(Change::done(self.old_name, None));
        }
        let (source, path, file) = self.current.locked(true)?;
        let dest = self.previous.locked()?;
        if self.stamp != Stamp::read(&file)?
            || source.identity()? != self.to_id
            || dest.identity()? != self.from_id
        {
            return Err(STALE);
        }
        let target = dest.path.join(&self.old_name);
        available(&target)?;
        if !permitted() {
            return Err(CANCELLED);
        }
        // Same exclusive rename as the forward operation. Never remove the
        // new item, copy over an existing name, or replace a missing parent.
        os::rename(&file, &path, &target).map_err(error)?;
        Ok(Change::done(self.old_name, None))
    }
}

impl Browser {
    pub fn duplicate(&self, item: Item) -> Option<Operation> {
        if self.list.partial {
            return None;
        }
        let n = self.free(&item, Item::duplicate_name)?;
        Some(Operation::Duplicate(item, n))
    }

    pub fn extract(&self, item: Item) -> Option<Operation> {
        let n = self.free(&item, Item::folder_name)?;
        Some(Operation::Extract(item, n))
    }

    /// Suggest a sibling name from the full snapshot, never just the search
    /// results. The actual change still requires an exclusive destination.
    fn free(&self, item: &Item, name: fn(&Item, u16) -> Option<String>) -> Option<u16> {
        if self.read_only() || self.loading || self.failed || self.home() || item.parent.read_only()
        {
            return None;
        }
        let names: std::collections::HashSet<_> = self
            .list
            .entries
            .iter()
            .filter_map(|entry| entry.name.to_str().map(str::to_lowercase))
            .collect();
        for n in 1..=u16::try_from(names.len() + 1).ok()? {
            if !names.contains(&name(item, n)?.to_lowercase()) {
                return Some(n);
            }
        }
        None
    }

    /// Only the currently visible ordering is considered. Never prefetch a
    /// neighbour or show a text file when the user is browsing photographs.
    pub fn preview_neighbours(&self, at: usize) -> [Option<usize>; 2] {
        if self.loading || self.failed || self.home() || self.is_drive_list() {
            return [None; 2];
        }
        let Some(kind) = self.at(at).and_then(preview_kind) else {
            return [None; 2];
        };
        let accepts = |&i: &usize| self.at(i).and_then(preview_kind) == Some(kind);
        [
            (0..at).rev().find(accepts),
            (at + 1..self.count()).find(accepts),
        ]
    }

    pub fn item(&self, i: usize) -> Option<Item> {
        if self.home() || self.is_drive_list() || self.loading || self.failed {
            return None;
        }
        let entry = self.at(i)?;
        Some(Item {
            parent: self.place(entry),
            entry: entry.clone(),
        })
    }

    /// The marked items, in the order of the list and whatever the search.
    pub fn marked_items(&self) -> Vec<Item> {
        if self.loading || self.failed {
            return Vec::new();
        }
        let marked = |entry: &&Entry| self.is_marked(entry);
        let item = |entry: &Entry| Item {
            parent: self.location.clone(),
            entry: entry.clone(),
        };
        self.list.entries.iter().filter(marked).map(item).collect()
    }
}

/// Not allowed in a name by Windows, or invisible in it.
fn reserved(c: char) -> bool {
    c.is_control()
        || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
            | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}' | '\u{feff}')
}

/// A single ordinary Win32 path component. Reject ambiguous device names even
/// before an extension, trailing whitespace, alternate streams and bidi tricks.
pub fn valid_name(name: &str) -> bool {
    if name.is_empty()
        || name.trim() != name
        || name.starts_with('.')
        || name.ends_with('.')
        || name.contains(".{")
        || name.encode_utf16().count() > 255
        || name.chars().any(reserved)
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "AUX" | "CON" | "NUL" | "PRN" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) && !["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p).is_some_and(|s| {
            matches!(
                s,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    }) && !name.eq_ignore_ascii_case("desktop.ini")
        && !name.eq_ignore_ascii_case("autorun.inf")
}

impl Item {
    /// Omit the quick paste action in the original folder or a known
    /// descendant of the item. These are navigation components only.
    /// The worker still checks real file identities at commit time.
    pub(crate) fn in_source_tree(&self, destination: &Browser) -> bool {
        let parent = self.parent.folders();
        let path = destination.location.folders();
        if path.len() < parent.len() || !parent.iter().zip(&path).all(|(a, b)| a.name == b.name) {
            return false;
        }
        path.len() == parent.len() || (self.is_dir() && path[parent.len()].name == self.entry.name)
    }

    /// Render the captured parent, never a path reconstructed from today's cursor.
    pub(crate) fn source_folder(&self) -> String {
        self.parent.trail()
    }

    pub fn label(&self) -> String {
        self.entry.label()
    }

    pub(crate) fn duplicate_name(&self, number: u16) -> Option<String> {
        let name = self.entry.name.to_str()?;
        if number == 0 || !valid_name(name) {
            return None;
        }
        let (stem, extension) = match name.rfind('.') {
            Some(at) if !self.is_dir() => name.split_at(at),
            _ => (name, ""),
        };
        let suffix = if number == 1 {
            String::new()
        } else {
            format!(" ({number})")
        };
        let proposed = format!("{stem} - copia{suffix}{extension}");
        valid_name(&proposed).then_some(proposed)
    }
    /// Of the new folder for what it has inside. None unless it is a ZIP.
    pub(crate) fn folder_name(&self, number: u16) -> Option<String> {
        let name = self.entry.name.to_str().filter(|name| valid_name(name))?;
        let (stem, extension) = name.rsplit_once('.')?;
        if self.is_dir() || !extension.eq_ignore_ascii_case("zip") {
            return None;
        }
        let stem = stem.trim_end_matches([' ', '.']);
        let proposed = if number > 1 {
            format!("{stem} ({number})")
        } else {
            stem.into()
        };
        valid_name(&proposed).then_some(proposed)
    }
    pub fn is_dir(&self) -> bool {
        self.entry.directory
    }
    /// Lower case, empty without one. Only for a file with an ordinary name.
    fn extension(&self) -> Option<String> {
        let name = self.entry.name.to_str()?;
        if self.is_dir() || !valid_name(name) {
            return None;
        }
        let extension = Path::new(name).extension().unwrap_or_default();
        Some(extension.to_str()?.to_ascii_lowercase())
    }

    pub fn opening(&self) -> Option<Opening> {
        if self.parent.network() {
            return None;
        }
        let opening = match self.extension()?.as_str() {
            "exe" | "msi" => Opening::Program,
            "lnk" | "url" => Opening::Shortcut,
            _ => return self.entry.icon_type().map(|_| Opening::Document),
        };
        // Cometa has to be opened with the panel closed.
        (!crate::launch::flight_app(self.entry.name.to_str()?)).then_some(opening)
    }

    pub fn can_open(&self) -> bool {
        self.opening().is_some()
    }

    pub fn can_open_with(&self) -> bool {
        !self.parent.network()
            && self.extension().is_some_and(|ext| {
                !matches!(ext.as_str(), "exe" | "msi" | "lnk" | "url") && !script(&ext)
            })
    }

    /// Where a shortcut leads, to say it before following it. Nothing for any
    /// other file.
    pub fn leads_to(&self) -> Result<Option<String>, &'static str> {
        if self.opening() != Some(Opening::Shortcut) {
            return Ok(None);
        }
        let _quiet = super::media::Quiet::begin().ok_or(STALE)?;
        let (_parent, path, _file) = self.locked(false)?;
        let path = self.parent.shell_path(path).ok_or(STALE)?;
        self.destination(&path).map(Some).ok_or(UNFOLLOWED)
    }

    fn destination(&self, path: &Path) -> Option<String> {
        #[cfg(windows)]
        let read = bin::link(path);
        #[cfg(not(windows))]
        let read = None::<[String; 2]>.filter(|_| path.exists());
        let url = self.extension().is_some_and(|ext| ext == "url");
        read.and_then(|[target, options]| follow(url, &target, &options))
    }

    // The metadata the listing knows about is not the destination that
    // the user reviewed. Read that again with the shortcut pinned.
    #[cfg(windows)]
    fn reviewed(&self, path: &Path, expected: Option<&str>) -> bool {
        if self.opening() == Some(Opening::Shortcut) {
            expected.is_some_and(|shown| self.destination(path).as_deref() == Some(shown))
        } else {
            expected.is_none()
        }
    }

    /// Invoke only in response to an explicit confirmation. The argument is an
    /// ordinary local file, with a fixed verb and no parameters. `choose` asks
    /// Windows to ask with which application.
    #[cfg(windows)]
    pub fn open(&self, choose: bool, expected: Option<&str>, permitted: impl Fn() -> bool) -> bool {
        use std::ptr::null;
        use windows_sys::{
            Win32::UI::{
                Input::KeyboardAndMouse::GetActiveWindow, Shell::ShellExecuteW,
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
            core::w,
        };
        let allowed = if choose {
            self.can_open_with()
        } else {
            self.can_open()
        };
        if !allowed || !permitted() {
            return false;
        }
        let Some(_quiet) = super::media::Quiet::begin() else {
            return false;
        };
        // Sharing only reads still lets Windows load or install what is held.
        let Ok((_parent, path, _file)) = self.locked(false) else {
            return false;
        };
        let Some(path) = self.parent.shell_path(path) else {
            return false;
        };
        if !self.reviewed(&path, expected) {
            return false;
        }
        let target = os::wide(&path);
        if choose {
            return permitted() && bin::choose(target);
        }
        // A program expects to start where it lives.
        let runs = matches!(self.opening(), Some(Opening::Program | Opening::Shortcut));
        let folder = path.parent().filter(|_| runs).map(os::wide);
        if !permitted() {
            return false;
        }
        // SAFETY: the absolute paths and verb are NUL-terminated, and the
        // directory chain and file are held against replacement here. What
        // Windows has to say goes over the panel, and not behind it.
        unsafe {
            ShellExecuteW(
                GetActiveWindow(),
                w!("open"),
                target.as_ptr(),
                null(),
                folder.as_ref().map_or(null(), Vec::as_ptr),
                SW_SHOWNORMAL,
            ) as isize
                > 32
        }
    }

    /// A name that `locked` accepts. The others are only listed.
    pub(crate) fn removable(&self) -> bool {
        self.entry.name.to_str().is_some_and(valid_name)
    }

    /// Never deletes for good. What the bin cannot hold stays where it is.
    fn recycle(self, folder: &FolderGuard, permitted: &dyn Fn() -> bool) -> CopyResult<Change> {
        if !self.parent.has_bin() {
            return Err(NO_BIN);
        }
        let (parent, path, file) = self.locked(true)?;
        let id = parent.identity()?;
        if id != folder.identity()? {
            return Err(STALE);
        }
        let stamp = Stamp::read(&file)?;
        // The shell needs to open it itself, to move it.
        drop(file);
        let path = self.parent.shell_path(path).ok_or(STALE)?;
        if !permitted() {
            return Err(CANCELLED);
        }
        let (bin, stamp) = recycle(&path, &stamp)?;
        let name = self.label();
        let ticket = Undo {
            previous: self.parent.clone(),
            current: self,
            old_name: name.clone(),
            stamp,
            from_id: id,
            to_id: id,
            bin: Some(bin),
            earlier: Vec::new(),
        };
        Ok(Change::done(name, Some(Box::new(ticket))))
    }

    /// Whether that folder is this one or is inside it, whatever the way to each.
    /// Asked first: Windows does not let go of what holds an open folder, and
    /// would only say that.
    fn holds(&self, folder: &FolderGuard) -> bool {
        let known = |path: &Path| os::identity(&os::pin_directory(path).ok()?).ok();
        let own = || known(&self.parent.locked().ok()?.path.join(&self.entry.name));
        self.is_dir()
            && own().is_some_and(|own| folder.path.ancestors().any(|at| known(at) == Some(own)))
    }

    fn locked(&self, moving: bool) -> Result<(FolderGuard, PathBuf, fs::File), &'static str> {
        if moving && self.parent.read_only() {
            return Err(READ_ONLY);
        }
        let parent = self.parent.locked()?;
        let name = self
            .entry
            .name
            .to_str()
            .filter(|n| valid_name(n))
            .ok_or(INVALID)?;
        let path = parent.path.join(name);
        if moving && self.is_dir() {
            let known = self.parent.shell_path(path.clone()).ok_or(STALE)?;
            if awaited(&known) {
                return Err(AWAITED);
            }
        }
        let file = os::source(&path, moving).map_err(error)?;
        let m = file.metadata().map_err(error)?;
        if !super::ordinary(&m)
            || m.is_dir() != self.is_dir()
            || self.entry.created != m.created().ok()
            || self.entry.id != Some(os::identity(&file)?)
            || (!self.is_dir()
                && (m.len() != self.entry.bytes || m.modified().ok() != self.entry.modified))
        {
            return Err(STALE);
        }
        Ok((parent, path, file))
    }
}

const INVALID: &str = "Elige un nombre válido sin rutas ni caracteres reservados.";
const STALE: &str = "El elemento cambió. Vuelve a abrir la carpeta.";
const CONFLICT: &str = "Ya existe ese nombre. No se reemplazó nada.";
const CANCELLED: &str = "Operación cancelada.";
const READ_ONLY: &str = "Desde el panel no se cambia nada en esa carpeta. Elige otra.";
const AWAITED: &str = "Windows necesita esa carpeta donde está y con ese nombre.";
const PROTECTED_DISK: &str = "La unidad está protegida contra escritura.";
#[cfg(windows)]
const GONE: &str = "La unidad ya no responde. Comprueba que sigue conectada.";
pub const NO_BIN: &str = "Esta unidad no tiene Papelera, y el panel no borra para siempre.";
const VOLUME: &str = "Está en otra unidad. Usa «Copiar a…».";
const LARGE: &str = "Pasa de 4 GB, y en esa unidad no caben archivos tan grandes.";
const TOO_DEEP: &str = "Se ha alcanzado la profundidad máxima.";
/// How many go in a single copy: what it checks of each stays in memory.
const TREE: usize = 100_000;
const TOO_MANY: &str = "Más de 100.000 elementos. Copia por partes.";
const OMITTED: &str = "Hay elementos ocultos, enlaces o nombres no admitidos.";
const NESTED: &str = "No puedes copiar una carpeta dentro de sí misma.";
const NESTED_MOVE: &str = "No puedes mover una carpeta dentro de sí misma.";
const INCOMPLETE: &str = "Copia sin terminar. Revisa «Copia incompleta» en el destino.";
const UNFINISHED: &str = "Sin terminar. Revisa «Extracción incompleta» en la carpeta.";
const FULL: &str = "No hay espacio suficiente.";
const PROTECTED: &str = "Tiene contraseña. Ábrelo con la aplicación que lo creó.";
const FOREIGN: &str = "El panel no sabe extraer este ZIP. Ábrelo con otra aplicación.";
const BROKEN: &str = "Está dañado o incompleto. No se ha extraído.";
const BROKEN_OFF: &str = "Está dañado o incompleto. Lo que ha salido está en la Papelera.";
const CANCELLED_OFF: &str = "Extracción cancelada. Lo que ha salido está en la Papelera.";
const HALTED_OFF: &str = "No se ha podido terminar. Lo que ha salido está en la Papelera.";
const FULL_OFF: &str = "No hay espacio suficiente. Lo que ha salido está en la Papelera.";
const EMPTY: &str = "Este ZIP está vacío.";
const UNFOLLOWED: &str = "No se puede enseñar entero a dónde lleva. No se abre desde aquí.";
const EMPTIED: &str = "Ya no está en la Papelera.";
const UNCONFIRMED: &str = "No se pudo confirmar. Comprueba la carpeta y la Papelera.";
#[cfg(windows)]
const UNFIT: &str = "No cabe en la Papelera o está desactivada. No se borró.";

fn error(e: io::Error) -> &'static str {
    #[cfg(windows)]
    if e.raw_os_error().is_some_and(os::gone) {
        return GONE;
    }
    match e.kind() {
        io::ErrorKind::AlreadyExists => CONFLICT,
        io::ErrorKind::PermissionDenied => {
            "Acceso denegado. Comprueba los permisos o si está en uso."
        }
        io::ErrorKind::NotFound => STALE,
        io::ErrorKind::StorageFull => FULL,
        io::ErrorKind::FileTooLarge => LARGE,
        io::ErrorKind::ReadOnlyFilesystem => PROTECTED_DISK,
        io::ErrorKind::CrossesDevices => VOLUME,
        io::ErrorKind::Interrupted => CANCELLED,
        _ => "No se pudo completar. Comprueba si el elemento está en uso.",
    }
}

struct FolderGuard {
    path: PathBuf,
    #[cfg(windows)]
    _parents: Vec<fs::File>,
}

impl FolderGuard {
    fn identity(&self) -> CopyResult<Identity> {
        os::identity(&os::pin_directory(&self.path).map_err(error)?)
    }
}

/// Whether a folder is one of those that Windows looks for, or holds it.
fn awaited(path: &Path) -> bool {
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let own = OWN.into_iter().filter_map(known_folder);
    #[cfg(test)]
    let own = own.chain(tests::HOME.with_borrow(Clone::clone));
    let path = lower(path);
    own.map(|own| lower(&own)).any(|own| own.starts_with(&path))
}

/// A helpful error on dangling links. Exclusivity is always enforced by
/// the OS operation itself, including when a name changes after this call.
fn available(path: &Path) -> CopyResult<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(CONFLICT),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(error(e)),
    }
}

impl Location {
    fn locked(&self) -> Result<FolderGuard, &'static str> {
        let path = self.resolve().ok_or(STALE)?;
        #[cfg(windows)]
        let _parents = os::lock_chain(&path).map_err(error)?;
        #[cfg(not(windows))]
        os::check_parents(&path)?;
        // Recheck the selected directories after pinning their names.
        if self.resolve().as_ref() != Some(&path) {
            return Err(STALE);
        }
        Ok(FolderGuard {
            path,
            #[cfg(windows)]
            _parents,
        })
    }

    /// The caller confirms the command and supplies the current destination.
    /// On success refresh the destination and select the returned basename.
    pub fn apply(
        &self,
        op: Operation,
        permitted: &dyn Fn() -> bool,
    ) -> Result<String, &'static str> {
        self.change(op, permitted).map(|result| result.name)
    }

    pub fn change(
        &self,
        op: Operation,
        permitted: &dyn Fn() -> bool,
    ) -> Result<Change, &'static str> {
        self.change_with_progress(op, permitted, &CopyProgress::default())
    }

    pub fn change_with_progress(
        &self,
        op: Operation,
        permitted: &dyn Fn() -> bool,
        progress: &CopyProgress,
    ) -> Result<Change, &'static str> {
        self.change_checked(op, &super::seldom(permitted), permitted, progress)
    }

    // Scanning a tree or a batch can ask thousands of times. Before giving
    // a copy its final name, always ask again without the 20 ms cache.
    fn change_checked(
        &self,
        op: Operation,
        permitted: &dyn Fn() -> bool,
        confirm: &dyn Fn() -> bool,
        progress: &CopyProgress,
    ) -> Result<Change, &'static str> {
        if !permitted() {
            return Err(CANCELLED);
        }
        // A card that is gone is an error here, never a question of Windows.
        let _quiet = super::media::Quiet::begin().ok_or(STALE)?;
        if let Operation::Undo(ticket) = op {
            return ticket.perform_all(self, permitted, progress);
        }
        if let Operation::Batch(steps) = op {
            return Ok(self.change_batch(&steps, permitted, confirm, progress));
        }
        if self.read_only()
            || matches!(
                &op,
                Operation::Move(item) | Operation::Rename(item, _) | Operation::Trash(item)
                    if item.parent.read_only()
            )
        {
            return Err(READ_ONLY);
        }
        let dest = self.locked()?;
        if let Operation::Trash(item) = op {
            return item.recycle(&dest, permitted);
        }
        let name = match &op {
            Operation::Undo(_) | Operation::Trash(_) | Operation::Batch(_) => unreachable!(),
            Operation::CreateFolder(s) | Operation::CreateText(s) | Operation::Rename(_, s) => {
                s.clone()
            }
            Operation::Copy(item) | Operation::Move(item) => item.label(),
            Operation::Duplicate(item, n) => item.duplicate_name(*n).ok_or(INVALID)?,
            Operation::Extract(item, n) => item.folder_name(*n).ok_or(INVALID)?,
        };
        if !valid_name(&name) {
            return Err(INVALID);
        }
        let target = dest.path.join(&name);
        available(&target)?;
        let mut undo = None;
        let depth_limit = self.depth() >= super::DEPTH;
        match op {
            Operation::Undo(_) | Operation::Trash(_) | Operation::Batch(_) => unreachable!(),
            Operation::CreateText(_) => {
                if !target
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
                {
                    return Err(INVALID);
                }
                if !permitted() {
                    return Err(CANCELLED);
                }
                fs::File::create_new(&target).map_err(error)?;
            }
            Operation::CreateFolder(_) => {
                if depth_limit {
                    return Err(TOO_DEEP);
                }
                if !permitted() {
                    return Err(CANCELLED);
                }
                fs::create_dir(&target).map_err(error)?;
            }
            Operation::Copy(ref item)
            | Operation::Duplicate(ref item, _)
            | Operation::Extract(ref item, _) => {
                let (parent, source, file) = item.locked(false)?;
                if !matches!(op, Operation::Copy(_))
                    && (item.parent.read_only() || parent.identity()? != dest.identity()?)
                {
                    return Err(STALE);
                }
                let mounted = || item.parent.current() && self.current();
                let here = || confirm() && mounted();
                if !permitted() || !mounted() {
                    return Err(CANCELLED);
                }
                if matches!(op, Operation::Extract(..)) {
                    if depth_limit {
                        return Err(TOO_DEEP);
                    }
                    let same = item.folder_name(1).ok_or(INVALID)?;
                    extract(&file, &source, self, &target, &same, &here, progress)?;
                } else if item.is_dir() {
                    copy_folder(&source, &file, &target, self.depth(), &here, progress)?;
                } else {
                    copy_file(item.entry.bytes, &file, &source, &target, &here, progress)?;
                }
            }
            Operation::Rename(ref item, _) | Operation::Move(ref item) => {
                if item.holds(&dest) {
                    return Err(NESTED_MOVE);
                }
                let (parent, source, file) = item.locked(true)?;
                if matches!(op, Operation::Rename(..)) {
                    if parent.path != dest.path {
                        return Err(STALE);
                    }
                    if !item.is_dir()
                        && !source
                            .extension()
                            .unwrap_or_default()
                            .eq_ignore_ascii_case(target.extension().unwrap_or_default())
                    {
                        return Err("Conserva la extensión original del archivo.");
                    }
                }
                if item.is_dir() && depth_limit {
                    return Err(TOO_DEEP);
                }
                let mut entry = item.entry.clone();
                entry.name = name.as_str().into();
                let mut ticket = Undo {
                    current: Item {
                        parent: self.clone(),
                        entry,
                    },
                    previous: item.parent.clone(),
                    old_name: item.entry.name.to_str().ok_or(INVALID)?.to_owned(),
                    stamp: Stamp::read(&file)?,
                    from_id: parent.identity()?,
                    to_id: dest.identity()?,
                    bin: None,
                    earlier: Vec::new(),
                };
                if !permitted() {
                    return Err(CANCELLED);
                }
                os::rename(&file, &source, &target).map_err(error)?;
                // Some disks know a file by its place, and that has changed.
                ticket.stamp = Stamp::read(&file).unwrap_or(ticket.stamp);
                ticket.current.entry.id = Some(ticket.stamp.id);
                undo = Some(Box::new(ticket));
            }
        }
        Ok(Change::done(name, undo))
    }

    /// Everything that can be known is checked before touching anything. Then
    /// each item goes the way of a single one, stopping at the first failure.
    fn change_batch(
        &self,
        steps: &[Operation],
        permitted: &dyn Fn() -> bool,
        confirm: &dyn Fn() -> bool,
        progress: &CopyProgress,
    ) -> Change {
        let total = steps.len();
        let verb = match steps[0] {
            Operation::Copy(_) => COPIED,
            Operation::Move(_) => MOVED,
            _ => BINNED,
        };
        let stopped = |step: &Operation, done: usize, why, tickets| {
            let name = step.item().map(Item::label).unwrap_or_default();
            let cancelled = why == CANCELLED || !confirm();
            (
                Change::receipt(tickets),
                Some(Stop::new(verb, done, total, name, why, cancelled)),
            )
        };
        let mut needed = 0;
        for step in steps {
            progress.tick();
            if let Err(why) = self.check_step(step, &mut needed, permitted) {
                let (undo, stop) = stopped(step, 0, why, Vec::new());
                return Change {
                    name: String::new(),
                    undo,
                    stop,
                };
            }
        }
        let mut name = String::new();
        let mut tickets = Vec::new();
        for (done, step) in steps.iter().enumerate() {
            progress.step(done, total);
            match self.change_checked(step.clone(), permitted, confirm, progress) {
                Ok(change) => {
                    if done == 0 {
                        name = change.name;
                    }
                    tickets.extend(change.undo.map(|t| *t));
                }
                Err(why) => {
                    let (undo, stop) = stopped(step, done, why, tickets);
                    return Change { name, undo, stop };
                }
            }
        }
        Change::done(name, Change::receipt(tickets))
    }

    /// What would stop one item of a batch, without writing anything. All of
    /// them have to fit: `needed` is what those before it take.
    fn check_step(
        &self,
        step: &Operation,
        needed: &mut u128,
        permitted: &dyn Fn() -> bool,
    ) -> CopyResult<()> {
        if !permitted() {
            return Err(CANCELLED);
        }
        let item = step.item().ok_or(INVALID)?;
        let copying = matches!(step, Operation::Copy(_));
        if self.read_only() {
            return Err(READ_ONLY);
        }
        let dest = self.locked()?;
        if item.holds(&dest) {
            return Err(if copying { NESTED } else { NESTED_MOVE });
        }
        let (parent, source, file) = item.locked(!copying)?;
        if matches!(step, Operation::Trash(_)) {
            return Stamp::read(&file).map(drop);
        }
        available(&dest.path.join(item.label()))?;
        if !copying && parent.identity()?.0 != dest.identity()?.0 {
            return Err(VOLUME);
        }
        if item.is_dir() && self.depth() >= super::DEPTH {
            return Err(TOO_DEEP);
        }
        if copying {
            let room = Room::of(&dest.path)?;
            *needed += if item.is_dir() {
                let (id, mut left) = (dest.identity()?, TREE);
                let tree = Tree::inspect(&source, &file, id, self.depth(), &mut left, permitted)?;
                tree.size(room)?.1
            } else {
                room.takes(item.entry.bytes)?
            };
            room.holds(*needed)?;
        }
        Ok(())
    }
}

pub(super) type Identity = (u64, u128);
type CopyResult<T> = Result<T, &'static str>;

// Keep only metadata in memory, opening at most one chain of directories.
// The volume and file ID also work across drive letters, volume GUID paths,
// short names and case aliases, where a textual prefix test is insufficient.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    id: Identity,
    file: Option<(u64, SystemTime)>,
}

impl Stamp {
    fn read(handle: &fs::File) -> CopyResult<Self> {
        let m = handle.metadata().map_err(error)?;
        if !super::ordinary(&m) {
            return Err(OMITTED);
        }
        Ok(Self {
            id: os::identity(handle)?,
            file: if m.is_file() {
                Some((m.len(), m.modified().map_err(error)?))
            } else {
                None
            },
        })
    }
}

#[derive(PartialEq, Eq)]
struct Tree {
    stamp: Stamp,
    children: BTreeMap<String, Tree>,
}

impl Tree {
    /// Unlike browser listings this must account for *every* child. A hidden
    /// entry, invalid name or read error aborts the whole operation.
    fn inspect(
        path: &Path,
        handle: &fs::File,
        destination: Identity,
        depth: usize,
        remaining: &mut usize,
        permitted: &dyn Fn() -> bool,
    ) -> CopyResult<Self> {
        let stamp = Stamp::read(handle)?;
        let mut children = BTreeMap::new();
        if stamp.file.is_none() {
            #[cfg(not(windows))]
            os::verify(path, handle)?;
            if stamp.id == destination {
                return Err(NESTED);
            }
            if depth >= super::DEPTH {
                return Err(TOO_DEEP);
            }
            for entry in fs::read_dir(path).map_err(error)? {
                if *remaining == 0 {
                    return Err(TOO_MANY);
                }
                if !permitted() {
                    return Err(CANCELLED);
                }
                *remaining -= 1;
                let entry = entry.map_err(error)?;
                let name = entry.file_name().into_string().map_err(|_| OMITTED)?;
                if !valid_name(&name) || !super::ordinary(&entry.metadata().map_err(error)?) {
                    return Err(OMITTED);
                }
                let child = path.join(&name);
                let pinned = os::source(&child, false).map_err(error)?;
                let node = Self::inspect(
                    &child,
                    &pinned,
                    destination,
                    depth + 1,
                    remaining,
                    permitted,
                )?;
                if children.insert(name, node).is_some() {
                    return Err(STALE);
                }
            }
        }
        Ok(Self { stamp, children })
    }

    /// The bytes of all its files, and what it takes up on that disk.
    fn size(&self, room: Room) -> CopyResult<(u128, u128)> {
        if let Some((bytes, _)) = self.stamp.file {
            return Ok((bytes.into(), room.takes(bytes)?));
        }
        let own = (0, room.cluster.into());
        self.children.values().try_fold(own, |(all, taken), child| {
            let (bytes, takes) = child.size(room)?;
            Ok((all + bytes, taken + takes))
        })
    }

    fn copy_into(
        &self,
        source: &Path,
        stage: &Path,
        guard: &fs::File,
        permitted: &dyn Fn() -> bool,
        count: &mut Counter<'_>,
    ) -> CopyResult<Self> {
        let stamp = Stamp::read(guard)?;
        if stamp.file.is_some() {
            return Err(STALE);
        }
        let mut children = BTreeMap::new();
        for (name, entry) in &self.children {
            let from = source.join(name);
            let to = stage.join(name);
            let pinned = os::source(&from, false).map_err(error)?;
            if Stamp::read(&pinned)? != entry.stamp {
                return Err(STALE);
            }
            if !permitted() {
                return Err(CANCELLED);
            }
            #[cfg(not(windows))]
            os::verify(stage, guard)?;
            let copied = if let Some((bytes, _)) = entry.stamp.file {
                count.file(bytes, &pinned, &from, &to, permitted)?;
                let output = os::source(&to, false).map_err(error)?;
                let stamp = Stamp::read(&output)?;
                if stamp.file.map(|f| f.0) != Some(bytes) {
                    return Err(STALE);
                }
                Self {
                    stamp,
                    children: BTreeMap::new(),
                }
            } else {
                fs::create_dir(&to).map_err(error)?;
                let directory = os::source(&to, false).map_err(error)?;
                entry.copy_into(&from, &to, &directory, permitted, count)?
            };
            children.insert(name.clone(), copied);
        }
        Ok(Self { stamp, children })
    }
}

/// What a disk has left. Nothing is started if it is known to end badly.
#[derive(Clone, Copy)]
struct Room {
    /// Bytes for this user.
    free: u64,
    /// The most that a single file can have.
    largest: u64,
    /// It is given out in whole pieces of this size, never zero.
    cluster: u64,
}

impl Room {
    fn of(folder: &Path) -> CopyResult<Self> {
        let room = os::room(folder);
        #[cfg(test)]
        let room = tests::ROOM.get().map_or(room, Ok);
        room.map_err(error)
    }

    /// What a file of that size takes up.
    fn takes(self, bytes: u64) -> CopyResult<u128> {
        if bytes > self.largest {
            return Err(LARGE);
        }
        Ok(u128::from(bytes).next_multiple_of(self.cluster.into()))
    }

    fn holds(self, taken: u128) -> CopyResult<()> {
        if taken > self.free.into() {
            return Err(FULL);
        }
        Ok(())
    }
}

/// A name of its own for what is still being written.
fn incomplete(dest: &Path, what: &str) -> CopyResult<PathBuf> {
    let nonce = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| STALE)?;
    Ok(dest.join(format!("{what}{INCOMPLETE_NAME}{:x}", nonce.as_nanos())))
}
const INCOMPLETE_NAME: &str = " incompleta - ";
pub(super) fn is_incomplete(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().contains(INCOMPLETE_NAME)
}

/// Shutting down or losing power kills the copier halfway, so the final name
/// only ever holds a whole file.
fn copy_file(
    bytes: u64,
    file: &fs::File,
    source: &Path,
    target: &Path,
    confirm: &dyn Fn() -> bool,
    progress: &CopyProgress,
) -> CopyResult<()> {
    let folder = target.parent().ok_or(INVALID)?;
    let room = Room::of(folder)?;
    room.holds(room.takes(bytes)?)?;
    let stage = incomplete(folder, "Copia")?;
    Counter::new(u128::from(bytes), progress).file(bytes, file, source, &stage, confirm)?;
    // A native copy may finish without another progress callback. Pin the
    // completed file and check it before either publishing or discarding it.
    let output = os::source(&stage, true).map_err(|_| INCOMPLETE)?;
    let stamp = Stamp::read(&output).map_err(|_| INCOMPLETE)?;
    if stamp.file.map(|f| f.0) != Some(bytes) {
        return Err(INCOMPLETE);
    }
    if !confirm() {
        return Err(if os::discard(&output, &stage) {
            CANCELLED
        } else {
            INCOMPLETE
        });
    }
    #[cfg(not(windows))]
    os::verify(&stage, &output).map_err(|_| INCOMPLETE)?;
    os::rename(&output, &stage, target).map_err(|_| INCOMPLETE)
}

fn copy_folder(
    source: &Path,
    root: &fs::File,
    target: &Path,
    depth: usize,
    confirm: &dyn Fn() -> bool,
    progress: &CopyProgress,
) -> CopyResult<()> {
    let permitted = &super::seldom(confirm);
    let dest = target.parent().ok_or(INVALID)?;
    let directory = os::pin_directory(dest).map_err(error)?;
    // The first level of a disk is hidden, and yet a good place.
    let destination = os::identity(&directory)?;
    let inspect = |path: &Path, file: &fs::File| {
        let mut remaining = TREE;
        Tree::inspect(path, file, destination, depth, &mut remaining, permitted)
    };
    let plan = inspect(source, root)?;
    let room = Room::of(dest)?;
    let (bytes, taken) = plan.size(room)?;
    room.holds(taken)?;
    if !permitted() {
        return Err(CANCELLED);
    }
    // Create exclusively beside the final name. Never merge with an old
    // attempt, never recursively delete a tree someone else could have edited.
    let stage = incomplete(dest, "Copia")?;
    #[cfg(not(windows))]
    os::verify(dest, &directory)?;
    fs::create_dir(&stage).map_err(error)?;
    let output = os::source(&stage, true).map_err(|_| INCOMPLETE)?;
    let copy = || {
        let mut count = Counter::new(bytes, progress);
        let copied = plan.copy_into(source, &stage, &output, permitted, &mut count)?;
        progress.publish(CopyStage::Checking);
        // Detect a new, removed or replaced entry on either side before
        // publishing. A changed card invalidates the permission callback.
        if !permitted() || inspect(source, root)? != plan || inspect(&stage, &output)? != copied {
            return Err(STALE);
        }
        if !permitted() {
            return Err(CANCELLED);
        }
        #[cfg(not(windows))]
        os::verify(&stage, &output)?;
        publish(&output, &stage, target, confirm).ok_or(STALE)
    };
    copy().map_err(|_| INCOMPLETE)
}

/// The entire folder becomes visible under its final name at once, and never
/// in the place of another.
fn publish(
    output: &fs::File,
    stage: &Path,
    target: &Path,
    permitted: &dyn Fn() -> bool,
) -> Option<()> {
    let free = || permitted() && available(target).is_ok();
    insist(&free, &|| os::rename(output, stage, target).is_ok())
}

/// All that a ZIP has, into a new folder that only gets its name when nothing
/// is missing. A folder in it with that `same` name would be one too many.
fn extract(
    file: &fs::File,
    source: &Path,
    place: &Location,
    target: &Path,
    same: &str,
    confirm: &dyn Fn() -> bool,
    progress: &CopyProgress,
) -> CopyResult<()> {
    let permitted = &super::seldom(confirm);
    let zone = os::zone(source).map_err(error)?;
    let archive = zip::Archive::open(file)?;
    let parent = target.parent().ok_or(INVALID)?;
    let room = Room::of(parent)?;
    // Windows is not left without any for itself.
    let mut taken: u128 = if place.stays() { 256 << 20 } else { 0 };
    // Nothing is written before all of its index has been understood.
    let (mut bytes, mut items, mut all_in) = (0_u128, 0, true);
    let mut before = Vec::new();
    for member in archive.members() {
        if !permitted() {
            return Err(CANCELLED);
        }
        let member = member?;
        // As deep as anyone goes on purpose. More would not fit in a path.
        if member.path.len() > 128 {
            return Err(TOO_DEEP);
        }
        all_in &= (member.folder || member.path.len() > 1)
            && member.path.first().map(|name| name.to_lowercase()) == Some(same.to_lowercase());
        bytes += u128::from(member.size);
        // With the folders down to it, except those that the one before has.
        let known = member.path.iter().zip(&before).take_while(|(a, b)| a == b);
        let new = member.path.len() - known.count();
        let folders = new.saturating_sub(usize::from(!member.folder));
        taken += room.takes(member.size)? + folders as u128 * u128::from(room.cluster);
        items += new;
        before = member.path;
    }
    if items == 0 {
        return Err(EMPTY);
    }
    room.holds(taken)?;
    if !confirm() {
        return Err(CANCELLED);
    }
    let stage = incomplete(parent, "Extracción")?;
    fs::create_dir(&stage).map_err(error)?;
    let output = os::source(&stage, true).map_err(|_| UNFINISHED)?;
    let stamp = Stamp::read(&output).map_err(|_| UNFINISHED)?;
    let mut count = Counter::new(bytes, progress);
    let mut write = || {
        let mut last = None;
        for member in archive.members() {
            let member = member?;
            if !permitted() {
                return Err(CANCELLED);
            }
            let mut down = member.path.get(usize::from(all_in)..).unwrap_or_default();
            let name = if member.folder {
                None
            } else {
                down.split_off_last()
            };
            let mut folder = stage.clone();
            folder.extend(down);
            if last.as_ref() != Some(&folder) {
                fs::create_dir_all(&folder).map_err(error)?;
            }
            if let Some(name) = name {
                let (path, mut file) = create(&folder, name).map_err(error)?;
                // Before its content, or stopping halfway would leave it out.
                if let Some(zone) = zone {
                    os::mark(&path, zone).map_err(error)?;
                }
                let result = archive.read(&member, &mut |piece| {
                    if !permitted() {
                        return Err(CANCELLED);
                    }
                    io::Write::write_all(&mut file, piece).map_err(error)?;
                    count.finished += piece.len() as u128;
                    count.update(0);
                    Ok(())
                });
                // A cancelled member may be empty or cut mid-block. Discard
                // only our open output, never a later occupant of this name.
                // Keep damaged-archive recovery separate from cancellation.
                if result == Err(CANCELLED) && !os::discard(&file, &path) {
                    return Err(UNFINISHED);
                }
                result?;
                if let Some(time) = member.modified {
                    // The file is good without its date.
                    let _ = file.set_modified(time);
                }
            }
            last = Some(folder);
        }
        Ok(())
    };
    let why = match write() {
        Ok(()) => {
            progress.publish(CopyStage::Checking);
            if publish(&output, &stage, target, confirm).is_some() {
                return Ok(());
            }
            // Whole, and only its name is missing.
            if confirm() {
                return Err(UNFINISHED);
            }
            CANCELLED
        }
        Err(UNFINISHED) => return Err(UNFINISHED),
        Err(why) => why,
    };
    drop(output);
    // The ZIP still has it all, so it is only in the way. Not even that is
    // deleted for good.
    if fs::remove_dir(&stage).is_ok() {
        return Err(why);
    }
    let gone = || {
        let stage = place.shell_path(stage.clone());
        stage.is_some_and(|stage| recycle(&stage, &stamp).is_ok())
    };
    // It may have been cancelled, but not because of a flight.
    insist(&|| place.has_bin() && os::clear(), &gone).ok_or(UNFINISHED)?;
    Err(match why {
        BROKEN => BROKEN_OFF,
        CANCELLED => CANCELLED_OFF,
        FULL => FULL_OFF,
        _ => HALTED_OFF,
    })
}

/// Two names that only differ in capitals fit in a ZIP, but not in a folder.
fn create(folder: &Path, name: &str) -> io::Result<(PathBuf, fs::File)> {
    let (stem, extension) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    };
    let mut path = folder.join(name);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_GENERIC_WRITE, FILE_SHARE_READ,
        };
        options
            .access_mode(FILE_GENERIC_WRITE | DELETE)
            .share_mode(FILE_SHARE_READ);
    }
    for n in 2..100 {
        match options.open(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                path = folder.join(format!("{stem} ({n}){extension}"));
            }
            file => return Ok((path, file?)),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// An antivirus looks into what has just been written, and meanwhile its folder
/// can neither change its name nor go.
fn insist(allowed: &dyn Fn() -> bool, work: &dyn Fn() -> bool) -> Option<()> {
    for turn in 0..20 {
        if turn > 0 {
            std::thread::sleep(Duration::from_millis(250));
        }
        if !allowed() {
            return None;
        }
        if work() {
            return Some(());
        }
    }
    None
}

#[cfg(windows)]
pub(crate) use bin::fields as link_fields;
#[cfg(windows)]
pub(super) use os::pin_directory;
#[cfg(windows)]
pub(crate) use os::{discard, identity, lock_chain, rename};
#[cfg(windows)]
mod os {
    use super::*;
    use std::{
        ffi::c_void,
        os::windows::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        },
        ptr::null_mut,
    };
    use windows_sys::Win32::{Foundation::HANDLE, Storage::FileSystem::*};

    pub fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    pub fn identity(file: &fs::File) -> CopyResult<Identity> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the live file handle and writable structure span this call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(error(io::Error::last_os_error()));
        }
        if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 && info.nNumberOfLinks > 1 {
            return Err(OMITTED);
        }
        // Prefer the full ReFS identifier. Some removable filesystems only
        // support the older file-index query above.
        let mut id = FILE_ID_INFO::default();
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                (&raw mut id).cast(),
                size_of::<FILE_ID_INFO>() as u32,
            )
        } != 0
        {
            return Ok((
                id.VolumeSerialNumber,
                u128::from_le_bytes(id.FileId.Identifier),
            ));
        }
        use windows_sys::Win32::Foundation::{
            ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
        };
        let err = io::Error::last_os_error();
        if !matches!(
            err.raw_os_error().map(|e| e as u32),
            Some(ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED | ERROR_INVALID_PARAMETER)
        ) {
            return Err(error(err));
        }
        let index = (u128::from(info.nFileIndexHigh) << 32) | u128::from(info.nFileIndexLow);
        Ok((u64::from(info.dwVolumeSerialNumber), index))
    }

    /// Publishing a child with FileRenameInfo needs write sharing on its
    /// parent. Deny delete sharing so the parent itself cannot move. Keep
    /// stricter sharing on the source tree and on the staging handle.
    pub fn pin_directory(path: &Path) -> io::Result<fs::File> {
        let f = fs::OpenOptions::new()
            // Attribute-only opens are exempt from Win32 sharing rules.
            .access_mode(FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let m = f.metadata()?;
        if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(f)
    }

    /// Pin every directory from the drive down without following reparses.
    pub fn lock_chain(path: &Path) -> io::Result<Vec<fs::File>> {
        let mut chain: Vec<_> = path.ancestors().collect();
        chain.pop(); // The drive root has already passed GetDriveTypeW.
        chain.into_iter().rev().map(pin_directory).collect()
    }

    pub fn source(path: &Path, moving: bool) -> io::Result<fs::File> {
        fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES | if moving { DELETE } else { FILE_READ_DATA })
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    }

    pub fn discard(file: &fs::File, _: &Path) -> bool {
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: the checked handle has DELETE rights and the fixed-size
        // structure spans the call. There is no second lookup by name.
        unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileDispositionInfo,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            ) != 0
        }
    }

    pub fn rename(file: &fs::File, _: &Path, target: &Path) -> io::Result<()> {
        let dest = wide(target);
        let len = (dest.len() - 1) * size_of::<u16>();
        let bytes = size_of::<FILE_RENAME_INFO>() + len;
        // The extra allocation holds the variable-length FileName. Zero
        // initialization selects ReplaceIfExists=false and no RootDirectory.
        let mut buf = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        // SAFETY: usize alignment covers the pointer-aligned struct, the
        // inline first WCHAR plus len bytes fit dest including its NUL.
        // The handle with DELETE rights remains live throughout the call.
        let ok = unsafe {
            (*info).FileNameLength = len as u32;
            std::ptr::copy_nonoverlapping(
                dest.as_ptr(),
                (&raw mut (*info).FileName).cast::<u16>(),
                dest.len(),
            );
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileRenameInfo,
                info.cast(),
                bytes as u32,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    struct Check<'a> {
        permit: &'a dyn Fn() -> bool,
        update: &'a dyn Fn(u64),
        last: std::cell::Cell<Option<std::time::Instant>>,
    }

    unsafe extern "system" fn progress(
        total: i64,
        done: i64,
        _: i64,
        _: i64,
        _: u32,
        _: u32,
        _: HANDLE,
        _: HANDLE,
        data: *const c_void,
    ) -> u32 {
        // SAFETY: CopyFileExW invokes this callback synchronously and the
        // pointer refers to the check in copy() for the entire call.
        let check = unsafe { &*data.cast::<Check<'_>>() };
        // Permission includes a process scan. Always check at the start and
        // end, but do not repeat it for every block of a large file.
        let now = std::time::Instant::now();
        if done < total
            && check
                .last
                .get()
                .is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(20))
        {
            return PROGRESS_CONTINUE;
        }
        check.last.set(Some(now));
        if (check.permit)() {
            (check.update)(done.max(0) as u64);
            PROGRESS_CONTINUE
        } else {
            PROGRESS_CANCEL
        }
    }

    pub fn copy(
        _: &fs::File,
        source: &Path,
        target: &Path,
        permitted: &dyn Fn() -> bool,
        update: &dyn Fn(u64),
    ) -> io::Result<()> {
        // Use the native copier to retain NTFS streams, including zone
        // information. COPY_SYMLINK makes even a dangling destination link
        // conflict. The source is already verified and pinned, never a link.
        let (from, to) = (wide(source), wide(target));
        let check = Check {
            permit: permitted,
            update,
            last: Default::default(),
        };
        // SAFETY: both paths are NUL-terminated. All callback state is kept
        // on this stack for the duration of the synchronous operation.
        let ok = unsafe {
            CopyFileExW(
                from.as_ptr(),
                to.as_ptr(),
                Some(progress),
                (&raw const check).cast(),
                null_mut(),
                COPY_FILE_FAIL_IF_EXISTS | COPY_FILE_COPY_SYMLINK,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_REQUEST_ABORTED as i32)
        {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Err(err)
    }

    /// Where Windows notes down that a file came from the Internet.
    fn origin(path: &Path) -> PathBuf {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        stream.into()
    }

    /// From how far it came, if it is far enough to be warned about.
    pub fn zone(path: &Path) -> io::Result<Option<u8>> {
        use {io::Read, windows_sys::Win32::Foundation::ERROR_INVALID_NAME};
        let mut text = Vec::new();
        match fs::File::open(origin(path)) {
            Ok(file) => file.take(1 << 16).read_to_end(&mut text)?,
            // The second is what a disk without room for these notes says.
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    || e.raw_os_error() == Some(ERROR_INVALID_NAME as i32) =>
            {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let text = String::from_utf8_lossy(&text);
        let zone = text.lines().find_map(|line| line.strip_prefix("ZoneId="));
        Ok(zone.and_then(|n| n.trim().parse().ok()).filter(|n| *n > 2))
    }

    /// Or Windows would run without a warning a program that came in a ZIP.
    pub fn mark(path: &Path, zone: u8) -> io::Result<()> {
        fs::write(origin(path), format!("[ZoneTransfer]\r\nZoneId={zone}\r\n"))
    }

    pub fn clear() -> bool {
        crate::desktop::allowed()
    }

    /// Asked of the disk: the way to a folder may be too long for these calls.
    pub fn room(folder: &Path) -> io::Result<Room> {
        let disk = wide(folder.ancestors().last().unwrap_or(folder));
        let (mut free, mut system) = (0, [0u16; 16]);
        let (mut sectors, mut bytes) = (0, 0);
        // SAFETY: the path is NUL-terminated and ends in a backslash. It and what
        // is written, with its length, outlive the calls.
        let known = unsafe {
            GetDiskFreeSpaceExW(disk.as_ptr(), &mut free, null_mut(), null_mut()) != 0
                && GetDiskFreeSpaceW(
                    disk.as_ptr(),
                    &mut sectors,
                    &mut bytes,
                    null_mut(),
                    null_mut(),
                ) != 0
                && GetVolumeInformationW(
                    disk.as_ptr(),
                    null_mut(),
                    0,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    system.as_mut_ptr(),
                    system.len() as u32,
                ) != 0
        };
        if !known {
            return Err(io::Error::last_os_error());
        }
        // Also FAT32, but not exFAT.
        let fat = system.starts_with(&b"FAT".map(u16::from));
        Ok(Room {
            free,
            largest: if fat { u32::MAX.into() } else { u64::MAX },
            cluster: (u64::from(sectors) * u64::from(bytes)).max(1),
        })
    }

    /// What Windows says of a disk that has just been taken out.
    pub fn gone(code: i32) -> bool {
        use windows_sys::Win32::Foundation::*;
        matches!(
            code as u32,
            ERROR_NOT_READY
                | ERROR_DEV_NOT_EXIST
                | ERROR_NO_SUCH_DEVICE
                | ERROR_FILE_INVALID
                | ERROR_MEDIA_CHANGED
                | ERROR_NO_MEDIA_IN_DRIVE
                | ERROR_IO_DEVICE
                | ERROR_DEVICE_NOT_CONNECTED
                | ERROR_DEVICE_REMOVED
        )
    }
}

/// The shell does both moves. It knows the bin of each volume, its limits and
/// its records, and gives the item the permissions of the folder it goes to.
#[cfg(windows)]
mod bin {
    use super::*;
    use std::os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle};
    use windows::{
        Win32::{
            Foundation::{ERROR_CANCELLED, MAX_PATH},
            Storage::EnhancedStorage::{
                PKEY_Link_Arguments, PKEY_Link_TargetParsingPath, PKEY_Link_TargetUrl,
            },
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
            },
            UI::Shell::*,
        },
        core::{HRESULT, Interface, PCWSTR, PWSTR, Result as Shell},
    };
    use windows_sys::Win32::{
        Storage::FileSystem::*, UI::WindowsAndMessaging::GetForegroundWindow,
    };

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: built only after CoInitializeEx succeeded on this thread.
            unsafe { CoUninitialize() };
        }
    }

    /// Runs `step` with the transfer of the folder that holds the object, and
    /// returns a handle that keeps pointing at that object wherever it went.
    fn transfer(
        path: &Path,
        expected: &Stamp,
        step: impl FnOnce(&ITransferSource, &IShellItem) -> Shell<IShellItem>,
    ) -> CopyResult<(fs::File, Shell<()>)> {
        // Asking only for the attributes does not get in the way of the shell.
        let object = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .map_err(error)?;
        if Stamp::read(&object)? != *expected {
            return Err(STALE);
        }
        let name = os::wide(path);
        // SAFETY: the path is NUL-terminated and outlives the call, and every
        // interface is released before the apartment of this thread.
        let done = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map(|()| Apartment)
            .and_then(|_apartment| unsafe {
                let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None)?;
                let source: ITransferSource =
                    item.GetParent()?.BindToHandler(None, &BHID_Transfer)?;
                step(&source, &item).map(drop)
            });
        Ok((object, done))
    }

    /// Where a shortcut leads and with which options, as Windows reads it.
    pub fn link(path: &Path) -> Option<[String; 2]> {
        let url = path.extension()?.eq_ignore_ascii_case("url");
        let name = os::wide(path);
        let name = PCWSTR(name.as_ptr());
        // SAFETY: balanced by the guard, which outlives the interface.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .ok()?;
        let _apartment = Apartment;
        // SAFETY: the name is NUL-terminated and outlives the call.
        let item: Option<IShellItem2> = unsafe { SHCreateItemFromParsingName(name, None) }.ok();
        // SAFETY: each string is ours, read once and then freed.
        let take = |raw: PWSTR| unsafe {
            if raw.is_null() {
                return None;
            }
            let text = raw.to_string().ok();
            CoTaskMemFree(Some(raw.0.cast()));
            text
        };
        let text = |key| take(unsafe { item.as_ref()?.GetString(key) }.ok()?);
        if url {
            let target = text(&PKEY_Link_TargetUrl).or_else(|| {
                // SAFETY: the name remains live. Read the URL without
                // invoking it, even if the property handler is absent.
                unsafe {
                    let link: IUniformResourceLocatorW =
                        CoCreateInstance(&CLSID_InternetShortcut, None, CLSCTX_INPROC_SERVER)
                            .ok()?;
                    link.cast::<IPersistFile>()
                        .ok()?
                        .Load(name, STGM_READ)
                        .ok()?;
                    take(link.GetURL().ok()?)
                }
            })?;
            return Some([target, String::new()]);
        }
        // Prefer the full property strings. An unread argument list is
        // different from an empty one. Ask the shortcut itself if necessary.
        if let (Some(target), Some(args)) = (
            text(&PKEY_Link_TargetParsingPath),
            text(&PKEY_Link_Arguments),
        ) {
            return Some([target, args]);
        }
        // SAFETY: the input lives through Load. Neither Resolve nor an
        // invocation is needed to read the stored path and arguments.
        let link: IShellLinkW = unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            link.cast::<IPersistFile>()
                .ok()?
                .Load(name, STGM_READ)
                .ok()?;
            link
        };
        fields(&link)
    }

    pub fn fields(link: &IShellLinkW) -> Option<[String; 2]> {
        let mut path = [0; MAX_PATH as usize];
        let mut args = [0; 2048];
        // SAFETY: both buffers are writable. Reject even a possibly truncated
        // result, including one whose terminator occupies the final slot.
        unsafe {
            link.GetPath(&mut path, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
                .ok()?;
            link.GetArguments(&mut args).ok()?;
        }
        let complete = |buf: &[u16]| {
            let n = buf.iter().position(|&c| c == 0)?;
            if n + 1 == buf.len() {
                return None;
            }
            String::from_utf16(&buf[..n]).ok()
        };
        Some([complete(&path)?, complete(&args)?])
    }

    /// The «Open with» dialog of Windows, which opens the file with what is
    /// chosen there. The call only comes back once it is closed, so it waits in
    /// a thread of its own. Says whether the dialog came out.
    pub fn choose(name: Vec<u16>) -> bool {
        use std::sync::mpsc::{RecvTimeoutError, channel};
        let (tell, answer) = channel();
        let ask = move || {
            // SAFETY: the name is NUL-terminated and outlives the call, and the
            // guard balances the apartment of this thread.
            let asked = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
                .ok()
                .map(|()| Apartment)
                .and_then(|_apartment| unsafe {
                    let file = OPENASINFO {
                        pcszFile: PCWSTR(name.as_ptr()),
                        oaifInFlags: OAIF_EXEC,
                        ..Default::default()
                    };
                    SHOpenWithDialog(None, &file)
                });
            // Closing it without choosing is an answer too.
            let closed = |e: windows::core::Error| e.code() == ERROR_CANCELLED.to_hresult();
            let _ = tell.send(asked.map_or_else(closed, |()| true));
        };
        // SAFETY: only asks which window is in front.
        let front = || unsafe { GetForegroundWindow() };
        let before = front();
        let thread = std::thread::Builder::new().name("open-with".into());
        if thread.spawn(ask).is_err() {
            return false;
        }
        // Whoever asks stays in front until the dialog is: it is only allowed
        // to take the focus while they have it.
        for _ in 0..80 {
            match answer.recv_timeout(Duration::from_millis(25)) {
                Ok(done) => return done,
                Err(RecvTimeoutError::Disconnected) => return false,
                Err(RecvTimeoutError::Timeout) if front() != before => break,
                Err(RecvTimeoutError::Timeout) => (),
            }
        }
        true
    }

    /// `RecycleItem` never deletes. `IFileOperation` would do it with whatever
    /// does not fit in the bin, and no option of it turns that into an error.
    pub fn recycle(path: &Path, expected: &Stamp) -> CopyResult<(PathBuf, Stamp)> {
        // SAFETY: fixed identifiers and live interfaces.
        let (object, sent) = transfer(path, expected, |source, item| unsafe {
            let bin: IShellItem =
                SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
            source.RecycleItem(item, &bin, TSF_NORMAL.0 as u32)
        })?;
        // Report where the object is, not what the call says it did.
        match place(&object) {
            // Some disks know a file by its place, and that has changed.
            Some(now) if inside(&now) => {
                Ok((now, Stamp::read(&object).unwrap_or(expected.clone())))
            }
            _ => Err(sent.err().map_or(UNCONFIRMED, |e| reason(e.code()))),
        }
    }

    /// Fails if the name is taken. It never replaces or merges anything.
    pub fn restore(path: &Path, expected: &Stamp, target: &Path) -> CopyResult<()> {
        let folder = os::wide(target.parent().ok_or(INVALID)?);
        let name = os::wide(Path::new(target.file_name().ok_or(INVALID)?));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        let (object, sent) = transfer(path, expected, |source, item| unsafe {
            let folder: IShellItem = SHCreateItemFromParsingName(PCWSTR(folder.as_ptr()), None)?;
            source.MoveItem(
                item,
                &folder,
                PCWSTR(name.as_ptr()),
                TSF_FAIL_EXIST.0 as u32,
            )
        })?;
        let there = os::source(target, false).map_err(error);
        match (
            there.and_then(|file| Stamp::read(&file)),
            Stamp::read(&object),
        ) {
            (Ok(there), Ok(now)) if there == now && now.file == expected.file => (),
            _ => return Err(sent.err().map_or(UNCONFIRMED, |e| reason(e.code()))),
        }
        // The shell leaves behind what it wrote down about the item, in a file
        // called $I like the $R that is gone. Failing to remove it is harmless.
        if let Some(name) = path.file_name().and_then(|name| name.to_str())
            && let Some(id) = name.strip_prefix("$R")
        {
            let _ = fs::remove_file(path.with_file_name(format!("$I{id}")));
        }
        Ok(())
    }

    fn reason(code: HRESULT) -> &'static str {
        // An ordinary Windows error in the clothes of a COM one.
        if code.0 as u32 >> 16 == 0x8007 {
            return error(io::Error::from_raw_os_error(code.0 & 0xffff));
        }
        match code {
            COPYENGINE_E_RECYCLE_UNKNOWN_ERROR
            | COPYENGINE_E_RECYCLE_FORCE_NUKE
            | COPYENGINE_E_RECYCLE_SIZE_TOO_BIG
            | COPYENGINE_E_RECYCLE_PATH_TOO_LONG
            | COPYENGINE_E_RECYCLE_BIN_NOT_FOUND => UNFIT,
            COPYENGINE_E_ALREADY_EXISTS_NORMAL
            | COPYENGINE_E_ALREADY_EXISTS_READONLY
            | COPYENGINE_E_ALREADY_EXISTS_SYSTEM
            | COPYENGINE_E_ALREADY_EXISTS_FOLDER
            | COPYENGINE_E_FILE_IS_FLD_DEST
            | COPYENGINE_E_FLD_IS_FILE_DEST => CONFLICT,
            COPYENGINE_E_ACCESS_DENIED_SRC
            | COPYENGINE_E_ACCESS_DENIED_DEST
            | COPYENGINE_E_REQUIRES_ELEVATION => error(io::ErrorKind::PermissionDenied.into()),
            _ => error(io::ErrorKind::Other.into()),
        }
    }

    fn place(file: &fs::File) -> Option<PathBuf> {
        let mut buf = vec![0u16; 1 << 15];
        // SAFETY: the handle and the buffer with its length live across the call.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
            )
        } as usize;
        // The shell does not take the prefix of a verbatim path.
        let path = buf.get(..len)?.strip_prefix(&[92, 92, 63, 92])?;
        Some(std::ffi::OsString::from_wide(path).into())
    }

    fn inside(path: &Path) -> bool {
        path.components()
            .any(|part| part.as_os_str().eq_ignore_ascii_case("$Recycle.Bin"))
    }
}

/// A pretend bin. No test reaches the one of the user unless it asks for it.
#[cfg(any(test, not(windows)))]
mod pretend {
    use super::*;

    #[cfg(test)]
    thread_local!(pub static BIN: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) });

    pub fn recycle(path: &Path, expected: &Stamp) -> CopyResult<(PathBuf, Stamp)> {
        #[cfg(windows)]
        if tests::REAL_BIN.get() {
            return bin::recycle(path, expected);
        }
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let bin =
            std::env::temp_dir().join(format!("legion-panel-bin-{}-{id}", std::process::id()));
        let stamp = relocate(path, expected, &bin)?;
        #[cfg(test)]
        BIN.with_borrow_mut(|all| all.push(bin.clone()));
        Ok((bin, stamp))
    }

    pub fn restore(path: &Path, expected: &Stamp, target: &Path) -> CopyResult<()> {
        #[cfg(windows)]
        if tests::REAL_BIN.get() {
            return bin::restore(path, expected, target);
        }
        relocate(path, expected, target).map(drop)
    }

    fn relocate(path: &Path, expected: &Stamp, target: &Path) -> CopyResult<Stamp> {
        let file = os::source(path, true).map_err(error)?;
        if Stamp::read(&file)? != *expected {
            return Err(STALE);
        }
        os::rename(&file, path, target).map_err(error)?;
        Stamp::read(&file)
    }
}

#[cfg(all(windows, not(test)))]
use bin::{recycle, restore};
#[cfg(any(test, not(windows)))]
use pretend::{recycle, restore};

// Portable test host. The GUI is only built for Windows.
#[cfg(not(windows))]
mod os {
    use super::*;
    use std::io::{Read, Write};

    pub fn zone(_: &Path) -> io::Result<Option<u8>> {
        Ok(None)
    }

    pub fn mark(_: &Path, _: u8) -> io::Result<()> {
        Ok(())
    }

    pub fn clear() -> bool {
        true
    }

    pub fn room(_: &Path) -> io::Result<Room> {
        Ok(Room {
            free: u64::MAX,
            largest: u64::MAX,
            cluster: 1,
        })
    }

    pub fn identity(file: &fs::File) -> CopyResult<Identity> {
        use std::os::unix::fs::MetadataExt;
        let m = file.metadata().map_err(error)?;
        if m.is_file() && m.nlink() > 1 {
            return Err(OMITTED);
        }
        Ok((m.dev(), u128::from(m.ino())))
    }

    pub fn check_parents(path: &Path) -> CopyResult<()> {
        if !path.ancestors().all(super::super::directory) {
            return Err(STALE);
        }
        Ok(())
    }

    pub fn verify(path: &Path, guard: &fs::File) -> CopyResult<()> {
        check_parents(path.parent().unwrap_or(path))?;
        if identity(&source(path, false).map_err(error)?)? != identity(guard)? {
            return Err(STALE);
        }
        Ok(())
    }

    pub fn pin_directory(path: &Path) -> io::Result<fs::File> {
        source(path, false)
    }

    pub fn source(path: &Path, _: bool) -> io::Result<fs::File> {
        if !super::super::ordinary(&fs::symlink_metadata(path)?) {
            return Err(io::ErrorKind::NotFound.into());
        }
        fs::File::open(path)
    }

    pub fn copy(
        mut input: &fs::File,
        _: &Path,
        target: &Path,
        permitted: &dyn Fn() -> bool,
        update: &dyn Fn(u64),
    ) -> io::Result<()> {
        let mut output = fs::File::create_new(target)?;
        let mut buf = vec![0; 65536];
        let mut done = 0;
        let result = (|| {
            loop {
                if !permitted() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let n = input.read(&mut buf)?;
                if n == 0 {
                    return output.flush();
                }
                output.write_all(&buf[..n])?;
                done += n as u64;
                update(done);
            }
        })();
        if result.is_err() {
            use std::os::unix::fs::MetadataExt;
            if let (Ok(a), Ok(b)) = (output.metadata(), fs::symlink_metadata(target))
                && (a.dev(), a.ino()) == (b.dev(), b.ino())
            {
                let _ = fs::remove_file(target);
            }
        }
        result
    }

    pub fn discard(file: &fs::File, path: &Path) -> bool {
        verify(path, file).is_ok() && fs::remove_file(path).is_ok()
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn rename(_: &fs::File, source: &Path, target: &Path) -> io::Result<()> {
        use std::{
            ffi::{CString, c_char},
            os::unix::ffi::OsStrExt,
        };
        let src = CString::new(source.as_os_str().as_bytes())?;
        let dst = CString::new(target.as_os_str().as_bytes())?;
        unsafe extern "C" {
            #[cfg(target_os = "macos")]
            fn renamex_np(from: *const c_char, to: *const c_char, flags: u32) -> i32;
            #[cfg(target_os = "linux")]
            fn renameat2(
                oldfd: i32,
                from: *const c_char,
                newfd: i32,
                to: *const c_char,
                flags: u32,
            ) -> i32;
        }
        // SAFETY: C strings live across the native no-replace rename.
        #[cfg(target_os = "macos")]
        let result = unsafe {
            renamex_np(src.as_ptr(), dst.as_ptr(), 4 /* RENAME_EXCL */)
        };
        #[cfg(target_os = "linux")]
        let result = unsafe {
            renameat2(
                -100,
                src.as_ptr(),
                -100,
                dst.as_ptr(),
                1, /* RENAME_NOREPLACE */
            )
        };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub fn rename(_: &fs::File, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{Volume, drives, media::PLUGGED},
        zip::made::member,
        *,
    };
    use std::{
        cell::{Cell, RefCell},
        sync::atomic::{AtomicUsize, Ordering},
    };

    const STAGE: &str = "Extracción incompleta - ";

    thread_local! {
        /// What `os::room` would say, for what depends on it.
        pub(super) static ROOM: Cell<Option<Room>> = const { Cell::new(None) };
        /// One more folder that Windows looks for.
        pub(super) static HOME: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    }

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir();
            #[cfg(unix)]
            let dir = dir.canonicalize().unwrap();
            let root = dir.join(format!(
                "legion-panel-files-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
        // Only the test can inject a private root. No lookup of user folders.
        fn browser(&self) -> Browser {
            let mut b = Browser::default();
            b.location.root = Some(self.0.clone());
            b.location.stack.push((b.list.entries[0].clone(), 0));
            refresh(&mut b);
            b
        }
        /// The same folder as the first level of a drive, that is plugged in.
        fn drive(&self, letter: u8, removable: bool) -> Browser {
            self.mapped_drive(letter, removable, false)
        }
        fn mapped_drive(&self, letter: u8, removable: bool, network: bool) -> Browser {
            let volume = Volume {
                removable,
                network,
                system: false,
                guid_path: by_volume(&self.0),
                ..Volume::sample(letter)
            };
            PLUGGED.set(Some((volume.clone(), self.0.clone())));
            let mut b = Browser::default();
            b.drives();
            let list = drives(
                1 << (letter - b'A'),
                &|| true,
                |_| Some(volume.clone()),
                |_| None,
            );
            b.finish(list, None);
            assert!(b.enter(0));
            refresh(&mut b);
            b
        }
    }
    /// Another way to it: on Windows, the one that real drives have.
    fn by_volume(path: &Path) -> PathBuf {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
            let root = path.ancestors().last().unwrap();
            let (root_name, mut guid) = (os::wide(root), [0u16; 64]);
            // SAFETY: the root is NUL-terminated and the length is that of the output.
            let known = unsafe {
                GetVolumeNameForVolumeMountPointW(root_name.as_ptr(), guid.as_mut_ptr(), 64)
            };
            assert_ne!(known, 0);
            let end = guid.iter().position(|&c| c == 0).unwrap();
            let volume = PathBuf::from(String::from_utf16(&guid[..end]).unwrap());
            volume.join(path.strip_prefix(root).unwrap())
        }
        #[cfg(not(windows))]
        path.join("..").join(path.file_name().unwrap())
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            PLUGGED.set(None);
            ROOM.set(None);
            HOME.set(None);
            fs::remove_dir_all(&self.0).unwrap();
            for left in pretend::BIN.take() {
                let _ = fs::remove_dir_all(&left).or_else(|_| fs::remove_file(&left));
            }
        }
    }

    fn refresh(b: &mut Browser) {
        let listing = b.location.read(&|| true).unwrap();
        b.finish(Some(listing), None);
    }

    fn stamp(path: &Path) -> Stamp {
        Stamp::read(&os::source(path, false).unwrap()).unwrap()
    }

    #[test]
    fn a_deleted_item_waits_in_the_bin_and_comes_back_as_the_same_object() {
        let (dir, _, other) = folder_pair();
        fs::write(dir.0.join("A/notes.txt"), b"keep").unwrap();
        fs::write(dir.0.join("list.txt"), b"one").unwrap();
        let b = dir.browser();
        for (at, name) in [(0, "A"), (2, "list.txt")] {
            let path = dir.0.join(name);
            let before = stamp(&path);
            let op = Operation::Trash(b.item(at).unwrap());
            // The last word is asked for right before touching anything.
            let asked = Cell::new(0);
            let once = || asked.replace(asked.get() + 1) == 0;
            assert_eq!(b.location.apply(op.clone(), &once), Err(CANCELLED));
            assert_eq!(asked.get(), 2);
            assert!(path.exists());
            let done = b.location.change(op, &|| true).unwrap();
            assert_eq!(done.name, name);
            assert!(!path.exists());
            let ticket = done.undo.unwrap();
            let bin = ticket.bin.clone().unwrap();
            assert_eq!(stamp(&bin), before);
            assert!(ticket.applies_to(&b.location) && !ticket.applies_to(&other));
            let (label, detail) = ticket.description();
            assert_eq!(label, name);
            assert_eq!(detail, format!("Devolver a · {}", b.location.trail()));
            let back = b
                .location
                .change(Operation::Undo(ticket), &|| true)
                .unwrap();
            assert_eq!(back.name, name);
            assert!(back.undo.is_none() && !bin.exists());
            assert_eq!(stamp(&path), before);
        }
        assert_eq!(fs::read(dir.0.join("A/notes.txt")).unwrap(), b"keep");
        assert_eq!(fs::read(dir.0.join("list.txt")).unwrap(), b"one");
    }

    #[test]
    fn undoing_a_deletion_never_replaces_or_mistakes_a_file() {
        let dir = Fixture::new();
        let path = dir.0.join("list.txt");
        fs::write(&path, b"one").unwrap();
        let b = dir.browser();
        let deleted = b
            .location
            .change(Operation::Trash(b.item(0).unwrap()), &|| true);
        let ticket = deleted.unwrap().undo.unwrap();
        let bin = ticket.bin.clone().unwrap();
        let undo = || b.location.apply(Operation::Undo(ticket.clone()), &|| true);
        fs::write(&path, b"two").unwrap();
        assert_eq!(undo(), Err(CONFLICT));
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(fs::read(&bin).unwrap(), b"one");
        fs::remove_file(&path).unwrap();
        // Emptied, and then another file under the very same name.
        let aside = bin.with_extension("aside");
        fs::rename(&bin, &aside).unwrap();
        assert_eq!(undo(), Err(EMPTIED));
        fs::write(&bin, b"one").unwrap();
        assert_eq!(undo(), Err(STALE));
        assert!(!path.exists());
        fs::remove_file(&bin).unwrap();
        fs::rename(&aside, &bin).unwrap();
        assert_eq!(undo().unwrap(), "list.txt");
        assert_eq!(fs::read(&path).unwrap(), b"one");
    }

    #[test]
    fn what_was_deleted_is_offered_back_with_something_still_to_paste() {
        use crate::{panel::Page, tasks::Command::*, ui::State};
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("A")).unwrap();
        for name in ["b.txt", "c.txt"] {
            fs::write(dir.0.join(name), name).unwrap();
        }
        let mut s = State::default();
        s.nav.push(Page::Files);
        s.files = dir.browser();
        s.work.transfer = Some(Operation::Copy(s.files.item(0).unwrap()));
        let op = Operation::Trash(s.files.item(2).unwrap());
        s.work.undo = s.files.location.change(op, &|| true).unwrap().undo;
        refresh(&mut s.files);
        // After what the row or the transfer is about, never in between.
        for (row, before) in [
            (None, CancelTransfer),
            (Some(0), CancelTransfer),
            (Some(1), OpenWith),
        ] {
            let menu = s.file_actions(row).unwrap().entries;
            let at = menu.iter().position(|&e| e == Undo).unwrap();
            assert_eq!(menu[at - 1], before, "{row:?}: {menu:?}");
        }
    }

    /// Windows does not rename a folder with anything open below it.
    #[cfg(windows)]
    #[test]
    fn what_is_being_copied_can_take_its_name_while_it_is_on_screen() {
        let dir = Fixture::new();
        let stage = incomplete(&dir.0, "Copia").unwrap();
        fs::create_dir_all(stage.join("Dentro")).unwrap();
        let mut b = dir.browser();
        assert!(b.location.follow(&|| true).1.is_some());
        let mut held = Vec::new();
        for name in ["Copia incompleta", "Dentro"] {
            let at = (0..b.count()).find(|&i| b.at(i).unwrap().label().starts_with(name));
            assert!(b.enter(at.unwrap()));
            let (listing, changes) = b.location.follow(&|| true);
            b.finish(listing, None);
            held.push(changes);
        }
        assert!(held.iter().all(Option::is_none));
        let output = os::source(&stage, true).unwrap();
        os::rename(&output, &stage, &dir.0.join("Viaje")).unwrap();
    }

    #[test]
    fn a_deletion_is_bound_to_the_item_and_the_folder_on_screen() {
        let (dir, _, other) = folder_pair();
        let path = dir.0.join("list.txt");
        fs::write(&path, b"one").unwrap();
        let b = dir.browser();
        let op = Operation::Trash(b.item(2).unwrap());
        assert_eq!(other.apply(op.clone(), &|| true), Err(STALE));
        fs::write(&path, b"longer").unwrap();
        assert_eq!(b.location.apply(op, &|| true), Err(STALE));
        assert_eq!(fs::read(&path).unwrap(), b"longer");
    }

    #[cfg(windows)]
    thread_local!(pub(super) static REAL_BIN: Cell<bool> = const { Cell::new(false) });

    /// The bin is the one of whoever runs this. It only touches its own files.
    #[cfg(windows)]
    #[test]
    #[ignore = "uses the Recycle Bin of the current user"]
    fn native_bin_returns_the_same_item_and_refuses_what_does_not_fit() {
        use std::{os::windows::fs::MetadataExt, process::Command};
        let run = |script: &str, path: &Path| {
            let out = Command::new("powershell.exe")
                .args(["-NoProfile", "-Command", script])
                .env("LEGION_PANEL_TEST", path)
                .output()
                .unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        REAL_BIN.set(true);
        let (dir, _, _) = folder_pair();
        // Permissions that the bin does not have, for whatever is inside.
        run(
            "icacls $env:LEGION_PANEL_TEST /grant '*S-1-1-0:(OI)(CI)R' | Out-Null",
            &dir.0,
        );
        fs::create_dir(dir.0.join("A/Dentro")).unwrap();
        fs::write(dir.0.join("A/Dentro/nota.txt"), b"keep").unwrap();
        fs::write(dir.0.join("Árbol ñ.txt"), b"one").unwrap();
        let fixed = dir.0.join("Fijo.txt");
        fs::write(&fixed, b"two").unwrap();
        let mut rights = fs::metadata(&fixed).unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(&fixed, rights).unwrap();
        let b = dir.browser();
        let seen = |path: &Path| {
            let m = fs::metadata(path).unwrap();
            let access = run("(Get-Acl -LiteralPath $env:LEGION_PANEL_TEST).Sddl", path);
            // Whether the shell or the file system copied them is not a difference.
            let access = access.replace("D:AI(", "D:(");
            (stamp(path), m.file_attributes(), m.creation_time(), access)
        };
        let inner = dir.0.join("A/Dentro/nota.txt");
        let inner_before = seen(&inner);
        // Another program is using something in the folder. All of it stays.
        let used = fs::File::open(&inner).unwrap();
        let op = Operation::Trash(b.item(0).unwrap());
        let refused = b.location.apply(op, &|| true);
        println!("in use: {refused:?}");
        assert!(refused.is_err());
        drop(used);
        assert_eq!(seen(&inner), inner_before);
        for name in ["A", "Árbol ñ.txt", "Fijo.txt"] {
            let at = (0..b.count())
                .find(|&i| b.item(i).unwrap().label() == name)
                .unwrap();
            let path = dir.0.join(name);
            let before = seen(&path);
            let started = std::time::Instant::now();
            let op = Operation::Trash(b.item(at).unwrap());
            let ticket = b.location.change(op, &|| true).unwrap().undo.unwrap();
            let bin = ticket.bin.clone().unwrap();
            println!("{name}: recycled in {:?}", started.elapsed());
            assert!(!path.exists());
            println!("before {before:?}\nin bin {:?}", seen(&bin));
            let id = bin.file_name().unwrap().to_str().unwrap();
            let record = bin.with_file_name(id.replacen("$R", "$I", 1));
            assert!(record != bin && record.exists());
            // A name taken meanwhile stops the shell itself, not only our check.
            fs::write(&path, b"new").unwrap();
            let taken = bin::restore(&bin, &ticket.stamp, &path);
            assert_eq!(taken, Err(CONFLICT));
            assert_eq!(fs::read(&path).unwrap(), b"new");
            fs::remove_file(&path).unwrap();
            fs::create_dir(&path).unwrap();
            let taken = bin::restore(&bin, &ticket.stamp, &path);
            assert_eq!(taken, Err(CONFLICT));
            assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
            fs::remove_dir(&path).unwrap();
            let started = std::time::Instant::now();
            b.location.apply(Operation::Undo(ticket), &|| true).unwrap();
            println!("{name}: back in {:?}", started.elapsed());
            println!("after  {:?}", seen(&path));
            assert!(!bin.exists() && !record.exists());
            assert_eq!(seen(&path), before);
        }
        assert_eq!(seen(&inner), inner_before);
        assert_eq!(fs::read(&inner).unwrap(), b"keep");

        let path = dir.0.join("enorme.txt");
        fs::write(&path, []).unwrap();
        run("fsutil sparse setflag $env:LEGION_PANEL_TEST", &path);
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(8 << 40).unwrap();
        drop(file);
        let b = dir.browser();
        let at = (0..b.count())
            .find(|&i| b.item(i).unwrap().label() == "enorme.txt")
            .unwrap();
        let op = Operation::Trash(b.item(at).unwrap());
        assert_eq!(b.location.apply(op, &|| true), Err(UNFIT));
        assert_eq!(fs::metadata(&path).unwrap().len(), 8 << 40);
    }

    #[test]
    fn duplicate_preserves_extension_and_confirmation_even_after_a_conflict() {
        let dir = Fixture::new();
        let original = "Álbum.v2.JPG";
        fs::write(dir.0.join(original), b"first").unwrap();
        fs::write(dir.0.join("álbum.v2 - copia.jpg"), b"second").unwrap();
        let mut b = dir.browser();
        b.filter("v2.JPG", 0);
        assert_eq!(b.count(), 1);
        let op = b.duplicate(b.item(0).unwrap()).unwrap();
        let next = "Álbum.v2 - copia (2).JPG";
        let result = b.location.apply(op.clone(), &|| true).unwrap();
        assert_eq!(result, next);
        assert_eq!(fs::read(dir.0.join(&result)).unwrap(), b"first");
        fs::write(dir.0.join(&result), b"new file").unwrap();
        assert_eq!(b.location.apply(op, &|| true), Err(CONFLICT));
        assert_eq!(fs::read(dir.0.join(original)).unwrap(), b"first");
        assert_eq!(
            fs::read(dir.0.join("álbum.v2 - copia.jpg")).unwrap(),
            b"second"
        );
        assert_eq!(fs::read(dir.0.join(next)).unwrap(), b"new file");
        assert!(!dir.0.join("Álbum.v2 - copia (3).JPG").exists());
    }

    #[test]
    fn duplicate_folder_stays_beside_the_original_and_never_merges() {
        let (dir, _, dest) = folder_pair();
        fs::rename(dir.0.join("A"), dir.0.join("A.v2")).unwrap();
        fs::create_dir(dir.0.join("A.v2/empty")).unwrap();
        fs::write(dir.0.join("A.v2/note.txt"), b"keep").unwrap();
        let mut b = dir.browser();
        let item = b.item(0).unwrap();
        let op = b.duplicate(item.clone()).unwrap();
        assert!(dest.apply(op.clone(), &|| true).is_err());
        assert_eq!(b.location.apply(op.clone(), &|| false), Err(CANCELLED));
        assert!(!dir.0.join("A.v2 - copia").exists());
        assert_eq!(
            b.location.apply(op.clone(), &|| true).unwrap(),
            "A.v2 - copia"
        );
        assert!(dir.0.join("A.v2 - copia/empty").is_dir());
        fs::write(dir.0.join("A.v2 - copia/note.txt"), b"edit").unwrap();
        assert_eq!(fs::read(dir.0.join("A.v2/note.txt")).unwrap(), b"keep");
        assert_eq!(b.location.apply(op, &|| true), Err(CONFLICT));
        assert_eq!(
            fs::read(dir.0.join("A.v2 - copia/note.txt")).unwrap(),
            b"edit"
        );
        b.list.partial = true;
        assert!(b.duplicate(item).is_none());
    }

    /// As from the panel: what is written filters first, and then goes further.
    fn search(b: &mut Browser, text: &str) {
        b.filter(text, 0);
        assert!(b.search(0) && b.loading);
        refresh(b);
        assert!(b.is_search());
    }

    #[test]
    fn a_search_reads_every_folder_and_hands_over_the_real_thing() {
        let (f, away) = (Fixture::new(), Fixture::new());
        let far = f.0.join("Viajes/2026/Álbum de la costa");
        fs::create_dir_all(&far).unwrap();
        fs::create_dir_all(f.0.join(".oculta/album")).unwrap();
        for (folder, body) in [("", "aquí"), ("Viajes", "cerca"), ("Viajes/2026", "lejos")] {
            fs::write(f.0.join(folder).join("ALBUM.txt"), body).unwrap();
        }
        fs::write(far.join("foto.jpg"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&f.0, f.0.join("Viajes/album otra vez")).unwrap();
        let mut b = f.browser();
        search(&mut b, "Álbum");
        // Folders first, and then the nearest of the same name.
        let row = |b: &Browser, at| {
            let entry = b.at(at).unwrap();
            (entry.label(), b.detail(entry))
        };
        let rows: Vec<_> = (0..b.count()).map(|at| row(&b, at)).collect();
        let expected = [
            ("Álbum de la costa", "2026"),
            ("ALBUM.txt", "Descargas"),
            ("ALBUM.txt", "Viajes"),
            ("ALBUM.txt", "2026"),
        ];
        assert_eq!(rows, expected.map(|(a, b)| (a.to_owned(), b.to_owned())));
        // Neither what is hidden nor a way back are worth a warning.
        assert_eq!(b.subtitle(), "4 resultados");
        for (at, body) in [(1, "aquí"), (2, "cerca"), (3, "lejos")] {
            let Preview::Text(text) = b.item(at).unwrap().preview(&|| true) else {
                panic!("no text")
            };
            assert_eq!(text, body);
        }
        // Copied from where it is, and nothing is done to the folder searched.
        let dest = away.browser().location;
        let copied = dest.change(Operation::Copy(b.item(3).unwrap()), &|| true);
        assert!(copied.unwrap().undo.is_none());
        assert_eq!(
            fs::read(away.0.join("ALBUM.txt")).unwrap(),
            "lejos".as_bytes()
        );
        // Undoing is of the folder changed, also when it is the one searched.
        let mut home = f.browser();
        let at = (0..home.count()).find(|&at| home.at(at).unwrap().label() == "ALBUM.txt");
        let rename = Operation::Rename(home.item(at.unwrap()).unwrap(), "Otro.txt".into());
        let undo = home
            .location
            .change(rename, &|| true)
            .unwrap()
            .undo
            .unwrap();
        assert!(undo.applies_to(&home.location) && !undo.applies_to(&b.location));
        refresh(&mut home);
        search(&mut home, "album");
        assert_eq!(home.count(), 3);
        // Into the folder found, that is one like any other, and back.
        assert!(b.enter(0));
        refresh(&mut b);
        assert_eq!((b.count(), row(&b, 0).0.as_str()), (1, "foto.jpg"));
        assert_eq!(b.trail(), "Descargas / Viajes / 2026 / Álbum de la costa");
        let made = b
            .location
            .change(Operation::CreateFolder("Más".into()), &|| true);
        assert!(made.is_ok() && far.join("Más").is_dir());
        // A search inside of what another one found.
        refresh(&mut b);
        search(&mut b, "foto");
        assert_eq!(row(&b, 0), ("foto.jpg".into(), "Álbum de la costa".into()));
        assert!(b.item(0).unwrap().locked(false).is_ok());
        // Once a folder on the way is another one, nothing there is touched.
        fs::rename(f.0.join("Viajes"), f.0.join("Antes")).unwrap();
        fs::create_dir_all(&far).unwrap();
        assert!(b.item(0).unwrap().locked(false).is_err());
        assert!(b.location.read(&|| true).is_none());
    }

    #[test]
    fn a_replaced_known_folder_invalidates_a_worker_clone_and_its_destination() {
        let parent = Fixture::new();
        let root = parent.0.join("Documentos");
        fs::create_dir(&root).unwrap();
        let mut b = Browser::default();
        b.location.root = Some(root.clone());
        b.location.stack.push((b.list.entries[0].clone(), 0));
        let worker = b.location.clone();
        b.finish(worker.read(&|| true), None);
        assert!(!b.failed);
        fs::rename(&root, parent.0.join("Antes")).unwrap();
        fs::create_dir(&root).unwrap();
        fs::write(root.join("otro.txt"), b"nuevo").unwrap();
        assert!(b.location.read(&|| true).is_none());
        assert_eq!(
            b.location
                .apply(Operation::CreateFolder("No aquí".into()), &|| true),
            Err(STALE)
        );
        assert!(!root.join("No aquí").exists());
        assert_eq!(fs::read(root.join("otro.txt")).unwrap(), b"nuevo");
    }

    #[cfg(windows)]
    fn copy_times(source: &Path, target: &Path) {
        use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES,
        };
        let metadata = fs::metadata(source).unwrap();
        let times = fs::FileTimes::new()
            .set_created(metadata.created().unwrap())
            .set_modified(metadata.modified().unwrap());
        fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(target)
            .unwrap()
            .set_times(times)
            .unwrap();
        let other = fs::metadata(target).unwrap();
        assert_eq!(metadata.created().unwrap(), other.created().unwrap());
        assert_eq!(metadata.modified().unwrap(), other.modified().unwrap());
        assert_eq!(metadata.len(), other.len());
    }

    #[cfg(windows)]
    #[test]
    fn a_replacement_with_the_same_windows_times_size_and_name_never_inherits_a_mark_or_action() {
        let root = Fixture::new();
        let file = root.0.join("Texto.txt");
        let previous = root.0.join("Previo.txt");
        fs::write(&file, b"azul").unwrap();
        let mut b = root.browser();
        let item = b.item(0).unwrap();
        let before = item.entry.id.unwrap();
        assert!(b.select() && b.toggle_mark(0));
        fs::rename(&file, &previous).unwrap();
        fs::write(&file, b"rosa").unwrap();
        copy_times(&previous, &file);
        assert_ne!(before, stamp(&file).id);
        assert_eq!(item.locked(false).err(), Some(STALE));
        assert_eq!(
            b.location
                .apply(Operation::Rename(item, "Otra.txt".into()), &|| true),
            Err(STALE)
        );
        assert_eq!(fs::read(&file).unwrap(), b"rosa");
        assert_eq!(fs::read(&previous).unwrap(), b"azul");
        assert!(!root.0.join("Otra.txt").exists());
        refresh(&mut b);
        assert_eq!(b.mark_count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn a_recreated_windows_search_ancestor_with_matching_dates_is_stale() {
        let f = Fixture::new();
        let original = f.0.join("Viajes");
        let old = f.0.join("Antes");
        // The panel offers recursive search only when a subfolder exists.
        fs::create_dir_all(original.join("Álbum/Extra")).unwrap();
        fs::write(original.join("Álbum/foto.jpg"), b"azul").unwrap();
        let mut b = f.browser();
        search(&mut b, "album");
        assert!(b.enter(0));
        refresh(&mut b);
        search(&mut b, "foto");
        let selected = b.item(0).unwrap();
        assert!(selected.locked(false).is_ok());
        fs::rename(&original, &old).unwrap();
        fs::create_dir_all(original.join("Álbum/Extra")).unwrap();
        fs::write(original.join("Álbum/foto.jpg"), b"rosa").unwrap();
        for path in ["Álbum/foto.jpg", "Álbum/Extra", "Álbum"] {
            copy_times(&old.join(path), &original.join(path));
        }
        copy_times(&old, &original);
        assert_eq!(selected.locked(false).err(), Some(STALE));
        assert!(b.location.read(&|| true).is_none());
        assert_eq!(fs::read(original.join("Álbum/foto.jpg")).unwrap(), b"rosa");
    }

    #[test]
    fn the_directory_reader_and_the_fallback_agree_across_multiple_batches() {
        let dir = Fixture::new();
        for i in 0..1100 {
            let path = dir.0.join(format!("Prueba número {i:04} 📷.txt"));
            fs::write(path, [i as u8; 3]).unwrap();
        }
        fs::create_dir(dir.0.join("Álbum")).unwrap();
        let id = super::super::ids::directory(&dir.0).unwrap();
        let mut slow = BTreeMap::new();
        let record = |e: &Entry| (e.id.unwrap(), e.created, e.modified, e.bytes, e.directory);
        let result = super::super::walk_portable(&dir.0, Some(id), &|| true, &mut |entry| {
            assert!(slow.insert(entry.name.clone(), record(&entry)).is_none());
            true
        });
        assert_eq!(result, Some(false));
        assert_eq!(slow.len(), 1101);
        let mut take = |entry: Entry| {
            assert_eq!(slow.remove(&entry.name), Some(record(&entry)));
            true
        };
        #[cfg(windows)]
        let result = super::super::ids::enumerate(&dir.0, Some(id), &|| true, &mut take).unwrap();
        #[cfg(not(windows))]
        let result = super::super::walk(&dir.0, Some(id), &|| true, &mut take);
        assert_eq!(result, Some(false));
        assert!(slow.is_empty());
        let mismatch = (id.0, id.1 ^ 1);
        for expected in [mismatch, (id.0 ^ 1, id.1)] {
            assert!(super::super::walk(&dir.0, Some(expected), &|| true, |_| panic!()).is_none());
            assert!(
                super::super::walk_portable(&dir.0, Some(expected), &|| true, &mut |_| panic!())
                    .is_none()
            );
        }
    }

    #[test]
    fn a_search_cut_short_says_so() {
        let f = Fixture::new();
        fs::create_dir_all(f.0.join("a/b/c")).unwrap();
        fs::write(f.0.join("a/b/c/nota.txt"), "x").unwrap();
        let minute = Duration::from_secs(60);
        let find = |text, room, budget, permitted: &dyn Fn() -> bool| {
            let list = super::super::search(&f.0, text, room, budget, permitted)?;
            Some((list.entries.len(), list.partial))
        };
        assert_eq!(find("nota", 3, minute, &|| true), Some((1, false)));
        assert_eq!(find("otra", 3, minute, &|| true), Some((0, false)));
        // Too deep, or out of time.
        assert_eq!(find("nota", 2, minute, &|| true), Some((0, true)));
        assert_eq!(find("nota", 3, Duration::ZERO, &|| true), Some((0, true)));
        // Nobody waits for it, from the start or halfway.
        assert_eq!(find("nota", 3, minute, &|| false), None);
        let asked = std::cell::Cell::new(0);
        let once = || asked.replace(asked.get() + 1) == 0;
        assert_eq!(find("nota", 3, minute, &once), None);
        // Something with that text that the panel cannot show.
        fs::write(f.0.join("a/.nota"), "x").unwrap();
        assert_eq!(find("nota", 3, minute, &|| true), Some((1, true)));
        // Or a folder that it does not enter and that is not hidden.
        fs::create_dir(f.0.join(".oculta")).unwrap();
        assert_eq!(find("txt", 3, minute, &|| true), Some((1, false)));
        let odd = f.0.join(" antes");
        fs::create_dir(&odd).unwrap();
        assert_eq!(find("txt", 3, minute, &|| true), Some((1, true)));
        fs::remove_dir(&odd).unwrap();
        let gone = f.0.join("no está");
        let list = super::super::search(&gone, "nota", 3, minute, &|| true);
        assert!(list.is_none());
        // One folder that cannot be read does not stop the rest.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let shut = f.0.join("cerrada");
            fs::create_dir(&shut).unwrap();
            fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
            let found = find("txt", 3, minute, &|| true);
            fs::set_permissions(&shut, fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(found, Some((1, true)));
        }
    }

    #[test]
    fn previews_are_explicit_bounded_and_do_not_follow_changes() {
        let f = Fixture::new();
        let path = f.0.join("Note.MD");
        let body = format!("\u{feff}Árbol\r\n\tDos\u{202e}{}", "é".repeat(3000));
        fs::write(&path, &body).unwrap();
        let file = f.browser().item(0).unwrap();
        assert!(file.previewable());
        assert!(matches!(file.preview(&|| false), Preview::Unavailable));
        let Preview::Text(text) = file.preview(&|| true) else {
            panic!("no text")
        };
        assert!(text.starts_with("Árbol\n  Dosé"));
        assert!(!text.contains('\u{202e}'));
        assert!(text.len() <= TEXT_BYTES);
        fs::write(&path, b"changed").unwrap();
        assert!(matches!(file.preview(&|| true), Preview::Unavailable));
        assert_eq!(excerpt(b"ab\xc3", true).as_deref(), Some("ab"));
        assert!(excerpt(b"ab\xc3", false).is_none());
        assert!(excerpt(b"a\0b", false).is_none());
        assert!(excerpt(b"a\xffb", true).is_none());
    }

    #[test]
    fn metadata_does_not_read_unsupported_files_or_folders() {
        let f = Fixture::new();
        fs::write(f.0.join("file.pdf"), b"no handler").unwrap();
        fs::create_dir(f.0.join("folder.png")).unwrap();
        let b = f.browser();
        for index in 0..2 {
            let item = b.item(index).unwrap();
            assert!(!item.previewable());
            assert!(!item.details()[0].1.is_empty());
        }
        let pdf = b.item(1).unwrap();
        assert!(pdf.pending_preview().is_none());
        assert!(matches!(
            pdf.preview(&|| panic!("must not schedule a read")),
            Preview::Info
        ));
    }

    #[test]
    fn a_folder_says_what_it_holds_and_never_a_false_figure() {
        let f = Fixture::new();
        let folder = f.0.join("Fotos");
        fs::create_dir_all(folder.join("a/b")).unwrap();
        fs::write(folder.join("uno.bin"), vec![0u8; 1500]).unwrap();
        fs::write(folder.join("a/b/.oculto"), vec![0u8; 2500]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&f.0, folder.join("a/vuelta")).unwrap();
        let item = f.browser().item(0).unwrap();
        assert!(matches!(
            item.pending_preview(),
            Some(Preview::Fact(text)) if text == "Calculando…"
        ));
        let Preview::Fact(text) = item.preview(&|| true) else {
            panic!("no figures")
        };
        assert_eq!(text, "4 kB · 2 archivos");
        assert!(matches!(item.preview(&|| false), Preview::Info));
        // Out of time before the first file there is nothing to claim.
        assert_eq!(count_folder(&folder, Duration::ZERO, &|| true), None);
        // Folders with nothing in them are on the clock too.
        fs::create_dir(f.0.join("Vacia")).unwrap();
        assert_eq!(
            count_folder(&f.0.join("Vacia"), Duration::ZERO, &|| true),
            None
        );
        fs::remove_file(folder.join("a/b/.oculto")).unwrap();
        assert_eq!(
            count_folder(&folder, COUNTING, &|| true).as_deref(),
            Some("1 kB · 1 archivo")
        );
        assert_eq!(thousands(3200), "3.200");
        assert_eq!(thousands(1_234_567), "1.234.567");
        assert_eq!(thousands(999), "999");
    }

    #[cfg(unix)]
    #[test]
    fn what_could_not_be_read_turns_the_figures_into_more_than() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new();
        fs::write(f.0.join("uno.bin"), b"data").unwrap();
        let closed = f.0.join("cerrada");
        fs::create_dir(&closed).unwrap();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o0)).unwrap();
        let text = count_folder(&f.0, COUNTING, &|| true);
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(text.as_deref(), Some("Más de 4 B · más de 1 archivo"));
    }

    #[test]
    fn programs_scripts_and_cometa_are_told_apart() {
        let f = Fixture::new();
        let cases = [
            ("Instalar.EXE", Some(Opening::Program), false),
            ("paquete.msi", Some(Opening::Program), false),
            ("Juego.lnk", Some(Opening::Shortcut), false),
            ("web.url", Some(Opening::Shortcut), false),
            ("cometa.exe", None, false),
            ("Abrir ALLY-NEO.lnk", None, false),
            ("cometa.pdf", Some(Opening::Document), true),
            ("datos.tar.gz", Some(Opening::Document), true),
            ("foto.avif", Some(Opening::Document), true),
            ("notas.log", Some(Opening::Document), true),
            ("desconocido.xyz", None, true),
            ("sin extension", None, true),
            ("a.bat", None, false),
            ("a.CMD", None, false),
            ("a.ps1", None, false),
            ("a.vbs", None, false),
            ("a.js", None, false),
            ("a.scr", None, false),
            ("a.wsc", None, false),
            ("a.SettingContent-ms", None, false),
            ("a.com", None, false),
            ("a.reg", None, false),
            ("a.hta", None, false),
            ("factura.pdf.cmd", None, false),
        ];
        for (name, ..) in cases {
            fs::write(f.0.join(name), b"x").unwrap();
        }
        let b = f.browser();
        assert_eq!(b.count(), cases.len());
        for index in 0..b.count() {
            let item = b.item(index).unwrap();
            let (name, opening, choose) = cases
                .into_iter()
                .find(|(name, ..)| *name == item.label())
                .unwrap();
            assert_eq!(item.opening(), opening, "{name}");
            assert_eq!(item.can_open_with(), choose, "{name}");
        }
    }

    #[test]
    fn a_shortcut_is_only_followed_if_it_can_say_where_it_leads() {
        let opens = |url, target, options| follow(url, target, options);
        for (target, options, shown) in [
            (r"C:\Juegos\Demo.exe", "", r"C:\Juegos\Demo.exe"),
            (r"C:\a\b.exe", "-x 1", r#""C:\a\b.exe" -x 1"#),
            (r"D:\Notas\nota.txt", "", r"D:\Notas\nota.txt"),
            (
                r"C:\Windows\System32\cmd.exe",
                "",
                r"C:\Windows\System32\cmd.exe",
            ),
            (r"C:\Fotos", "", r"C:\Fotos"),
        ] {
            assert_eq!(opens(false, target, options).as_deref(), Some(shown));
        }
        for (target, options) in [
            ("", ""),
            ("Descargas", ""),
            (r"\\servidor\a.exe", ""),
            ("https://example.com", ""),
            (r"C:\a\run.ps1", ""),
            (r"C:\a\run.cmd", ""),
            (r"C:\a\run.wsc", ""),
            (r"C:\a\run.settingcontent-ms", ""),
            (r"C:\Windows\System32\CMD.EXE", "/c echo"),
            (r"C:\a\powershell.exe", "-enc AAAA"),
            (r"C:\a\Cometa.exe", ""),
            (r"C:\a\python.exe", r"C:\ally-neo\main.py"),
            (r"C:\a\b.exe", "uno\ndos"),
            (r"C:\Windows\System32\cmd", "/c echo"),
            ("C:\\a\\b\u{202e}txt.exe", ""),
        ] {
            assert_eq!(opens(false, target, options), None, "{target} {options}");
        }
        // Too much to be read before opening it.
        let long = "--opcion ".repeat(90);
        assert_eq!(opens(false, r"C:\a\b.exe", &long), None);
        for (target, allowed) in [
            ("https://example.com/a?b=1", true),
            ("HTTP://example.com", true),
            ("steam://rungameid/730", true),
            ("file:///C:/Windows/System32/calc.exe", false),
            ("ms-settings:display", false),
            (r"C:\a\b.exe", false),
            ("", false),
        ] {
            assert_eq!(opens(true, target, "").is_some(), allowed, "{target}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_says_where_each_shortcut_leads() {
        use windows::{
            Win32::{
                System::Com::*,
                UI::Shell::{IShellLinkW, ShellLink},
            },
            core::{Interface, PCWSTR},
        };
        let f = Fixture::new();
        let text = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        let system = std::env::var("WINDIR").unwrap();
        // SAFETY: every string is NUL-terminated and outlives its call.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            for (name, target, options) in [
                ("a.lnk", "notepad.exe", ""),
                ("b.lnk", "notepad.exe", r"C:\con espacio.txt"),
                ("c.lnk", r"System32\cmd.exe", "/c echo hola"),
            ] {
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                let target = text(&format!(r"{system}\{target}"));
                link.SetPath(PCWSTR(target.as_ptr())).unwrap();
                link.SetArguments(PCWSTR(text(options).as_ptr())).unwrap();
                let file = os::wide(&f.0.join(name));
                let store = link.cast::<IPersistFile>().unwrap();
                store.Save(PCWSTR(file.as_ptr()), true).unwrap();
            }
        }
        for (name, url) in [
            ("d.url", "https://example.com/a?b=1"),
            ("e.url", "steam://rungameid/730"),
            ("f.url", "file:///C:/Windows/System32/calc.exe"),
        ] {
            fs::write(
                f.0.join(name),
                format!("[InternetShortcut]\r\nURL={url}\r\n"),
            )
            .unwrap();
        }
        fs::write(f.0.join("g.url"), "nada").unwrap();
        fs::write(f.0.join("h.txt"), "nada").unwrap();
        let b = f.browser();
        // Windows writes its own folder in more than one way.
        let leads = |i| {
            let to = b.item(i).unwrap().leads_to()?;
            Ok(to.map(|to| to.to_lowercase()))
        };
        let notepad = format!(r"{system}\notepad.exe").to_lowercase();
        assert_eq!(leads(0), Ok(Some(notepad.clone())));
        assert_eq!(
            leads(1),
            Ok(Some(format!(r#""{notepad}" c:\con espacio.txt"#)))
        );
        assert_eq!(leads(2), Err(UNFOLLOWED));
        assert_eq!(leads(3), Ok(Some("https://example.com/a?b=1".into())));
        assert_eq!(leads(4), Ok(Some("steam://rungameid/730".into())));
        assert_eq!(leads(5), Err(UNFOLLOWED));
        assert_eq!(leads(6), Err(UNFOLLOWED));
        assert_eq!(leads(7), Ok(None));
        let note = b.item(0).unwrap();
        let with_args = b.item(1).unwrap();
        let expected = note.leads_to().unwrap().unwrap();
        assert!(note.reviewed(&f.0.join("a.lnk"), Some(&expected)));
        assert!(!note.reviewed(&f.0.join("a.lnk"), None));
        assert!(!with_args.reviewed(&f.0.join("b.lnk"), Some(&expected)));
        assert!(!note.reviewed(&f.0.join("c.lnk"), Some(&expected)));
        let site = b.item(3).unwrap();
        let url = site.leads_to().unwrap().unwrap();
        assert!(!site.reviewed(&f.0.join("e.url"), Some(&url)));
        assert!(!site.reviewed(&f.0.join("g.url"), Some(&url)));
        // These stay blocked even if the system has no association for them.
        assert!(script("wsc") && script("settingcontent-ms") && !script("txt"));
        // SAFETY: balances the call above, with no interface left.
        unsafe { CoUninitialize() };
    }

    #[cfg(windows)]
    #[test]
    fn holding_a_program_does_not_stop_it_from_starting() {
        let f = Fixture::new();
        let path = f.0.join("demo.exe");
        // This very test program, asked only to list itself.
        fs::copy(std::env::current_exe().unwrap(), &path).unwrap();
        let item = f.browser().item(0).unwrap();
        let held = item.locked(false).unwrap();
        let out = std::process::Command::new(&path)
            .arg("--list")
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(fs::remove_file(&path).is_err());
        drop(held);
    }

    #[cfg(windows)]
    #[test]
    fn explicit_photo_preview_decodes_only_the_named_codec() {
        let f = Fixture::new();
        let png = include_bytes!("../assets/legion-panel.png");
        fs::write(f.0.join("file.PNG"), png).unwrap();
        let file = f.browser().item(0).unwrap();
        let Preview::Photo {
            image,
            width,
            height,
        } = file.preview(&|| true)
        else {
            panic!("PNG unavailable");
        };
        assert_eq!((width, height), (256, 256));
        assert_eq!(image.px.len(), 256 * 256);
        assert!(image.px.iter().any(|&p| p >> 24 != 0));
        assert!(crate::media::decode_photo(png, false).is_none());
        assert!(crate::media::decode_photo(&png[..48], true).is_none());
    }

    #[test]
    fn beside_the_folders_of_windows_nothing_is_written_nor_moved() {
        let mut b = Browser::default();
        let mut document = b.list.entries.remove(0);
        document.name = "photo.jpg".into();
        document.directory = false;
        b.drives();
        let create = || Operation::CreateFolder("New".into());
        assert_eq!(b.location.apply(create(), &|| true), Err(READ_ONLY));
        b.finish(Some(super::super::Listing::sample_drives()), None);
        b.enter(0);
        b.finish(
            Some(super::super::Listing {
                entries: vec![document],
                partial: false,
            }),
            None,
        );
        let item = b.item(0).unwrap();
        assert!(item.can_open());
        assert_eq!(b.location.apply(create(), &|| true), Err(READ_ONLY));
        assert_eq!(
            b.location.apply(Operation::Copy(item.clone()), &|| true),
            Err(READ_ONLY)
        );
        // The captured source retains the restriction even after navigating away.
        b.up();
        b.up();
        assert_eq!(
            b.location.apply(Operation::Move(item.clone()), &|| true),
            Err(READ_ONLY)
        );
        assert_eq!(
            b.location
                .apply(Operation::Rename(item.clone(), "new.jpg".into()), &|| true),
            Err(READ_ONLY)
        );
        assert_eq!(
            b.location.apply(Operation::Trash(item.clone()), &|| true),
            Err(READ_ONLY)
        );
        assert_eq!(item.locked(false).err(), Some(STALE));
        assert_eq!(item.locked(true).err(), Some(READ_ONLY));
    }

    #[test]
    fn a_drive_is_changed_like_any_other_folder() {
        let dir = Fixture::new();
        for name in ["A", "B"] {
            fs::create_dir(dir.0.join(name)).unwrap();
        }
        fs::write(dir.0.join("A/notes.txt"), b"keep").unwrap();
        let mut b = dir.drive(b'E', true);
        assert_eq!(b.trail(), "Unidades / Extraíble (E:)");
        let act = |b: &mut Browser, op| {
            let change = b.location.change(op, &|| true).unwrap();
            assert!(change.stop.is_none());
            refresh(b);
            change
        };
        act(&mut b, Operation::CreateFolder("C".into()));
        act(&mut b, Operation::CreateText("list.txt".into()));
        assert_eq!(names(&dir.0), ["A", "B", "C", "list.txt"]);
        let list = b.item(3).unwrap();
        let renamed = act(&mut b, Operation::Rename(list, "cards.txt".into()));
        act(&mut b, Operation::Undo(renamed.undo.unwrap()));
        assert_eq!(names(&dir.0), ["A", "B", "C", "list.txt"]);
        for at in [0, 4] {
            let op = b.duplicate(b.item(at).unwrap()).unwrap();
            act(&mut b, op);
        }
        assert_eq!(
            names(&dir.0),
            ["A", "A - copia", "B", "C", "list - copia.txt", "list.txt"]
        );
        // Within it, and there and back from a folder that is not on a drive.
        let folder = b.item(0).unwrap();
        let mut inside = dir.drive(b'E', true);
        assert!(inside.enter(2));
        refresh(&mut inside);
        let moved = act(&mut inside, Operation::Move(folder.clone()));
        assert_eq!(names(&dir.0.join("B/A")), ["notes.txt"]);
        act(&mut inside, Operation::Undo(moved.undo.unwrap()));
        assert_eq!(names(&dir.0.join("A")), ["notes.txt"]);
        let (pc, card) = (Fixture::new(), inside.location);

        fs::write(pc.0.join("photo.jpg"), b"pixels").unwrap();
        let home = pc.browser();
        card.apply(Operation::Copy(home.item(0).unwrap()), &|| true)
            .unwrap();
        assert_eq!(fs::read(dir.0.join("B/photo.jpg")).unwrap(), b"pixels");
        home.location
            .apply(Operation::Copy(folder), &|| true)
            .unwrap();
        assert_eq!(fs::read(pc.0.join("A/notes.txt")).unwrap(), b"keep");
    }

    #[test]
    fn a_mapped_share_only_allows_reading_and_copying_out() {
        let (source, local) = (Fixture::new(), Fixture::new());
        fs::write(source.0.join("notes.txt"), b"reading only").unwrap();
        let share = source.mapped_drive(b'Z', false, true);
        let home = local.browser().location;
        let item = share.item(0).unwrap();
        assert!(share.network() && !item.can_open() && !item.can_open_with());
        assert_eq!(
            home.apply(Operation::Move(item.clone()), &|| true),
            Err(READ_ONLY)
        );
        for op in [
            Operation::CreateFolder("folder".into()),
            Operation::Rename(item.clone(), "other.txt".into()),
            Operation::Trash(item.clone()),
        ] {
            assert_eq!(share.location.apply(op, &|| true), Err(READ_ONLY));
        }
        home.apply(Operation::Copy(item.clone()), &|| true).unwrap();
        for dir in [&local, &source] {
            assert_eq!(names(&dir.0), ["notes.txt"]);
            assert_eq!(fs::read(dir.0.join("notes.txt")).unwrap(), b"reading only");
        }
        PLUGGED.set(None);
        let empty = Fixture::new();
        assert_eq!(
            empty
                .browser()
                .location
                .apply(Operation::Copy(item), &|| true),
            Err(STALE)
        );
        assert!(names(&empty.0).is_empty());
    }

    #[test]
    fn a_card_that_leaves_or_is_another_one_stops_everything() {
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("A")).unwrap();
        for n in 0..3 {
            fs::write(dir.0.join(format!("A/{n}")), b"data").unwrap();
        }
        let (pc, b) = (Fixture::new(), dir.drive(b'E', true));
        fs::write(pc.0.join("photo.jpg"), b"pixels").unwrap();
        let here = PLUGGED.with_borrow(Clone::clone);
        let (item, photo) = (b.item(0).unwrap(), pc.browser().item(0).unwrap());
        let home = pc.browser().location;
        let mut another = here.clone().unwrap();
        another.0.serial += 1;
        for now in [None, Some(another)] {
            PLUGGED.set(now.clone());
            for op in [
                Operation::CreateFolder("New".into()),
                Operation::Rename(item.clone(), "New".into()),
                Operation::Copy(photo.clone()),
            ] {
                assert_eq!(b.location.apply(op, &|| true), Err(STALE));
            }
            assert_eq!(
                home.apply(Operation::Copy(item.clone()), &|| true),
                Err(STALE)
            );
            // Just before something is copied to it or from it, and halfway.
            for (to, item, halfway, why) in [
                (&b.location, &photo, false, STALE),
                (&b.location, &photo, true, CANCELLED),
                (&home, &item, false, STALE),
                (&home, &item, true, INCOMPLETE),
            ] {
                PLUGGED.set(here.clone());
                let progress = CopyProgress::default();
                let leaves = || {
                    if !halfway || progress.current() != CopyStage::Preparing {
                        PLUGGED.set(now.clone());
                    }
                    true
                };
                let copy = Operation::Copy(item.clone());
                let done = to.change_with_progress(copy, &leaves, &progress);
                assert_eq!(done.unwrap_err(), why);
            }
        }
        assert_eq!(names(&dir.0), ["A"]);
        let mut left = names(&pc.0);
        left.retain(|name| !name.starts_with("Copia incompleta"));
        assert_eq!(left, ["photo.jpg"]);
    }

    #[test]
    fn a_folder_is_not_put_inside_itself_whatever_the_way_to_it() {
        let dir = Fixture::new();
        fs::create_dir_all(dir.0.join("A/B")).unwrap();
        fs::create_dir(dir.0.join("C")).unwrap();
        let (mut b, mut disk) = (dir.browser(), dir.drive(b'E', false));
        let ways = [&b, &disk].map(|b| [0, 1].map(|at| b.item(at).unwrap()));
        for to in [&mut b, &mut disk] {
            // In it, and in the one that it has.
            for _ in 0..2 {
                assert!(to.enter(0));
                refresh(to);
                for [folder, other] in &ways {
                    let into = |op| to.location.change(op, &|| true);
                    let why = into(Operation::Move(folder.clone())).unwrap_err();
                    assert_eq!(why, NESTED_MOVE);
                    let both = [other, folder].map(|item| Operation::Copy(item.clone()));
                    let stop = into(Operation::batch(both.into()).unwrap()).unwrap().stop;
                    let told = format!("No se copió nada. «A»: {NESTED}");
                    assert_eq!(stop.unwrap().notice, told);
                }
            }
        }
        assert!(names(&dir.0.join("A/B")).is_empty());
        let [_, [_, other]] = ways;
        b.location.apply(Operation::Move(other), &|| true).unwrap();
        assert_eq!(names(&dir.0.join("A/B")), ["C"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_disk_says_what_it_has_left_by_either_of_its_names() {
        let dir = Fixture::new();
        let ways = [dir.0.clone(), by_volume(&dir.0)];
        let [letter, volume] = ways.map(|way| os::room(&way.join("Not there")).unwrap());
        assert!(letter.free > 0 && letter.largest == u64::MAX);
        assert!(letter.cluster.is_power_of_two() && letter.cluster >= 512);
        assert_eq!(letter.cluster, volume.cluster);
        for (code, told) in [(21, GONE), (433, GONE), (1167, GONE), (112, FULL)] {
            assert_eq!(error(io::Error::from_raw_os_error(code)), told, "{code}");
        }
    }

    #[test]
    fn only_a_disk_that_stays_has_a_bin() {
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("A")).unwrap();
        fs::write(dir.0.join("A/notes.txt"), b"keep").unwrap();
        fs::write(dir.0.join("list.txt"), b"one").unwrap();
        let card = dir.drive(b'E', true);
        let binned = |b: &Browser| Operation::Trash(b.item(0).unwrap());
        assert_eq!(card.location.apply(binned(&card), &|| true), Err(NO_BIN));
        let both = [0, 1].map(|at| Operation::Trash(card.item(at).unwrap()));
        let both = Operation::batch(both.into()).unwrap();
        let stop = card.location.change(both, &|| true).unwrap().stop.unwrap();
        assert_eq!(
            stop.notice,
            format!("No se envió nada a la Papelera. «A»: {NO_BIN}")
        );
        assert_eq!(names(&dir.0), ["A", "list.txt"]);
        let disk = dir.drive(b'E', false);
        let change = disk.location.change(binned(&disk), &|| true).unwrap();
        assert_eq!(names(&dir.0), ["list.txt"]);
        let undo = Operation::Undo(change.undo.unwrap());
        disk.location.apply(undo, &|| true).unwrap();
        assert_eq!(names(&dir.0.join("A")), ["notes.txt"]);
    }

    #[test]
    fn what_windows_looks_for_stays_where_it_is() {
        let dir = Fixture::new();
        for name in ["OneDrive/Desk", "OneDrive/Desktop", "Other"] {
            fs::create_dir_all(dir.0.join(name)).unwrap();
        }
        // Not always written as it is on the disk.
        HOME.set(Some(dir.0.join("ONEDRIVE/desktop")));
        let ways: [fn(&Fixture) -> Browser; 2] = [Fixture::browser, |dir| dir.drive(b'E', false)];
        for open in ways {
            let (mut b, mut other) = (open(&dir), open(&dir));
            assert!(other.enter(1));
            refresh(&mut other);
            let refused = |b: &Browser, at| {
                let item = b.item(at).unwrap();
                let renamed = Operation::Rename(item.clone(), "New".into());
                let binned = Operation::Trash(item.clone());
                for (to, op) in [(b, renamed), (b, binned), (&other, Operation::Move(item))] {
                    assert_eq!(to.location.apply(op, &|| true), Err(AWAITED));
                }
            };
            // The one that holds it, and itself.
            refused(&b, 0);
            assert!(b.enter(0));
            refresh(&mut b);
            refused(&b, 1);
            let desk = Operation::Rename(b.item(0).unwrap(), "New".into());
            let undo = b.location.change(desk, &|| true).unwrap().undo.unwrap();
            b.location.apply(Operation::Undo(undo), &|| true).unwrap();
        }
        assert_eq!(names(&dir.0), ["OneDrive", "Other"]);
        assert_eq!(names(&dir.0.join("OneDrive")), ["Desk", "Desktop"]);
    }

    /// Only by asking: nothing is changed in the real ones.
    #[cfg(windows)]
    #[test]
    fn the_folders_of_whoever_runs_this_are_awaited() {
        let own: Vec<_> = OWN.into_iter().filter_map(known_folder).collect();
        assert!(own.len() >= OWN.len() - 1, "{own:?}");
        for path in own {
            assert!(awaited(&path) && awaited(path.parent().unwrap()));
            assert!(!awaited(&path.join("Inside")));
        }
    }

    #[test]
    fn what_does_not_fit_is_known_before_writing_anything() {
        let (dir, folder, dest) = folder_pair();
        fs::write(dir.0.join("A/large"), [0; 60]).unwrap();
        fs::write(dir.0.join("A/small"), [0; 33]).unwrap();
        fs::write(dir.0.join("file"), [0; 51]).unwrap();
        let file = dir.browser().item(2).unwrap();
        let copy = |item: &Item| Operation::Copy(item.clone());
        // In pieces of 10, the first takes 110 with its own and the other 60.
        let left = |(free, largest)| {
            let cluster = 10;
            ROOM.set(Some(Room {
                free,
                largest,
                cluster,
            }));
        };
        for (room, op, why) in [
            ((109, 100), copy(&folder), FULL),
            ((1000, 59), copy(&folder), LARGE),
            ((59, 100), copy(&file), FULL),
            ((1000, 50), copy(&file), LARGE),
        ] {
            left(room);
            assert_eq!(dest.apply(op, &|| true), Err(why), "{room:?}");
        }
        // Each of them would fit alone.
        let both = Operation::batch(vec![copy(&folder), copy(&file)]).unwrap();
        for (room, told) in [
            ((169, 100), format!("No se copió nada. «file»: {FULL}")),
            ((1000, 59), format!("No se copió nada. «A»: {LARGE}")),
        ] {
            left(room);
            let stop = dest.change(both.clone(), &|| true).unwrap().stop.unwrap();
            assert_eq!(stop.notice, told);
        }
        assert!(names(&dir.0.join("B")).is_empty());
        left((170, 60));
        assert!(dest.change(both, &|| true).unwrap().stop.is_none());
        assert_eq!(names(&dir.0.join("B")), ["A", "file"]);
    }

    #[test]
    fn several_names_are_told_in_good_spanish() {
        let told = |names: &[&str]| summary(names.len(), |at| names[at].into());
        assert_eq!(told(&["Mapa", "Notas"]), "Mapa y Notas");
        for next in ["Isla", "índice", "hilos", "IA"] {
            assert_eq!(told(&["Mapa", next]), format!("Mapa e {next}"));
        }
        assert_eq!(told(&["Mapa", "hierro"]), "Mapa y hierro");
        assert_eq!(told(&["a", "b", "Isla"]), "a, b e Isla");
        assert_eq!(told(&["a", "b", "Isla", "c"]), "a, b y 2 más");
        assert_eq!(told(&["a"; 20_000]), "a, a y 19.998 más");
    }

    #[test]
    fn names_are_single_windows_components() {
        for name in [
            "",
            ".",
            "..",
            ".secret",
            "a/b",
            r"..\s",
            r"C:\test",
            "file:stream",
            "CON",
            "con.txt",
            "PRN",
            "NUL .txt",
            "Aux.doc",
            "LPT2",
            "Com9.A.B",
            "COM¹",
            "lpt³.exe",
            "CONOUT$",
            "file.",
            "a ",
            " a",
            "a?",
            "a*",
            "name\u{202e}txt",
            "a\0b",
            "System.{id}",
            "Desktop.ini",
            "AUTORUN.inf",
        ] {
            assert!(!valid_name(name), "{name:?}");
        }
        assert!(!valid_name(&"😀".repeat(128)));
        for name in ["Día 1", "Café & notas (2).txt", "COM10", "Las fotos de Ana"] {
            assert!(valid_name(name), "{name}");
        }
    }

    #[test]
    fn the_last_extension_decides_what_opens() {
        assert!(Browser::default().item(0).is_none());
        let dir = Fixture::new();
        for name in [
            "nota.txt",
            "a.PDF",
            "prueba.heic",
            "programa.exe",
            "nota.pdf.lnk",
            "a.url",
            "clip.jpg.cmd",
            "run.ps1",
            "index.html",
            "documento.docm",
            "datos",
        ] {
            fs::write(dir.0.join(name), []).unwrap();
        }
        fs::create_dir(dir.0.join("folder.txt")).unwrap();
        let b = dir.browser();
        assert_eq!(b.count(), 12);
        for i in 0..b.count() {
            let item = b.item(i).unwrap();
            assert_eq!(
                item.can_open(),
                !matches!(
                    item.label().as_str(),
                    "folder.txt" | "clip.jpg.cmd" | "run.ps1" | "documento.docm" | "datos"
                )
            );
            #[cfg(windows)]
            assert!(!item.open(false, None, || false) && !item.open(true, None, || false));
        }
    }

    #[test]
    fn native_operations_bind_origin_keep_extension_and_restore_selection() {
        use Operation::*;
        let dir = Fixture::new();
        let original = dir.0.join("Mi foto.txt");
        fs::write(&original, b"original").unwrap();
        let mut b = dir.browser();
        let yes = || true;
        let src = b.item(0).unwrap();
        assert!(
            b.location
                .apply(Rename(src.clone(), "Demo.exe".into()), &yes)
                .is_err()
        );
        let renamed = b
            .location
            .apply(Rename(src, "Álbum.txt".into()), &yes)
            .unwrap();
        assert!(!original.exists());
        b.location
            .apply(CreateFolder("Destino".into()), &yes)
            .unwrap();
        let listing = b.location.read(&yes);
        assert_eq!(b.finish(listing, Some((renamed, 0))), 1);
        b.filter("album", 0);
        let picked = b.item(0).unwrap();
        b.filter("", 0);
        assert!(b.enter(0));
        refresh(&mut b);
        assert_eq!(
            b.location.apply(Copy(picked.clone()), &yes).unwrap(),
            "Álbum.txt"
        );
        assert_eq!(
            fs::read(dir.0.join("Destino/Álbum.txt")).unwrap(),
            b"original"
        );
        assert_eq!(b.location.apply(Move(picked.clone()), &yes), Err(CONFLICT));
        assert_eq!(fs::read(dir.0.join("Álbum.txt")).unwrap(), b"original");
        refresh(&mut b);
        b.location
            .apply(Rename(b.item(0).unwrap(), "Copia.txt".into()), &yes)
            .unwrap();
        assert_eq!(b.location.apply(Move(picked), &yes).unwrap(), "Álbum.txt");
        assert!(!dir.0.join("Álbum.txt").exists());
        assert_eq!(
            fs::read(dir.0.join("Destino/Álbum.txt")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn folder_move_never_merges_or_descends_into_itself() {
        use Operation::*;
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("A")).unwrap();
        fs::create_dir(dir.0.join("B")).unwrap();
        fs::write(dir.0.join("A/file.txt"), b"preserve").unwrap();
        let mut b = dir.browser();
        let yes = || true;
        let folder = b.item(0).unwrap();
        assert_eq!(
            b.location.apply(Rename(folder.clone(), "B".into()), &yes),
            Err(CONFLICT)
        );
        b.enter(0);
        assert!(b.location.apply(Move(folder.clone()), &yes).is_err());
        assert_eq!(b.location.apply(Copy(folder.clone()), &yes), Err(NESTED));
        b.up().unwrap();
        refresh(&mut b);
        b.enter(1);
        b.location.apply(Move(folder), &yes).unwrap();
        refresh(&mut b);
        b.location
            .apply(Rename(b.item(0).unwrap(), "Nueva".into()), &yes)
            .unwrap();
        assert_eq!(
            fs::read(dir.0.join("B/Nueva/file.txt")).unwrap(),
            b"preserve"
        );
    }

    fn folder_pair() -> (Fixture, Item, Location) {
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("A")).unwrap();
        fs::create_dir(dir.0.join("B")).unwrap();
        let mut b = dir.browser();
        let source = b.item(0).unwrap();
        assert!(b.enter(1));
        (dir, source, b.location)
    }

    fn unfinished(dir: &Fixture) -> Option<PathBuf> {
        fs::read_dir(dir.0.join("B"))
            .unwrap()
            .map(|child| child.unwrap().path())
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("Copia incompleta")
            })
    }

    #[test]
    fn move_undo_returns_the_same_folder_and_rejects_an_occupied_name() {
        let (dir, source, dest) = folder_pair();
        fs::write(dir.0.join("A/notes.txt"), b"keep").unwrap();
        let receipt = dest.change(Operation::Move(source), &|| true).unwrap();
        let ticket = receipt.undo.unwrap();
        assert!(ticket.applies_to(&dest));
        let root = dir.browser().location;
        assert!(!ticket.applies_to(&root));
        let op = Operation::Undo(ticket);
        assert_eq!(root.apply(op.clone(), &|| true), Err(STALE));
        assert_eq!(dest.apply(op.clone(), &|| false), Err(CANCELLED));
        fs::create_dir(dir.0.join("A")).unwrap();
        assert_eq!(dest.apply(op.clone(), &|| true), Err(CONFLICT));
        assert_eq!(fs::read(dir.0.join("B/A/notes.txt")).unwrap(), b"keep");
        fs::remove_dir(dir.0.join("A")).unwrap();
        let done = dest.change(op, &|| true).unwrap();
        assert!(done.undo.is_none());
        assert_eq!(fs::read(dir.0.join("A/notes.txt")).unwrap(), b"keep");
        assert!(!dir.0.join("B/A").exists());
    }

    #[test]
    fn undo_never_puts_the_moved_file_in_a_replacement_parent() {
        let (dir, _, dest) = folder_pair();
        fs::write(dir.0.join("A/sample.txt"), b"keep").unwrap();
        let mut view = dir.browser();
        assert!(view.enter(0));
        refresh(&mut view);
        let source = view.item(0).unwrap();
        let ticket = dest
            .change(Operation::Move(source), &|| true)
            .unwrap()
            .undo
            .unwrap();
        fs::rename(dir.0.join("A"), dir.0.join("old")).unwrap();
        fs::create_dir(dir.0.join("A")).unwrap();
        assert!(dest.change(Operation::Undo(ticket), &|| true).is_err());
        assert_eq!(fs::read(dir.0.join("B/sample.txt")).unwrap(), b"keep");
        assert!(!dir.0.join("A/sample.txt").exists());
        assert!(!dir.0.join("old/sample.txt").exists());
    }

    #[test]
    fn rename_receipt_is_not_a_reference_to_whatever_now_has_that_name() {
        let dir = Fixture::new();
        fs::write(dir.0.join("first.txt"), b"text").unwrap();
        let b = dir.browser();
        let rename = || Operation::Rename(b.item(0).unwrap(), "second.txt".into());
        let ticket = b.location.change(rename(), &|| true).unwrap().undo.unwrap();
        let undo = Operation::Undo(ticket.clone());
        assert_eq!(
            b.location.apply(undo.clone(), &|| true).unwrap(),
            "first.txt"
        );
        assert_eq!(fs::read(dir.0.join("first.txt")).unwrap(), b"text");
        fs::rename(dir.0.join("first.txt"), dir.0.join("backup.txt")).unwrap();
        fs::write(dir.0.join("second.txt"), b"next").unwrap();
        // Keep the new object's metadata in the fixture, as if a filesystem
        // rounded the times of two files to the same value.
        let mut ticket = ticket;
        let new = fs::metadata(dir.0.join("second.txt")).unwrap();
        ticket.current.entry.created = new.created().ok();
        ticket.current.entry.modified = new.modified().ok();
        ticket.stamp.file = Some((new.len(), new.modified().unwrap()));
        assert_eq!(
            b.location.apply(Operation::Undo(ticket), &|| true),
            Err(STALE)
        );
        assert_eq!(fs::read(dir.0.join("second.txt")).unwrap(), b"next");
        assert_eq!(fs::read(dir.0.join("backup.txt")).unwrap(), b"text");
        assert!(!dir.0.join("first.txt").exists());
    }

    #[test]
    fn text_creation_is_exclusive_and_never_opens_or_launches_it() {
        let dir = Fixture::new();
        let b = dir.browser();
        for bad in [
            "run.cmd",
            "name.txt.exe",
            "../notes.txt",
            "aux.txt",
            "link.url",
        ] {
            assert_eq!(
                b.location
                    .apply(Operation::CreateText(bad.into()), &|| true),
                Err(INVALID)
            );
        }
        let op = Operation::CreateText("Ideas.TXT".into());
        assert_eq!(b.location.apply(op.clone(), &|| false), Err(CANCELLED));
        assert!(
            b.location
                .change(op.clone(), &|| true)
                .unwrap()
                .undo
                .is_none()
        );
        let path = dir.0.join("Ideas.TXT");
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        fs::write(&path, b"preserve").unwrap();
        assert_eq!(b.location.apply(op, &|| true), Err(CONFLICT));
        assert_eq!(fs::read(&path).unwrap(), b"preserve");
    }

    #[test]
    fn two_tabs_transfer_a_real_file_and_reread_the_source_on_return() {
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("Destination")).unwrap();
        fs::write(dir.0.join("song.txt"), b"hecho").unwrap();
        let mut b = dir.browser();
        let mut tabs = super::super::Tabs::default();
        let pending = Operation::Move(b.item(1).unwrap());
        tabs.switch(&mut b, 1).unwrap();
        b = dir.browser();
        assert!(b.enter(0));
        refresh(&mut b);
        let receipt = b.location.change(pending, &|| true).unwrap();
        assert!(receipt.undo.is_some());
        tabs.switch(&mut b, 0).unwrap();
        assert!(b.loading && b.item(1).is_none());
        refresh(&mut b);
        assert_eq!(b.count(), 1);
        assert!(b.item(1).is_none());
        tabs.switch(&mut b, 0).unwrap();
        refresh(&mut b);
        assert_eq!(b.at(0).unwrap().label(), "song.txt");
        assert_eq!(
            fs::read(dir.0.join("Destination/song.txt")).unwrap(),
            b"hecho"
        );
    }

    #[test]
    fn copy_publishes_all_entries_and_never_merges_an_existing_folder() {
        let (dir, source, dest) = folder_pair();
        fs::create_dir_all(dir.0.join("A/Fotos/Vacía")).unwrap();
        fs::write(dir.0.join("A/Fotos/nota.txt"), b"original").unwrap();
        fs::write(dir.0.join("A/zero"), []).unwrap();
        let op = Operation::Copy(source);
        assert_eq!(dest.apply(op.clone(), &|| true).unwrap(), "A");
        assert!(unfinished(&dir).is_none());
        assert!(dir.0.join("B/A/Fotos/Vacía").is_dir());
        assert_eq!(fs::read(dir.0.join("B/A/zero")).unwrap(), b"");
        assert_eq!(
            fs::read(dir.0.join("B/A/Fotos/nota.txt")).unwrap(),
            b"original"
        );
        fs::write(dir.0.join("A/Fotos/nota.txt"), b"other").unwrap();
        assert_eq!(dest.apply(op, &|| true), Err(CONFLICT));
        assert_eq!(
            fs::read(dir.0.join("B/A/Fotos/nota.txt")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn copy_progress_counts_nested_bytes_and_reserves_completion_for_commit() {
        let progress = CopyProgress::default();
        assert_eq!(progress.current(), CopyStage::Preparing);
        let mut count = Counter::new(1000, &progress);
        count.finished = 125;
        count.update(250);
        assert_eq!(progress.current(), CopyStage::Copying(37));
        count.update(u64::MAX);
        assert_eq!(progress.current(), CopyStage::Copying(99));
        let (dir, source, dest) = folder_pair();
        fs::create_dir(dir.0.join("A/Inside")).unwrap();
        fs::write(dir.0.join("A/Inside/data"), [0; 1024]).unwrap();
        fs::write(dir.0.join("A/other"), [1; 1024]).unwrap();
        let saw_half = Cell::new(false);
        let progress = CopyProgress::default();
        let permit = || {
            if progress.current() == CopyStage::Copying(50) {
                saw_half.set(true);
            }
            true
        };
        dest.change_with_progress(Operation::Copy(source), &permit, &progress)
            .unwrap();
        assert!(saw_half.get());
        assert_eq!(progress.current(), CopyStage::Checking);
        assert!(dir.0.join("B/A/Inside/data").is_file());
    }

    #[test]
    fn a_file_takes_its_final_name_only_once_it_is_whole() {
        let (dir, _, dest) = folder_pair();
        fs::write(dir.0.join("video.mp4"), vec![7; 200_000]).unwrap();
        let source = dir.browser().item(2).unwrap();
        let progress = CopyProgress::default();
        let staged = Cell::new(false);
        let permit = || {
            if matches!(progress.current(), CopyStage::Copying(_)) {
                staged.set(unfinished(&dir).is_some() && !dir.0.join("B/video.mp4").exists());
            }
            true
        };
        dest.change_with_progress(Operation::Copy(source), &permit, &progress)
            .unwrap();
        assert!(staged.get());
        assert!(unfinished(&dir).is_none());
        assert_eq!(fs::read(dir.0.join("B/video.mp4")).unwrap().len(), 200_000);
    }

    #[test]
    fn a_last_cancel_at_99_percent_keeps_the_file_out_of_the_destination() {
        let (dir, _, dest) = folder_pair();
        let source = dir.0.join("photo.jpg");
        fs::write(&source, [9; 100]).unwrap();
        let item = dir.browser().item(2).unwrap();
        let progress = CopyProgress::default();
        let result = dest.change_with_progress(
            Operation::Copy(item),
            &|| progress.current().percent() < 99,
            &progress,
        );
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert_eq!(fs::read(&source).unwrap(), [9; 100]);
        assert!(names(&dir.0.join("B")).is_empty());
    }

    #[test]
    fn a_cached_yes_cannot_publish_a_cancelled_batch() {
        let (dir, b, dest) = marked(3);
        let progress = CopyProgress::default();
        let result = dest
            .change_checked(
                batch(&b, Operation::Copy),
                &|| true,
                &|| progress.at() < 1 || progress.current().percent() < 66,
                &progress,
            )
            .unwrap();
        let stop = result.stop.unwrap();
        assert_eq!(stop.done, 1);
        assert_eq!(stop.notice, "Cancelado. Se copió 1 de 3.");
        assert_eq!(names(&dir.0.join("B")), ["0"]);
        intact(&dir.0.join("A"), 3);
    }

    #[test]
    fn cancel_during_copy_does_not_publish_or_damage_the_source() {
        let (dir, source, dest) = folder_pair();
        fs::write(dir.0.join("A/0"), [4; 32]).unwrap();
        fs::write(dir.0.join("A/1"), [5; 32]).unwrap();
        let progress = CopyProgress::default();
        let result = dest.change_with_progress(
            Operation::Copy(source),
            &|| !matches!(progress.current(), CopyStage::Copying(50..)),
            &progress,
        );
        assert_eq!(result.unwrap_err(), INCOMPLETE);
        assert_eq!(fs::read(dir.0.join("A/1")).unwrap(), [5; 32]);
        assert!(!dir.0.join("B/A").exists());
    }

    /// «Viaje.zip» on its own in a folder, and how to extract it.
    fn zipped(bytes: &[u8]) -> (Fixture, Location, Operation) {
        let dir = Fixture::new();
        fs::write(dir.0.join("Viaje.zip"), bytes).unwrap();
        let b = dir.browser();
        let op = b.extract(b.item(0).unwrap()).unwrap();
        (dir, b.location, op)
    }

    #[test]
    fn a_zip_comes_out_whole_in_a_new_folder_beside_it() {
        let members = [
            member("Fotos/Vacía/", ""),
            member("Fotos/Mar/ola.txt", "azul"),
            member("notas.txt", "una"),
            // Here they are the same.
            member("Notas.TXT", "otra"),
            member(".oculto", ""),
            member(".oculto", "x"),
        ];
        let dir = Fixture::new();
        fs::write(dir.0.join("Viaje.zip"), zip::made::zip(&members, false)).unwrap();
        fs::create_dir(dir.0.join("viaje")).unwrap();
        let b = dir.browser();
        let op = b.extract(b.item(1).unwrap()).unwrap();
        let progress = CopyProgress::default();
        let staged = Cell::new(false);
        let permit = || {
            let all = names(&dir.0);
            staged.set(all.iter().any(|name| name.starts_with(STAGE)));
            assert!(!all.contains(&"Viaje (2)".into()));
            true
        };
        let done = b
            .location
            .change_with_progress(op.clone(), &permit, &progress)
            .unwrap();
        assert!(staged.get());
        assert_eq!(done.name, "Viaje (2)");
        assert!(done.undo.is_none() && done.stop.is_none());
        assert_eq!(progress.current(), CopyStage::Checking);
        assert_eq!(names(&dir.0), ["Viaje (2)", "Viaje.zip", "viaje"]);
        let folder = dir.0.join("Viaje (2)");
        let expected = [
            ".oculto",
            ".oculto (2)",
            "Fotos",
            "Notas (2).TXT",
            "notas.txt",
        ];
        assert_eq!(names(&folder), expected);
        assert!(folder.join("Fotos/Vacía").is_dir());
        for (name, content) in [
            (".oculto", ""),
            (".oculto (2)", "x"),
            ("Fotos/Mar/ola.txt", "azul"),
            ("notas.txt", "una"),
            ("Notas (2).TXT", "otra"),
        ] {
            let path = folder.join(name);
            assert_eq!(fs::read_to_string(&path).unwrap(), content);
            assert_eq!(
                fs::metadata(&path).unwrap().modified().ok(),
                super::super::moment([2024, 12, 31, 23, 59, 58])
            );
        }
        // The name was free when it was offered.
        assert_eq!(b.location.apply(op, &|| true), Err(CONFLICT));
        assert_eq!(names(&folder), expected);
    }

    #[test]
    fn a_folder_with_the_name_of_the_zip_does_not_go_inside_another() {
        for (members, expected) in [
            (["viaje/", "Viaje/Mar/a"], "Mar/a"),
            (["./", "Viaje/Mar/a"], "Mar/a"),
            (["Otro/", "Otro/Mar/a"], "Otro/Mar/a"),
            (["b", "Viaje/a"], "Viaje/a"),
            // A file is not a folder.
            (["Viaje", "viaje"], "Viaje"),
        ] {
            let members = members.map(|name| member(name, ""));
            let (dir, _, _) = zipped(&zip::made::zip(&members, false));
            // Whatever the name of its own that it gets.
            for name in ["Viaje", "Viaje (2)"] {
                let b = dir.browser();
                let op = b.extract(b.item(b.count() - 1).unwrap()).unwrap();
                assert_eq!(b.location.apply(op, &|| true).unwrap(), name);
                assert!(dir.0.join(name).join(expected).is_file(), "{expected}");
            }
        }
    }

    #[test]
    fn a_zip_that_cannot_come_out_is_known_before_writing_anything() {
        let good = zip::made::zip(&[member("a", "x")], false);
        let one = |change: fn(&mut zip::made::Member)| {
            let mut made = member("b", "x");
            change(&mut made);
            zip::made::zip(&[member("a", "x"), made], true)
        };
        for (bytes, why) in [
            (one(|made| made.flags = 1), PROTECTED),
            (one(|made| made.method = 14), FOREIGN),
            (one(|made| made.size = u64::MAX), FULL),
            (one(|made| made.name = b"a/".repeat(9999)), TOO_DEEP),
            (zip::made::zip(&[], false), EMPTY),
            (zip::made::zip(&[member("__MACOSX/a", "x")], false), EMPTY),
            (zip::made::zip(&[member("./", "")], false), EMPTY),
            (good[..good.len() - 1].into(), BROKEN),
        ] {
            let (dir, folder, op) = zipped(&bytes);
            let writing = || assert_eq!(names(&dir.0), ["Viaje.zip"]);
            let permit = || {
                writing();
                true
            };
            assert_eq!(folder.apply(op, &permit), Err(why));
            writing();
        }
        let (dir, folder, op) = zipped(&good);
        assert_eq!(folder.apply(op, &|| false), Err(CANCELLED));
        assert_eq!(names(&dir.0), ["Viaje.zip"]);
        assert!(pretend::BIN.take().is_empty());
    }

    #[test]
    fn all_that_a_zip_brings_has_to_fit_with_its_folders() {
        let deep = "a/".repeat(100);
        // The folders once, one of them empty, and what each file takes up.
        let members = [
            member(format!("{deep}one"), "x"),
            member(format!("{deep}none"), ""),
            member(format!("{deep}more"), "x".repeat(4097)),
            member(format!("{deep}empty/"), ""),
        ];
        let bytes = zip::made::zip(&members, false);
        let (dir, _, _) = zipped(&bytes);
        let taken = (100 + 1 + 1 + 2) * 4096;
        // Windows needs some for itself, but only in its own disk.
        for (b, own) in [(dir.browser(), 256 << 20), (dir.drive(b'E', false), 0)] {
            for (free, largest, why) in [
                (taken + own - 1, 4097, Some(FULL)),
                (taken + own, 4096, Some(LARGE)),
                (taken + own, 4097, None),
            ] {
                ROOM.set(Some(Room {
                    free,
                    largest,
                    cluster: 4096,
                }));
                let op = b.extract(b.item(0).unwrap()).unwrap();
                assert_eq!(b.location.apply(op, &|| true).err(), why);
                assert_eq!(names(&dir.0).len(), 1 + usize::from(why.is_none()));
            }
            fs::remove_dir_all(dir.0.join("Viaje")).unwrap();
        }
    }

    #[test]
    fn what_came_out_of_a_damaged_or_cancelled_zip_goes_to_the_bin() {
        let mut bad = member("Fotos/b", "damaged");
        bad.crc ^= 1;
        let damaged = [member("Fotos/a", "good"), bad, member("c", "never")];
        // It is asked before each one and within each one: the second is full of
        // zeros, 258 at a time.
        let many: Vec<_> = (0..5000).map(|n| member(format!("{n}"), "")).collect();
        let round = [5, 163, 96, 20, 140, 130, 81, 48, 10, 70, 193, 40, 24];
        let mut long = member("0", [&[99, 24][..], &round.repeat(130_000)].concat());
        (long.method, long.size) = (8, 1 << 28);
        let file_and_folder = [member("a", "x"), member("a/b", "")];
        for (members, stop, why) in [
            (&damaged[..], false, BROKEN_OFF),
            (&many, true, CANCELLED_OFF),
            (&[long], true, CANCELLED),
            (&file_and_folder, false, HALTED_OFF),
        ] {
            let (dir, folder, op) = zipped(&zip::made::zip(members, false));
            let written = || {
                let mut all = names(&dir.0).into_iter();
                all.find(|name| name.starts_with(STAGE))
                    .is_some_and(|stage| !names(&dir.0.join(stage)).is_empty())
            };
            let progress = CopyProgress::default();
            let permit = || !(stop && written());
            let done = folder.change_with_progress(op, &permit, &progress);
            assert_eq!(done.unwrap_err(), why);
            assert_eq!(names(&dir.0), ["Viaje.zip"]);
            if why == CANCELLED {
                // Stopped within the very first file. Nothing complete yet.
                assert!(pretend::BIN.with_borrow(Vec::is_empty));
                continue;
            }
            let bin = pretend::BIN.with_borrow(|all| all[0].clone());
            if stop {
                assert!(names(&bin).len() < many.len());
                assert_eq!(fs::metadata(bin.join("0")).unwrap().len(), 0);
            } else if why == HALTED_OFF {
                assert_eq!(names(&bin), ["a"]);
            } else {
                assert_eq!(names(&bin), ["Fotos"]);
                assert_eq!(fs::read(bin.join("Fotos/a")).unwrap(), b"good");
                // It had written 11 of the 16.
                assert_eq!(progress.current(), CopyStage::Copying(68));
            }
        }
    }

    #[test]
    fn cancelling_inside_a_zip_member_keeps_only_the_finished_files() {
        let bytes = zip::made::zip(
            &[
                member("ready.txt", "keep"),
                member("unfinished.txt", "x".repeat(1 << 20)),
                member("later.txt", "later"),
            ],
            false,
        );
        for removable in [false, true] {
            let (dir, _, _) = zipped(&bytes);
            let browser = dir.drive(b'E', removable);
            let op = browser.extract(browser.item(0).unwrap()).unwrap();
            let progress = CopyProgress::default();
            let permit = || !matches!(progress.current(), CopyStage::Copying(1..));
            let done = browser
                .location
                .change_with_progress(op, &permit, &progress);
            let why = if removable { UNFINISHED } else { CANCELLED_OFF };
            assert_eq!(done.unwrap_err(), why);
            assert_eq!(fs::read(dir.0.join("Viaje.zip")).unwrap(), bytes);
            assert!(!dir.0.join("Viaje").exists());
            let recovered = if removable {
                let name = names(&dir.0)
                    .into_iter()
                    .find(|n| n.starts_with(STAGE))
                    .unwrap();
                dir.0.join(name)
            } else {
                pretend::BIN.with_borrow(|all| all[0].clone())
            };
            assert_eq!(names(&recovered), ["ready.txt"]);
            assert_eq!(fs::read(recovered.join("ready.txt")).unwrap(), b"keep");
        }
    }

    #[test]
    fn cancelling_a_zip_member_cannot_discard_a_replacement() {
        let (dir, folder, op) = zipped(&zip::made::zip(&[member("a", "x")], false));
        let stage = || names(&dir.0).into_iter().find(|n| n.starts_with(STAGE));
        let attempted = Cell::new(false);
        let permit = || {
            let Some(name) = stage() else { return true };
            let output = dir.0.join(name).join("a");
            if !output.exists() {
                return true;
            }
            attempted.set(true);
            let replaced = fs::rename(&output, dir.0.join("old"));
            if cfg!(windows) {
                assert!(replaced.is_err());
            } else {
                replaced.unwrap();
                fs::write(&output, "somebody else").unwrap();
            }
            false
        };
        let result = folder.apply(op, &permit);
        assert!(attempted.get());
        if cfg!(windows) {
            assert_eq!(result, Err(CANCELLED));
            assert_eq!(names(&dir.0), ["Viaje.zip"]);
        } else {
            assert_eq!(result, Err(UNFINISHED));
            let path = dir.0.join(stage().unwrap()).join("a");
            assert_eq!(fs::read(path).unwrap(), b"somebody else");
        }
        assert!(pretend::BIN.with_borrow(Vec::is_empty));
    }

    #[test]
    fn cancelling_while_checking_a_zip_index_creates_nothing() {
        let (dir, folder, op) = zipped(&zip::made::zip(&[member("a", "x")], false));
        let progress = CopyProgress::default();
        let permit = || {
            assert_eq!(names(&dir.0), ["Viaje.zip"]);
            false
        };
        let done = folder.change_checked(op, &|| true, &permit, &progress);
        assert_eq!(done.unwrap_err(), CANCELLED);
        assert_eq!(progress.current(), CopyStage::Preparing);
        assert!(pretend::BIN.with_borrow(Vec::is_empty));
    }

    #[test]
    fn a_whole_extraction_can_still_be_cancelled() {
        let (dir, folder, op) = zipped(&zip::made::zip(&[member("a", "x")], false));
        let progress = CopyProgress::default();
        let permit = || progress.current() != CopyStage::Checking;
        let done = folder.change_with_progress(op, &permit, &progress);
        assert_eq!(done.unwrap_err(), CANCELLED_OFF);
        assert_eq!(names(&dir.0), ["Viaje.zip"]);
        assert_eq!(
            names(&pretend::BIN.with_borrow(|all| all[0].clone())),
            ["a"]
        );
    }

    #[test]
    fn what_comes_out_halfway_goes_to_the_bin_of_its_drive_or_stays() {
        let mut bad = member("Fotos/b", "damaged");
        bad.crc ^= 1;
        let damaged = zip::made::zip(&[member("Fotos/a", "good"), bad], false);
        for (removable, why) in [(true, UNFINISHED), (false, BROKEN_OFF)] {
            let (dir, _, _) = zipped(&damaged);
            let b = dir.drive(b'E', removable);
            let op = b.extract(b.item(0).unwrap()).unwrap();
            let start = Instant::now();
            assert_eq!(b.location.apply(op, &|| true), Err(why));
            // It is not asked again and again for what is not there.
            assert!(start.elapsed() < Duration::from_secs(1));
            let left = names(&dir.0);
            assert_eq!(left.len(), 1 + usize::from(removable), "{left:?}");
            if removable {
                assert!(left[0].starts_with(STAGE));
                assert_eq!(names(&dir.0.join(&left[0]).join("Fotos")), ["a", "b"]);
            }
        }
    }

    #[test]
    fn a_whole_extraction_that_loses_its_name_stays_where_it_is() {
        let (dir, folder, op) = zipped(&zip::made::zip(&[member("a", "x")], false));
        let stage = || names(&dir.0).into_iter().find(|n| n.starts_with(STAGE));
        // Another takes it when there is nothing left to write.
        let permit = || {
            if stage().is_some_and(|name| dir.0.join(name).join("a").exists()) {
                let _ = fs::create_dir(dir.0.join("Viaje"));
            }
            true
        };
        assert_eq!(folder.apply(op, &permit), Err(UNFINISHED));
        assert_eq!(
            fs::read(dir.0.join(stage().unwrap()).join("a")).unwrap(),
            b"x"
        );
        assert!(names(&dir.0.join("Viaje")).is_empty());
        assert!(pretend::BIN.take().is_empty());
    }

    #[test]
    fn what_an_antivirus_holds_for_a_moment_is_tried_again() {
        let tries = Cell::new(0);
        let work = || tries.replace(tries.get() + 1) == 1;
        assert!(insist(&|| true, &work).is_some());
        assert_eq!(tries.get(), 2);
        assert!(insist(&|| false, &work).is_none());
        assert_eq!(tries.get(), 2);
    }

    #[test]
    fn only_a_zip_offers_to_come_out_and_with_a_free_name() {
        let dir = Fixture::new();
        // As it is: the short way to CON.x.zip leads to the console.
        let whole = fs::canonicalize(&dir.0).unwrap();
        for (name, expected) in [
            ("Viaje.zip", Some("Viaje (3)")),
            ("a.b.ZIP", Some("a.b")),
            ("fin .zip", Some("fin")),
            (".zip", None),
            ("CON.x.zip", None),
            ("zip", None),
            ("a.zip.exe", None),
            ("a.7z", None),
        ] {
            fs::write(whole.join(name), []).unwrap();
            for taken in ["VIAJE", "viaje (2)", "carpeta.zip"] {
                let _ = fs::create_dir(dir.0.join(taken));
            }
            let b = dir.browser();
            let at = (0..b.count()).find(|i| b.at(*i).unwrap().label() == name);
            let Some(item) = at.and_then(|at| b.item(at)) else {
                assert_eq!(expected, None);
                continue;
            };
            let to = b.extract(item).map(|op| match op {
                Operation::Extract(item, n) => item.folder_name(n).unwrap(),
                _ => unreachable!(),
            });
            assert_eq!(to.as_deref(), expected, "{name}");
        }
        let b = dir.browser();
        let folder = b.item(0).unwrap();
        assert_eq!(folder.label(), "carpeta.zip");
        assert!(folder.is_dir() && b.extract(folder).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn not_even_what_fails_halfway_loses_that_it_is_from_the_internet() {
        let mut lie = member("instalar.exe", "MZ");
        lie.crc ^= 1;
        let (dir, _, _) = zipped(&zip::made::zip(&[lie], false));
        let stream = dir.0.join("Viaje.zip:Zone.Identifier");
        fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let b = dir.browser();
        let op = b.extract(b.item(0).unwrap()).unwrap();
        assert_eq!(b.location.apply(op, &|| true), Err(BROKEN_OFF));
        let path = pretend::BIN.with_borrow(|all| all[0].join("instalar.exe"));
        assert_eq!(fs::read(&path).unwrap(), b"MZ");
        assert_eq!(os::zone(&path).unwrap(), Some(3));
    }

    #[cfg(windows)]
    #[test]
    fn what_a_zip_from_the_internet_brings_is_from_there_too() {
        let members = [member("Juego/instalar.exe", "MZ"), member("a", "")];
        for (note, zone) in [
            ("", None),
            ("[ZoneTransfer]\r\nZoneId=1\r\n", None),
            (
                "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://a/\r\n",
                Some(3),
            ),
        ] {
            let (dir, _, _) = zipped(&zip::made::zip(&members, false));
            let stream = dir.0.join("Viaje.zip:Zone.Identifier");
            if !note.is_empty() {
                fs::write(stream, note).unwrap();
            }
            // It changes its date, so this is another item.
            let b = dir.browser();
            let op = b.extract(b.item(0).unwrap()).unwrap();
            b.location.apply(op, &|| true).unwrap();
            for name in ["Viaje/Juego/instalar.exe", "Viaje/a"] {
                let path = dir.0.join(name);
                assert_eq!(os::zone(&path).unwrap(), zone);
                assert_eq!(
                    fs::metadata(&path).unwrap().modified().ok(),
                    super::super::moment([2024, 12, 31, 23, 59, 58])
                );
            }
        }
    }

    /// Files «0»… in «A», each full of its number, all marked, and «B» to go to.
    fn marked(n: u8) -> (Fixture, Browser, Location) {
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("A")).unwrap();
        fs::create_dir(dir.0.join("B")).unwrap();
        for i in 0..n {
            fs::write(dir.0.join(format!("A/{i}")), [i; 32]).unwrap();
        }
        let mut dest = dir.browser();
        assert!(dest.enter(1));
        let mut b = dir.browser();
        assert!(b.enter(0));
        refresh(&mut b);
        assert!(b.select());
        b.mark_all();
        (dir, b, dest.location)
    }

    fn batch(b: &Browser, kind: fn(Item) -> Operation) -> Operation {
        Operation::batch(b.marked_items().into_iter().map(kind).collect()).unwrap()
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn intact(folder: &Path, n: u8) {
        for i in 0..n {
            assert_eq!(fs::read(folder.join(i.to_string())).unwrap(), [i; 32]);
        }
    }

    #[test]
    fn one_taken_name_leaves_the_whole_batch_untouched() {
        for kind in [Operation::Copy, Operation::Move] {
            let (dir, b, dest) = marked(3);
            fs::write(dir.0.join("B/2"), b"mine").unwrap();
            let change = dest.change(batch(&b, kind), &|| true).unwrap();
            let stop = change.stop.unwrap();
            assert_eq!(stop.done, 0);
            assert!(stop.notice.starts_with("No se "));
            assert!(stop.notice.ends_with(&format!(" nada. «2»: {CONFLICT}")));
            assert!(change.undo.is_none());
            assert_eq!(names(&dir.0.join("B")), ["2"]);
            assert_eq!(names(&dir.0.join("A")), ["0", "1", "2"]);
        }
    }

    #[test]
    fn a_folder_never_goes_inside_itself_nor_takes_the_rest_with_it() {
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("A")).unwrap();
        fs::write(dir.0.join("first"), b"x").unwrap();
        let mut b = dir.browser();
        assert!(b.select());
        b.mark_all();
        let mut inside = dir.browser();
        assert!(inside.enter(0));
        for (kind, why) in [
            (Operation::Copy as fn(Item) -> Operation, NESTED),
            (Operation::Move, NESTED_MOVE),
        ] {
            let change = inside.location.change(batch(&b, kind), &|| true).unwrap();
            let notice = change.stop.unwrap().notice;
            assert!(notice.ends_with(&format!(" nada. «A»: {why}")));
            assert!(names(&dir.0.join("A")).is_empty());
        }
    }

    #[test]
    fn a_failure_halfway_counts_what_was_done_and_that_much_can_be_undone() {
        let (dir, b, dest) = marked(4);
        let progress = CopyProgress::default();
        // The name is taken after everything was checked.
        let change = dest
            .change_with_progress(
                batch(&b, Operation::Move),
                &|| {
                    if progress.at() == 2 {
                        let _ = fs::write(dir.0.join("B/2"), b"mine");
                    }
                    true
                },
                &progress,
            )
            .unwrap();
        let stop = change.stop.unwrap();
        assert_eq!(stop.done, 2);
        assert_eq!(stop.notice, format!("Se movieron 2 de 4. «2»: {CONFLICT}"));
        assert_eq!(names(&dir.0.join("A")), ["2", "3"]);
        let ticket = change.undo.unwrap();
        assert_eq!(ticket.count(), 2);
        let back = dest.change(Operation::Undo(ticket), &|| true).unwrap();
        assert!(back.stop.is_none() && back.undo.is_none());
        assert_eq!(names(&dir.0.join("B")), ["2"]);
        intact(&dir.0.join("A"), 4);
    }

    #[test]
    fn after_a_batch_stops_halfway_what_was_done_is_offered_back() {
        use crate::{panel::Page, tasks::Command, ui::State};
        for kind in [Operation::Move, Operation::Trash] {
            let (_dir, b, dest) = marked(3);
            let op = batch(&b, kind);
            let trash = matches!(op.kind(), Operation::Trash(_));
            let at = if trash { b.location.clone() } else { dest };
            let change = at.change(op.clone(), &|| true).unwrap();
            let mut s = State::default();
            s.nav.push(Page::Files);
            s.files = b;
            s.files.location = at;
            s.files.end_selection();
            if !trash {
                s.work.transfer = Some(op.clone());
            }
            s.keep_partial(&op, change.undo, 2);
            assert!(s.work.transfer.is_none());
            let menu = s.file_actions(None).unwrap();
            assert!(menu.entries.contains(&Command::Undo), "{:?}", menu.entries);
        }
    }

    #[test]
    fn undoing_gets_as_long_per_item_as_recycling() {
        use crate::panel::Deadline;
        let (_dir, b, dest) = marked(2);
        let op = batch(&b, Operation::Move);
        assert_eq!(op.time_limit(), Deadline::TIMEOUT_MS);
        assert_eq!(batch(&b, Operation::Trash).time_limit(), Deadline::TRASH_MS);
        let ticket = dest.change(op, &|| true).unwrap().undo.unwrap();
        assert_eq!(Operation::Undo(ticket).time_limit(), Deadline::TRASH_MS);
    }

    #[test]
    fn a_stopped_batch_agrees_in_number() {
        let say =
            |done, why, cancelled| Stop::new(MOVED, done, 4, "1".into(), why, cancelled).notice;
        assert_eq!(
            say(1, CONFLICT, false),
            format!("Se movió 1 de 4. «1»: {CONFLICT}")
        );
        assert_eq!(
            say(0, CONFLICT, false),
            format!("No se movió nada. «1»: {CONFLICT}")
        );
        assert_eq!(say(0, CANCELLED, true), "Cancelado. No se movió nada.");
        assert_eq!(say(1, CANCELLED, true), "Cancelado. Se movió 1 de 4.");
        let many = Stop::new(COPIED, 1234, 20_000, "1".into(), FULL, false);
        assert_eq!(
            many.notice,
            format!("Se copiaron 1.234 de 20.000. «1»: {FULL}")
        );
        // Nobody knows about that one, so it is never told that nothing moved.
        for cancelled in [false, true] {
            let unsure = format!("«1»: {UNCONFIRMED}");
            assert_eq!(say(0, UNCONFIRMED, cancelled), unsure);
            assert_eq!(
                say(1, UNCONFIRMED, cancelled),
                format!("Se movió 1 de 4. {unsure}")
            );
        }
    }

    #[test]
    fn a_batch_is_undone_from_the_last_and_stops_where_it_cannot() {
        for kind in [Operation::Move, Operation::Trash] {
            let (dir, b, dest) = marked(3);
            let trash = matches!(kind(b.marked_items()[0].clone()), Operation::Trash(_));
            let at = if trash { &b.location } else { &dest };
            let change = at.change(batch(&b, kind), &|| true).unwrap();
            assert!(change.stop.is_none());
            assert!(names(&dir.0.join("A")).is_empty());
            let ticket = change.undo.unwrap();
            assert_eq!(ticket.description().0, "0, 1 y 2");
            // «1» is taken: «2» comes back, «1» and «0» wait.
            fs::write(dir.0.join("A/1"), b"mine").unwrap();
            let half = at.change(Operation::Undo(ticket), &|| true).unwrap();
            let stop = half.stop.unwrap();
            assert_eq!(stop.done, 1);
            assert_eq!(stop.notice, format!("Se deshizo 1 de 3. «1»: {CONFLICT}"));
            assert_eq!(names(&dir.0.join("A")), ["1", "2"]);
            let left = half.undo.unwrap();
            assert_eq!(left.count(), 2);
            fs::remove_file(dir.0.join("A/1")).unwrap();
            let rest = at.change(Operation::Undo(left), &|| true).unwrap();
            assert!(rest.stop.is_none() && rest.undo.is_none());
            intact(&dir.0.join("A"), 3);
        }
    }

    #[test]
    fn cancelling_a_batch_keeps_the_finished_copies_and_no_half_of_one() {
        let (dir, b, dest) = marked(4);
        let progress = CopyProgress::default();
        let change = dest
            .change_with_progress(
                batch(&b, Operation::Copy),
                &|| progress.at() < 2 || unfinished(&dir).is_none(),
                &progress,
            )
            .unwrap();
        let stop = change.stop.unwrap();
        assert_eq!(stop.done, 2);
        assert_eq!(stop.notice, "Cancelado. Se copiaron 2 de 4.");
        assert_eq!(names(&dir.0.join("B")), ["0", "1"]);
        intact(&dir.0.join("B"), 2);
        intact(&dir.0.join("A"), 4);
        assert!(change.undo.is_none());
    }

    #[test]
    fn one_percentage_for_a_batch_never_goes_back_nor_ends_early() {
        let (dir, _, dest) = marked(3);
        fs::create_dir(dir.0.join("A/more")).unwrap();
        fs::write(dir.0.join("A/more/x"), [1; 32]).unwrap();
        let mut b = dir.browser();
        assert!(b.enter(0));
        refresh(&mut b);
        assert!(b.select());
        b.mark_all();
        let ticks = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&ticks);
        let progress = CopyProgress::ticking(move || {
            seen.fetch_add(1, Ordering::Relaxed);
        });
        let shown = Cell::new((0, 0));
        let change = dest
            .change_with_progress(
                batch(&b, Operation::Copy),
                &|| {
                    let (most, at) = shown.get();
                    let now = progress.current().percent();
                    let preparing = progress.current() == CopyStage::Preparing;
                    assert!(preparing || now >= most, "{now} after {most}");
                    assert!(now < 100 && progress.at() >= at);
                    shown.set((now.max(most), progress.at()));
                    true
                },
                &progress,
            )
            .unwrap();
        assert!(change.stop.is_none());
        assert_eq!(shown.get().1, 3);
        assert!(shown.get().0 >= 75);
        // Its time limit starts again with every item.
        assert!(ticks.load(Ordering::Relaxed) >= 8);
    }

    #[test]
    fn a_batch_of_one_is_the_single_operation() {
        let (_dir, mut b, _) = marked(2);
        assert!(b.toggle_mark(1));
        let one = batch(&b, Operation::Trash);
        assert!(matches!(&one, Operation::Trash(item) if item.label() == "0"));
        let change = b.location.change(one, &|| true).unwrap();
        assert!(change.stop.is_none());
        assert_eq!(change.undo.unwrap().count(), 1);
        assert!(Operation::batch(Vec::new()).is_none());
    }

    #[test]
    fn marks_follow_the_items_through_order_search_and_rereads() {
        let (dir, mut b, _) = marked(3);
        b.end_selection();
        assert!(!b.toggle_mark(0) && b.select() && b.toggle_mark(2));
        fs::write(dir.0.join("A/big"), [0; 99]).unwrap();
        b.pending();
        refresh(&mut b);
        let marked = |b: &Browser| {
            let names = b.marked_items().iter().map(Item::label).collect::<Vec<_>>();
            assert_eq!(names.len(), b.mark_count());
            names
        };
        assert_eq!(marked(&b), ["2"]);
        b.cycle_sort(0);
        b.cycle_sort(0);
        assert_eq!(marked(&b), ["2"]);
        // With a search, «all» is what it finds, on top of what was marked.
        b.filter("big", 0);
        b.mark_all();
        b.filter("", 0);
        assert_eq!(marked(&b), ["big", "2"]);
        // Changed or gone, and no longer marked.
        fs::write(dir.0.join("A/2"), b"longer than before, so another").unwrap();
        fs::remove_file(dir.0.join("A/big")).unwrap();
        b.pending();
        refresh(&mut b);
        assert!(b.selecting() && marked(&b).is_empty());
        b.mark_all();
        assert_eq!(b.mark_count(), 3);
        // Another folder forgets them. Another tab does not have them.
        b.up().unwrap();
        assert!(!b.selecting());
        refresh(&mut b);
        assert!(b.select() && b.toggle_mark(0) && b.enter(0));
        assert!(!b.selecting());
        refresh(&mut b);
        assert!(b.select());
        let mut tabs = crate::files::Tabs::default();
        tabs.switch(&mut b, 0).unwrap();
        assert!(!b.selecting());
        tabs.switch(&mut b, 0).unwrap();
        refresh(&mut b);
        assert!(b.selecting());
        b.finish(None, None);
        assert!(!b.selecting());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "uses the Recycle Bin of the current user"]
    fn native_bin_takes_a_batch_and_gives_it_back_from_the_last() {
        REAL_BIN.set(true);
        let (dir, b, _) = marked(3);
        let change = b
            .location
            .change(batch(&b, Operation::Trash), &|| true)
            .unwrap();
        assert!(change.stop.is_none() && names(&dir.0.join("A")).is_empty());
        let back = b
            .location
            .change(Operation::Undo(change.undo.unwrap()), &|| true)
            .unwrap();
        assert!(back.stop.is_none());
        intact(&dir.0.join("A"), 3);
        REAL_BIN.set(false);
    }

    #[test]
    fn copy_accepts_an_empty_folder() {
        let (dir, source, dest) = folder_pair();
        dest.apply(Operation::Copy(source), &|| true).unwrap();
        assert!(dir.0.join("A").is_dir());
        assert!(dir.0.join("B/A").is_dir());
        assert!(unfinished(&dir).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn publishing_a_child_never_requires_unpinning_its_parent() {
        let (dir, _, _) = folder_pair();
        let parent = dir.0.join("B");
        let stage = parent.join("in progress");
        let target = parent.join("finished");
        let guard = os::pin_directory(&parent).unwrap();
        fs::create_dir(&stage).unwrap();
        let output = os::source(&stage, true).unwrap();
        assert!(fs::rename(&parent, dir.0.join("moved")).is_err());
        os::rename(&output, &stage, &target).unwrap();
        drop(output);
        assert!(target.is_dir());
        assert!(fs::rename(&parent, dir.0.join("moved")).is_err());
        drop(guard);
        fs::rename(&parent, dir.0.join("moved")).unwrap();
    }

    #[test]
    fn preflight_checks_the_destination_identity_even_under_another_root() {
        let (dir, source, _) = folder_pair();
        fs::create_dir(dir.0.join("A/Sub")).unwrap();
        let mut alias = dir.browser().location;
        // Distinct lexical roots resolving to the very same directory.
        alias.root = Some(dir.0.join("B/../A/Sub"));
        // This fixture represents entering a new root, not reusing the
        // stale ticket for the previously displayed directory.
        alias.root_id = Default::default();
        assert_eq!(alias.apply(Operation::Copy(source), &|| true), Err(NESTED));
        assert_eq!(fs::read_dir(dir.0.join("A/Sub")).unwrap().count(), 0);
    }

    #[test]
    fn no_partial_listing_or_unsupported_name_becomes_a_copy() {
        let (dir, source, dest) = folder_pair();
        fs::create_dir(dir.0.join("A/Sub")).unwrap();
        fs::write(dir.0.join("A/Sub/file"), b"data").unwrap();
        let root = dir.0.join("A");
        let file = os::source(&root, false).unwrap();
        let other = os::source(&dir.0.join("B"), false).unwrap();
        let id = os::identity(&other).unwrap();
        let inspect =
            |depth, mut budget| Tree::inspect(&root, &file, id, depth, &mut budget, &|| true).err();
        assert_eq!(inspect(1, 1), Some(TOO_MANY));
        assert_eq!(inspect(super::super::DEPTH - 1, 2), Some(TOO_DEEP));
        assert_eq!(inspect(1, 2), None);
        fs::write(dir.0.join("A/Sub/.private"), b"skip").unwrap();
        assert_eq!(dest.apply(Operation::Copy(source), &|| true), Err(OMITTED));
        assert_eq!(fs::read_dir(dir.0.join("B")).unwrap().count(), 0);
    }

    #[test]
    fn hard_links_cannot_smuggle_another_file_into_a_folder_copy() {
        let (dir, source, dest) = folder_pair();
        let outside = dir.0.join("other.txt");
        fs::write(&outside, b"private").unwrap();
        fs::hard_link(&outside, dir.0.join("A/link.txt")).unwrap();
        assert_eq!(dest.apply(Operation::Copy(source), &|| true), Err(OMITTED));
        assert_eq!(fs::read(outside).unwrap(), b"private");
        assert_eq!(fs::read_dir(dir.0.join("B")).unwrap().count(), 0);
    }

    #[test]
    fn cancelled_folders_are_never_published_or_recursively_removed() {
        let (dir, source, dest) = folder_pair();
        fs::write(dir.0.join("A/item"), b"safe").unwrap();
        let op = Operation::Copy(source);
        let calls = Cell::new(0);
        assert_eq!(
            dest.apply(op.clone(), &|| {
                calls.set(calls.get() + 1);
                calls.get() < 3
            }),
            Err(CANCELLED)
        );
        assert!(unfinished(&dir).is_none());
        let cancel = || {
            if let Some(stage) = unfinished(&dir) {
                fs::write(stage.join("unrelated"), b"keep").unwrap();
                return false;
            }
            true
        };
        assert_eq!(dest.apply(op, &cancel), Err(INCOMPLETE));
        assert_eq!(
            fs::read(unfinished(&dir).unwrap().join("unrelated")).unwrap(),
            b"keep"
        );
        assert_eq!(fs::read(dir.0.join("A/item")).unwrap(), b"safe");
        assert!(!dir.0.join("B/A").exists());
    }

    #[test]
    fn changes_during_transfer_do_not_publish_or_overwrite_a_folder() {
        for extra in ["A/new", "B/A/other", "stage"] {
            let (dir, source, dest) = folder_pair();
            fs::write(dir.0.join("A/item"), b"safe").unwrap();
            let changed = Cell::new(false);
            let inject = || {
                if let Some(stage) = unfinished(&dir)
                    && !changed.replace(true)
                {
                    if extra == "B/A/other" {
                        fs::create_dir(dir.0.join("B/A")).unwrap();
                    }
                    let path = if extra == "stage" {
                        stage.join("other")
                    } else {
                        dir.0.join(extra)
                    };
                    fs::write(path, b"preserve").unwrap();
                }
                true
            };
            assert_eq!(
                dest.apply(Operation::Copy(source), &inject),
                Err(INCOMPLETE)
            );
            let path = if extra == "stage" {
                unfinished(&dir).unwrap().join("other")
            } else {
                dir.0.join(extra)
            };
            assert_eq!(fs::read(path).unwrap(), b"preserve");
            assert!(!dir.0.join("B/A/item").exists());
            assert_eq!(fs::read(dir.0.join("A/item")).unwrap(), b"safe");
        }
    }

    #[cfg(unix)]
    #[test]
    fn folder_copy_rejects_source_links_and_replaced_staging_directories() {
        use std::os::unix::fs::symlink;
        let (dir, source, dest) = folder_pair();
        let op = Operation::Copy(source);
        symlink(dir.0.join("B"), dir.0.join("A/link")).unwrap();
        assert_eq!(dest.apply(op.clone(), &|| true), Err(OMITTED));
        assert!(unfinished(&dir).is_none());
        fs::remove_file(dir.0.join("A/link")).unwrap();
        fs::write(dir.0.join("A/file"), b"data").unwrap();
        fs::create_dir(dir.0.join("Other")).unwrap();
        let replace = || {
            if let Some(stage) = unfinished(&dir)
                && !stage.is_symlink()
            {
                fs::rename(&stage, dir.0.join("Old")).unwrap();
                symlink(dir.0.join("Other"), stage).unwrap();
            }
            true
        };
        assert_eq!(dest.apply(op, &replace), Err(INCOMPLETE));
        assert_eq!(fs::read_dir(dir.0.join("Other")).unwrap().count(), 0);
        assert!(!dir.0.join("B/A").exists());
    }

    #[test]
    fn conflicts_after_validation_never_replace_a_new_destination() {
        use Operation::*;
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("B")).unwrap();
        fs::write(dir.0.join("f.txt"), b"source").unwrap();
        let mut b = dir.browser();
        let source = b.item(1).unwrap();
        let dst = dir.0.join("B/f.txt");
        b.enter(0);
        for op in [Copy(source.clone()), Move(source.clone())] {
            let calls = Cell::new(0);
            let race = || {
                calls.set(calls.get() + 1);
                if calls.get() == 2 {
                    fs::write(&dst, b"other").unwrap();
                }
                true
            };
            assert!(b.location.apply(op, &race).is_err());
            assert_eq!(fs::read(&dst).unwrap(), b"other");
            assert_eq!(fs::read(dir.0.join("f.txt")).unwrap(), b"source");
            fs::remove_file(&dst).unwrap();
        }
    }

    #[test]
    fn cancelled_and_stale_operations_leave_the_source_intact() {
        use Operation::*;
        let dir = Fixture::new();
        let source = dir.0.join("big.txt");
        fs::write(&source, vec![42u8; 2 * 1024 * 1024]).unwrap();
        fs::create_dir(dir.0.join("B")).unwrap();
        let mut b = dir.browser();
        let picked = b.item(1).unwrap();
        assert!(
            b.location
                .apply(CreateFolder("../bad".into()), &|| true)
                .is_err()
        );
        assert_eq!(
            b.location.apply(CreateFolder("ok".into()), &|| false),
            Err(CANCELLED)
        );
        assert!(!dir.0.join("ok").exists());
        b.enter(0);
        let n = Cell::new(0);
        assert_eq!(
            b.location.apply(Copy(picked.clone()), &|| {
                n.set(n.get() + 1);
                n.get() <= 2
            }),
            Err(CANCELLED)
        );
        assert!(!dir.0.join("B/big.txt").exists());
        assert_eq!(fs::metadata(&source).unwrap().len(), 2 * 1024 * 1024);
        fs::write(&source, b"changed").unwrap();
        assert_eq!(b.location.apply(Move(picked), &|| true), Err(STALE));
        assert_eq!(fs::read(&source).unwrap(), b"changed");
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_redirect_a_saved_item_or_the_destination() {
        use std::os::unix::fs::symlink;
        let dir = Fixture::new();
        fs::create_dir(dir.0.join("folder")).unwrap();
        fs::write(dir.0.join("note.txt"), b"source").unwrap();
        let mut b = dir.browser();
        let item = b.item(1).unwrap();
        b.enter(0);
        let yes = || true;
        let source = dir.0.join("note.txt");
        let target = dir.0.join("folder/note.txt");
        symlink(dir.0.join("absent"), &target).unwrap();
        assert_eq!(
            b.location.apply(Operation::Copy(item.clone()), &yes),
            Err(CONFLICT)
        );
        assert!(!dir.0.join("absent").exists());
        fs::remove_file(&target).unwrap();
        fs::remove_file(&source).unwrap();
        symlink(dir.0.join("absent"), &source).unwrap();
        assert!(b.location.apply(Operation::Move(item), &yes).is_err());
        fs::remove_dir(dir.0.join("folder")).unwrap();
        symlink(&dir.0, dir.0.join("folder")).unwrap();
        assert!(
            b.location
                .apply(Operation::CreateFolder("out".into()), &yes)
                .is_err()
        );
        assert!(!dir.0.join("out").exists());
    }
}
