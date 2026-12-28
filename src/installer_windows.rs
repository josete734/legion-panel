//! The only writable roots are this account's local Programs folder and
//! the Programs folder of its Start menu. An active logon link is a veto.
//! All changes require a fresh snapshot after the user's decision.
use super::*;
use crate::{
    distribution::sha256,
    files,
    launch::{Folder, known_folder},
    maintenance::windows as local,
    rescue::{Desktop, windows as rescue},
    shell_policy::{self, Policy},
    startup,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    ptr::null,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
        Storage::FileSystem::*,
        System::Threading::CreateMutexW,
    },
    core::w,
};

const LINK: &str = "Legion Panel.lnk";
const MARK: &str = "Legion Panel · Abrir el panel";
const PANEL: &str = "legion-panel.exe";
const RECEIPT: &str = "instalacion.dat";
const SUBDIRS: [&str; 2] = ["licenses", "scripts"];
const LIMIT: usize = 1 << 20;
const LOCAL: &str =
    "Windows no pudo confirmar las carpetas locales de tu cuenta. Usa la edición portátil.";
const TAKEN: &str =
    "Hay otro acceso en Inicio o se ha modificado. Revísalo antes de continuar. No se sustituirá.";
const INVALID: &str = "La carpeta ya existe y su contenido no coincide con esta instalación. Consérvala y revisa sus archivos.";
const STALE: &str =
    "Cambió la instalación o la sesión. Cierra el instalador y vuelve a comprobarla.";
const LOGON: &str = "Desactiva primero el inicio automático en la copia que lo creó. Si Windows lo tiene detenido, revisa el acceso de la carpeta Inicio.";
const WRITE: &str = "Windows no pudo escribir y comprobar la copia. Revisa el espacio libre y los permisos de la carpeta.";
const CHANGE: &str = "Windows no pudo actualizar el acceso de Inicio. Vuelve a abrir el instalador para comprobarlo.";
const PARTIAL: &str =
    "Quedan archivos de esta versión. Conserva su carpeta y revísala antes de volver a instalar.";
const UNPUBLISHED: &str = "No se pudo completar la instalación. Revisa la carpeta .new en Programas. Se han conservado los archivos que no se pudieron verificar.";
pub const BLOCKED: &str = "Cierra Cometa y el panel. Ejecuta el instalador sin permisos de administrador, con el escritorio de Windows activo.";
type Result<T> = std::result::Result<T, &'static str>;
type Id = (u64, u128);

pub fn allowed() -> bool {
    rescue::permitted()
        && rescue::active_desktop()
        && shell_policy::configuration() == Policy::Default
        && rescue::inspect() == Desktop::Ready
}

struct Exclusive(HANDLE);
impl Exclusive {
    fn acquire() -> Result<Self> {
        // SAFETY: identical mutex name to the panel and practice. Keep the
        // new handle only while setup has sole use of the name.
        unsafe {
            let handle = CreateMutexW(null(), 0, w!(r"Local\LegionPanel.Instance.v1"));
            if handle.is_null() {
                return Err(BLOCKED);
            }
            let taken = GetLastError() == ERROR_ALREADY_EXISTS;
            let guard = Self(handle);
            if taken { Err(BLOCKED) } else { Ok(guard) }
        }
    }
}
impl Drop for Exclusive {
    fn drop(&mut self) {
        // SAFETY: guarded, owned non-null mutex handle.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn read(file: &File, limit: usize) -> Option<Vec<u8>> {
    let len = file.metadata().ok()?.len();
    if len == 0 || len > limit as u64 {
        return None;
    }
    local::allocation(file, len)?;
    let mut reader = file;
    reader.rewind().ok()?;
    let mut bytes = vec![0; len as usize];
    reader.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn absent(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}

fn stamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}-{}", std::process::id(), now.as_nanos())
}

fn directory(path: &Path, deleting: bool) -> Result<File> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY | if deleting { DELETE } else { 0 })
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| INVALID)?;
    let m = file.metadata().map_err(|_| INVALID)?;
    if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(INVALID);
    }
    if deleting {
        // NTFS directories have no unnamed $DATA. FileStreamInfo signals
        // the absence of all streams with ERROR_HANDLE_EOF, not success.
        let mut data = [0u64; 64];
        // SAFETY: the aligned output buffer is live through the bounded call.
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileStreamInfo,
                data.as_mut_ptr().cast(),
                size_of_val(&data) as u32,
            )
        } != 0
            || unsafe { GetLastError() } != windows_sys::Win32::Foundation::ERROR_HANDLE_EOF
        {
            return Err(INVALID);
        }
    }
    Ok(file)
}

fn new_file(path: &Path) -> Result<File> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| WRITE)
}

