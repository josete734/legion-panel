//! Local folder navigation. Reading a listing never opens its documents.
//! Explicit operations use captured entries, never paths provided by the UI.
use crate::{
    icons,
    launch::{Folder, known_folder},
};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[path = "file_ops.rs"]
mod ops;
pub use ops::{Item, Operation, valid_name};

const LIMIT: usize = 2048;
const DEPTH: usize = 24;
const ROOTS: [(Folder, &str, char); 6] = [
    (Folder::Downloads, "Descargas", icons::DOWNLOAD),
    (Folder::Documents, "Documentos", icons::FILE_TEXT),
    (Folder::Desktop, "Escritorio", icons::MONITOR),
    (Folder::Pictures, "Imágenes", icons::IMAGE),
    (Folder::Videos, "Vídeos", icons::PLAY),
    (Folder::Music, "Música", icons::MUSIC),
];

#[derive(Clone, Debug)]
pub struct Entry {
    name: OsString,
    created: Option<SystemTime>,
    modified: Option<SystemTime>,
    pub directory: bool,
    pub bytes: u64,
    pub glyph: char,
}
impl Entry {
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
        let n = self.bytes;
        match n {
            0..=999 => format!("{n} B"),
            1000..=999_999 => format!("{} kB", n / 1000),
            1_000_000..=999_999_999 => format!("{:.1} MB", n as f64 / 1e6),
            _ => format!("{:.1} GB", n as f64 / 1e9),
        }
        .replace('.', ",")
    }
}

#[derive(Clone, Debug, Default)]
pub struct Location {
    // Each level remembers the cursor in its parent, including the root card.
    stack: Vec<(Entry, usize)>,
    // Keep an item tied to its original known folder when navigating elsewhere.
    root: Option<PathBuf>,
}

#[derive(Default, Debug)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub partial: bool,
}

#[derive(Debug)]
pub struct Browser {
    pub location: Location,
    pub list: Listing,
    pub loading: bool,
    pub failed: bool,
    pub query: String,
    results: Vec<usize>,
}

impl Default for Browser {
    fn default() -> Self {
        let entries = ROOTS
            .map(|(_, name, glyph)| Entry {
                name: name.into(),
                created: None,
                modified: None,
                glyph,
                directory: true,
                bytes: 0,
            })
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
        }
    }
}

impl Browser {
    pub fn home(&self) -> bool {
        self.location.stack.is_empty()
    }
    /// Even the last page of a parent precedes its first child.
    pub fn scene_index(&self, start: usize) -> usize {
        self.location.stack.len() * (LIMIT + 1) + start
    }
    pub fn trail(&self) -> String {
        self.location
            .stack
            .iter()
            .map(|(entry, _)| entry.label())
            .collect::<Vec<_>>()
            .join(" / ")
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
            return "Leyendo…".into();
        }
        if self.failed {
            return "Sin acceso".into();
        }
        let n = self.list.entries.len();
        if self.list.partial {
            return format!("{n} · parcial");
        }
        if n == 1 {
            return "1 elemento".into();
        }
        format!("{n} elementos")
    }
    pub fn searchable(&self) -> bool {
        !self.home() && !self.loading && !self.list.entries.is_empty()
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
        self.results.clear();
        self.query = text.into();
        if text.is_empty() {
            return current;
        }
        let query = crate::launch::normalize(text);
        for (i, e) in self.list.entries.iter().enumerate() {
            let name = crate::launch::normalize(&e.label());
            if query.split_whitespace().all(|word| name.contains(word)) {
                self.results.push(i)
            }
        }
        0
    }

    pub fn enter(&mut self, i: usize) -> bool {
        let Some(i) = self.index(i) else { return false };
        let Some(entry) = self.list.entries.get(i).filter(|e| e.directory) else {
            return false;
        };
        if self.location.stack.len() >= DEPTH {
            return false;
        }
        if self.home() {
            // KF_FLAG_DONT_VERIFY. Only the worker accesses the filesystem.
            self.location.root = ROOTS.get(i).and_then(|r| known_folder(r.0));
        }
        self.location.stack.push((entry.clone(), i));
        self.pending();
        true
    }
    /// Reset the visible snapshot before refreshing the current folder.
    pub fn pending(&mut self) {
        if self.home() {
            return;
        }
        self.results.clear();
        self.query.clear();
        self.list = Listing::default();
        self.loading = true;
        self.failed = false;
    }
    /// Reread on return. Restore the selected name, even if the order changed.
    pub fn up(&mut self) -> Option<(String, usize)> {
        let (entry, i) = self.location.stack.pop()?;
        if self.home() {
            *self = Self::default()
        } else {
            self.pending()
        }
        Some((entry.label(), i))
    }
    pub fn finish(&mut self, listing: Option<Listing>, cursor: Option<(String, usize)>) -> usize {
        self.results.clear();
        self.query.clear();
        self.failed = listing.is_none();
        self.loading = false;
        self.list = listing.unwrap_or_default();
        cursor.map_or(0, |(name, i)| {
            self.list
                .entries
                .iter()
                .position(|e| e.label() == name)
                .unwrap_or(i.min(self.list.entries.len().saturating_sub(1)))
        })
    }
    /// The file name always comes from a directory entry, never from display text.
    pub fn selection(&self, index: Option<usize>) -> Option<Selection> {
        if self.home() || self.loading {
            return None;
        }
        let child = match index {
            Some(i) => Some(self.at(i).filter(|e| !e.directory)?.name.clone()),
            None => None,
        };
        Some(Selection {
            location: self.location.clone(),
            child,
        })
    }
}

