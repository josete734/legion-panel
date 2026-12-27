//! Operations on a selected item or the folder shown in the panel. None of the
//! public entry points accept a path or a command to execute.
use super::{Browser, Entry, Location};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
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
}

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
            let ty = self
                .entry
                .icon_type()
                .map_or_else(|| "Archivo".into(), |ext| ext.to_uppercase());
            format!("{} · {}", ty, self.entry.size())
        };
        let date =
            |time: Option<SystemTime>| time.and_then(super::utc_date).unwrap_or_else(|| "—".into());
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
        if !self.previewable() {
            return Preview::Info;
        }
        self.read_preview(permitted).unwrap_or(Preview::Unavailable)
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
    Move(Item),
}

impl Operation {
    pub fn copy_source(&self) -> Option<&Item> {
        match self {
            Self::Copy(item) | Self::Duplicate(item, _) => Some(item),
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

#[derive(Default)]
pub struct CopyProgress(std::sync::Mutex<CopyStage>);

impl CopyProgress {
    pub fn current(&self) -> CopyStage {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn publish(&self, next: CopyStage) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = next;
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
}

#[derive(Debug)]
pub struct Change {
    pub name: String,
    pub undo: Option<Box<Undo>>,
}

impl Undo {
    pub fn applies_to(&self, location: &Location) -> bool {
        let saved = &self.current.parent;
        !location.read_only()
            && saved.root == location.root
            && saved
                .stack
                .iter()
                .map(|(e, _)| &e.name)
                .eq(location.stack.iter().map(|(e, _)| &e.name))
    }

    pub fn description(&self) -> (String, String) {
        let to = if self.from_id == self.to_id {
            format!("Nombre anterior · {}", self.old_name)
        } else {
            format!("Devolver a · {}", self.previous.trail())
        };
        (self.current.label(), to)
    }

    fn perform(self, location: &Location, permitted: &dyn Fn() -> bool) -> CopyResult<Change> {
        if !self.applies_to(location) || self.previous.read_only() || !valid_name(&self.old_name) {
            return Err(STALE);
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
        Ok(Change {
            name: self.old_name,
            undo: None,
        })
    }
}

impl Browser {
    /// Suggest a sibling name from the full snapshot, never just the search
    /// results. The actual copy still requires an exclusive destination.
    pub fn duplicate(&self, item: Item) -> Option<Operation> {
        if self.read_only()
            || self.list.partial
            || self.loading
            || self.failed
            || self.home()
            || item.parent.read_only()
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
            if !names.contains(&item.duplicate_name(n)?.to_lowercase()) {
                return Some(Operation::Duplicate(item, n));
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
        Some(Item {
            parent: self.location.clone(),
            entry: self.at(i)?.clone(),
        })
    }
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
        || name.chars().any(|c| {
            c.is_control()
                || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                    | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}' | '\u{feff}')
        })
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
        let parent = &self.parent.stack;
        let path = &destination.location.stack;
        if path.len() < parent.len()
            || !parent
                .iter()
                .zip(path)
                .all(|((a, _), (b, _))| a.name == b.name)
        {
            return false;
        }
        path.len() == parent.len()
            || (self.is_dir() && path[parent.len()].0.name == self.entry.name)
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
    pub fn is_dir(&self) -> bool {
        self.entry.directory
    }
    pub fn can_open(&self) -> bool {
        let Some(name) = self.entry.name.to_str() else {
            return false;
        };
        if self.is_dir() || !valid_name(name) {
            return false;
        }
        let extension = Path::new(name)
            .extension()
            .unwrap_or_default()
            .to_ascii_lowercase();
        matches!(
            extension.to_str(),
            Some(
                "txt"
                    | "pdf"
                    | "png"
                    | "jpg"
                    | "jpeg"
                    | "heic"
                    | "gif"
                    | "webp"
                    | "mp3"
                    | "wav"
                    | "flac"
                    | "m4a"
                    | "mp4"
                    | "mkv"
                    | "webm"
                    | "mov"
            )
        )
    }
    /// Invoke only in response to an explicit Open confirmation. The argument
    /// is an ordinary local document, with a fixed verb and no parameters.
    #[cfg(windows)]
    pub fn open(&self, permitted: impl Fn() -> bool) -> bool {
        use std::ptr::{null, null_mut};
        use windows_sys::{
            Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
            core::w,
        };
        if !self.can_open() || !permitted() {
            return false;
        }
        let Some(_quiet) = super::media::Quiet::begin() else {
            return false;
        };
        let Ok((_parent, path, _file)) = self.locked(false) else {
            return false;
        };
        let Some(path) = self.parent.shell_path(path) else {
            return false;
        };
        let wide = os::wide(&path);
        if !permitted() {
            return false;
        }
        // SAFETY: the absolute path and verb are NUL-terminated, and the
        // directory chain and document are held against replacement here.
        unsafe {
            ShellExecuteW(
                null_mut(),
                w!("open"),
                wide.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            ) as isize
                > 32
        }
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
        let file = os::source(&path, moving).map_err(error)?;
        let m = file.metadata().map_err(error)?;
        if !super::ordinary(&m)
            || m.is_dir() != self.is_dir()
            || self.entry.created != m.created().ok()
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
const READ_ONLY: &str = "Unidad de solo lectura. Elige una de las seis carpetas de inicio.";
const VOLUME: &str = "Solo puedes mover dentro de la misma unidad.";
const TOO_DEEP: &str = "Se ha alcanzado la profundidad máxima.";
const TOO_MANY: &str = "Más de 2048 elementos. Copia por partes.";
const OMITTED: &str = "Hay elementos ocultos, enlaces o nombres no admitidos.";
const NESTED: &str = "No puedes copiar una carpeta dentro de sí misma.";
const INCOMPLETE: &str = "Copia sin terminar. Revisa «Copia incompleta» en el destino.";

fn error(e: io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::AlreadyExists => CONFLICT,
        io::ErrorKind::PermissionDenied => "Acceso denegado. Comprueba los permisos.",
        io::ErrorKind::NotFound => STALE,
        io::ErrorKind::StorageFull => "No hay espacio suficiente.",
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
        if !permitted() {
            return Err(CANCELLED);
        }
        if let Operation::Undo(ticket) = op {
            return ticket.perform(self, permitted);
        }
        if self.read_only()
            || matches!(&op, Operation::Move(item) | Operation::Rename(item, _) if item.parent.read_only())
        {
            return Err(READ_ONLY);
        }
        let dest = self.locked()?;
        let name = match &op {
            Operation::Undo(_) => unreachable!(),
            Operation::CreateFolder(s) | Operation::CreateText(s) | Operation::Rename(_, s) => {
                s.clone()
            }
            Operation::Copy(item) | Operation::Move(item) => item.label(),
            Operation::Duplicate(item, n) => item.duplicate_name(*n).ok_or(INVALID)?,
        };
        if !valid_name(&name) {
            return Err(INVALID);
        }
        let target = dest.path.join(&name);
        available(&target)?;
        let mut undo = None;
        let depth_limit = self.stack.len() >= super::DEPTH;
        match op {
            Operation::Undo(_) => unreachable!(),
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
            Operation::Copy(ref item) | Operation::Duplicate(ref item, _) => {
                let _quiet = super::media::Quiet::begin().ok_or(STALE)?;
                let (parent, source, file) = item.locked(false)?;
                if matches!(op, Operation::Duplicate(..))
                    && (item.parent.read_only() || parent.identity()? != dest.identity()?)
                {
                    return Err(STALE);
                }
                let still_here = || permitted() && item.parent.current();
                if !still_here() {
                    return Err(CANCELLED);
                }
                if item.is_dir() {
                    copy_folder(
                        &source,
                        &file,
                        &target,
                        self.stack.len(),
                        &still_here,
                        progress,
                    )?;
                } else {
                    Counter::new(u128::from(item.entry.bytes), progress).file(
                        item.entry.bytes,
                        &file,
                        &source,
                        &target,
                        &still_here,
                    )?;
                }
            }
            Operation::Rename(ref item, _) | Operation::Move(ref item) => {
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
                if item.is_dir() {
                    if depth_limit {
                        return Err(TOO_DEEP);
                    }
                    if dest.path.starts_with(&source) {
                        return Err("No puedes mover una carpeta dentro de sí misma.");
                    }
                }
                let mut entry = item.entry.clone();
                entry.name = name.as_str().into();
                let ticket = Undo {
                    current: Item {
                        parent: self.clone(),
                        entry,
                    },
                    previous: item.parent.clone(),
                    old_name: item.entry.name.to_str().ok_or(INVALID)?.to_owned(),
                    stamp: Stamp::read(&file)?,
                    from_id: parent.identity()?,
                    to_id: dest.identity()?,
                };
                if !permitted() {
                    return Err(CANCELLED);
                }
                os::rename(&file, &source, &target).map_err(error)?;
                undo = Some(Box::new(ticket));
            }
        }
        Ok(Change { name, undo })
    }
}

type Identity = (u64, u128);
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
                // Permission also scans running processes. Limit that cost
                // for read-only inspection, but check before every write.
                if (*remaining).is_multiple_of(32) && !permitted() {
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

    fn bytes(&self) -> u128 {
        self.stamp.file.map_or_else(
            || self.children.values().map(Tree::bytes).sum(),
            |(size, _)| u128::from(size),
        )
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

fn copy_folder(
    source: &Path,
    root: &fs::File,
    target: &Path,
    depth: usize,
    permitted: &dyn Fn() -> bool,
    progress: &CopyProgress,
) -> CopyResult<()> {
    let dest = target.parent().ok_or(INVALID)?;
    let directory = os::pin_directory(dest).map_err(error)?;
    let destination = Stamp::read(&directory)?.id;
    let inspect = |path: &Path, file: &fs::File| {
        let mut remaining = super::LIMIT;
        Tree::inspect(path, file, destination, depth, &mut remaining, permitted)
    };
    let plan = inspect(source, root)?;
    if !permitted() {
        return Err(CANCELLED);
    }
    // Create exclusively beside the final name. Never merge with an old
    // attempt, never recursively delete a tree someone else could have edited.
    let nonce = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| STALE)?;
    let stage = dest.join(format!("Copia incompleta - {:x}", nonce.as_nanos()));
    #[cfg(not(windows))]
    os::verify(dest, &directory)?;
    fs::create_dir(&stage).map_err(error)?;
    let output = os::source(&stage, true).map_err(|_| INCOMPLETE)?;
    let copy = || {
        let mut count = Counter::new(plan.bytes(), progress);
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
        // The entire folder becomes visible under its final name at once.
        os::rename(&output, &stage, target).map_err(error)
    };
    copy().map_err(|_| INCOMPLETE)
}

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
}

// Portable test host. The GUI is only built for Windows.
#[cfg(not(windows))]
mod os {
    use super::*;
    use std::io::{Read, Write};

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
        check_parents(path)?;
        if identity(&fs::File::open(path).map_err(error)?)? != identity(guard)? {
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
    use super::*;
    use std::{
        cell::Cell,
        sync::atomic::{AtomicUsize, Ordering},
    };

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
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn refresh(b: &mut Browser) {
        let listing = b.location.read(&|| true).unwrap();
        b.finish(Some(listing), None);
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

    #[test]
    fn previews_are_explicit_bounded_and_do_not_follow_changes() {
        let f = Fixture::new();
        let path = f.0.join("Note.MD");
        let body = format!("\u{feff}Árbol\r\n\tDos\u{202e}{}", "é".repeat(3000));
        fs::write(&path, &body).unwrap();
        let file = f.browser().item(0).unwrap();
        assert!(file.previewable());
        assert!(!file.can_open());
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
            assert!(matches!(
                item.preview(&|| panic!("must not schedule a read")),
                Preview::Info
            ));
            assert!(!item.details()[0].1.is_empty());
        }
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
    fn drive_views_cannot_be_write_targets_or_sources_of_moves() {
        let mut b = Browser::default();
        let mut document = b.list.entries.remove(0);
        document.name = "photo.jpg".into();
        document.directory = false;
        b.drives();
        let create = || Operation::CreateFolder("New".into());
        assert_eq!(b.location.apply(create(), &|| true), Err(READ_ONLY));
        b.finish(Some(super::super::Listing::sample_drives()), None);
        b.enter(1);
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
        assert_eq!(item.locked(false).err(), Some(STALE));
        assert_eq!(item.locked(true).err(), Some(READ_ONLY));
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
    fn opening_is_limited_to_documents_even_with_multiple_extensions() {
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
                matches!(item.label().as_str(), "nota.txt" | "a.PDF" | "prueba.heic")
            );
            #[cfg(windows)]
            assert!(!item.open(|| false));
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
