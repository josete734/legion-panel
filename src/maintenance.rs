//! A measured, reversible light mode and a very small cleanup scope. The
//! scanner never sees Documents, Downloads, the recycle bin or copy staging.

use crate::files::size_text;

#[cfg(windows)]
#[path = "maintenance_windows.rs"]
pub mod windows;

pub const GROUPS: [&str; 3] = ["Apariencia", "Favoritos", "Biblioteca"];
#[cfg(any(windows, test))]
const SAVED: [&str; 3] = ["appearance.txt", "favorites.txt", "library.txt"];
#[cfg(any(windows, test))]
const MAX_BYTES: [u64; 3] = [512, 8192, 512 * 1024];

#[cfg(any(windows, test))]
fn category(name: &str) -> Option<usize> {
    let [base, pid, suffix]: [&str; 3] = name.split('.').collect::<Vec<_>>().try_into().ok()?;
    let id = pid.parse::<u32>().ok()?;
    if id == 0 || id == std::process::id() || id.to_string() != pid {
        return None;
    }
    match (base, suffix) {
        ("appearance", "new") => Some(0),
        ("favorites", "tmp") => Some(1),
        ("library", "tmp") => Some(2),
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn duplicate(group: usize, temporary: &[u8], saved: &[u8]) -> bool {
    // A different file could contain the only surviving copy of a change.
    let version = ["v1", crate::launch::VERSION, crate::library::VERSION][group];
    temporary
        .strip_prefix(version.as_bytes())
        .is_some_and(|tail| tail.starts_with(if group == 0 { b" " } else { b"\n" }))
        && temporary.ends_with(b"\n")
        && temporary.len() as u64 <= MAX_BYTES[group]
        && temporary == saved
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub count: usize,
    pub allocated: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Space {
    pub disk: char,
    pub free: u64,
    pub total: u64,
}

/// Summaries can be previewed, but only the scanner can issue a deletion
/// ticket. Neither a name from the UI nor a count is a ticket.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub space: Option<Space>,
    pub groups: [Group; 3],
    pub protected: usize,
    pub limited: bool,
    pub result: Option<Outcome>,
    #[cfg(windows)]
    tickets: Vec<windows::Ticket>,
}

#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub before: Option<u64>,
    pub removed: usize,
    pub retained: usize,
}

impl Report {
    pub fn selected(&self, mask: u8) -> Group {
        let mut total = Group::default();
        for (i, group) in self.groups.iter().enumerate() {
            if mask & (1 << i) != 0 {
                total.count += group.count;
                total.allocated += group.allocated;
            }
        }
        total
    }
    pub fn note(&self) -> String {
        if let Some(result) = &self.result {
            return format!(
                "Eliminados {} · Conservados {}",
                result.removed, result.retained
            );
        }
        if self.limited {
            return "Revisión parcial. Se mantienen los archivos sin verificar.".into();
        }
        if self.protected > 0 {
            return format!("Se conservan {} temporales sin verificar.", self.protected);
        }
        if self.selected(7).count == 0 {
            return "No hay duplicados antiguos del panel.".into();
        }
        "Solo copias idénticas de ajustes de hace más de 7 días.".into()
    }
}

#[derive(Debug, Default)]
pub enum Scan {
    #[default]
    Idle,
    Reading,
    Cleaning,
    Ready(Report),
    Failed,
}
#[derive(Debug, Default)]
pub struct Maintenance {
    pub scan: Scan,
    pub selected: u8,
    pub usage: Usage,
}
impl Maintenance {
    pub fn report(&self) -> Option<&Report> {
        match &self.scan {
            Scan::Ready(r) => Some(r),
            _ => None,
        }
    }
    pub fn toggle(&mut self, i: usize) {
        if self
            .report()
            .and_then(|r| r.groups.get(i))
            .is_some_and(|g| g.count != 0)
        {
            self.selected ^= 1 << i;
        }
    }
    pub fn summary(&self) -> Option<Group> {
        let g = self.report()?.selected(self.selected);
        (g.count != 0).then_some(g)
    }
    pub fn status(&self) -> String {
        match &self.scan {
            Scan::Idle | Scan::Reading => "Revisando el espacio local…".into(),
            Scan::Cleaning => "Comprobando cada duplicado…".into(),
            Scan::Ready(r) => r.note(),
            Scan::Failed => "Sin lectura fiable. Revisa el almacenamiento en Windows.".into(),
        }
    }
    pub fn disk(&self) -> String {
        match self.report().and_then(|r| r.space) {
            Some(s) => format!(
                "{} · {} libres de {}",
                s.disk,
                size_text(s.free),
                size_text(s.total)
            ),
            None => "Unidad de Windows".into(),
        }
    }
}

/// CPU is the fraction of total logical-processor time used by this process,
/// in tenths of a percent. Private commit is neither RSS nor free RAM.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub private: Option<u64>,
    pub cpu: Option<u16>,
}