fn ordinary(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
        };
        if m.file_attributes()
            & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_REPARSE_POINT)
            != 0
        {
            return false;
        }
    }
    m.is_dir() || m.is_file()
}

fn directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| ordinary(&m) && m.is_dir())
}

impl Location {
    fn resolve(&self) -> Option<PathBuf> {
        let (_, rest) = self.stack.split_first()?;
        let mut path = self.root.clone()?;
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
        for (entry, _) in rest {
            if !entry.name.to_str().is_some_and(valid_name) {
                return None;
            }
            path.push(&entry.name);
            let m = fs::symlink_metadata(&path).ok()?;
            if !ordinary(&m) || !m.is_dir() || entry.created != m.created().ok() {
                return None;
            }
        }
        Some(path)
    }
    pub fn read(&self, permitted: &dyn Fn() -> bool) -> Option<Listing> {
        if !permitted() {
            return None;
        }
        scan(&self.resolve()?, permitted)
    }
}

fn scan(path: &Path, permitted: &dyn Fn() -> bool) -> Option<Listing> {
    let mut list = Listing::default();
    for (i, item) in fs::read_dir(path).ok()?.enumerate() {
        if i == LIMIT {
            list.partial = true;
            break;
        }
        if i % 128 == 0 && !permitted() {
            return None;
        }
        let Ok(item) = item else {
            list.partial = true;
            continue;
        };
        let Ok(meta) = item.metadata() else {
            list.partial = true;
            continue;
        };
        if !ordinary(&meta) {
            continue;
        }
        let name = item.file_name();
        if !name.to_str().is_some_and(valid_name) {
            list.partial = true;
            continue;
        }
        let directory = meta.is_dir();
        let glyph = if directory {
            icons::FOLDER
        } else {
            match Path::new(&name)
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase()
                .as_str()
            {
                "png" | "jpg" | "jpeg" | "heic" | "webp" | "gif" => icons::IMAGE,
                "mp4" | "mkv" | "mov" | "webm" => icons::PLAY,
                "mp3" | "flac" | "m4a" | "wav" => icons::MUSIC,
                _ => icons::FILE_TEXT,
            }
        };
        list.entries.push(Entry {
            name,
            created: meta.created().ok(),
            modified: meta.modified().ok(),
            directory,
            bytes: meta.len(),
            glyph,
        });
    }
    list.entries
        .sort_by_cached_key(|e| (!e.directory, e.label().to_lowercase()));
    Some(list)
}

pub struct Selection {
    location: Location,
    child: Option<OsString>,
}

impl Selection {
    #[cfg(windows)]
    pub fn show(&self, permitted: impl Fn() -> bool) -> bool {
        use std::{
            os::windows::ffi::OsStrExt,
            ptr::{null, null_mut},
        };
        use windows_sys::{
            Win32::UI::{
                Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
            core::w,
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
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        if !permitted() {
            return false;
        }
        // SAFETY: NUL terminated absolute local path. For a file the shell
        // selects exactly the item identified by the PIDL, with no open verb.
        unsafe {
            if self.child.is_none() {
                return ShellExecuteW(
                    null_mut(),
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
            let ok = permitted() && SHOpenFolderAndSelectItems(item, 0, null(), 0) >= 0;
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
    fn entry(name: &str, directory: bool) -> Entry {
        Entry {
            name: name.into(),
            created: None,
            modified: None,
            directory,
            bytes: 1024,
            glyph: icons::FILE_TEXT,
        }
    }
    fn sample() -> Listing {
        Listing {
            entries: vec![entry("A", true), entry("B", true), entry("demo.exe", false)],
            partial: false,
        }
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
        let result = scan(&dir, &|| true);
        let stopped = scan(&dir, &|| false);
        fs::remove_dir_all(&dir).unwrap();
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