fn put(mut file: &File, bytes: &[u8]) -> Result<()> {
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| WRITE)?;
    if read(file, bytes.len()).as_deref() != Some(bytes) || files::identity(file).is_err() {
        return Err(WRITE);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Paths {
    disk: u8,
    programs: PathBuf,
    menu: PathBuf,
    startup: PathBuf,
}

impl Paths {
    fn discover() -> Result<Self> {
        Ok(Self {
            disk: local::system_disk().ok_or(LOCAL)?,
            programs: known_folder(Folder::UserPrograms).ok_or(LOCAL)?,
            menu: known_folder(Folder::StartMenuPrograms).ok_or(LOCAL)?,
            startup: known_folder(Folder::Startup).ok_or(LOCAL)?,
        })
    }

    fn folder(&self, number: &str) -> PathBuf {
        debug_assert!(version(number));
        self.programs.join(format!("Legion Panel {number}"))
    }

    fn panel(&self, number: &str) -> PathBuf {
        self.folder(number).join(PANEL)
    }

    fn check(&self) -> Result<Roots> {
        let pin = |p: &Path| local::pin(p, self.disk).ok_or(LOCAL);
        let (mut locks, menu) = pin(&self.menu)?;
        let (held, startup) = pin(&self.startup)?;
        locks.extend(held);
        let (held, parent) = pin(self.programs.parent().ok_or(LOCAL)?)?;
        locks.extend(held);
        let programs = if absent(&self.programs) {
            None
        } else {
            let (held, id) = pin(&self.programs)?;
            locks.extend(held);
            Some(id)
        };
        if menu == startup
            || programs == Some(menu)
            || programs == Some(startup)
            || self.panel("65535.65535.65535").as_os_str().len() >= 250
        {
            return Err(LOCAL);
        }
        if !absent(&self.startup.join(LINK)) {
            return Err(LOGON);
        }
        Ok(Roots {
            _locks: locks,
            ids: [Some(menu), Some(startup), Some(parent), programs],
        })
    }

    // Only the canonical, local target of this one managed link may name
    // an installed release. Do not query or resolve any other path.
    fn target(&self, bytes: &[u8]) -> Result<String> {
        let [description, target, args] = startup::shortcut_fields(bytes).ok_or(TAKEN)?;
        let path = Path::new(&target);
        let number = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("Legion Panel "))
            .filter(|s| version(s))
            .ok_or(TAKEN)?;
        if description != MARK
            || !args.is_empty()
            || !self
                .panel(number)
                .to_str()
                .is_some_and(|p| p.eq_ignore_ascii_case(&target))
        {
            return Err(TAKEN);
        }
        Ok(number.to_owned())
    }
}

struct Roots {
    _locks: Vec<File>,
    ids: [Option<Id>; 4],
}

struct Link {
    path: PathBuf,
    original: Option<(File, Vec<u8>)>,
}

impl Link {
    fn load(paths: &Paths, writing: bool) -> Result<Self> {
        let path = paths.menu.join(LINK);
        let original = if absent(&path) {
            None
        } else {
            let file = local::ordinary(&path, writing).ok_or(TAKEN)?;
            let bytes = read(&file, LIMIT).ok_or(TAKEN)?;
            paths.target(&bytes)?;
            Some((file, bytes))
        };
        Ok(Self { path, original })
    }

    fn fingerprint(&self) -> Result<Option<(Id, [u8; 32])>> {
        self.original
            .as_ref()
            .map(|(f, b)| {
                Ok((
                    files::identity(f).map_err(|_| TAKEN)?,
                    sha256(b).ok_or(TAKEN)?,
                ))
            })
            .transpose()
    }

    fn switch(
        self,
        paths: &Paths,
        next: Option<&Release>,
        permitted: &dyn Fn() -> bool,
    ) -> Result<()> {
        let path = &self.path;
        let old = self.original;
        let Some(next) = next else {
            let Some((file, _)) = old else {
                return Ok(());
            };
            if !permitted() {
                return Err(STALE);
            }
            return files::discard(&file, path).then_some(()).ok_or(CHANGE);
        };
        let target = paths.panel(&next.number);
        let bytes = startup::shortcut(target.to_str().ok_or(LOCAL)?, MARK).ok_or(CHANGE)?;
        if paths.target(&bytes)? != next.number {
            return Err(CHANGE);
        }
        let name = stamp();
        let temp = paths.menu.join(format!("LegionPanel-{name}.new"));
        let backup = paths.menu.join(format!("LegionPanel-{name}.old"));
        let file = new_file(&temp)?;
        let publish = || {
            put(&file, &bytes)?;
            if !permitted() {
                return Err(STALE);
            }
            if let Some((saved, _)) = &old {
                files::rename(saved, path, &backup).map_err(|_| CHANGE)?;
            }
            // Never replace a file that arrived between the review and the
            // commit. If publication fails, put the checked original back.
            if !permitted() || files::rename(&file, &temp, path).is_err() {
                if let Some((saved, _)) = &old {
                    files::rename(saved,&backup,path).map_err(|_| "El acceso anterior está guardado como .old en la carpeta de programas de Inicio. No se ha sobrescrito ningún acceso.")?;
                }
                return Err(CHANGE);
            }
            Ok(())
        };
        if let Err(e) = publish() {
            if !files::discard(&file, &temp) {
                return Err(
                    "Queda un archivo .new en la carpeta de programas de Inicio. Revisa sus accesos antes de continuar.",
                );
            }
            return Err(e);
        }
        // After publication this handle designates the live link. Never run
        // the failed-staging cleanup against it, even if the backup remains.
        if let Some((saved, _)) = old
            && !files::discard(&saved, &backup)
        {
            return Err(
                "Inicio ya apunta a la versión elegida. Queda una copia .old del acceso anterior en la carpeta de programas de Inicio.",
            );
        }
        Ok(())
    }
}

