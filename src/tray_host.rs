//! In-memory, single-threaded notification area. Native windows, borrowed
//! icon handles and untrusted text never cross into the display model.
use crate::{
    canvas::Image,
    tray_wire::{self, Operation, Packet},
};

const LIMIT: usize = 64;
pub const CALLBACK: u32 = 0x8000 + 37;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub pid: u32,
    pub tid: u32,
    pub hwnd: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Key {
    Window(u32, u32),
    Guid([u8; 16]),
}

struct Slot {
    owner: Owner,
    key: Key,
    id: u32,
    art: Option<Image>,
    hidden: bool,
    version: u32,
    callback: Option<u32>,
    // Only the known client supplies display text. A third party's tooltip
    // may contain a message, credentials, or account details.
    caption: &'static str,
}

/// Only aggregate information about entries that must not be drawn.
/// Hidden registrations take precedence even when no art has arrived.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Unshown {
    pub hidden: usize,
    pub pending: usize,
}

#[derive(Default)]
pub struct Book {
    items: Vec<Slot>,
}

impl Book {
    pub fn prune(&mut self, alive: impl Fn(Owner) -> bool) -> bool {
        let before = self.items.len();
        self.items.retain(|i| alive(i.owner));
        self.items.len() != before
    }

    pub fn unshown(&self) -> Unshown {
        let mut counts = Unshown::default();
        for entry in &self.items {
            if entry.hidden {
                counts.hidden += 1;
            } else if entry.art.is_none() {
                counts.pending += 1;
            }
        }
        counts
    }

    pub fn pixels(&self) -> Vec<Image> {
        self.visible().filter_map(|i| i.art.clone()).collect()
    }

    fn visible(&self) -> impl Iterator<Item = &Slot> {
        self.items.iter().filter(|i| !i.hidden && i.art.is_some())
    }

    fn apply(
        &mut self,
        owner: Owner,
        p: Packet,
        fixture: bool,
        raster: impl FnOnce(u32) -> Option<Image>,
    ) -> bool {
        if owner.hwnd != p.hwnd || owner.pid == 0 || owner.tid == 0 {
            return false;
        }
        let key = p.guid.map_or(Key::Window(p.hwnd, p.id), Key::Guid);
        let at = self.items.iter().position(|i| i.key == key);
        if let Some(i) = at
            && self.items[i].owner != owner
        {
            return false;
        }
        match p.op {
            Operation::Add if at.is_some() || self.items.len() >= LIMIT => return false,
            Operation::Add => (),
            _ if at.is_none() => return false,
            Operation::Delete => {
                self.items.remove(at.unwrap());
                return true;
            }
            Operation::SetVersion => {
                let item = &mut self.items[at.unwrap()];
                let Some(version) = p.version else {
                    return false;
                };
                if version == 4 && item.id > u16::MAX as u32 {
                    return false;
                }
                item.version = version;
                return true;
            }
            // No focus switching or menu hosting in the private desktop.
            Operation::SetFocus => return false,
            Operation::Modify => (),
        }
        // Acquire the replacement first. Failed drawing cannot partially
        // change a valid registration, including visibility and callbacks.
        let replacement = match p.icon {
            None | Some(0) => None,
            Some(handle) => match raster(handle) {
                Some(art) => Some(art),
                None => return false,
            },
        };
        let item = match at {
            Some(i) => &mut self.items[i],
            None => {
                self.items.push(Slot {
                    owner,
                    key,
                    id: p.id,
                    art: None,
                    hidden: false,
                    version: 0,
                    callback: None,
                    caption: "",
                });
                self.items.last_mut().unwrap()
            }
        };
        if let Some(hidden) = p.hidden {
            item.hidden = hidden;
        }
        if p.icon.is_some() {
            item.art = replacement;
        }
        if fixture {
            if let Some(message) = p.callback {
                item.callback = Some(message);
            }
            if let Some(label) = p.tip {
                item.caption = match label.as_str() {
                    "Notas" => "Notas",
                    "Reloj" => "Reloj",
                    "Temporizador" => "Temporizador",
                    "Notas nuevas" => "Notas nuevas",
                    _ => "",
                };
            }
        }
        true
    }
}

