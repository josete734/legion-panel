//! Only what is compiled in or listed by the Start menu can be opened. Neither
//! search text nor the favorites file is interpreted as a path, command line or URI.

use crate::{canvas::legible, icons, panel::is_game_client, ui::stem};
use std::borrow::Cow;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

const LIMIT: usize = FavoriteEditor::LIMIT;
pub(crate) const VERSION: &str = "legion-panel-favorites-v1";
const APPS: &str = r"shell:AppsFolder\";
/// How the shortcuts that game stores leave in Start begin.
const GAMES: [&str; 3] = ["steam://", "com.epicgames.launcher://", "uplay://"];
/// The only tools of Windows that the Library offers, by program and not by name.
const TOOLS: [&str; 3] = [
    r":\windows\system32\taskmgr.exe",
    r":\windows\system32\cmd.exe",
    r":\windows\system32\msinfo32.exe",
];
const CONTROL_PANEL: &str = "Microsoft.Windows.ControlPanel";

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    /// Base name for matching existing windows. Empty for specific destinations.
    pub exe: String,
    pub game: bool,
    /// Borrowed only in the ones compiled in.
    pub id: Cow<'static, str>,
    keywords: &'static str,
    target: Target,
}

#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// With its entry in Start, if there is one, which may carry options.
    Program(PathBuf, Option<String>),
    /// An entry in Start, with an optional local exe for artwork only.
    Start(String, Option<String>),
    /// A declared Store app with no shortcut parameters or executable path.
    Packaged {
        id: String,
        direct: bool,
    },
    Folder(Folder),
    /// The desktop handles this in-process. The old path is only for artwork.
    Files(PathBuf),
    Xbox,
    Settings(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Folder {
    Local,
    Programs,
    ProgramsX86,
    Windows,
    Downloads,
    Documents,
    Desktop,
    Pictures,
    Videos,
    Music,
    SavedGames,
    OneDrive,
    /// What opens when the user signs in.
    #[cfg(windows)]
    Startup,
    #[cfg(windows)]
    UserPrograms,
    #[cfg(windows)]
    StartMenuPrograms,
}

/// What Windows and the applications go on looking for where it was. Explorer
/// tells them when one of these moves.
pub(crate) const OWN: [Folder; 9] = [
    Folder::Local,
    Folder::Downloads,
    Folder::Documents,
    Folder::Desktop,
    Folder::Pictures,
    Folder::Videos,
    Folder::Music,
    Folder::SavedGames,
    Folder::OneDrive,
];

impl App {
    /// Built-in folder actions can be handled directly by the desktop,
    /// without relying on Windows to dispatch a path to Explorer.
    pub fn file_root(&self) -> Option<usize> {
        let Target::Folder(folder) = self.target else {
            return None;
        };
        crate::files::ROOTS
            .iter()
            .position(|&(id, ..)| id == folder)
    }
    pub fn opens_browser(&self) -> bool {
        matches!(self.target, Target::Files(_)) || self.file_root().is_some()
    }
    /// Where Windows keeps its icon: a path or an item of the applications folder.
    pub fn source(&self) -> Option<String> {
        match &self.target {
            Target::Program(path, _) | Target::Files(path) => path.to_str().map(String::from),
            Target::Start(id, _) | Target::Packaged { id, .. } => Some(format!("{APPS}{id}")),
            Target::Folder(id) => os::folder(*id)?.to_str().map(String::from),
            Target::Xbox => Some(format!("{APPS}{XBOX_APP_ID}")),
            Target::Settings(_) => None,
        }
    }
    /// Prefer the same Start entry that launches the app. A merged desktop
    /// program still has an independent executable icon if Start is unavailable.
    pub fn icon_sources(&self) -> [Option<String>; 2] {
        match &self.target {
            Target::Program(_, Some(id)) => [Some(format!("{APPS}{id}")), self.source()],
            Target::Start(_, path) => [self.source(), path.clone()],
            _ => [self.source(), None],
        }
    }
    /// Compiled in: its name and its program were chosen by hand.
    pub fn known(&self) -> bool {
        matches!(self.id, Cow::Borrowed(_))
    }
    /// Stands in for the icon until Windows gives it, or if it has none.
    pub fn glyph(&self) -> char {
        if let Some(root) = self.file_root() {
            return crate::files::ROOTS[root].2;
        }
        match &*self.id {
            "t3" => icons::CODE_XML,
            "edge" => icons::GLOBE,
            "explorer" => icons::FOLDER,
            "display" => icons::MONITOR,
            "audio" => icons::VOLUME_2,
            "wifi" => icons::WIFI,
            "bluetooth" => icons::BLUETOOTH,
            "battery" => icons::ZAP,
            "keyboard" => icons::KEYBOARD,
            _ if self.game => icons::GAMEPAD_2,
            _ => icons::APP_WINDOW,
        }
    }
}

/// Preserve saved IDs, pin positions and the icon. In desktop mode the
/// shortcut must never activate a running Explorer window or start a process.
pub fn for_desktop(catalog: &mut [App]) {
    for app in catalog {
        if let Target::Packaged { direct, .. } = &mut app.target {
            *direct = true;
        }
        if matches!(app.id, Cow::Borrowed("explorer"))
            && let Target::Program(path, _) = &app.target
        {
            app.target = Target::Files(path.clone());
            app.exe.clear();
            app.name = "Archivos".into();
            app.keywords = "explorador explorer carpetas windows";
        }
    }
}

// The game's store/product URI is intentionally not used. Only open the
// Xbox app itself, and only if Windows still associates it with msxbox.
const XBOX_APP_ID: &str = "Microsoft.GamingApp_8wekyb3d8bbwe!Microsoft.Xbox.App";

fn official_xbox(handler: Option<&str>) -> bool {
    handler.is_some_and(|id| id.eq_ignore_ascii_case(XBOX_APP_ID))
}

/// An entry in Start, as Windows describes it.
#[derive(Clone, Debug)]
pub struct Installed {
    pub name: String,
    /// Its place in the folder of applications.
    pub id: String,
    /// The program, document or link behind it. None in applications of the Store.
    pub path: Option<String>,
    pub options: Option<String>,
}

impl Installed {
    /// A console with arguments is some other tool's prompt.
    fn tool(&self, path: &str) -> bool {
        TOOLS.iter().any(|tool| path.ends_with(tool))
            && (self.options.is_none() || !path.ends_with(r"\cmd.exe"))
    }

    /// Leaves out most tools of Windows, documents, links and uninstallers.
    fn useful(&self) -> bool {
        let useful = match self.path.as_deref().map(str::to_lowercase) {
            _ if self.id == CONTROL_PANEL => true,
            None => self.id.contains('!'),
            Some(path) if path.ends_with(".exe") => {
                let file = path.rsplit('\\').next().unwrap_or_default();
                self.tool(&path) || !path.contains(r":\windows\") && !file.starts_with("unins")
            }
            Some(path) => is_game_link(&path),
        };
        // Cometa has to be opened with the panel closed.
        let cometa = [Some(&self.name), Some(&self.id), self.path.as_ref()]
            .into_iter()
            .flatten()
            .any(|s| flight_app(s));
        // The identifier becomes a line in the file of favorites.
        let sound = self.id.len() <= ID_LIMIT && !self.id.contains(char::is_control);
        useful && !cometa && sound && legible(&self.name)
    }
}

pub(crate) fn flight_app(s: &str) -> bool {
    let s = s.to_lowercase();
    s.contains("cometa") || s.contains("ally-neo")
}

pub fn is_game_link(s: &str) -> bool {
    GAMES.iter().any(|link| s.starts_with(link))
}

/// How an entry in Start is opened. A link already says it.
fn command(id: &str) -> String {
    if is_game_link(id) {
        id.into()
    } else {
        format!("{APPS}{id}")
    }
}

/// Drive-qualified, never a URL or UNC path.
pub(crate) fn local_path(path: &str) -> bool {
    matches!(
        path.as_bytes(),
        [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\', ..]
    ) && !path[2..].contains([':', '/', '"'])
        && !path.contains(char::is_control)
}

/// Shell links can also point at servers and game protocols. Only ask for a
/// second image from a local executable.
fn local_icon_path(path: &str) -> bool {
    local_path(path) && path.to_ascii_lowercase().ends_with(".exe")
}

/// Intentionally conservative. Other IDs keep their original Start behavior.
/// This check does not grant launch authority: the ID also has to come from
/// Windows' installed app catalog, never user text, favorites or a URI.
fn package_id(id: &str) -> bool {
    let Some((family, app)) = id.split_once('!') else {
        return false;
    };
    let Some((name, publisher)) = family.rsplit_once('_') else {
        return false;
    };
    let component = |s: &str| {
        s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
    };
    (3..=50).contains(&name.len())
        && component(name)
        && publisher.len() == 13
        && publisher.bytes().all(|c| c.is_ascii_alphanumeric())
        && (1..=64).contains(&app.len())
        && component(app)
}

/// The known ones come first. If one is also in Start, it is opened from there.
fn merge(apps: &mut Vec<App>, mut installed: Vec<Installed>) {
    installed.retain(Installed::useful);
    installed.sort_by_cached_key(|new| normalize(&new.name));
    let known = apps.len();
    for new in installed {
        let path = new.path.unwrap_or_default();
        let known = &mut apps[..known];
        let entry = known.iter_mut().find_map(|app| match &mut app.target {
            Target::Program(program, entry @ None) => program
                .as_os_str()
                .eq_ignore_ascii_case(&path)
                .then_some(entry),
            _ => None,
        });
        if let Some(entry) = entry {
            *entry = Some(new.id);
            continue;
        }
        // Playnite has two programs and Xbox does not say which one is its own.
        let name = normalize(&new.name);
        if known
            .iter()
            .any(|app| !app.exe.is_empty() && normalize(&app.name) == name)
        {
            continue;
        }
        let mut file = path.rsplit('\\').next().unwrap_or_default();
        let game = path.contains("://") || is_game_client(file) || new.id == XBOX_APP_ID;
        // It leaves the window to another program.
        if file.eq_ignore_ascii_case("Battle.net Launcher.exe") {
            file = "Battle.net.exe";
        }
        // With options, the same program may have other things open.
        let single = new.options.is_none() && !path.contains("://");
        apps.push(App {
            name: new.name,
            exe: if single { file.into() } else { String::new() },
            game,
            id: Cow::Owned(new.id.clone()),
            keywords: "",
            target: if single && path.is_empty() && package_id(&new.id) {
                Target::Packaged {
                    id: new.id,
                    direct: false,
                }
            } else {
                Target::Start(new.id, local_icon_path(&path).then_some(path))
            },
        });
    }
}

#[cfg(any(test, not(windows)))]
fn roots(id: Folder) -> Option<PathBuf> {
    Some(PathBuf::from(match id {
        Folder::Local => "local",
        Folder::Programs => "programs",
        Folder::ProgramsX86 => "x86",
        Folder::Windows => "windows",
        _ => return None,
    }))
}

/// What a console with everything installed would offer.
#[cfg(any(test, not(windows)))]
pub fn sample() -> Vec<App> {
    let mut apps = discover(roots, |_| true, Some(XBOX_APP_ID));
    merge(&mut apps, start_menu());
    apps
}

/// A bit of everything that can be found in Start.
#[cfg(any(test, not(windows)))]
fn start_menu() -> Vec<Installed> {
    let store = [
        ("AMD Software", "AMDRadeonSoftware_0a9344xs7nr4m!App"),
        (
            "Bloc de notas",
            "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
        ),
        ("Cámara", "Microsoft.WindowsCamera_8wekyb3d8bbwe!App"),
        ("Claude", "Claude_pzs8sxrjxfjjc!Claude"),
        (
            "Configuración",
            "windows.immersivecontrolpanel_cw5n1h2txyewy!app",
        ),
        ("Game Bar", "Microsoft.XboxGamingOverlay_8wekyb3d8bbwe!App"),
        (
            "Herramienta Recortes",
            "Microsoft.ScreenSketch_8wekyb3d8bbwe!App",
        ),
        (
            "Microsoft Store",
            "Microsoft.WindowsStore_8wekyb3d8bbwe!App",
        ),
        (
            "Seguridad de Windows",
            "Microsoft.SecHealthUI_8wekyb3d8bbwe!SecHealthUI",
        ),
        ("Spotify", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
        ("Telegram", "38833FF26BA1D.UnigramPreview_g9c9v27vpyspw!App"),
        ("Terminal", "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"),
        ("XBOX", XBOX_APP_ID),
    ]
    .map(|(name, id)| (name, id, None, None));
    let desktop = [
        (
            "7-Zip File Manager",
            r"C:\Program Files\7-Zip\7zFM.exe",
            None,
        ),
        ("7-Zip Help", r"C:\Program Files\7-Zip\7-zip.chm", None),
        (
            "Administrador de tareas",
            r"C:\WINDOWS\system32\taskmgr.exe",
            Some("/7"),
        ),
        (
            "Battle.net",
            r"C:\Program Files (x86)\Battle.net\Battle.net Launcher.exe",
            None,
        ),
        ("chiaki-ng", r"C:\Program Files\chiaki-ng\chiaki.exe", None),
        (
            "chiaki-ng (OpenGL)",
            r"C:\Program Files\chiaki-ng\chiaki.exe",
            Some("--opengl"),
        ),
        (
            "Cometa RS",
            r"C:\Users\Usuario\AppData\Local\Programs\cometa-rs\cometa.exe",
            None,
        ),
        ("Counter-Strike 2", "steam://rungameid/730", None),
        (
            "CrystalDiskInfo",
            r"C:\Program Files\CrystalDiskInfo\DiskInfo64.exe",
            None,
        ),
        ("Ejecutar", "::{2559A1F3-21D7-11D4-BDAF-00C04F60B9F0}", None),
        (
            "Google Drive",
            r"C:\Program Files\Google\Drive File Stream\GoogleDriveFS.exe",
            None,
        ),
        (
            "HWiNFO® 64",
            r"C:\Program Files\HWiNFO64\HWiNFO64.EXE",
            None,
        ),
        (
            "LegionSpace",
            r"C:\Program Files\Lenovo\LegionSpace\LegionSpace.exe",
            Some("/rc"),
        ),
        (
            "Playnite",
            r"C:\Users\Usuario\AppData\Local\Playnite\Playnite.DesktopApp.exe",
            None,
        ),
        (
            "Safe Mode",
            r"C:\Users\Usuario\AppData\Local\Playnite\Safe Mode.bat",
            None,
        ),
        ("Servicios", r"C:\WINDOWS\system32\services.msc", None),
        (
            "Steam Support Center",
            "http://support.steampowered.com/",
            None,
        ),
        (
            "Tailscale",
            r"C:\Program Files\Tailscale\tailscale-ipn.exe",
            None,
        ),
        (
            "Uninstall",
            r"C:\Users\Usuario\AppData\Local\Playnite\unins000.exe",
            None,
        ),
        // The one of Windows, but not the known one: it opens another folder.
        (
            "Windows Software Development Kit",
            r"C:\WINDOWS\explorer.exe",
            Some(r"C:\Kits"),
        ),
    ]
    .map(|(name, path, options)| (name, path, Some(path), options));
    store
        .into_iter()
        .chain(desktop)
        .map(|(name, id, path, options)| Installed {
            name: name.into(),
            id: id.into(),
            path: path.map(String::from),
            options: options.map(String::from),
        })
        .collect()
}

pub(crate) use os::folder as known_folder;

pub fn catalog(installed: Vec<Installed>) -> Vec<App> {
    let mut apps = discover(os::folder, available, os::xbox_handler().as_deref());
    merge(&mut apps, installed);
    apps
}

fn available(path: &Path) -> bool {
    path.is_absolute() && fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

fn discover(
    folder: impl Fn(Folder) -> Option<PathBuf>,
    exists: impl Fn(&Path) -> bool,
    xbox_handler: Option<&str>,
) -> Vec<App> {
    let mut apps = Vec::new();
    let local = folder(Folder::Local);
    let user = local.as_ref().map(|p| p.join("Programs"));
    let system = folder(Folder::Programs);
    let x86 = folder(Folder::ProgramsX86);
    let windows = folder(Folder::Windows);
    let roots = [&user, &system, &x86, &local];
    let program =
        |id: &'static str, name: &str, keywords, bases: &[&Option<PathBuf>], paths: &[&str]| {
            let found = bases
                .iter()
                .filter_map(|root| root.as_ref())
                .find_map(|root| {
                    paths
                        .iter()
                        .map(|p| {
                            let mut path = root.clone();
                            path.extend(p.split('/'));
                            path
                        })
                        .find(|p| exists(p))
                });
            found.map(|path| App {
                id: id.into(),
                name: name.into(),
                exe: path
                    .file_name()
                    .expect("fixed filename")
                    .to_string_lossy()
                    .into_owned(),
                keywords,
                game: matches!(id, "playnite" | "steam"),
                target: Target::Program(path, None),
            })
        };
    apps.extend(program(
        "t3",
        "T3 Code",
        "hilos agentes código beta",
        &roots,
        &[
            "T3 Code/T3 Code.exe",
            "T3 Code (Beta)/T3 Code (Beta).exe",
            "T3 Code (Beta)/T3 Code.exe",
            "T3 Code/T3 Code (Beta).exe",
            "T3 Code/T3Code.exe",
            "T3 Code (Beta)/T3Code.exe",
            "T3Code/T3 Code (Beta).exe",
            "T3Code/T3Code.exe",
            "T3Code/T3 Code.exe",
            "t3-code/T3 Code.exe",
            "t3-code/T3 Code (Beta).exe",
            "t3-code/T3Code.exe",
            "t3-code-desktop/T3 Code (Beta).exe",
            "t3-code-desktop/T3 Code.exe",
        ],
    ));
    apps.extend(program(
        "edge",
        "Edge",
        "microsoft navegador internet web",
        &[&x86, &system, &local],
        &["Microsoft/Edge/Application/msedge.exe"],
    ));
    apps.extend(program(
        "explorer",
        "Explorador",
        "archivos carpetas windows",
        &[&windows],
        &["explorer.exe"],
    ));
    apps.extend(program(
        "playnite",
        "Playnite",
        "juegos biblioteca",
        &[&local, &user, &system, &x86],
        &[
            "Playnite/Playnite.FullscreenApp.exe",
            "Playnite/Playnite.DesktopApp.exe",
        ],
    ));
    for (id, name, keywords, target) in [
        (
            "downloads",
            "Descargas",
            "downloads archivos",
            Target::Folder(Folder::Downloads),
        ),
        (
            "documents",
            "Documentos",
            "documents archivos",
            Target::Folder(Folder::Documents),
        ),
    ] {
        apps.push(App {
            id: id.into(),
            name: name.into(),
            exe: String::new(),
            game: false,
            keywords,
            target,
        });
    }
    apps.extend(program(
        "steam",
        "Steam",
        "juegos biblioteca valve",
        &[&x86, &system, &local, &user],
        &["Steam/steam.exe"],
    ));
    if official_xbox(xbox_handler) {
        apps.push(App {
            id: "xbox".into(),
            name: "Xbox".into(),
            exe: "XboxPcApp.exe".into(),
            game: true,
            keywords: "juegos biblioteca game pass microsoft",
            target: Target::Xbox,
        });
    }
    for (id, name, keywords, target) in [
        (
            "folder.desktop",
            "Escritorio",
            "desktop archivos",
            Target::Folder(Folder::Desktop),
        ),
        (
            "folder.pictures",
            "Imágenes",
            "pictures fotos archivos",
            Target::Folder(Folder::Pictures),
        ),
        (
            "folder.videos",
            "Vídeos",
            "videos archivos",
            Target::Folder(Folder::Videos),
        ),
        (
            "folder.music",
            "Música",
            "music canciones archivos",
            Target::Folder(Folder::Music),
        ),
        (
            "display",
            "Pantalla",
            "ajustes brillo resolución",
            Target::Settings("display"),
        ),
        (
            "audio",
            "Sonido",
            "ajustes altavoces volumen audio",
            Target::Settings("sound"),
        ),
        (
            "wifi",
            "Wi-Fi",
            "ajustes wifi red conexión",
            Target::Settings("network-wifi"),
        ),
        (
            "bluetooth",
            "Bluetooth",
            "ajustes dispositivos",
            Target::Settings("bluetooth"),
        ),
        (
            "battery",
            "Batería",
            "ajustes energía carga",
            Target::Settings("battery"),
        ),
        (
            "keyboard",
            "Teclado",
            "ajustes accesibilidad",
            Target::Settings("easeofaccess-keyboard"),
        ),
    ] {
        apps.push(App {
            id: id.into(),
            name: name.into(),
            exe: String::new(),
            game: false,
            keywords,
            target,
        });
    }
    apps
}

// The owner must still have focus after potentially slow folder, filesystem
// and handler lookups. Keep authorization adjacent to ShellExecuteW.
fn dispatch(
    target: &OsStr,
    permit: impl FnOnce() -> bool,
    open: impl FnOnce(&OsStr) -> bool,
) -> bool {
    permit() && open(target)
}

pub fn launch(app: &App, permit: impl Fn() -> bool) -> bool {
    match &app.target {
        Target::Files(_) => false,
        Target::Program(path, entry) => {
            let start = |id: &String| dispatch(command(id).as_ref(), &permit, os::open);
            entry.as_ref().is_some_and(start)
                || available(path) && dispatch(path.as_os_str(), &permit, os::open)
        }
        Target::Packaged { id, direct: true } => {
            if !permit() {
                return false;
            }
            // Only fall back when we never reached the activation call. A
            // failed or delayed reply must not cause a second launch.
            os::activate(id, &permit)
                .unwrap_or_else(|| dispatch(command(id).as_ref(), permit, os::open))
        }
        Target::Start(id, _) | Target::Packaged { id, direct: false } => {
            dispatch(command(id).as_ref(), permit, os::open)
        }
        Target::Folder(id) => os::folder(*id)
            .is_some_and(|path| path.is_dir() && dispatch(path.as_os_str(), permit, os::open)),
        Target::Settings(section) => open_settings(section, permit),
        Target::Xbox => {
            official_xbox(os::xbox_handler().as_deref())
                && dispatch("msxbox:".as_ref(), permit, os::open)
        }
    }
}

fn settings_uri(section: &str) -> Option<&'static str> {
    Some(match section {
        "display" => "ms-settings:display",
        "bluetooth" => "ms-settings:bluetooth",
        "network-wifi" => "ms-settings:network-wifi",
        "network-status" => "ms-settings:network-status",
        "notifications" => "ms-settings:notifications",
        "taskbar" => "ms-settings:taskbar",
        "easeofaccess-keyboard" => "ms-settings:easeofaccess-keyboard",
        "sound" => "ms-settings:sound",
        "apps-volume" => "ms-settings:apps-volume",
        "battery" => "ms-settings:powersleep",
        "startupapps" => "ms-settings:startupapps",
        "storagerecommendations" => "ms-settings:storagerecommendations",
        "storagesense" => "ms-settings:storagesense",
        _ => return None,
    })
}

pub fn open_settings(section: &str, permit: impl FnOnce() -> bool) -> bool {
    settings_uri(section).is_some_and(|uri| dispatch(uri.as_ref(), permit, os::open))
}

/// The dialog of Windows to turn it off, restart it or put it to sleep. The
/// panel does none of that by itself.
pub fn end_session(permit: impl Fn() -> bool) -> bool {
    os::end_session(&permit)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PowerAction {
    TurnOff,
    Restart,
}

impl PowerAction {
    // Positive timeouts imply /f on Windows. Do not force-close applications.
    pub fn arguments(self) -> [&'static str; 3] {
        [
            match self {
                Self::TurnOff => "/s",
                Self::Restart => "/r",
            },
            "/t",
            "0",
        ]
    }

    #[cfg(windows)]
    pub fn request(self, permitted: impl Fn() -> bool) -> bool {
        #[cfg(test)]
        {
            let _ = (self, permitted);
            false
        }
        #[cfg(not(test))]
        {
            use std::{
                ffi::OsString,
                os::windows::{ffi::OsStringExt, process::CommandExt},
                path::PathBuf,
            };
            use windows_sys::Win32::System::{
                SystemInformation::GetSystemDirectoryW, Threading::CREATE_NO_WINDOW,
            };
            let mut path = [0u16; 512];
            // SAFETY: the buffer length is in WCHARs. Do not consult PATH or environment variables.
            let len = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
            if len == 0 || len >= path.len() {
                return false;
            }
            let root = PathBuf::from(OsString::from_wide(&path[..len]));
            root.is_absolute()
                && permitted()
                && std::process::Command::new(root.join("shutdown.exe"))
                    .current_dir(root)
                    .args(self.arguments())
                    .creation_flags(CREATE_NO_WINDOW)
                    .status()
                    .is_ok_and(|s| s.success())
        }
    }
}

#[test]
fn power_choices_never_supply_force_or_remote_options() {
    assert_eq!(PowerAction::TurnOff.arguments(), ["/s", "/t", "0"]);
    assert_eq!(PowerAction::Restart.arguments(), ["/r", "/t", "0"]);
}

pub(crate) fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter_map(|c| match c {
            'á' => Some('a'),
            'é' => Some('e'),
            'í' => Some('i'),
            'ó' => Some('o'),
            'ú' | 'ü' => Some('u'),
            'ñ' => Some('n'),
            '\u{300}'..='\u{36f}' => None,
            c => Some(c),
        })
        .collect()
}

/// How far a name is from what was written. Nothing is closer than 0.
fn distance(name: &str, query: &str) -> usize {
    let far = |term| {
        let mut words = name.split(|c: char| !c.is_alphanumeric());
        match words.any(|word| word.starts_with(term)) {
            true => 0,
            false => 2 - usize::from(name.contains(term)),
        }
    };
    query.split_whitespace().map(far).sum()
}

/// The closest names go first. The settings of Windows go after the applications.
pub fn filtered(catalog: &[App], query: &str) -> Vec<usize> {
    // Opening the library or moving a tile needs the default order, not
    // normalized search strings for every program in Start.
    if query.trim().is_empty() {
        let mut items = Vec::with_capacity(catalog.len());
        let mut settings = Vec::new();
        for (index, app) in catalog.iter().enumerate() {
            if matches!(app.target, Target::Settings(_)) {
                settings.push(index);
            } else {
                items.push(index);
            }
        }
        items.extend(settings);
        return items;
    }
    let query = normalize(query);
    let mut found: Vec<_> = catalog
        .iter()
        .enumerate()
        .filter_map(|(i, app)| {
            // Nobody would look for the extension or for what Windows makes up.
            let exe = stem(&app.exe);
            let id = if app.known() { &*app.id } else { "" };
            let text = normalize(&format!("{} {exe} {} {id}", app.name, app.keywords));
            query
                .split_whitespace()
                .all(|term| text.contains(term))
                .then_some(i)
        })
        .collect();
    found.sort_by_cached_key(|&i| {
        let name = normalize(&catalog[i].name);
        let settings = matches!(catalog[i].target, Target::Settings(_));
        let start = name.starts_with(query.trim());
        (distance(&name, &query), !start, settings)
    });
    found
}

/// Changes stay in memory until the user explicitly saves the whole list.
#[derive(Default)]
pub struct FavoriteEditor {
    draft: Vec<usize>,
    replacing: Option<usize>,
}

impl FavoriteEditor {
    pub const LIMIT: usize = 6;
    pub fn begin(current: &[usize]) -> Self {
        Self {
            draft: current.to_vec(),
            replacing: None,
        }
    }
    pub fn items(&self) -> &[usize] {
        &self.draft
    }
    pub fn candidate(&self) -> Option<usize> {
        self.replacing
    }
    /// One-based position in the draft. The order also determines which
    /// shortcuts are visible on Home and the dock.
    pub fn rank(&self, index: usize) -> Option<usize> {
        self.draft.iter().position(|&i| i == index).map(|p| p + 1)
    }
    pub fn promote(&mut self, index: usize) -> bool {
        let Some(rank) = self.rank(index) else {
            return false;
        };
        if rank == 1 || self.replacing.is_some() {
            return false;
        }
        self.draft[..rank].rotate_right(1);
        true
    }
    pub fn toggle(&mut self, index: usize) {
        self.replacing = None;
        if let Some(position) = self.draft.iter().position(|&i| i == index) {
            self.draft.remove(position);
        } else if self.draft.len() < LIMIT {
            self.draft.push(index);
        } else {
            self.replacing = Some(index);
        }
    }
    pub fn replace(&mut self, position: usize) -> bool {
        let (Some(index), Some(slot)) = (self.replacing, self.draft.get_mut(position)) else {
            return false;
        };
        *slot = index;
        self.replacing = None;
        true
    }
    pub fn cancel_replace(&mut self) {
        self.replacing = None;
    }
    pub fn commit(&self, current: &mut Vec<usize>, save: impl FnOnce(&[usize]) -> bool) -> bool {
        if self.replacing.is_some() || (*current != self.draft && !save(&self.draft)) {
            return false;
        }
        current.clone_from(&self.draft);
        true
    }
}

pub(crate) fn favorites_path() -> Option<PathBuf> {
    Some(
        os::folder(Folder::Local)?
            .join("LegionPanel")
            .join("favorites.txt"),
    )
}

pub fn load_favorites(catalog: &[App]) -> Vec<usize> {
    favorites_path()
        .and_then(|path| read_at(catalog, &path))
        .unwrap_or_else(|| (0..catalog.len().min(LIMIT)).collect())
}

/// Room for the chosen ones and as many that are missing, with long identifiers.
const FILE_LIMIT: u64 = crate::maintenance::MAX_BYTES[1];
pub(crate) const ID_LIMIT: usize = 512;

fn read_ids(path: &Path) -> Option<Vec<String>> {
    ids_in(&crate::profile::read(path, FILE_LIMIT)?)
}

fn ids_in(text: &str) -> Option<Vec<String>> {
    let mut lines = text.lines();
    if text.len() as u64 > FILE_LIMIT || lines.next()? != VERSION {
        return None;
    }
    Some(lines.map(String::from).collect())
}

/// Some programs have their version in the path, so it changes with each update.
fn same(a: &str, b: &str) -> bool {
    let version = |s: &str| s.contains('.') && s.chars().all(|c| matches!(c, '.' | '0'..='9'));
    let (a, b): (Vec<_>, Vec<_>) = (a.split('\\').collect(), b.split('\\').collect());
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| *a == b || version(a) && version(b))
}

fn read_at(catalog: &[App], path: &Path) -> Option<Vec<usize>> {
    let mut saved = Vec::new();
    for id in read_ids(path)? {
        let exact = catalog.iter().position(|app| app.id == id);
        if let Some(index) = exact.or_else(|| catalog.iter().position(|app| same(&app.id, &id)))
            && !saved.contains(&index)
        {
            saved.push(index);
            if saved.len() == LIMIT {
                break;
            }
        }
    }
    Some(saved)
}

pub fn save_favorites(catalog: &[App], indexes: &[usize]) -> bool {
    favorites_path().is_some_and(|path| write_at(catalog, indexes, &path).is_ok())
}

fn write_at(catalog: &[App], indexes: &[usize], path: &Path) -> std::io::Result<()> {
    use std::io::ErrorKind;
    if indexes.len() > LIMIT
        || indexes
            .iter()
            .enumerate()
            .any(|(i, &v)| v >= catalog.len() || indexes[..i].contains(&v))
    {
        return Err(ErrorKind::InvalidInput.into());
    }
    let valid =
        |id: &str| !id.trim().is_empty() && id.len() <= ID_LIMIT && !id.contains(char::is_control);
    crate::profile::update(path, FILE_LIMIT, |old| {
        // Read missing favorites under the same exclusive handle as the save.
        let mut missing = match old {
            Some(data) => ids_in(data)?,
            None => Vec::new(),
        };
        if !missing.iter().all(|id| valid(id)) || !indexes.iter().all(|&i| valid(&catalog[i].id)) {
            return None;
        }
        missing.retain(|id| !catalog.iter().any(|app| same(&app.id, id)));
        let mut text = format!("{VERSION}\n");
        for id in indexes
            .iter()
            .map(|&i| catalog[i].id.as_ref())
            .chain(missing.iter().take(LIMIT).map(String::as_str))
        {
            text.push_str(id);
            text.push('\n');
        }
        Some(text)
    })
}

#[cfg(not(windows))]
mod os {
    pub fn xbox_handler() -> Option<String> {
        None
    }
    pub fn folder(_: super::Folder) -> Option<std::path::PathBuf> {
        None
    }
    pub fn activate(_: &str, _: &dyn Fn() -> bool) -> Option<bool> {
        None
    }
    pub fn end_session(_: &dyn Fn() -> bool) -> bool {
        false
    }
    pub fn open(_: &std::ffi::OsStr) -> bool {
        false
    }
}

#[cfg(windows)]
mod os {
    use super::Folder;
    use std::ffi::{OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Component, Path, PathBuf, Prefix};
    use std::ptr::{null, null_mut};
    use windows::core::PCWSTR;
    use windows_sys::{
        Win32::System::Com::CoTaskMemFree,
        Win32::UI::Input::KeyboardAndMouse::GetActiveWindow,
        Win32::UI::Shell::{
            ASSOCF_IS_PROTOCOL, ASSOCSTR_APPID, AssocQueryStringW, FOLDERID_Documents,
            FOLDERID_Downloads, FOLDERID_LocalAppData, FOLDERID_ProgramFiles,
            FOLDERID_ProgramFilesX86, FOLDERID_Windows, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
            ShellExecuteW,
        },
        Win32::UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, GetShellWindow, GetWindowThreadProcessId, SW_SHOWNORMAL,
        },
        core::w,
    };

    pub fn folder(id: Folder) -> Option<PathBuf> {
        let guid = match id {
            Folder::Local => FOLDERID_LocalAppData,
            Folder::Programs => FOLDERID_ProgramFiles,
            Folder::ProgramsX86 => FOLDERID_ProgramFilesX86,
            Folder::Windows => FOLDERID_Windows,
            Folder::Downloads => FOLDERID_Downloads,
            Folder::Documents => FOLDERID_Documents,
            Folder::Desktop => windows_sys::Win32::UI::Shell::FOLDERID_Desktop,
            Folder::Pictures => windows_sys::Win32::UI::Shell::FOLDERID_Pictures,
            Folder::Videos => windows_sys::Win32::UI::Shell::FOLDERID_Videos,
            Folder::Music => windows_sys::Win32::UI::Shell::FOLDERID_Music,
            Folder::SavedGames => windows_sys::Win32::UI::Shell::FOLDERID_SavedGames,
            Folder::OneDrive => windows_sys::Win32::UI::Shell::FOLDERID_OneDrive,
            Folder::Startup => windows_sys::Win32::UI::Shell::FOLDERID_Startup,
            Folder::UserPrograms => windows_sys::Win32::UI::Shell::FOLDERID_UserProgramFiles,
            Folder::StartMenuPrograms => windows_sys::Win32::UI::Shell::FOLDERID_Programs,
        };
        let mut raw = null_mut();
        // Do not probe a redirected folder while simply building the catalog.
        // SAFETY: raw is an owned, NUL-terminated CoTaskMem allocation on success.
        unsafe {
            let hr = SHGetKnownFolderPath(&guid, KF_FLAG_DONT_VERIFY as u32, null_mut(), &mut raw);
            if hr < 0 || raw.is_null() {
                CoTaskMemFree(raw.cast());
                return None;
            }
            let path = PathBuf::from(OsString::from_wide(PCWSTR(raw).as_wide()));
            CoTaskMemFree(raw.cast());
            let local = matches!(path.components().next(),
                Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
            (local && path.is_absolute()).then_some(path)
        }
    }

    pub fn xbox_handler() -> Option<String> {
        // ASSOCSTR_APPID returns the current user's AppUserModelID for a URI.
        // The associated executable or command string is never retrieved or run.
        let mut buffer = [0u16; 256];
        let mut size = buffer.len() as u32;
        // SAFETY: The protocol is a static UTF-16 literal, and size is the
        // actual number of writable UTF-16 units in buffer.
        let hr = unsafe {
            AssocQueryStringW(
                ASSOCF_IS_PROTOCOL,
                ASSOCSTR_APPID,
                w!("msxbox"),
                null(),
                buffer.as_mut_ptr(),
                &mut size,
            )
        };
        if hr != 0 {
            return None;
        }
        let end = buffer.iter().position(|&c| c == 0)?;
        String::from_utf16(&buffer[..end]).ok()
    }

    pub fn activate(id: &str, permit: &dyn Fn() -> bool) -> Option<bool> {
        use windows::Win32::{
            System::Com::{CLSCTX_LOCAL_SERVER, CoAllowSetForegroundWindow, CoCreateInstance},
            UI::Shell::{
                AO_NOERRORUI, ApplicationActivationManager, IApplicationActivationManager,
            },
        };
        let wide: Vec<u16> = id.encode_utf16().chain([0]).collect();
        // SAFETY: the foreground panel owns its COM apartment. The local
        // server retains activation arguments if the panel exits for a game.
        let activation: IApplicationActivationManager =
            unsafe { CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER) }
                .ok()?;
        if !permit() {
            return Some(false);
        }
        // Keep focus permission scoped to the system activation manager.
        let _ = unsafe { CoAllowSetForegroundWindow(&activation, None) };
        Some(
            permit()
                && unsafe {
                    activation.ActivateApplication(
                        PCWSTR(wide.as_ptr()),
                        PCWSTR::null(),
                        AO_NOERRORUI,
                    )
                }
                .is_ok(),
        )
    }

    /// Explorer shows it, so without Explorer there is none.
    pub fn end_session(permit: &dyn Fn() -> bool) -> bool {
        use windows::Win32::{
            System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            UI::Shell::{IShellDispatch, Shell},
        };
        let mut explorer = 0;
        // SAFETY: the foreground panel owns its COM apartment, and a window
        // that is gone leaves the identifier at zero.
        unsafe {
            GetWindowThreadProcessId(GetShellWindow(), &mut explorer);
            let Ok(shell) =
                CoCreateInstance::<_, IShellDispatch>(&Shell, None, CLSCTX_INPROC_SERVER)
            else {
                return false;
            };
            // Only Explorer may take the focus from the panel.
            explorer != 0
                && permit()
                && AllowSetForegroundWindow(explorer) != 0
                && shell.ShutdownWindows().is_ok()
        }
    }

    pub fn open(target: &OsStr) -> bool {
        let mut wide: Vec<u16> = target.encode_wide().collect();
        if wide.is_empty() || wide.contains(&0) {
            return false;
        }
        wide.push(0);
        // What Start opens has its own verb and its own folder.
        let start = target.as_encoded_bytes().starts_with(b"shell:");
        let verb = if start { null() } else { w!("open") };
        let folder: Option<Vec<u16>> = Path::new(target)
            .parent()
            .filter(|path| path.is_absolute())
            .map(|path| path.as_os_str().encode_wide().chain([0]).collect());
        // SAFETY: the UTF-16 strings live for the full call. No arguments,
        // requested elevation or command interpreter. What Windows has to say
        // goes over the panel, and not behind it.
        unsafe {
            ShellExecuteW(
                GetActiveWindow(),
                verb,
                wide.as_ptr(),
                null(),
                folder.as_ref().map_or(null(), Vec::as_ptr),
                SW_SHOWNORMAL,
            ) as isize
                > 32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without the ones of Start.
    fn known() -> Vec<App> {
        discover(roots, |_| true, Some(XBOX_APP_ID))
    }

    fn place(apps: &[App], name: &str) -> usize {
        apps.iter().position(|a| a.name == name).unwrap()
    }

    #[test]
    fn start_adds_its_applications_without_the_rest() {
        let (apps, known) = (sample(), known());
        let (first, more) = apps.split_at(known.len());
        assert_eq!(first, known);
        let names: Vec<_> = more.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "7-Zip File Manager",
                "Administrador de tareas",
                "AMD Software",
                "Battle.net",
                "Bloc de notas",
                "Cámara",
                "chiaki-ng",
                "chiaki-ng (OpenGL)",
                "Claude",
                "Configuración",
                "Counter-Strike 2",
                "CrystalDiskInfo",
                "Game Bar",
                "Google Drive",
                "Herramienta Recortes",
                "HWiNFO® 64",
                "LegionSpace",
                "Microsoft Store",
                "Seguridad de Windows",
                "Spotify",
                "Tailscale",
                "Telegram",
                "Terminal",
            ]
        );
        for app in more {
            let game = matches!(&*app.name, "Battle.net" | "Counter-Strike 2");
            assert_eq!(app.game, game, "{app:?}");
            assert!(!app.known() && app.source().unwrap().starts_with(APPS));
        }
        let exe = |name| more[place(more, name)].exe.as_str();
        assert_eq!(exe("chiaki-ng"), "chiaki.exe");
        assert_eq!(exe("Battle.net"), "Battle.net.exe");
        for name in [
            // With its arguments it never takes the window of another.
            "Administrador de tareas",
            "chiaki-ng (OpenGL)",
            "Counter-Strike 2",
            "LegionSpace",
            "Spotify",
        ] {
            assert_eq!(exe(name), "", "{name}");
        }
    }

    fn entry(name: &str, id: &str, path: Option<&str>) -> Installed {
        Installed {
            name: name.into(),
            id: id.into(),
            path: path.map(String::from),
            options: Some("--touch".into()),
        }
    }

    #[test]
    fn only_unambiguous_installed_packages_use_desktop_activation() {
        let id = "Demo.Photo_8wekyb3d8bbwe!Photo.App";
        assert!(package_id(id));
        for other in [
            "x!A",
            "not-a-package!A",
            "Photo_8wekyb3d8bbwe!",
            "Photo_8wekyb3d8bbwe!App!2",
            "Photo_8wekyb3d8bbwe!App /c",
            "Photo_8wekyb3d8bbwe!App\0",
        ] {
            assert!(!package_id(other));
        }
        let mut package = entry("Photo", id, None);
        package.options = None;
        let with_command = entry("Shortcut", id, None);
        let mut with_exe = entry("Local", id, Some(r"C:\Demo\Photo.exe"));
        with_exe.options = None;
        let mut apps = Vec::new();
        merge(&mut apps, vec![package, with_command, with_exe]);
        assert_eq!(apps.len(), 3);
        assert!(matches!(
            apps[1].target,
            Target::Packaged { direct: false, .. }
        ));
        let original = apps[1].icon_sources();
        for_desktop(&mut apps);
        assert!(matches!(apps[0].target, Target::Start(..)));
        assert!(matches!(
            apps[1].target,
            Target::Packaged { direct: true, .. }
        ));
        assert!(matches!(apps[2].target, Target::Start(..)));
        assert_eq!(apps[1].icon_sources(), original);
        assert!(!launch(&apps[1], || false));
    }

    #[test]
    fn start_artwork_falls_back_only_to_a_local_executable() {
        let path = r"C:\WindowsApps\Example\App.EXE";
        let mut apps = Vec::new();
        merge(&mut apps, vec![entry("Example", "Example!App", Some(path))]);
        assert_eq!(
            apps[0].icon_sources(),
            [Some(format!("{APPS}Example!App")), Some(path.to_owned())]
        );
        for invalid in [
            r"\\example\test.exe",
            "game.exe",
            "steam://game",
            "https://example/app.exe",
            r"D:\test.exe:other.exe",
            r"C:\game.lnk",
        ] {
            assert!(!local_icon_path(invalid));
        }
    }

    #[test]
    fn a_known_program_opens_as_start_does() {
        let (mut apps, before) = (known(), known());
        let path = before[0].source().unwrap().to_uppercase();
        let found = vec![
            entry("T3 Code (sin nada)", "second", Some(&path)),
            entry("T3 Code (Beta)", "com.t3tools.t3code", Some(&path)),
            entry("STEAM", "other.steam", Some(r"D:\steam\steam.exe")),
        ];
        merge(&mut apps, found);
        assert!(matches!(&apps[0].target,
            Target::Program(_, Some(id)) if id == "com.t3tools.t3code"));
        assert_eq!(
            apps[0].icon_sources(),
            [
                Some(format!("{APPS}com.t3tools.t3code")),
                before[0].source()
            ]
        );
        // The fallback executable and identity are unchanged.
        assert_eq!(apps[0].source(), before[0].source());
        assert_eq!((&apps[0].id, &apps[0].exe), (&before[0].id, &before[0].exe));
        assert_eq!(apps[1..before.len()], before[1..]);
        assert_eq!(apps.len(), before.len() + 1);
        assert_eq!(apps.last().unwrap().name, "T3 Code (sin nada)");
        assert_eq!(
            command("com.t3tools.t3code"),
            r"shell:AppsFolder\com.t3tools.t3code"
        );
        assert_eq!(command("steam://rungameid/730"), "steam://rungameid/730");
    }

    #[test]
    fn entries_that_could_do_harm_are_left_out() {
        let long = format!("{}!App", "a".repeat(ID_LIMIT));
        for (name, id, path) in [
            ("Cometa", "Vendor.App_1!App", None),
            ("Vuelo", "Vendor.Cometa_1!App", None),
            ("Vuelo", "vuelo", Some(r"C:\Apps\ALLY-NEO\vuelo.exe")),
            ("Dos líneas", "Vendor.App_1!App\nt3", None),
            ("Largo", &long, None),
            (" 夜 ", "Vendor.App_1!App", None),
            ("Sin paquete", "Vendor.App", None),
            (
                "Enlace",
                "Vendor.App",
                Some("https://example.com/setup.exe?!"),
            ),
            (
                "Consola",
                "Vendor.App",
                Some(r"D:\Windows\System32\cmd.exe"),
            ),
        ] {
            assert!(!entry(name, id, path).useful(), "{name} {id} {path:?}");
        }
        assert!(entry("Largo", &long[4..], None).useful());
    }

    #[test]
    fn only_four_tools_of_windows_are_offered() {
        let system = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}";
        let tool = |file: &str, options: Option<&str>| Installed {
            name: "Herramienta".into(),
            id: format!(r"{system}\{file}"),
            path: Some(format!(r"C:\WINDOWS\system32\{file}")),
            options: options.map(String::from),
        };
        let panel = |path| entry("Panel de control", CONTROL_PANEL, path);
        for useful in [
            tool("Taskmgr.exe", Some("/7")),
            tool("cmd.exe", None),
            tool("msinfo32.exe", None),
            panel(None),
            panel(Some("::{26EE0668-A00A-44D7-9371-BEB064C98683}")),
        ] {
            assert!(useful.useful(), "{useful:?}");
        }
        for other in [
            tool("cleanmgr.exe", None),
            tool("services.msc", None),
            tool("osk.exe", None),
            tool("cmd.exe", Some(r"/k C:\nodejs\nodevars.bat")),
            entry(
                "Símbolo del sistema",
                "x",
                Some(r"C:\WINDOWS\SysWOW64\cmd.exe"),
            ),
        ] {
            assert!(!other.useful(), "{other:?}");
        }
    }

    #[test]
    fn a_favorite_that_is_missing_is_not_forgotten() {
        const { assert!(2 * LIMIT * (ID_LIMIT + 1) + VERSION.len() < FILE_LIMIT as usize) };
        with_preferences(|path| {
            let (apps, known) = (sample(), known());
            let (spotify, claude) = (place(&apps, "Spotify"), place(&apps, "Claude"));
            write_at(&apps, &[spotify, 0, claude], path).unwrap();
            // Start has not been read yet.
            assert_eq!(read_at(&known, path).unwrap(), [0]);
            write_at(&known, &[2, 0], path).unwrap();
            assert_eq!(read_at(&apps, path).unwrap(), [2, 0, spotify, claude]);
            // Once everything is known, what is not chosen goes.
            write_at(&apps, &[claude], path).unwrap();
            assert_eq!(read_at(&apps, path).unwrap(), [claude]);
        });
    }

    #[test]
    fn a_favorite_survives_the_update_that_changes_its_path() {
        let drive = |version: &str| {
            let id = format!(r"{{6D809377}}\Google\Drive File Stream\{version}\GoogleDriveFS.exe");
            let path = format!(r"C:\Program Files\{version}\GoogleDriveFS.exe");
            let mut apps = known();
            merge(&mut apps, vec![entry("Google Drive", &id, Some(&path))]);
            apps
        };
        with_preferences(|path| {
            let (old, new) = (drive("135.0.1.0"), drive("136.0.2.0"));
            let last = old.len() - 1;
            write_at(&old, &[last, 1], path).unwrap();
            assert_eq!(read_at(&new, path).unwrap(), [last, 1]);
            // The old one is not kept as if it were missing.
            write_at(&new, &[1], path).unwrap();
            assert_eq!(read_ids(path).unwrap(), ["edge"]);
        });
        for (a, b) in [
            ("t3", "edge"),
            (r"a\1.0\b.exe", r"a\1.0\c.exe"),
            (r"a\1.0\b.exe", r"a\b.exe"),
            (r"a\730", r"a\440"),
        ] {
            assert!(same(a, a) && !same(a, b), "{a} {b}");
        }
    }

    #[test]
    fn searches_find_applications_by_name_and_leave_the_settings_last() {
        let apps = sample();
        assert_eq!(filtered(&apps, "spoti"), [place(&apps, "Spotify")]);
        assert_eq!(filtered(&apps, "legionspace").len(), 1);
        assert!(filtered(&apps, "zpdnekdrzrea0").is_empty());
        assert!(filtered(&apps, "exe").is_empty());
        for (query, best) in [
            ("te", &["Telegram", "Terminal", "Teclado"][..]),
            ("co", &["Configuración", "T3 Code", "Counter-Strike 2"]),
            ("ba", &["Batería", "Battle.net", "Game Bar"]),
            ("ex", &["Explorador"]),
            ("7-z", &["7-Zip File Manager"]),
            ("recortes h", &["Herramienta Recortes"]),
            ("juegos", &["Playnite", "Steam", "Xbox"]),
        ] {
            let found = filtered(&apps, query).into_iter();
            let mut names: Vec<_> = found.map(|i| apps[i].name.as_str()).collect();
            names.truncate(best.len());
            names.sort_unstable();
            let mut best = best.to_vec();
            best.sort_unstable();
            assert_eq!(names, best, "{query}");
        }
        assert_eq!(filtered(&apps, "te ")[0], place(&apps, "Telegram"));
        let all = filtered(&apps, "");
        assert_eq!(all.len(), apps.len());
        let settings = known()
            .iter()
            .filter(|a| matches!(a.target, Target::Settings(_)))
            .count();
        let end = all[all.len() - settings..].iter();
        assert!(
            end.map(|&i| &apps[i].target)
                .all(|t| matches!(t, Target::Settings(_)))
        );
    }

    #[test]
    fn only_known_folder_shortcuts_go_to_the_internal_browser() {
        let b = crate::files::Browser::default();
        let apps = sample();
        let shortcuts: Vec<_> = apps
            .iter()
            .filter_map(|app| {
                app.file_root()
                    .map(|index| (app.name.as_str(), b.at(index).unwrap().label()))
            })
            .collect();
        assert_eq!(shortcuts.len(), crate::files::ROOTS.len());
        assert!(shortcuts.iter().all(|(name, label)| *name == label));
    }
    #[test]
    fn desktop_shortcuts_are_local_and_preserve_pins_after_refresh() {
        let mut apps = known();
        let original = apps.clone();
        let i = place(&apps, "Explorador");
        assert!(!apps[i].opens_browser());
        for_desktop(&mut apps);
        let once = apps.clone();
        for_desktop(&mut apps);
        assert_eq!(apps, once);
        assert_eq!(apps[i].source(), original[i].source());
        assert_eq!(apps[i].name, "Archivos");
        assert!(apps[i].exe.is_empty());
        assert_eq!(filtered(&apps, "Explorador")[0], i);
        assert!(!launch(&apps[i], || panic!("internal shortcut escaped")));
        assert_eq!(apps.iter().filter(|a| a.opens_browser()).count(), 7);
        for (now, before) in apps.iter().zip(&original) {
            assert_eq!(now.id, before.id);
            if now.id != "explorer" {
                assert_eq!(now, before);
            }
        }
        let mut imported = original[i].clone();
        imported.id = Cow::Owned("explorer".into());
        for_desktop(std::slice::from_mut(&mut imported));
        assert!(!imported.opens_browser());
    }
    #[test]
    fn order_and_target_types() {
        let apps = known();
        let ids: Vec<_> = apps.iter().take(6).map(|a| &*a.id).collect();
        assert_eq!(
            ids,
            [
                "t3",
                "edge",
                "explorer",
                "playnite",
                "downloads",
                "documents"
            ]
        );
        assert_eq!(apps[3].exe, "Playnite.FullscreenApp.exe");
        assert!(apps[3].game);
        assert!(
            apps.iter()
                .all(|a| a.game == matches!(&*a.id, "playnite" | "steam" | "xbox"))
        );
        assert!(
            apps.iter()
                .filter(|a| matches!(a.target, Target::Folder(_) | Target::Settings(_)))
                .all(|a| a.exe.is_empty())
        );
        for app in apps {
            if let Target::Settings(section) = app.target {
                assert!(settings_uri(section).is_some());
            }
        }
    }

    #[test]
    fn detects_beta_and_desktop_variants_without_guessing_other_routes() {
        for (dir, exe) in [
            ("T3 Code (Beta)", "T3 Code (Beta).exe"),
            ("T3 Code", "T3 Code.exe"),
            ("T3Code", "T3 Code (Beta).exe"),
            ("T3Code", "T3Code.exe"),
        ] {
            let t3 = Path::new("local").join("Programs").join(dir).join(exe);
            let apps = discover(
                roots,
                |p| p == t3 || p == Path::new("local/Playnite/Playnite.DesktopApp.exe"),
                None,
            );
            assert_eq!(apps[0].exe, exe);
            assert_eq!(apps[1].exe, "Playnite.DesktopApp.exe");
            assert!(apps[1].game);
            assert!(!apps.iter().any(|a| a.id == "edge"));
        }
        let apps = discover(
            roots,
            |p| {
                p.ends_with("cometa.exe")
                    || p.ends_with("ally-neo.exe")
                    || p.ends_with("T3 Code.lnk")
            },
            None,
        );
        assert!(apps.iter().all(|app| app.exe.is_empty() && !app.game));
    }

    #[test]
    fn only_trusted_game_installations_appear() {
        for handler in [
            None,
            Some(""),
            Some("msxbox:"),
            Some("XboxPcApp.exe"),
            Some("Microsoft.GamingApp_8wekyb3d8bbwe!OtherApp"),
            Some("Untrusted"),
        ] {
            let apps = discover(roots, |_| false, handler);
            assert!(!apps.iter().any(|app| app.game));
        }
        let apps = discover(
            roots,
            |path| path == Path::new("x86/Steam/steam.exe"),
            Some(XBOX_APP_ID),
        );
        let games: Vec<_> = apps
            .iter()
            .filter(|a| a.game)
            .map(|a| a.exe.as_str())
            .collect();
        assert_eq!(games, ["steam.exe", "XboxPcApp.exe"]);
        assert_eq!(filtered(&apps, "game pass"), filtered(&apps, "xbox"));
    }

    #[test]
    fn settings_are_an_exact_allowlist() {
        for option in [
            "display",
            "bluetooth",
            "network-wifi",
            "network-status",
            "notifications",
            "taskbar",
            "easeofaccess-keyboard",
            "sound",
            "apps-volume",
            "battery",
            "startupapps",
            "storagerecommendations",
            "storagesense",
        ] {
            assert!(settings_uri(option).unwrap().starts_with("ms-settings:"));
        }
        for unknown in [
            "",
            " display",
            "sound\0",
            "ms-settings:display",
            "privacy",
            "cmd.exe",
            "C:\\bad.lnk",
            "sound & calc",
        ] {
            assert!(settings_uri(unknown).is_none());
        }
    }

    #[test]
    fn accent_insensitive_named_search_is_not_a_command() {
        let apps = known();
        assert_eq!(filtered(&apps, "  "), (0..apps.len()).collect::<Vec<_>>());
        assert_eq!(filtered(&apps, "CÓDIGO t3"), vec![0]);
        assert_eq!(
            filtered(&apps, "bateriA"),
            filtered(&apps, "BATERI\u{301}A")
        );
        assert!(!filtered(&apps, "bateria").is_empty());
        assert_eq!(filtered(&apps, "internet web"), vec![1]);
        assert!(filtered(&apps, "C:\\app.exe").is_empty());
        assert!(filtered(&apps, "cometa").is_empty());
    }

    fn with_preferences(run: impl FnOnce(&Path)) {
        let test = std::thread::current();
        let name = test.name().unwrap().rsplit("::").next().unwrap();
        let dir = std::env::temp_dir().join(format!("legion-panel-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("prefs");
        run(&path);
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn promoting_a_favorite_only_reorders_the_saved_draft_on_success() {
        let mut current = vec![3, 5, 1, 0, 4, 2];
        let mut edit = FavoriteEditor::begin(&current);
        assert!(!edit.promote(3));
        assert!(!edit.promote(42));
        edit.toggle(7);
        assert!(!edit.promote(5));
        assert_eq!(edit.candidate(), Some(7));
        edit.cancel_replace();
        assert!(edit.promote(4));
        assert_eq!(edit.items(), [4, 3, 5, 1, 0, 2]);
        assert_eq!(edit.rank(4), Some(1));
        assert!(!edit.commit(&mut current, |_| false));
        assert_eq!(current, [3, 5, 1, 0, 4, 2]);
        with_preferences(|path| {
            let apps = known();
            assert!(edit.commit(&mut current, |draft| write_at(&apps, draft, path).is_ok()));
            assert_eq!(read_at(&apps, path).unwrap(), [4, 3, 5, 1, 0, 2]);
        });
        assert_eq!(current, edit.items());
    }

    #[test]
    fn favorites_keep_order_when_installed_apps_change() {
        with_preferences(|path| {
            let apps = known();
            write_at(&apps, &[4, 3, 0, 5], path).unwrap();
            assert_eq!(read_at(&apps, path).unwrap(), [4, 3, 0, 5]);
            assert!(!fs::read_to_string(path).unwrap().contains(".exe"));
            let changed = discover(roots, |_| false, None);
            assert_eq!(read_at(&changed, path).unwrap(), [0, 1]);
            write_at(&apps, &[], path).unwrap();
            assert_eq!(read_at(&apps, path), Some(vec![]));
        });
    }

    #[test]
    fn invalid_edits_do_not_replace_last_good_selection() {
        with_preferences(|path| {
            let apps = known();
            write_at(&apps, &[5, 2], path).unwrap();
            for bad in [&[0, 0][..], &[usize::MAX], &[0, 1, 2, 3, 4, 5, 6]] {
                assert!(write_at(&apps, bad, path).is_err());
                assert_eq!(read_at(&apps, path).unwrap(), [5, 2]);
            }
        });
    }

    #[test]
    fn malformed_preferences_are_bounded_and_never_introduce_targets() {
        with_preferences(|path| {
            let apps = known();
            assert!(read_at(&apps, path).is_none());
            for bad in [
                "legacy\nt3".to_owned(),
                format!("{VERSION}\n{}", "t3\n".repeat(3000)),
            ] {
                fs::write(path, &bad).unwrap();
                assert!(read_at(&apps, path).is_none());
                assert!(write_at(&apps, &[0], path).is_err());
                assert_eq!(fs::read_to_string(path).unwrap(), bad);
            }
            fs::write(path, format!("{VERSION}\nedge\nedge\ninvalid.exe\nt3\nexplorer\nplaynite\ndocuments\ndownloads\naudio")).unwrap();
            assert_eq!(read_at(&apps, path).unwrap(), [1, 0, 2, 3, 5, 4]);
        });
    }
}

#[cfg(test)]
mod dispatch_tests {
    use super::*;
    #[test]
    fn no_launch_if_the_panel_went_away_during_a_lookup() {
        let uri = std::ffi::OsStr::new("ms-settings:display");
        assert!(!dispatch(uri, || false, |_| panic!("stale target")));
        assert!(dispatch(uri, || true, |s| s == uri));
        assert!(!open_settings("not-an-allowed-page", || panic!(
            "unrecognized action"
        )));
    }
}