fn inventory() -> impl Iterator<Item = &'static str> {
    CONTENTS.into_iter().chain([MANIFEST, RECEIPT])
}

/// The read handles pin the same files verified below. On removal every
/// handle must grant DELETE before any shortcut or installed file changes.
#[derive(Default)]
struct Tree(Vec<(PathBuf, File)>);
impl Tree {
    fn push(&mut self, path: &Path, file: File) {
        self.0.push((path.to_owned(), file));
    }

    fn remove(mut self) -> Result<()> {
        let mut complete = true;
        while let Some((path, file)) = self.0.pop() {
            complete &= files::discard(&file, &path);
        }
        complete.then_some(()).ok_or(PARTIAL)
    }

    fn finish(mut self, dest: &Path, id: Id, receipt: &Receipt) -> Result<()> {
        // Close children before the directory rename. The old path stays
        // pinned until the kernel publishes it without replacing anything.
        self.0.truncate(1);
        let (temp, dir) = self.0.pop().ok_or(WRITE)?;
        if files::rename(&dir, &temp, dest).is_ok() {
            return Ok(());
        }
        drop(dir);
        // A late destination collision must not strand the staged copies.
        // Reacquire and recheck all entries after closing the child handles.
        let verified = inspect(&temp, &receipt.owner.number, true).map_err(|_| UNPUBLISHED)?;
        if verified.id != id || verified.receipt != *receipt {
            return Err(UNPUBLISHED);
        }
        verified.tree.remove().map_err(|_| UNPUBLISHED)?;
        Err(WRITE)
    }
}

fn inspect_names(folder: &Path) -> Result<()> {
    for sub in std::iter::once("").chain(SUBDIRS) {
        let here = if sub.is_empty() {
            folder.to_owned()
        } else {
            folder.join(sub)
        };
        let mut expected = std::collections::BTreeSet::new();
        if sub.is_empty() {
            expected.extend(SUBDIRS);
        }
        for item in inventory() {
            let (prefix, name) = item.split_once('/').unwrap_or(("", item));
            if prefix == sub {
                expected.insert(name);
            }
        }
        for entry in fs::read_dir(here).map_err(|_| INVALID)? {
            let name = entry.map_err(|_| INVALID)?.file_name();
            if !expected.remove(name.to_str().ok_or(INVALID)?) {
                return Err(INVALID);
            }
        }
        if !expected.is_empty() {
            return Err(INVALID);
        }
    }
    Ok(())
}

struct Checked {
    tree: Tree,
    receipt: Receipt,
    id: Id,
}

fn inspect(folder: &Path, number: &str, deleting: bool) -> Result<Checked> {
    let mut tree = Tree::default();
    let dir = directory(folder, deleting)?;
    let id = files::identity(&dir).map_err(|_| INVALID)?;
    tree.push(folder, dir);
    for name in SUBDIRS {
        let path = folder.join(name);
        tree.push(&path, directory(&path, deleting)?);
    }
    inspect_names(folder)?;
    let mut get = |name: &str, limit| {
        let path = folder.join(name);
        let file = local::ordinary(&path, deleting)?;
        let data = read(&file, limit)?;
        tree.push(&path, file);
        Some(data)
    };
    let receipt = Receipt::decode(&get(RECEIPT, 256).ok_or(INVALID)?).ok_or(INVALID)?;
    let manifest = get(MANIFEST, 4096).ok_or(INVALID)?;
    if receipt.owner.number != number
        || sha256(&manifest) != Some(receipt.owner.manifest)
        || !manifest_matches(
            std::str::from_utf8(&manifest).map_err(|_| INVALID)?,
            |name| {
                let data = get(name, MAX_FILE)?;
                if name == "LEEME.txt" && !guide(&data, number) {
                    return None;
                }
                sha256(&data)
            },
        )
    {
        return Err(INVALID);
    }
    Ok(Checked { tree, receipt, id })
}

