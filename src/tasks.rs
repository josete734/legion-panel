//! Actions belong to a snapshot. A change of directory never retargets a
//! pending copy, move or confirmation. Nothing uses the Windows clipboard.
use crate::{
    desktop::Window,
    files::{Browser, Item, Operation},
    icons,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    Activate,
    Minimize,
    Maximize,
    Restore,
    Close,
    Refresh,
    Sort,
    Open,
    Reveal,
    ShowFolder,
    Rename,
    NewFolder,
    Copy,
    Move,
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
            Close => ("Cerrar ventana", icons::X),
            Refresh => ("Actualizar", icons::REFRESH_CW),
            Sort => ("Cambiar orden", icons::MOVE_VERTICAL),
            Open => (
                "Abrir con la aplicación predeterminada",
                icons::ARROW_UP_RIGHT,
            ),
            Reveal => ("Localizar en el Explorador", icons::SEARCH),
            ShowFolder => (
                "Ver carpeta en el Explorador",
                icons::SQUARE_ARROW_OUT_UP_RIGHT,
            ),
            Rename => ("Cambiar nombre", icons::PENCIL),
            NewFolder => ("Nueva carpeta", icons::PLUS),
            Copy => ("Copiar a…", icons::LAYERS),
            Move => ("Mover a…", icons::ARROW_RIGHT),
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
                entries.push(Reveal);
                b.at(i)?.size()
            };
            entries.push(Copy);
            if !b.read_only() {
                entries.extend([Move, Rename]);
            }
            (Target::Entry(item, i), title, note)
        } else {
            (Target::Directory, b.title(), b.subtitle())
        };
        if !b.read_only() {
            entries.push(NewFolder);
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
    Open(Item),
    Close(Window),
    Change(Operation),
}
impl Request {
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
                "La barra de Windows seguirá disponible".into(),
                "Sal con Ctrl + Mayús + F11 o desde Ajustes. El inicio de sesión no cambia.".into(),
                "Probar",
            ),
            Self::Open(file) => (
                "Abrir archivo",
                file.label(),
                "Se abrirá con su aplicación predeterminada.".into(),
                "Abrir",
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
            Self::Change(Operation::Move(item)) => (
                "Mover elemento",
                item.label(),
                format!("Destino · {destination}"),
                "Mover",
            ),
            Self::Change(Operation::Rename(item, name)) => (
                "Cambiar nombre",
                item.label(),
                format!("Nuevo nombre · {name}"),
                "Renombrar",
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
    pub transfer: Option<Operation>,
    pub rename: Option<Item>,
    pub name: String,
    pub request: Option<Request>,
    pub busy: bool,
}
impl Tasks {
    pub fn transfer_label(&self) -> Option<String> {
        match &self.transfer {
            Some(Operation::Copy(item)) => Some(format!("Copiar · {}", item.label())),
            Some(Operation::Move(item)) => Some(format!("Mover · {}", item.label())),
            _ => None,
        }
    }
    pub fn begin_name(&mut self, item: Option<Item>) {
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
        b.finish(Some(folders), None);
        let menu = Menu::files(&b, Some(0), false).unwrap();
        assert_eq!(menu.entries, [Command::Copy, Command::Sort]);
        let operation = Operation::Copy(b.item(0).unwrap());
        let (title, name, detail, action) = Request::Change(operation).detail("Documentos / Fotos");
        assert_eq!(title, "Copiar carpeta");
        assert_eq!(name, "Descargas");
        assert!(detail.contains("contenido") && detail.ends_with("Documentos / Fotos"));
        assert_eq!(action, "Copiar");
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