impl Usage {
    pub fn cpu_label(self) -> String {
        self.cpu
            .map(|v| format!("{},{} %", v / 10, v % 10))
            .unwrap_or_else(|| "—".into())
    }
    pub fn private_label(self) -> String {
        self.private.map(size_text).unwrap_or_else(|| "—".into())
    }
}

#[cfg(any(test, windows))]
fn cpu_share(last: (u64, u64), next: (u64, u64), processors: u32) -> Option<u16> {
    let elapsed_ms = next.0.checked_sub(last.0)?;
    let ticks = next.1.checked_sub(last.1)?;
    if processors == 0 || !(250..=15_000).contains(&elapsed_ms) {
        return None;
    }
    let capacity = elapsed_ms as u128 * 10_000 * processors as u128;
    Some(((ticks as u128 * 1000 + capacity / 2) / capacity).min(1000) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_panel_writers_and_exact_copies_qualify() {
        assert_eq!(category("appearance.1234567.new"), Some(0));
        assert_eq!(category("favorites.1234567.tmp"), Some(1));
        assert_eq!(category("library.1234567.tmp"), Some(2));
        for name in [
            "appearance.txt",
            "favorites.tmp",
            "library.1.tmp.tmp",
            "library.0.tmp",
            "library.+13.tmp",
            "library.03.tmp",
            "library.３.tmp",
            "library.2.tmp:zone",
            "favorites.1.new",
            "appearance.7.tmp",
            "../library.1.tmp",
            "Relleno.bin",
            "library.4294967296.tmp",
            &format!("library.{}.tmp", std::process::id()),
        ] {
            assert_eq!(category(name), None, "{name}");
        }
        for (i, saved) in SAVED.iter().enumerate() {
            let data = [
                "v1 1 1 1\n",
                "legion-panel-favorites-v1\nid\n",
                "LegionPanel/library/1\ngrid\nmanual\n",
            ][i]
                .as_bytes();
            assert!(duplicate(i, data, data), "{saved}");
            assert!(!duplicate(i, data, b""));
            assert!(!duplicate(i, b"", b""));
            assert!(!duplicate(i, b"important", b"important"));
            assert!(!duplicate(i, data, &data[1..]));
        }
    }
    #[test]
    fn cleanup_requires_a_nonempty_explicit_selection() {
        let mut m = Maintenance::default();
        m.toggle(0);
        assert!(m.summary().is_none());
        let mut r = Report::default();
        r.groups[1] = Group {
            count: 2,
            allocated: 8192,
        };
        m.scan = Scan::Ready(r);
        for i in [0, 2, usize::MAX] {
            m.toggle(i);
        }
        assert_eq!(m.selected, 0);
        m.toggle(1);
        assert_eq!(
            m.summary(),
            Some(Group {
                count: 2,
                allocated: 8192
            })
        );
        m.toggle(1);
        assert!(m.summary().is_none());
    }
    #[test]
    fn cpu_uses_process_time_and_skips_stale_or_reversed_samples() {
        let old = (1000, 60_000);
        assert_eq!(cpu_share(old, (2000, 10_060_000), 8), Some(125));
        assert_eq!(cpu_share(old, (2000, 60_000), 8), Some(0));
        assert_eq!(cpu_share(old, (2000, 10_060_000), 0), None);
        assert_eq!(cpu_share(old, (2000, 0), 8), None);
        assert_eq!(cpu_share(old, (1000, 10_060_000), 8), None);
        assert_eq!(cpu_share(old, (100_000, 10_060_000), 8), None);
    }
}