fn stage(
    paths: &Paths,
    payload: &Bundle<'_>,
    receipt: &Receipt,
    permitted: &dyn Fn() -> bool,
) -> Result<Checked> {
    let dest = paths.folder(payload.release());
    if !absent(&dest) || !permitted() {
        return Err(STALE);
    }
    let temp = paths.programs.join(format!("LegionPanel-{}.new", stamp()));
    fs::create_dir(&temp).map_err(|_| WRITE)?;
    let mut tree = Tree::default();
    let root = directory(&temp, true)?;
    let id = files::identity(&root).map_err(|_| WRITE)?;
    tree.push(&temp, root);
    let mut copy = || {
        for name in SUBDIRS {
            let path = temp.join(name);
            fs::create_dir(&path).map_err(|_| WRITE)?;
            tree.push(&path, directory(&path, true)?);
        }
        let receipt = receipt.encode();
        for name in inventory() {
            if !permitted() {
                return Err(STALE);
            }
            let path = temp.join(name);
            let data = if name == RECEIPT {
                &receipt[..]
            } else {
                payload.file(name).ok_or(INVALID)?
            };
            let file = new_file(&path)?;
            tree.push(&path, file);
            put(&tree.0.last().ok_or(WRITE)?.1, data)?;
        }
        inspect_names(&temp)?;
        if !permitted() || !absent(&dest) {
            return Err(STALE);
        }
        Ok(())
    };
    if let Err(e) = copy() {
        tree.remove()?;
        return Err(e);
    }
    tree.finish(&dest, id, receipt)?;
    let ready = inspect(&dest, payload.release(), false)?;
    if ready.receipt != *receipt || ready.id != id {
        return Err(INVALID);
    }
    Ok(ready)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    state: State,
    roots: [Option<Id>; 4],
    link: Option<(Id, [u8; 32])>,
    active_id: Option<Id>,
    target_id: Option<Id>,
    prior_id: Option<Id>,
}

struct Review {
    _roots: Roots,
    _active: Option<Checked>,
    _previous: Option<Checked>,
    target: Option<Checked>,
    link: Link,
    snapshot: Snapshot,
}

fn owner(data: &Bundle<'_>) -> Result<Release> {
    Ok(Release {
        number: data.release().into(),
        manifest: sha256(data.manifest).ok_or(INVALID)?,
    })
}

fn review(paths: &Paths, payload: &Bundle<'_>, action: Option<Choice>) -> Result<Review> {
    let roots = paths.check()?;
    let writing = action.is_some() && action != Some(Choice::Open);
    let link = Link::load(paths, writing)?;
    let number = link
        .original
        .as_ref()
        .map(|(_, b)| paths.target(b))
        .transpose()?;
    let dest = paths.folder(payload.release());
    let target = if absent(&dest) {
        None
    } else {
        let item = inspect(&dest, payload.release(), action == Some(Choice::Remove))?;
        if item.receipt.owner != owner(payload)? {
            return Err(INVALID);
        }
        Some(item)
    };
    let selected = number.as_deref() == Some(payload.release());
    let mut active = None;
    let mut previous = None;
    if selected {
        let own = target.as_ref().ok_or(TAKEN)?;
        if let Some(prior) = &own.receipt.previous {
            previous = inspect(&paths.folder(&prior.number), &prior.number, false)
                .ok()
                .filter(|item| item.receipt.owner == *prior);
        }
    } else if let Some(n) = number {
        active = Some(inspect(&paths.folder(&n), &n, false).map_err(|_| TAKEN)?);
    }
    let current = if selected {
        target.as_ref()
    } else {
        active.as_ref()
    };
    let snapshot = Snapshot {
        roots: roots.ids,
        link: link.fingerprint()?,
        active_id: current.map(|item| item.id),
        target_id: target.as_ref().map(|item| item.id),
        prior_id: previous.as_ref().map(|item| item.id),
        state: State {
            active: current.map(|item| item.receipt.owner.clone()),
            present: target.as_ref().map(|item| item.receipt.clone()),
            prior: previous.as_ref().map(|item| item.receipt.owner.clone()),
        },
    };
    Ok(Review {
        _roots: roots,
        link,
        target,
        _active: active,
        _previous: previous,
        snapshot,
    })
}

fn apply(
    paths: &Paths,
    payload: &Bundle<'_>,
    shown: &Snapshot,
    choice: Choice,
    permits: &dyn Fn() -> bool,
) -> Result<Option<Checked>> {
    let permit = || permits() && absent(&paths.startup.join(LINK));
    if !shown.state.choices().contains(&choice) || !permits() {
        return Err(STALE);
    }
    let review = review(paths, payload, Some(choice))?;
    if &review.snapshot != shown || !permit() {
        return Err(STALE);
    }
    let state = &shown.state;
    match choice {
        Choice::Install => {
            if review._roots.ids[3].is_none() {
                fs::create_dir(&paths.programs).map_err(|_| WRITE)?;
            }
            let _guard = local::pin(&paths.programs, paths.disk).ok_or(LOCAL)?;
            let receipt = Receipt {
                owner: owner(payload)?,
                previous: state.active.clone(),
            };
            // A publication failure leaves a complete, verified inactive
            // copy. Reopening setup offers activation or removal.
            let ready = stage(paths, payload, &receipt, &permit)?;
            review
                .link
                .switch(paths, Some(&ready.receipt.owner), &permit)?;
        }
        Choice::Activate => {
            let item = review.target.as_ref().ok_or(STALE)?;
            review
                .link
                .switch(paths, Some(&item.receipt.owner), &permit)?;
        }
        Choice::Revert => {
            review
                .link
                .switch(paths, Some(state.prior.as_ref().ok_or(STALE)?), &permit)?;
        }
        Choice::Remove => {
            let item = review.target.ok_or(STALE)?;
            inspect_names(&paths.folder(payload.release()))?;
            if state.selected() {
                review.link.switch(paths, state.after_removal(), &permit)?;
            }
            if !permit() {
                return Err(STALE);
            }
            item.tree.remove()?;
        }
        Choice::Open => return Ok(review.target),
    }
    Ok(None)
}

