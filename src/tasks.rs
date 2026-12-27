//! Actions belong to a snapshot. A change of directory never retargets a
//! pending copy, move or confirmation. Nothing uses the Windows clipboard.
use crate::{
    desktop::{Half, Window},
    files::{Browser, Item, Opening, Operation},
    icons,
};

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
    Move,
    Trash,
    Paste,
    CancelTransfer,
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
            Reveal => ("Localizar en el Explorador", icons::SEARCH),
            ShowFolder => (
                "Ver carpeta en el Explorador",
                icons::SQUARE_ARROW_OUT_UP_RIGHT,
            ),
            Rename => ("Cambiar nombre", icons::PENCIL),
            NewFolder => ("Nueva carpeta", icons::PLUS),
            NewText => ("Nuevo documento de texto", icons::FILE_TEXT),
            Undo => ("Deshacer último cambio", icons::ROTATE_CCW),
            Copy => ("Copiar a…", icons::LAYERS),
            Duplicate => ("Duplicar", icons::LAYERS),
            Move => ("Mover a…", icons::ARROW_RIGHT),
            Trash => ("Enviar a la Papelera", icons::TRASH_2),
            Paste => ("Pegar aquí", icons::DOWNLOAD),
            CancelTransfer => ("Cancelar transferencia", icons::X),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Target {
    Window(Window),
    Entry(Item, usize),
    Directory,
}
#[derive(Clone, Debug)]
pub struct Menu {
    pub title: String,
    pub note: String,
    pub target: Target,
    pub entries: Vec<Command>,
}
impl Menu {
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
                if item.can_open() {
                    entries.push(Open);
                }
                if item.can_open_with() {
                    entries.push(OpenWith);
                }
                entries.push(Reveal);
                b.at(i)?.size()
            };
            entries.push(Copy);
            entries.push(if item.previewable() { Inspect } else { Info });
            if !b.read_only() {
                entries.extend([Move, Rename]);
                if !pending && !b.list.partial && item.duplicate_name(1).is_some() {
                    entries.push(Duplicate);
                }
                if item.removable() {
                    entries.push(Trash);
                }
            }
            (Target::Entry(item, i), title, note)
        } else {
            (Target::Directory, b.title(), b.subtitle())
        };
        if !b.read_only() {
            entries.extend([NewFolder, NewText]);
        }
        if b.searchable() {
            entries.push(Sort);
        }
        if index.is_none() {
            entries.extend([Refresh, ShowFolder]);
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
            Self::Change(Operation::Copy(item) | Operation::Move(item)) => {
                Some(item.source_folder())
            }
            _ => None,
        }
    }

    pub fn detail(&self, destination: &str) -> (&'static str, String, String, &'static str) {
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
                "Se ejecutará en esta consola. Ábrelo solo si sabes de dónde viene.".into(),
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
            Self::Change(Operation::Move(item)) => (
                "Mover elemento",
                item.label(),
                format!("Destino · {destination}"),
                "Mover",
            ),
            Self::Change(Operation::Trash(item)) => (
                "Enviar a la Papelera",
                item.label(),
                format!(
                    "{}Puedes deshacerlo desde Acciones.",
                    if item.is_dir() {
                        "Irá con todo su contenido. "
                    } else {
                        ""
                    }
                ),
                "Enviar",
            ),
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
    pub busy: bool,
    pub copying: Option<crate::files::CopyStage>,
}
impl Tasks {
    pub fn can_cancel_copy(&self) -> bool {
        self.busy
            && self
                .request
                .as_ref()
                .and_then(Request::copy_source)
                .is_some()
            && self
                .copying
                .is_some_and(|s| s != crate::files::CopyStage::Cancelling)
    }
    pub fn transfer_label(&self) -> Option<String> {
        match &self.transfer {
            Some(Operation::Copy(item)) => Some(format!("Copiar · {}", item.label())),
            Some(Operation::Move(item)) => Some(format!("Mover · {}", item.label())),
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
    fn a_drive_is_never_an_edit_or_paste_destination() {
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
        assert_eq!(menu.entries, [Command::Copy, Command::Info, Command::Sort]);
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
            assert_eq!((title, verb), ("Enviar a la Papelera", "Enviar"));
            assert_eq!(name, b.at(at).unwrap().label());
            assert_eq!(detail.contains("todo su contenido"), folder);
            assert!(detail.ends_with("Puedes deshacerlo desde Acciones."));
        }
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
