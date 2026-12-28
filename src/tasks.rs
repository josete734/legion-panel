//! Actions belong to a snapshot. A change of directory never retargets a
//! pending copy, move or confirmation. Nothing uses the Windows clipboard.
use crate::{
    desktop::{Half, Window},
    files::{Browser, CopyStage, Item, Location, Opening, Operation, thousands},
    icons,
};
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    Activate,
    Minimize,
    Maximize,
    Restore,
    Place(Half),
    Close,
    Refresh,
    Sort,
    Open,
    OpenWith,
    /// To the folder of something that was found.
    Locate,
    Reveal,
    Inspect,
    Info,
    ShowFolder,
    Rename,
    NewFolder,
    NewText,
    Undo,
    Copy,
    Duplicate,
    Extract,
    Move,
    Trash,
    Select,
    SelectAll,
    EndSelection,
    Paste,
    CancelTransfer,
    CopyStatus,
    CloseTab,
    OnePane,
    TwoPanes,
    Back,
    IconSelect,
    IconMenu,
    IconWindows,
    Power,
    TurnOff,
    Restart,
    ConfirmPower,
    /// Ends the desktop. What was behind it goes on.
    Leave,
}
impl Command {
    pub fn label(self) -> (&'static str, char) {
        use Command::*;
        match self {
            Activate => ("Cambiar a esta ventana", icons::APP_WINDOW),
            Minimize => ("Minimizar", icons::MINUS),
            Maximize => ("Maximizar", icons::SQUARE),
            Restore => ("Restaurar", icons::ROTATE_CCW),
            Place(Half::Left) => ("Mitad izquierda", icons::ARROW_LEFT),
            Place(Half::Right) => ("Mitad derecha", icons::ARROW_RIGHT),
            Place(Half::Top) => ("Mitad superior", icons::CHEVRON_UP),
            Place(Half::Bottom) => ("Mitad inferior", icons::CHEVRON_DOWN),
            Close => ("Cerrar ventana", icons::X),
            Refresh => ("Actualizar", icons::REFRESH_CW),
            Sort => ("Cambiar orden", icons::MOVE_VERTICAL),
            Open => ("Abrir", icons::ARROW_UP_RIGHT),
            OpenWith => ("Abrir con…", icons::APP_WINDOW),
            Inspect => ("Vista previa", icons::EYE),
            Info => ("Información", icons::INFO),
            Locate => ("Ir a su carpeta", icons::FOLDER),
            Reveal => ("Localizar en el Explorador", icons::SEARCH),
            ShowFolder => (
                "Ver carpeta en el Explorador",
                icons::SQUARE_ARROW_OUT_UP_RIGHT,
            ),
            Rename => ("Cambiar nombre", icons::PENCIL),
            NewFolder => ("Nueva carpeta", icons::PLUS),
            NewText => ("Nuevo documento de texto", icons::FILE_TEXT),
            Undo => ("Deshacer último cambio", icons::ROTATE_CCW),
            Copy => ("Copiar a…", icons::COPY),
            Duplicate => ("Duplicar", icons::COPY_PLUS),
            Extract => ("Extraer todo", icons::ARCHIVE_RESTORE),
            Move => ("Mover a…", icons::ARROW_RIGHT),
            Trash => ("Enviar a la Papelera", icons::TRASH_2),
            Select => ("Seleccionar varios", icons::CHECK),
            SelectAll => ("Seleccionar todo", icons::LAYERS),
            EndSelection => ("Terminar selección", icons::X),
            Paste => ("Pegar aquí", icons::DOWNLOAD),
            CancelTransfer => ("Cancelar transferencia", icons::X),
            CopyStatus => ("Ver progreso", icons::LAYERS),
            CloseTab => ("Cerrar pestaña", icons::X),
            OnePane => ("Una lista grande", icons::APP_WINDOW),
            TwoPanes => ("Dos paneles en horizontal", icons::LAYERS),
            Power => ("Apagar o reiniciar…", icons::POWER),
            Back => ("Volver", icons::ARROW_LEFT),
            TurnOff => ("Apagar el equipo…", icons::POWER),
            Restart => ("Reiniciar el equipo…", icons::ROTATE_CCW),
            ConfirmPower => ("Confirmar ahora", icons::POWER),
            IconSelect => ("Activar icono", icons::ARROW_UP_RIGHT),
            IconMenu => ("Menú del icono", icons::LAYERS),
            IconWindows => ("Ver ventanas", icons::APP_WINDOW),
            Leave => ("Salir del escritorio", icons::LOG_OUT),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Target {
    Window(Window),
    Entry(Item, usize),
    /// What was marked when the menu opened.
    Marked(Vec<Item>),
    Directory,
    Desktop,
    TrayIcon(Box<crate::tray_host::Notification>),
    ConfirmPower(crate::launch::PowerAction),
}
#[derive(Clone, Debug)]
pub struct Menu {
    pub title: String,
    pub note: String,
    pub target: Target,
    pub entries: Vec<Command>,
}
impl Menu {
    pub fn tray_icon(icon: crate::tray_host::Notification, windows: bool) -> Self {
        use Command::*;
        let mut entries = vec![Back];
        if windows {
            entries.push(IconWindows);
        }
        if icon.interactive {
            entries.extend([IconSelect, IconMenu]);
        }
        Self {
            title: icon.label.clone(),
            note: "Bandeja".into(),
            target: Target::TrayIcon(Box::new(icon)),
            entries,
        }
    }

    pub fn power(action: Option<crate::launch::PowerAction>) -> Self {
        use crate::launch::PowerAction;
        use Command::*;
        match action {
            None => Self {
                title: "Energía".into(),
                note: String::new(),
                target: Target::Desktop,
                entries: vec![Back, TurnOff, Restart],
            },
            Some(action) => Self {
                title: match action {
                    PowerAction::TurnOff => "¿Apagar el equipo?",
                    PowerAction::Restart => "¿Reiniciar el equipo?",
                }
                .into(),
                note: "Guarda tu trabajo".into(),
                target: Target::ConfirmPower(action),
                entries: vec![Back, ConfirmPower],
            },
        }
    }

    pub fn window(w: Window, name: String, maximized: bool, minimized: bool, game: bool) -> Self {
        use Command::*;
        let mut entries = vec![Activate];
        if !game {
            if !minimized {
                entries.push(Minimize)
            }
            if maximized || minimized {
                entries.push(Restore)
            }
            if !maximized {
                entries.push(Maximize)
            }
            entries.push(Close);
        }
        entries.push(Refresh);
        Self {
            title: name,
            note: w.title.clone(),
            target: Target::Window(w),
            entries,
        }
    }

    pub fn leave() -> Self {
        Self {
            title: "Escritorio".into(),
            note: String::new(),
            target: Target::Desktop,
            entries: vec![Command::Power, Command::Leave],
        }
    }

    pub fn with_halves(mut self, area: Option<[i32; 4]>) -> Self {
        use Command::*;
        if let Some(halves) = area.and_then(Half::choices)
            && matches!(self.target, Target::Window(_))
            && self.entries.contains(&Minimize)
            && let Some(i) = self.entries.iter().position(|&e| e == Close)
        {
            self.entries.splice(i..i, halves.map(Place));
        }
        self
    }

    pub fn internal_only(mut self) -> Self {
        self.entries
            .retain(|e| !matches!(e, Command::ShowFolder | Command::Reveal));
        self
    }

    pub fn files(b: &Browser, index: Option<usize>, pending: bool) -> Option<Self> {
        use Command::*;
        if b.home() || b.is_drive_list() || b.loading || b.failed {
            return None;
        }
        let mut entries = Vec::new();
        if b.selecting() {
            let items = b.marked_items();
            if !items.is_empty() {
                entries.push(Copy);
                if !b.read_only() {
                    entries.push(Move);
                    entries.extend(b.has_bin().then_some(Trash));
                }
            }
            entries.extend([SelectAll, EndSelection]);
            return Some(Self {
                title: if items.is_empty() {
                    b.title()
                } else {
                    crate::files::summary(items.len(), |at| items[at].label())
                },
                note: selection_title(items.len()),
                target: Target::Marked(items),
                entries,
            });
        }
        if pending {
            if !b.read_only() {
                entries.push(Paste);
            }
            entries.push(CancelTransfer);
        }
        let (target, title, note) = if let Some(i) = index {
            let item = b.item(i)?;
            let title = item.label();
            let note = if item.is_dir() {
                "Carpeta".to_owned()
            } else {
                if !b.read_only() && item.folder_name(1).is_some() {
                    entries.push(Extract);
                }
                if item.can_open() {
                    entries.push(Open);
                }
                if item.can_open_with() {
                    entries.push(OpenWith);
                }
                b.at(i)?.size()
            };
            if b.is_search() {
                entries.push(Locate);
            }
            if !item.is_dir() && !b.network() {
                entries.push(Reveal);
            }
            entries.push(Copy);
            entries.push(if item.previewable() { Inspect } else { Info });
            if !b.is_search() {
                entries.push(Select);
            }
            if !b.read_only() {
                entries.extend([Move, Rename]);
                if !pending && !b.list.partial && item.duplicate_name(1).is_some() {
                    entries.push(Duplicate);
                }
                if item.removable() && b.has_bin() {
                    entries.push(Trash);
                }
            }
            (Target::Entry(item, i), title, note)
        } else {
            if !b.list.entries.is_empty() && !b.is_search() {
                entries.push(Select);
            }
            (Target::Directory, b.title(), b.subtitle())
        };
        if !b.read_only() {
            entries.extend([NewFolder, NewText]);
        }
        if b.searchable() {
            entries.push(Sort);
        }
        if index.is_none() {
            entries.push(Refresh);
            if !b.network() {
                entries.push(ShowFolder);
            }
        }
        Some(Self {
            title,
            note,
            target,
            entries,
        })
    }
}

#[derive(Clone, Debug)]
pub enum Request {
    Rehearse,
    /// With what is behind it, if it is a shortcut.
    Open(Item, Option<String>),
    OpenWith(Item),
    Close(Window),
    Change(Operation),
}
impl Request {
    pub fn copy_source(&self) -> Option<&Item> {
        match self {
            Self::Change(operation) => operation.copy_source(),
            _ => None,
        }
    }

    pub(crate) fn transfer_source(&self) -> Option<String> {
        match self {
            Self::Change(operation) => match operation.kind() {
                Operation::Copy(item) | Operation::Move(item) => Some(item.source_folder()),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether something that goes with it is a folder.
    pub(crate) fn with_folders(&self) -> bool {
        matches!(self, Self::Change(operation)
            if operation.steps().iter().any(|step| step.item().is_some_and(Item::is_dir)))
    }

    pub fn detail(&self, destination: &str) -> (Cow<'static, str>, String, String, &'static str) {
        if let Self::Change(Operation::Batch(steps)) = self {
            let name = |at: usize| steps[at].item().map_or_else(String::new, Item::label);
            let names = crate::files::summary(steps.len(), name);
            let n = thousands(steps.len());
            let to = format!("Destino · {destination}");
            let (title, detail, verb) = match steps[0] {
                Operation::Copy(_) => (format!("Copiar {n} elementos"), to, "Copiar"),
                Operation::Move(_) => (format!("Mover {n} elementos"), to, "Mover"),
                _ => (
                    format!("Enviar {n} elementos a la Papelera"),
                    bin_note(self.with_folders()),
                    "Enviar",
                ),
            };
            return (title.into(), names, detail, verb);
        }
        let (title, name, detail, verb) = self.single(destination);
        (title.into(), name, detail, verb)
    }

    fn single(&self, destination: &str) -> (&'static str, String, String, &'static str) {
        match self {
            Self::Rehearse => (
                "Probar escritorio",
                "Tapa la barra de Windows mientras lo usas".into(),
                "Sal con Ctrl + Mayús + F11 o desde Ajustes. El inicio de sesión no cambia.".into(),
                "Probar",
            ),
            Self::Open(file, Some(target)) => (
                "Abrir acceso directo",
                file.label(),
                format!("Abre · {target}"),
                "Abrir",
            ),
            Self::Open(file, None) if file.opening() == Some(Opening::Program) => (
                "Abrir programa",
                file.label(),
                "Se ejecutará en este equipo. Ábrelo solo si sabes de dónde viene.".into(),
                "Ejecutar",
            ),
            Self::Open(file, None) => (
                "Abrir archivo",
                file.label(),
                "Se abrirá con su aplicación predeterminada.".into(),
                "Abrir",
            ),
            Self::OpenWith(file) => (
                "Abrir con…",
                file.label(),
                "Windows preguntará con qué aplicación.".into(),
                "Elegir",
            ),
            Self::Close(w) => (
                "Cerrar ventana",
                w.title.clone(),
                "La aplicación puede pedirte que guardes los cambios.".into(),
                "Cerrar",
            ),
            Self::Change(Operation::Copy(item)) if item.is_dir() => (
                "Copiar carpeta",
                item.label(),
                format!("Se copiará con todo su contenido en {destination}"),
                "Copiar",
            ),
            Self::Change(Operation::Copy(item)) => (
                "Copiar archivo",
                item.label(),
                format!("Destino · {destination}"),
                "Copiar",
            ),
            Self::Change(Operation::Duplicate(item, n)) => (
                if item.is_dir() {
                    "Duplicar carpeta"
                } else {
                    "Duplicar archivo"
                },
                item.label(),
                format!(
                    "Nuevo nombre · {}",
                    item.duplicate_name(*n).unwrap_or_default()
                ),
                "Duplicar",
            ),
            Self::Change(Operation::Extract(item, n)) => (
                "Extraer todo",
                item.label(),
                format!(
                    "En una carpeta nueva · {}",
                    item.folder_name(*n).unwrap_or_default()
                ),
                "Extraer",
            ),
            Self::Change(Operation::Move(item)) => (
                "Mover elemento",
                item.label(),
                format!("Destino · {destination}"),
                "Mover",
            ),
            Self::Change(Operation::Trash(item)) => (
                "Enviar a la Papelera",
                item.label(),
                bin_note(item.is_dir()),
                "Enviar",
            ),
            Self::Change(Operation::Batch(_)) => unreachable!("detail() has it"),
            Self::Change(Operation::Rename(item, name)) => (
                "Cambiar nombre",
                item.label(),
                format!("Nuevo nombre · {name}"),
                "Renombrar",
            ),
            Self::Change(Operation::Undo(undo)) => {
                let (name, destination) = undo.description();
                ("Deshacer último cambio", name, destination, "Deshacer")
            }
            Self::Change(Operation::CreateText(name)) => (
                "Crear documento",
                name.clone(),
                format!("Texto vacío en · {destination}"),
                "Crear",
            ),
            Self::Change(Operation::CreateFolder(name)) => (
                "Crear carpeta",
                name.clone(),
                format!("En · {destination}"),
                "Crear",
            ),
        }
    }
}
#[test]
fn both_power_steps_start_on_back_and_retain_the_selected_action() {
    use crate::launch::PowerAction;
    use Command::*;
    assert_eq!(Menu::power(None).entries, [Back, TurnOff, Restart]);
    for action in [PowerAction::TurnOff, PowerAction::Restart] {
        let menu = Menu::power(Some(action));
        assert_eq!(menu.entries, [Back, ConfirmPower]);
        assert!(matches!(menu.target, Target::ConfirmPower(selected) if selected == action));
    }
}

fn bin_note(folder: bool) -> String {
    format!(
        "{}Puedes deshacerlo desde Acciones.",
        if folder {
            "Irá con todo su contenido. "
        } else {
            ""
        }
    )
}

pub(crate) fn selection_title(n: usize) -> String {
    match n {
        0 => "Ninguno seleccionado".into(),
        1 => "1 seleccionado".into(),
        n => format!("{} seleccionados", thousands(n)),
    }
}

/// A copy, or what comes out of a ZIP, that goes on by itself whatever the
/// panel is showing.
#[derive(Clone, Debug)]
pub struct Copying {
    pub extracting: bool,
    pub item: Item,
    pub destination: Location,
    pub stage: CopyStage,
    /// From zero, the item at work and how many were asked for.
    pub at: usize,
    pub of: usize,
}
impl Copying {
    pub fn what(&self) -> &'static str {
        if self.extracting {
            "extracción"
        } else {
            "copia"
        }
    }
    /// How it goes, and how much of it is done when that is known.
    pub(crate) fn status(&self) -> (String, Option<u8>) {
        let what = self.what();
        match self.stage {
            CopyStage::Preparing => (format!("Preparando {what}…"), None),
            CopyStage::Copying(n) => {
                let doing = if self.extracting {
                    "Extrayendo"
                } else {
                    "Copiando"
                };
                (doing.into(), Some(n.min(99)))
            }
            CopyStage::Checking => (format!("Verificando {what}…"), None),
            CopyStage::Cancelling => ("Cancelando…".into(), None),
        }
    }
}

#[path = "file_review.rs"]
mod file_review;
pub use file_review::Review;

#[derive(Default)]
pub struct Tasks {
    pub menu: Option<Menu>,
    pub preview: crate::files::Preview,
    pub transfer: Option<Operation>,
    pub undo: Option<Box<crate::files::Undo>>,
    pub text_file: bool,
    pub rename: Option<Item>,
    pub name: String,
    pub request: Option<Request>,
    pub review: Option<Review>,
    pub busy: bool,
}
impl Tasks {
    /// Only what can still be pasted or undone stays. Both make sure again
    /// that it is the same element.
    pub fn close(&mut self) {
        *self = Self {
            transfer: self.transfer.take(),
            undo: self.undo.take(),
            ..Self::default()
        };
    }
    pub fn transfer_label(&self) -> Option<String> {
        let operation = self.transfer.as_ref()?;
        let what = match operation.steps() {
            [one] => one.item()?.label(),
            all => format!("{} elementos", thousands(all.len())),
        };
        match operation.kind() {
            Operation::Copy(_) => Some(format!("Copiar · {what}")),
            Operation::Move(_) => Some(format!("Mover · {what}")),
            _ => None,
        }
    }
    pub fn begin_name(&mut self, item: Option<Item>) {
        self.text_file = false;
        self.name = item.as_ref().map_or_else(String::new, editable_name);
        self.rename = item;
    }
    pub fn type_char(&mut self, c: char) {
        if c == '\u{8}' {
            self.name.pop();
        } else if !c.is_control()
            && !(c.is_whitespace() && self.name.is_empty())
            && self.name.chars().count() < 120
        {
            self.name.push(c);
        }
    }
    /// What will be appended to the editable stem on confirmation. Don't add
    /// it twice when a user explicitly enters the extension.
    pub(crate) fn retained_suffix(&self) -> Option<String> {
        if self.text_file {
            return (!self.name.to_ascii_lowercase().ends_with(".txt")).then(|| ".txt".into());
        }
        let item = self.rename.as_ref().filter(|item| !item.is_dir())?;
        let old = item.label();
        let (stem, ext) = old.rsplit_once('.')?;
        if stem.is_empty() || ext.is_empty() {
            return None;
        }
        let suffix = format!(".{ext}");
        (!self.name.to_lowercase().ends_with(&suffix.to_lowercase())).then_some(suffix)
    }

    pub fn named_operation(&self) -> Option<Operation> {
        if !crate::files::valid_name(&self.name) {
            return None;
        }
        Some(if let Some(item) = &self.rename {
            if self.name == editable_name(item) {
                return None;
            }
            let mut name = self.name.clone();
            if let Some(suffix) = self.retained_suffix() {
                name.push_str(&suffix);
            }
            if !crate::files::valid_name(&name) || name == item.label() {
                return None;
            }
            Operation::Rename(item.clone(), name)
        } else if self.text_file {
            let name = self.name.clone() + &self.retained_suffix().unwrap_or_default();
            if !crate::files::valid_name(&name) {
                return None;
            }
            Operation::CreateText(name)
        } else {
            Operation::CreateFolder(self.name.clone())
        })
    }
}

// Show just the editable part. Keep dots in directory names and all but
// the last suffix of files. The confirmation still shows the final name.
fn editable_name(item: &Item) -> String {
    let mut name = item.label();
    if !item.is_dir()
        && let Some(dot) = name.rfind('.')
    {
        name.truncate(dot);
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Window {
        Window {
            title: "Test".into(),
            hwnd: 2,
            pid: 3,
            exe: "sample.exe".into(),
        }
    }
    #[test]
    fn window_commands_follow_the_snapshot() {
        use Command::*;
        let menu = |max, min, game| Menu::window(sample(), "Test".into(), max, min, game).entries;
        assert_eq!(menu(false, false, true), [Activate, Refresh]);
        assert_eq!(
            menu(false, false, false),
            [Activate, Minimize, Maximize, Close, Refresh]
        );
        assert!(!menu(true, false, false).contains(&Maximize));
        assert!(menu(true, false, false).contains(&Restore));
        assert!(!menu(false, true, false).contains(&Minimize));
    }
    #[test]
    fn resizable_windows_can_tile_directly_from_maximized_but_never_minimized() {
        use Command::Place;
        let menu = |max, min, game, work| {
            Menu::window(sample(), "Test".into(), max, min, game)
                .with_halves(work)
                .entries
        };
        let area = Some([0, 0, 1600, 960]);
        let items = menu(false, false, false, area);
        assert!(items.contains(&Place(Half::Left)) && items.contains(&Place(Half::Right)));
        let zoomed = menu(true, false, false, area);
        assert!(zoomed.contains(&Command::Restore));
        assert!(zoomed.contains(&Place(Half::Left)) && zoomed.contains(&Place(Half::Right)));
        for m in [
            menu(false, false, true, area),
            menu(true, false, false, None),
            menu(false, true, false, area),
            menu(false, false, false, None),
        ] {
            assert!(!m.iter().any(|e| matches!(e, Place(_))));
        }
    }
    #[test]
    fn an_empty_or_unsafe_name_never_becomes_a_write() {
        let mut tasks = Tasks::default();
        for bad in ["", "..", "a/b", "C:\\bad", "bad."] {
            tasks.name = bad.into();
            assert!(tasks.named_operation().is_none());
        }
        tasks.begin_name(None);
        for c in "ÁlbumX\u{8}".chars() {
            tasks.type_char(c)
        }
        assert!(matches!(tasks.named_operation(),Some(Operation::CreateFolder(s)) if s=="Álbum"));
    }
    #[test]
    fn the_drive_with_windows_is_never_an_edit_or_paste_destination() {
        use crate::files::Listing;
        let folders = Browser::default().list;
        let mut b = Browser::default();
        assert!(b.drives());
        b.finish(Some(Listing::sample_drives()), None);
        assert!(Menu::files(&b, Some(0), true).is_none());
        assert!(b.enter(0));
        b.finish(Some(Listing::default()), None);
        let menu = Menu::files(&b, None, true).unwrap();
        assert_eq!(
            menu.entries,
            [
                Command::CancelTransfer,
                Command::Refresh,
                Command::ShowFolder
            ]
        );
        assert_eq!(
            menu.internal_only().entries,
            [Command::CancelTransfer, Command::Refresh]
        );
        b.finish(Some(folders), None);
        let menu = Menu::files(&b, Some(0), false).unwrap();
        assert_eq!(
            menu.entries,
            [Command::Copy, Command::Info, Command::Select, Command::Sort]
        );
        let operation = Operation::Copy(b.item(0).unwrap());
        let (title, name, detail, action) = Request::Change(operation).detail("Documentos / Fotos");
        assert_eq!(title, "Copiar carpeta");
        assert_eq!(name, "Descargas");
        assert!(detail.contains("contenido") && detail.ends_with("Documentos / Fotos"));
        assert_eq!(action, "Copiar");
    }
    #[test]
    fn the_bin_is_offered_for_an_item_and_says_what_goes_with_it() {
        use crate::files::Listing;
        let mut b = Browser::default();
        b.enter(1);
        let listing = Listing::sample_documents_with_photo(".oculta.jpg");
        b.finish(Some(listing), None);
        assert!(
            !Menu::files(&b, None, false)
                .unwrap()
                .entries
                .contains(&Command::Trash)
        );
        for (at, offered) in [(0, true), (2, false), (4, true)] {
            for pending in [false, true] {
                let menu = Menu::files(&b, Some(at), pending).unwrap();
                assert_eq!(menu.entries.contains(&Command::Trash), offered);
            }
        }
        for (at, folder) in [(0, true), (4, false)] {
            let request = Request::Change(Operation::Trash(b.item(at).unwrap()));
            assert!(request.copy_source().is_none() && request.transfer_source().is_none());
            let (title, name, detail, verb) = request.detail("Documentos");
            assert_eq!((&*title, verb), ("Enviar a la Papelera", "Enviar"));
            assert_eq!(name, b.at(at).unwrap().label());
            assert_eq!(detail.contains("todo su contenido"), folder);
            assert!(detail.ends_with("Puedes deshacerlo desde Acciones."));
        }
    }
    #[test]
    fn a_zip_offers_what_it_has_first_where_it_can_be_written() {
        use crate::files::Listing;
        use Command::*;
        let listing = || Some(Listing::sample_documents_with_photo("Viaje.zip"));
        let mut b = Browser::default();
        b.enter(1);
        b.finish(listing(), None);
        for (pending, before) in [(false, 0), (true, 2)] {
            let menu = Menu::files(&b, Some(2), pending).unwrap();
            assert_eq!(menu.entries[before], Extract);
            let other = Menu::files(&b, Some(3), pending).unwrap();
            assert!(!other.entries.contains(&Extract));
        }
        let extract = b.extract(b.item(2).unwrap()).unwrap();
        assert_eq!(
            Request::Change(extract).detail("Documentos"),
            (
                "Extraer todo".into(),
                "Viaje.zip".into(),
                "En una carpeta nueva · Viaje".into(),
                "Extraer"
            )
        );
        // There is nowhere to put it beside the folders of Windows.
        b = Browser::default();
        assert!(b.drives());
        b.finish(Some(Listing::sample_drives()), None);
        assert!(b.enter(0));
        b.finish(listing(), None);
        let menu = Menu::files(&b, Some(2), false).unwrap();
        assert!(!menu.entries.contains(&Extract));
        assert!(b.extract(b.item(2).unwrap()).is_none());
    }
    #[test]
    fn a_selection_is_copied_moved_or_binned_and_nothing_else() {
        use crate::files::Listing;
        use Command::*;
        let mut b = Browser::default();
        b.enter(1);
        b.finish(Some(Listing::sample_documents()), None);
        for menu in [None, Some(4)] {
            let menu = Menu::files(&b, menu, false).unwrap();
            assert!(menu.entries.contains(&Select));
        }
        assert!(b.select());
        // Whatever the row under the cursor, and even with something to paste.
        let menu = Menu::files(&b, Some(0), true).unwrap();
        assert_eq!(menu.entries, [SelectAll, EndSelection]);
        b.mark_all();
        let menu = Menu::files(&b, Some(0), true).unwrap();
        assert_eq!(menu.entries, [Copy, Move, Trash, SelectAll, EndSelection]);
        assert_eq!(menu.note, "6 seleccionados");
        assert!(menu.title.ends_with(" y 4 más"), "{}", menu.title);
        let Target::Marked(items) = menu.target else {
            panic!()
        };
        let batch = |kind: fn(Item) -> Operation, n: usize| {
            Request::Change(
                Operation::batch(items.iter().take(n).cloned().map(kind).collect()).unwrap(),
            )
        };
        for (kind, title, verb) in [
            (
                Operation::Copy as fn(Item) -> Operation,
                "Copiar 3 elementos",
                "Copiar",
            ),
            (Operation::Move, "Mover 3 elementos", "Mover"),
            (
                Operation::Trash,
                "Enviar 3 elementos a la Papelera",
                "Enviar",
            ),
        ] {
            let request = batch(kind, 3);
            let (heading, names, detail, action) = request.detail("Fotos");
            assert_eq!((&*heading, action), (title, verb));
            let [a, _, c] = [0, 1, 2].map(|i| items[i].label());
            let names = names.replace('\u{a0}', " ");
            assert!(names.starts_with(&a) && names.ends_with(&c), "{names}");
            if verb == "Enviar" {
                assert!(detail.starts_with("Irá con todo su contenido."));
                assert!(request.transfer_source().is_none());
            } else {
                assert_eq!(detail, "Destino · Fotos");
                assert!(request.transfer_source().is_some());
            }
            // A set of one reads exactly like the single operation.
            let one = batch(kind, 1);
            let single = Request::Change(kind(items[0].clone()));
            assert_eq!(one.detail("Fotos"), single.detail("Fotos"));
        }
        let tasks = Tasks {
            transfer: Operation::batch(items.into_iter().map(Operation::Copy).collect()),
            ..Tasks::default()
        };
        assert_eq!(tasks.transfer_label().unwrap(), "Copiar · 6 elementos");
    }

    #[test]
    fn what_was_found_is_used_there_and_changed_in_its_folder() {
        use crate::files::Listing;
        use Command::*;
        let mut b = Browser::default();
        b.enter(1);
        b.finish(Some(Listing::sample_documents()), None);
        b.filter("costa", 0);
        assert!(b.search(0));
        assert!(Menu::files(&b, None, false).is_none());
        b.finish(Some(Listing::sample_found()), None);
        // With something to paste it is the same: this is not a folder.
        for pending in [false, true] {
            let wait = if pending { &[CancelTransfer][..] } else { &[] };
            let menu = |at| Menu::files(&b, at, pending).unwrap();
            let with = |rest: &[Command]| [wait, rest].concat();
            assert_eq!(menu(Some(0)).entries, with(&[Locate, Copy, Info, Sort]));
            assert_eq!(
                menu(Some(2)).entries,
                with(&[Open, OpenWith, Locate, Reveal, Copy, Inspect, Sort])
            );
            assert_eq!(menu(None).entries, with(&[Sort, Refresh, ShowFolder]));
        }
        let menu = Menu::files(&b, None, false).unwrap();
        assert_eq!(
            (menu.title.as_str(), menu.note.as_str()),
            ("«costa»", "6 resultados")
        );
    }

    #[test]
    fn a_card_takes_every_change_but_the_bin() {
        use crate::files::Listing;
        use Command::*;
        let mut b = Browser::default();
        assert!(b.drives());
        b.finish(Some(Listing::sample_drives()), None);
        assert!(b.enter(1));
        b.finish(Some(Listing::sample_documents()), None);
        let menu = |b: &Browser, at, pending| Menu::files(b, at, pending).unwrap().entries;
        let folder = [Select, NewFolder, NewText, Sort, Refresh, ShowFolder];
        assert_eq!(
            menu(&b, None, true),
            [&[Paste, CancelTransfer][..], &folder].concat()
        );
        assert_eq!(
            menu(&b, Some(0), false),
            [
                Copy, Info, Select, Move, Rename, Duplicate, NewFolder, NewText, Sort
            ]
        );
        assert!(b.select());
        b.mark_all();
        assert_eq!(menu(&b, None, false), [Copy, Move, SelectAll, EndSelection]);
    }

    #[test]
    fn beside_the_folders_of_windows_things_are_only_copied_from() {
        use crate::files::Listing;
        let mut b = Browser::default();
        assert!(b.drives());
        b.finish(Some(Listing::sample_drives()), None);
        assert!(!b.select());
        assert!(b.enter(0));
        b.finish(Some(Listing::sample_documents()), None);
        assert!(b.select());
        b.mark_all();
        let menu = Menu::files(&b, None, false).unwrap();
        assert_eq!(
            menu.entries,
            [Command::Copy, Command::SelectAll, Command::EndSelection]
        );
    }

    #[test]
    fn no_actions_when_a_directory_is_unavailable() {
        let mut b = Browser::default();
        assert!(Menu::files(&b, None, false).is_none());
        b.enter(0);
        assert!(Menu::files(&b, None, false).is_none());
        b.finish(None, None);
        assert!(Menu::files(&b, None, true).is_none());
        b.finish(Some(Default::default()), None);
        let m = Menu::files(&b, None, true).unwrap();
        assert_eq!(m.entries[0], Command::Paste);
        assert!(!m.entries.contains(&Command::Move));
        assert!(Menu::files(&b, Some(0), false).is_none());
    }
}