/// A separate handle covers the review dialog. Release the panel mutex only
/// after the choice has been checked against the exact displayed state.
pub struct Setup<'a> {
    guard: Exclusive,
    paths: Paths,
    bundle: &'a Bundle<'a>,
    shown: Snapshot,
}

impl<'a> Setup<'a> {
    pub fn begin(bundle: &'a Bundle<'a>) -> Result<Self> {
        if !allowed() {
            return Err(BLOCKED);
        }
        let guard = Exclusive::acquire()?;
        let paths = Paths::discover()?;
        let shown = review(&paths, bundle, None)?.snapshot;
        Ok(Self {
            guard,
            paths,
            bundle,
            shown,
        })
    }
    pub fn state(&self) -> &State {
        &self.shown.state
    }
    pub fn destination(&self) -> PathBuf {
        self.paths.folder(self.bundle.release())
    }
    pub fn commit(self, choice: Choice) -> Result<()> {
        if self.paths != Paths::discover()? || !allowed() {
            return Err(STALE);
        }
        let permit = || {
            rescue::permitted()
                && rescue::active_desktop()
                && shell_policy::configuration() == Policy::Default
        };
        let held = apply(&self.paths, self.bundle, &self.shown, choice, &permit)?;
        if choice == Choice::Open {
            let _target = held.ok_or(INVALID)?;
            let panel = self.paths.panel(self.bundle.release());
            drop(self.guard);
            if !allowed() {
                return Err(STALE);
            }
            std::process::Command::new(&panel)
                .current_dir(panel.parent().ok_or(LOCAL)?)
                .arg("--configurar")
                .spawn()
                .map_err(|_| "No se pudo abrir Legion Panel. Prueba desde el menú Inicio.")?;
        }
        Ok(())
    }
}