#[derive(Default)]
pub struct Report {
    pub accepted: usize,
    pub rejected: usize,
    pub peak: usize,
    pub picture: Vec<(&'static str, Image)>,
    pub step: usize,
}

impl Report {
    pub fn complete(&self) -> bool {
        self.step == 7
            && self.rejected == 0
            && self.accepted == 7
            && self.peak == 2
            && self.picture.len() == 2
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reply {
    Reject,
    Accept,
    SelectFixture,
}

#[derive(Default)]
pub struct Receiver {
    pub book: Book,
    pub report: Report,
    first: Option<Image>,
    second: Option<Image>,
}

impl Receiver {
    pub fn receive(
        &mut self,
        owner: Owner,
        channel: usize,
        bytes: &[u8],
        fixture: bool,
        raster: impl FnOnce(u32) -> Option<Image>,
    ) -> Reply {
        let reply = tray_wire::parse(channel, bytes).ok().and_then(|packet| {
            let op = packet.op;
            if !self.book.apply(owner, packet, fixture, raster) {
                return None;
            }
            let count = self.book.visible().count();
            self.report.peak = self.report.peak.max(count);
            if fixture {
                self.check(op, count)
            } else {
                Some(Reply::Accept)
            }
        });
        if let Some(reply) = reply {
            self.report.accepted += 1;
            reply
        } else {
            self.report.rejected += 1;
            Reply::Reject
        }
    }

    fn snapshot(&mut self) {
        self.report.picture = self
            .book
            .visible()
            .filter_map(|i| Some((i.caption, i.art.clone()?)))
            .collect();
    }

    // Only the private test client can advance this exact conversation.
    // The passive receiver can never request a callback.
    fn check(&mut self, op: Operation, visible: usize) -> Option<Reply> {
        use Operation::*;
        let slots = &self.book.items;
        let result = match (self.report.step, op, slots.as_slice(), visible) {
            (0, Add, [a], 1)
                if a.id == 7
                    && matches!(a.key, Key::Window(..))
                    && a.caption == "Notas"
                    && a.callback == Some(CALLBACK) =>
            {
                self.first = a.art.clone();
                Reply::Accept
            }
            (1, SetVersion, [a], 1) if a.version == 4 => Reply::Accept,
            (2, Add, [a, b], 1)
                if a.owner == b.owner
                    && b.id == 8
                    && matches!(b.key, Key::Guid(_))
                    && b.hidden
                    && b.art.is_some()
                    && b.caption == "Reloj" =>
            {
                self.second = b.art.clone();
                Reply::Accept
            }
            (3, Modify, [_, b], 2) if b.caption == "Temporizador" && b.art == self.second => {
                Reply::Accept
            }
            (4, Modify, [a, b], 2)
                if a.caption == "Notas nuevas"
                    && a.art != self.first
                    && a.callback == Some(CALLBACK)
                    && a.version == 4
                    && b.art == self.second =>
            {
                self.snapshot();
                Reply::SelectFixture
            }
            (5, Delete, [a], 1) if a.id == 7 => Reply::Accept,
            (6, Delete, [], 0) => Reply::Accept,
            _ => return None,
        };
        self.report.step += 1;
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{artwork, packets};
    const APP: Owner = Owner {
        pid: 12,
        tid: 34,
        hwnd: 4242,
    };

    fn packet(i: usize) -> Packet {
        tray_wire::parse(1, &packets()[i]).unwrap()
    }

    #[test]
    fn passive_delivery_never_calls_back_or_exports_a_tooltip() {
        let mut state = Receiver::default();
        for (i, p) in packets().iter().enumerate() {
            assert_eq!(state.receive(APP, 1, p, false, artwork), Reply::Accept);
            assert!(state.report.picture.is_empty());
            assert!(
                state
                    .book
                    .items
                    .iter()
                    .all(|i| i.caption.is_empty() && i.callback.is_none())
            );
            assert_eq!(state.book.pixels().len(), [1, 1, 1, 2, 2, 1, 0][i]);
            assert_eq!(
                state.book.unshown(),
                Unshown {
                    hidden: usize::from(i == 2),
                    pending: 0
                }
            );
        }
        assert!(!state.report.complete());
    }

    #[test]
    fn pending_and_hidden_never_count_twice_or_expose_art() {
        let mut book = Book::default();
        let mut add = packet(0);
        add.icon = None;
        assert!(book.apply(APP, add, false, artwork));
        assert_eq!(
            book.unshown(),
            Unshown {
                hidden: 0,
                pending: 1
            }
        );
        let mut change = packet(4);
        change.hidden = Some(true);
        change.icon = None;
        assert!(book.apply(APP, change, false, artwork));
        assert_eq!(
            book.unshown(),
            Unshown {
                hidden: 1,
                pending: 0
            }
        );
        assert!(book.apply(APP, packet(4), false, artwork));
        assert!(book.pixels().is_empty());
        assert_eq!(
            book.unshown(),
            Unshown {
                hidden: 1,
                pending: 0
            }
        );
        assert!(book.prune(|_| false));
        assert_eq!(book.unshown(), Unshown::default());
    }

    #[test]
    fn stale_targets_and_guid_collisions_cannot_replace_or_remove_an_icon() {
        let mut book = Book::default();
        assert!(book.apply(APP, packet(0), false, artwork));
        assert!(book.apply(APP, packet(2), false, artwork));
        for other in [
            Owner { pid: 88, ..APP },
            Owner { tid: 90, ..APP },
            Owner { hwnd: 8, ..APP },
        ] {
            for i in [3, 4, 5, 6] {
                assert!(!book.apply(other, packet(i), false, artwork));
            }
        }
        let mut other_guid = packet(5);
        other_guid.guid = Some([4; 16]);
        assert!(!book.apply(APP, other_guid, false, artwork));
        assert_eq!(book.items.len(), 2);
        // The GUID takes precedence even if a later call omits the numeric ID.
        let mut remove = packet(5);
        remove.id = 0;
        assert!(book.apply(APP, remove, false, artwork));
        assert_eq!(book.pixels(), [artwork(1).unwrap()]);
    }

    #[test]
    fn failed_replacement_preserves_visibility_and_original_art() {
        let mut book = Book::default();
        assert!(!book.apply(APP, packet(0), false, |_| None));
        assert!(book.items.is_empty());
        assert!(book.apply(APP, packet(0), false, artwork));
        let mut hide = packet(4);
        hide.hidden = Some(true);
        assert!(!book.apply(APP, hide, false, |_| None));
        assert_eq!(book.pixels(), [artwork(1).unwrap()]);
        let mut clear = packet(4);
        clear.icon = Some(0);
        assert!(book.apply(APP, clear, false, |_| panic!()));
        assert!(book.pixels().is_empty());
        assert!(book.apply(APP, packet(4), false, artwork));
        assert_eq!(book.pixels(), [artwork(3).unwrap()]);
    }

    #[test]
    fn remove_only_dead_windows_and_allow_their_positions_to_be_reused() {
        let mut book = Book::default();
        for id in 0..LIMIT {
            let owner = Owner {
                hwnd: 100 + id as u32,
                ..APP
            };
            let mut add = packet(0);
            add.hwnd = owner.hwnd;
            assert!(book.apply(owner, add, false, artwork));
        }
        assert!(!book.apply(APP, packet(0), false, |_| panic!()));
        assert!(book.prune(|owner| owner.hwnd != 105));
        assert!(!book.prune(|_| true));
        assert!(book.apply(APP, packet(0), false, artwork));
        assert_eq!(book.pixels().len(), LIMIT);
        assert!(!book.apply(APP, packet(0), false, |_| panic!()));
    }

    #[test]
    fn reject_unknown_updates_and_duplicate_registrations() {
        let mut book = Book::default();
        for i in [1, 3, 4, 5, 6] {
            assert!(!book.apply(APP, packet(i), false, |_| panic!()));
        }
        let mut add = packet(0);
        add.id = u32::MAX;
        assert!(book.apply(APP, add.clone(), false, artwork));
        assert!(!book.apply(APP, add, false, |_| panic!()));
        let mut version = packet(1);
        version.id = u32::MAX;
        assert!(!book.apply(APP, version, false, |_| panic!()));
        assert_eq!(book.items[0].version, 0);
    }

    #[test]
    fn no_replayed_or_out_of_order_selection() {
        let mut state = Receiver::default();
        let data = packets();
        let mut count = 0;
        for i in [0, 1, 2, 3, 4, 4, 5, 6] {
            count +=
                usize::from(state.receive(APP, 1, &data[i], true, artwork) == Reply::SelectFixture);
        }
        assert_eq!(count, 1);
        assert!(!state.report.complete());
        assert_eq!(state.report.rejected, 1);
    }
}
