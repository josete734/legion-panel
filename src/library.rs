//! Library preferences reference catalog identities only. Nothing here can
//! supply a launch target, change Start, or remove a shortcut from Home.
use crate::launch::{self, App};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

const LIMIT: u64 = 512 * 1024;
pub(crate) const VERSION: &str = "LegionPanel/library/1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Manual,
    Name,
    Favorites,
}

impl Order {
    pub const ALL: [Order; 3] = [Order::Manual, Order::Name, Order::Favorites];

    pub fn label(self) -> &'static str {
        match self {
            Order::Manual => "Manual",
            Order::Name => "Nombre",
            Order::Favorites => "Favoritos primero",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Library {
    pub list: bool,
    pub order: Order,
    hidden: HashSet<String>,
    first: Vec<String>,
}

impl Library {
    pub fn view_label(&self) -> &'static str {
        if self.list { "Lista" } else { "Cuadrícula" }
    }
    pub fn has_hidden(&self) -> bool {
        !self.hidden.is_empty()
    }
    pub fn show_all(&mut self) {
        self.hidden.clear();
    }
    pub fn visible(&self, app: &App) -> bool {
        !self.hidden.contains(app.id.as_ref())
    }
    pub fn toggle(&mut self, app: &App) {
        if !self.hidden.remove(app.id.as_ref()) {
            self.hidden.insert(app.id.to_string());
        }
    }
    pub fn promote(&mut self, app: &App) {
        self.order = Order::Manual;
        self.hidden.remove(app.id.as_ref());
        self.first.retain(|id| id != app.id.as_ref());
        self.first.insert(0, app.id.to_string());
    }
    pub fn items(
        &self,
        catalog: &[App],
        favorites: &[usize],
        query: &str,
        all: bool,
    ) -> Vec<usize> {
        let mut items = launch::filtered(catalog, query);
        if !all {
            items.retain(|&i| self.visible(&catalog[i]));
        }
        // Keep the search engine's ranking while a query is active.
        if query.trim().is_empty() {
            match self.order {
                Order::Manual => {
                    let ranks: HashMap<_, _> = self
                        .first
                        .iter()
                        .enumerate()
                        .map(|(i, id)| (id.as_str(), i))
                        .collect();
                    if !ranks.is_empty() {
                        items.sort_by_key(|&i| {
                            ranks
                                .get(catalog[i].id.as_ref())
                                .copied()
                                .unwrap_or(usize::MAX)
                        });
                    }
                }
                Order::Name | Order::Favorites => items.sort_by_cached_key(|&i| {
                    let rank = if self.order == Order::Favorites {
                        favorites.iter().position(|&n| n == i).unwrap_or(usize::MAX)
                    } else {
                        0
                    };
                    (rank, launch::normalize(&catalog[i].name))
                }),
            }
        }
        items
    }

    pub fn load() -> Self {
        launch::favorites_path()
            .and_then(|path| Self::read(&path.with_file_name("library.txt")))
            .unwrap_or_default()
    }
    pub fn save(&self) -> bool {
        launch::favorites_path()
            .is_some_and(|path| self.write(&path.with_file_name("library.txt")).is_ok())
    }
    fn valid(id: &str) -> bool {
        !id.trim().is_empty() && id.len() <= launch::ID_LIMIT && !id.contains(char::is_control)
    }
    fn read(path: &Path) -> Option<Self> {
        let mut data = String::new();
        File::open(path)
            .ok()?
            .take(LIMIT + 1)
            .read_to_string(&mut data)
            .ok()?;
        if data.len() as u64 > LIMIT {
            return None;
        }
        let mut lines = data.lines();
        if lines.next()? != VERSION {
            return None;
        }
        let list = match lines.next()? {
            "grid" => false,
            "list" => true,
            _ => return None,
        };
        let order = match lines.next()? {
            "manual" => Order::Manual,
            "name" => Order::Name,
            "favorites" => Order::Favorites,
            _ => return None,
        };
        let mut result = Self {
            list,
            order,
            ..Self::default()
        };
        let mut seen = HashSet::new();
        for line in lines {
            let (action, id) = line.split_once(' ')?;
            if !Self::valid(id) {
                return None;
            }
            match action {
                "hide" if result.hidden.insert(id.to_owned()) => (),
                "first" if seen.insert(id) => result.first.push(id.to_owned()),
                _ => return None,
            }
        }
        Some(result)
    }
    fn write(&self, path: &Path) -> io::Result<()> {
        let view = if self.list { "list" } else { "grid" };
        let order = match self.order {
            Order::Manual => "manual",
            Order::Name => "name",
            Order::Favorites => "favorites",
        };
        let mut data = format!("{VERSION}\n{view}\n{order}\n");
        let mut hidden: Vec<_> = self.hidden.iter().collect();
        hidden.sort_unstable();
        for (kind, id) in self
            .first
            .iter()
            .map(|id| ("first", id))
            .chain(hidden.into_iter().map(|id| ("hide", id)))
        {
            if !Self::valid(id) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            data.push_str(&format!("{kind} {id}\n"));
            if data.len() as u64 > LIMIT {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
        fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = File::create_new(&temp)?;
        let result = (|| {
            file.write_all(data.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_keeps_relevance_and_organize_can_recover_every_hidden_app() {
        let apps = launch::sample();
        let mut lib = Library::default();
        lib.promote(&apps[2]);
        lib.promote(&apps[1]);
        assert_eq!(&lib.items(&apps, &[], "", false)[..2], &[1, 2]);
        assert_eq!(
            lib.items(&apps, &[], "e", false),
            launch::filtered(&apps, "e")
        );
        // Start can list two shortcuts for the same launch identity.
        for app in &apps {
            if lib.visible(app) {
                lib.toggle(app);
            }
        }
        assert!(lib.items(&apps, &[1], "", false).is_empty());
        assert!(lib.items(&apps, &[1], "e", false).is_empty());
        assert_eq!(lib.items(&apps, &[], "", true).len(), apps.len());
        lib.promote(&apps[1]);
        assert_eq!(lib.items(&apps, &[], "", false), [1]);
    }

    #[test]
    fn views_survive_reindexing_and_favorites_have_their_own_order() {
        let mut apps = launch::sample();
        let mut lib = Library::default();
        lib.promote(&apps[2]);
        lib.toggle(&apps[1]);
        apps.swap(1, 2);
        lib.order = Order::Name;
        let by_name = lib.items(&apps, &[4, 3], "", false);
        assert!(by_name.windows(2).all(|p| launch::normalize(&apps[p[0]].name) <= launch::normalize(&apps[p[1]].name)));
        lib.order = Order::Favorites;
        assert_eq!(&lib.items(&apps, &[4, 2, 3], "", false)[..2], &[4, 3]);
        lib.order = Order::Manual;
        assert_eq!(lib.items(&apps, &[], "", false)[0], 1);
        assert!(!lib.visible(&apps[2]));
    }

    #[test]
    fn only_a_complete_bounded_file_can_replace_saved_preferences() {
        let path = std::env::temp_dir().join(format!("lp-library-{}.txt", std::process::id()));
        let apps = launch::sample();
        let mut lib = Library {
            list: true,
            ..Library::default()
        };
        lib.promote(&apps[1]);
        lib.toggle(&apps[1]);
        lib.toggle(&apps[0]);
        lib.write(&path).unwrap();
        lib.order = Order::Name;
        lib.write(&path).unwrap();
        assert_eq!(Library::read(&path), Some(lib.clone()));
        let mut bad = lib.clone();
        bad.first.push("a\nhide b".to_owned());
        assert!(bad.write(&path).is_err());
        assert_eq!(Library::read(&path), Some(lib));
        for body in [
            "unknown".to_owned(),
            format!("{VERSION}\ngrid\nmanual\nhide a\nhide a"),
            "x".repeat(LIMIT as usize + 1),
        ] {
            fs::write(&path, body).unwrap();
            assert!(Library::read(&path).is_none());
        }
        fs::remove_file(path).unwrap();
    }
}