/// Only the exact managed path opts into automatic onboarding. Once it
/// matches, a missing receipt must never turn a broken installation into
/// a portable copy. Verify the pinned content before opening any panel UI.
fn installed_at(programs: &Path, exe: &Path, disk: Option<u8>) -> Result<bool> {
    let folder = programs.join(format!("Legion Panel {VERSION}"));
    let expected = folder.join(PANEL);
    let Some(actual) = exe.to_str() else {
        return Ok(false);
    };
    let plain = actual.strip_prefix(r"\\?\").unwrap_or(actual);
    if !expected
        .to_str()
        .is_some_and(|s| s.eq_ignore_ascii_case(plain))
    {
        return Ok(false);
    }
    let _pins = local::pin(programs, disk.ok_or(LOCAL)?).ok_or(LOCAL)?;
    inspect(&folder, VERSION, false)?;
    Ok(true)
}

pub(crate) fn installed() -> Result<bool> {
    let exe = std::env::current_exe().map_err(|_| LOCAL)?;
    let Some(programs) = known_folder(Folder::UserPrograms) else {
        // A portable copy can be used without a configured Programs folder.
        return Ok(false);
    };
    installed_at(&programs, &exe, local::system_disk())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    struct Sandbox {
        root: PathBuf,
        id: Id,
        paths: Paths,
    }
    impl Sandbox {
        fn new() -> Self {
            let disk = local::system_disk().unwrap();
            let temp = std::env::temp_dir();
            let _pins = local::pin(&temp, disk).unwrap();
            let root = temp.join(format!("LP-setup-ñ-{}", stamp()));
            fs::create_dir(&root).unwrap();
            let id = local::pin(&root, disk).unwrap().1;
            let paths = Paths {
                disk,
                programs: root.join("Apps"),
                menu: root.join("Menú Inicio"),
                startup: root.join("Sesión"),
            };
            for p in [&paths.menu, &paths.programs, &paths.startup] {
                fs::create_dir(p).unwrap();
            }
            Self { root, id, paths }
        }
        fn review(&self, data: &Bundle<'_>) -> Snapshot {
            review(&self.paths, data, None).unwrap().snapshot
        }
        fn run(&self, data: &Bundle<'_>, action: Choice) {
            let s = self.review(data);
            apply(&self.paths, data, &s, action, &|| true).unwrap();
        }
        fn count(&self, p: &Path) -> usize {
            fs::read_dir(p).unwrap().count()
        }
        fn empty(&self) {
            for path in [&self.paths.menu, &self.paths.programs, &self.paths.startup] {
                assert_eq!(self.count(path), 0);
            }
        }
        fn link(&self) -> Vec<u8> {
            fs::read(self.paths.menu.join(LINK)).unwrap()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            // The test may have injected hostile names. Confine disposal to
            // this newly created fixture, never a path supplied by setup.
            if let Some((held, id)) = local::pin(&self.root, self.paths.disk)
                && self.root.parent() == Some(std::env::temp_dir().as_path())
                && self.id == id
            {
                drop(held);
                fs::remove_dir_all(&self.root).unwrap();
            }
        }
    }

    fn fake(n: &str) -> Vec<u8> {
        let parts: Vec<_> = CONTENTS
            .iter()
            .map(|name| format!("LEGION PANEL {n} test only {name}\n").into_bytes())
            .collect();
        let manifest: String = CONTENTS
            .iter()
            .zip(&parts)
            .map(|(name, data)| {
                let hex: String = sha256(data)
                    .unwrap()
                    .iter()
                    .map(|v| format!("{v:02x}"))
                    .collect();
                format!("{hex}  {name}\n")
            })
            .collect();
        let mut bytes = HEADER.to_vec();
        for entry in std::iter::once(manifest.as_bytes()).chain(parts.iter().map(Vec::as_slice)) {
            bytes.extend((entry.len() as u32).to_le_bytes());
            bytes.extend(entry);
        }
        bytes
    }

    fn payload() -> Vec<u8> {
        if std::env::var_os("LP_TEST_PACKAGED").as_deref() == Some(std::ffi::OsStr::new("1")) {
            let source = std::env::current_exe()
                .unwrap()
                .with_file_name("legion-panel.payload");
            let data = fs::read(&source).unwrap();
            assert!(
                Bundle::parse(&data, VERSION, sha256)
                    .unwrap()
                    .file(PANEL)
                    .unwrap()
                    .starts_with(b"MZ")
            );
            data
        } else {
            fake(VERSION)
        }
    }

    fn parse<'a>(bytes: &'a [u8], number: &'a str) -> Bundle<'a> {
        Bundle::parse(bytes, number, sha256).unwrap()
    }

    #[test]
    #[ignore = "read only check of Windows known folders on the target account"]
    fn existing_account_uses_three_distinct_local_program_folders() {
        let paths = Paths::discover().unwrap();
        let mut ids = std::collections::BTreeSet::new();
        for root in [&paths.menu, &paths.startup, &paths.programs] {
            assert!(ids.insert(local::pin(root, paths.disk).unwrap().1));
        }
    }

    #[test]
    fn install_check_uninstall_and_repeat_without_a_real_start_menu() {
        let home = Sandbox::new();
        let bytes = payload();
        let app = parse(&bytes, VERSION);
        let destination = home.paths.folder(VERSION);
        let s = home.review(&app);
        assert_eq!(s.state.choices(), [Choice::Install]);
        home.empty();
        for _ in 0..2 {
            home.run(&app, Choice::Install);
            assert_eq!(home.paths.target(&home.link()).unwrap(), VERSION);
            assert!(home.review(&app).state.selected());
            assert_eq!(crate::distribution::verify_at(&destination), Some(true));
            for name in inventory().filter(|&n| n != RECEIPT) {
                assert_eq!(
                    fs::read(destination.join(name)).unwrap().as_slice(),
                    app.file(name).unwrap()
                );
            }
            assert!(apply(&home.paths, &app, &s, Choice::Install, &|| true).is_err());
            assert_eq!(home.count(&home.paths.startup), 0);
            home.run(&app, Choice::Remove);
            home.empty();
        }
    }

    #[test]
    fn managed_location_requires_an_intact_receipt_manifest_and_payload_even_after_first_run() {
        let home = Sandbox::new();
        let data = payload();
        let bundle = parse(&data, VERSION);
        home.run(&bundle, Choice::Install);
        let dir = home.paths.folder(VERSION);
        let exe = home.paths.panel(VERSION);
        let check = |file: &Path| installed_at(&home.paths.programs, file, Some(home.paths.disk));
        assert_eq!(check(&exe), Ok(true));
        assert_eq!(
            check(Path::new(&exe.to_str().unwrap().to_ascii_uppercase())),
            Ok(true)
        );
        assert_eq!(
            check(Path::new(&format!(r"\\?\{}", exe.display()))),
            Ok(true)
        );
        assert_eq!(check(&home.root.join(PANEL)), Ok(false));
        assert_eq!(check(&home.paths.panel("1.2.3")), Ok(false));
        assert_eq!(check(&dir.join("Practicar.exe")), Ok(false));
        for file in [
            RECEIPT,
            MANIFEST,
            "LEEME.txt",
            "scripts/verify-windows.ps1",
            PANEL,
        ] {
            let item = dir.join(file);
            let saved = fs::read(&item).unwrap();
            fs::remove_file(&item).unwrap();
            assert!(check(&exe).is_err());
            fs::write(&item, b"wrong version").unwrap();
            assert!(check(&exe).is_err());
            fs::write(&item, saved).unwrap();
            assert_eq!(check(&exe), Ok(true));
        }
        home.run(&bundle, Choice::Remove);
        home.empty();
    }

    #[test]
    fn a_late_rename_failure_reclaims_only_a_complete_and_unchanged_stage() {
        let home = Sandbox::new();
        let bytes = fake(VERSION);
        let app = parse(&bytes, VERSION);
        let dest = home.paths.programs.join("already-used");
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("keep"), b"unrelated").unwrap();
        for changed in [false, true] {
            home.run(&app, Choice::Install);
            let folder = home.paths.folder(VERSION);
            let item = inspect(&folder, VERSION, true).unwrap();
            if changed {
                fs::write(folder.join("mine"), b"mine").unwrap();
            }
            let result = item.tree.finish(&dest, item.id, &item.receipt);
            assert_eq!(fs::read(dest.join("keep")).unwrap(), b"unrelated");
            if changed {
                assert_eq!(result, Err(UNPUBLISHED));
                assert_eq!(fs::read(folder.join("mine")).unwrap(), b"mine");
                fs::remove_file(folder.join("mine")).unwrap();
                home.run(&app, Choice::Remove);
            } else {
                assert_eq!(result, Err(WRITE));
                assert!(absent(&folder));
                fs::remove_file(home.paths.menu.join(LINK)).unwrap();
            }
        }
    }

    #[test]
    fn updates_revert_reactivate_and_retire_only_the_requested_release() {
        let home = Sandbox::new();
        // Release QA can run the exact same transaction against the last
        // shipped payload. Neither executable is launched by this test.
        let prior = std::env::var("LP_TEST_PREVIOUS_VERSION").ok();
        let first = if let Some(number) = &prior {
            assert!(version(number) && number != VERSION);
            let path = std::env::current_exe()
                .unwrap()
                .with_file_name("legion-panel-previous.payload");
            let data = fs::read(path).unwrap();
            assert!(parse(&data, number).file(PANEL).unwrap().starts_with(b"MZ"));
            data
        } else {
            fake("0.0.1")
        };
        let later = payload();
        let old = parse(&first, prior.as_deref().unwrap_or("0.0.1"));
        let new = parse(&later, VERSION);
        home.run(&old, Choice::Install);
        home.run(&new, Choice::Install);
        assert_eq!(home.review(&new).state.prior.unwrap(), owner(&old).unwrap());
        home.run(&new, Choice::Revert);
        assert_eq!(home.paths.target(&home.link()).unwrap(), old.release());
        assert_eq!(home.count(&home.paths.programs), 2);
        home.run(&new, Choice::Activate);
        home.run(&new, Choice::Remove);
        assert_eq!(home.paths.target(&home.link()).unwrap(), old.release());
        home.run(&new, Choice::Install);
        home.run(&new, Choice::Revert);
        let before = home.link();
        home.run(&new, Choice::Remove);
        assert_eq!(home.link(), before);
        home.run(&old, Choice::Remove);
        home.empty();
    }

    #[test]
    fn a_foreign_shortcut_or_logon_entry_is_untouchable() {
        let home = Sandbox::new();
        let bytes = fake(VERSION);
        let app = parse(&bytes, VERSION);
        let original = home.review(&app);
        let menu = home.paths.menu.join(LINK);
        for unknown in [
            b"unknown".to_vec(),
            startup::shortcut(home.paths.panel(VERSION).to_str().unwrap(), "other").unwrap(),
            startup::shortcut(home.root.join("foreign.exe").to_str().unwrap(), MARK).unwrap(),
        ] {
            fs::write(&menu, &unknown).unwrap();
            assert!(apply(&home.paths, &app, &original, Choice::Install, &|| true).is_err());
            assert_eq!(fs::read(&menu).unwrap(), unknown);
            fs::remove_file(&menu).unwrap();
        }
        let startup = home.paths.startup.join(LINK);
        fs::write(&startup, b"do not touch").unwrap();
        assert_eq!(review(&home.paths, &app, None).err(), Some(LOGON));
        assert!(apply(&home.paths, &app, &original, Choice::Install, &|| true).is_err());
        assert_eq!(fs::read(&startup).unwrap(), b"do not touch");
        assert_eq!(home.count(&home.paths.programs), 0);
        assert!(absent(&menu));
    }

    #[test]
    fn changed_extra_streamed_or_linked_content_blocks_removal() {
        let home = Sandbox::new();
        let data = fake(VERSION);
        let app = parse(&data, VERSION);
        home.run(&app, Choice::Install);
        let ready = home.review(&app);
        let link = home.link();
        let dest = home.paths.folder(VERSION);
        let check = || {
            assert!(apply(&home.paths, &app, &ready, Choice::Remove, &|| true).is_err());
            assert_eq!(link, home.link());
            assert!(dest.is_dir());
        };
        let guide = dest.join("LEEME.txt");
        let other = dest.join("scripts").join("personal.txt");
        fs::write(&other, b"mine").unwrap();
        check();
        assert_eq!(fs::read(&other).unwrap(), b"mine");
        fs::remove_file(other).unwrap();
        let external = home.root.join("other");
        fs::hard_link(&guide, &external).unwrap();
        check();
        assert_ne!(crate::distribution::verify_at(&dest), Some(true));
        fs::remove_file(&external).unwrap();
        fs::write(&guide, b"mine").unwrap();
        check();
        fs::write(&guide, app.file("LEEME.txt").unwrap()).unwrap();
        let stream = dest.join("LEEME.txt:note");
        fs::write(&stream, b"mine").unwrap();
        check();
        assert_eq!(fs::read(&stream).unwrap(), b"mine");
        fs::remove_file(stream).unwrap();
        let directory_stream = dest.with_file_name(format!("Legion Panel {VERSION}:test"));
        fs::write(&directory_stream, b"private").unwrap();
        check();
        assert_eq!(fs::read(&directory_stream).unwrap(), b"private");
        fs::remove_file(directory_stream).unwrap();
        let guard = File::open(&guide).unwrap();
        check();
        drop(guard);
        home.run(&app, Choice::Remove);
        home.empty();
    }

    #[test]
    fn loss_of_permission_at_each_install_boundary_never_exposes_partial_files() {
        let bytes = fake(VERSION);
        let app = parse(&bytes, VERSION);
        let mut completed = false;
        for at in 0..40 {
            let home = Sandbox::new();
            let shown = home.review(&app);
            let calls = Cell::new(0);
            let result = apply(&home.paths, &app, &shown, Choice::Install, &|| {
                let current = calls.get();
                calls.set(current + 1);
                current < at
            });
            if result.is_ok() {
                completed = true;
                assert!(home.review(&app).state.selected());
                break;
            }
            assert_eq!(home.count(&home.paths.menu), 0, "gate {at}");
            if home.count(&home.paths.programs) != 0 {
                assert_eq!(
                    home.review(&app).state.choices(),
                    [Choice::Activate, Choice::Remove]
                );
                home.run(&app, Choice::Activate);
                home.run(&app, Choice::Remove);
            }
            home.empty();
        }
        assert!(completed);
    }

    #[test]
    fn link_rollback_keeps_the_old_bytes_if_permission_ends_during_publication() {
        let home = Sandbox::new();
        let data = fake("0.0.1");
        let app = parse(&data, "0.0.1");
        let later = fake(VERSION);
        let next = parse(&later, VERSION);
        home.run(&app, Choice::Install);
        home.run(&next, Choice::Install);
        let before = home.link();
        let link = Link::load(&home.paths, true).unwrap();
        let allowed = Cell::new(true);
        assert!(
            link.switch(&home.paths, Some(&owner(&app).unwrap()), &|| allowed
                .replace(false))
                .is_err()
        );
        assert_eq!(before, home.link());
        assert_eq!(home.count(&home.paths.menu), 1);
        assert!(home.review(&next).state.selected());
    }

    #[test]
    fn stale_menu_parent_and_replaced_version_folder_veto_the_old_decision() {
        let home = Sandbox::new();
        let bytes = fake(VERSION);
        let app = parse(&bytes, VERSION);
        let shown = home.review(&app);
        let old = home.root.join("Old Menu");
        fs::rename(&home.paths.menu, &old).unwrap();
        fs::create_dir(&home.paths.menu).unwrap();
        assert!(apply(&home.paths, &app, &shown, Choice::Install, &|| true).is_err());
        home.empty();
        home.run(&app, Choice::Install);
        let ready = home.review(&app);
        let folder = home.paths.folder(VERSION);
        let parked = home.root.join("saved");
        fs::rename(&folder, &parked).unwrap();
        fs::create_dir(&folder).unwrap();
        for dir in SUBDIRS {
            fs::create_dir(folder.join(dir)).unwrap();
        }
        for name in inventory() {
            fs::copy(parked.join(name), folder.join(name)).unwrap();
        }
        assert!(apply(&home.paths, &app, &ready, Choice::Remove, &|| true).is_err());
        assert!(folder.join(PANEL).is_file() && parked.join(PANEL).is_file());
    }

    #[test]
    fn absent_user_programs_created_only_on_install_and_missing_links_can_be_repaired() {
        let home = Sandbox::new();
        let bytes = fake(VERSION);
        let app = parse(&bytes, VERSION);
        fs::remove_dir(&home.paths.programs).unwrap();
        assert_eq!(home.review(&app).state.choices(), [Choice::Install]);
        assert!(absent(&home.paths.programs));
        home.run(&app, Choice::Install);
        fs::remove_file(home.paths.menu.join(LINK)).unwrap();
        assert_eq!(
            home.review(&app).state.choices(),
            [Choice::Activate, Choice::Remove]
        );
        home.run(&app, Choice::Activate);
        assert!(home.review(&app).state.selected());
        home.run(&app, Choice::Remove);
        home.empty();
    }

    #[test]
    fn no_revert_to_a_previous_release_with_a_different_manifest() {
        let home = Sandbox::new();
        let a = fake("0.0.1");
        let b = fake(VERSION);
        let (old, new) = (parse(&a, "0.0.1"), parse(&b, VERSION));
        home.run(&old, Choice::Install);
        home.run(&new, Choice::Install);
        let ready = home.review(&new);
        let path = home.paths.folder("0.0.1").join(PANEL);
        fs::write(&path, b"CHANGED").unwrap();
        assert_eq!(
            home.review(&new).state.choices(),
            [Choice::Open, Choice::Remove]
        );
        assert!(apply(&home.paths, &new, &ready, Choice::Revert, &|| true).is_err());
        assert!(apply(&home.paths, &new, &ready, Choice::Remove, &|| true).is_err());
        assert_eq!(home.paths.target(&home.link()).unwrap(), VERSION);
        assert_eq!(fs::read(path).unwrap(), b"CHANGED");
    }
}
