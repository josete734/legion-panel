//! In-memory, single-threaded notification area. Native windows, borrowed
//! icon handles and untrusted text never cross into the display model.
use crate::{
    canvas::{Image, Shape},
    icons,
    tray_wire::{self, Operation, Packet},
};

const LIMIT: usize = 64;
pub const CALLBACK: u32 = 0x8000 + 37;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub pid: u32,
    pub tid: u32,
    pub hwnd: u32,
    pub started: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Key {
    Window(u32, u32),
    Guid([u8; 16]),
}

#[derive(Clone)]
struct Slot {
    generation: u64,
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

#[derive(Clone, Default)]
pub struct Book {
    items: Vec<Slot>,
    generation: u64,
    alert: Option<(u64, std::time::Instant)>,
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

    /// Registration alone never triggers an action. Alerts are coalesced and
    /// their text is never decoded, even for an application with a callback.
    pub fn receive(
        &mut self,
        owner: Owner,
        channel: usize,
        bytes: &[u8],
        raster: impl FnOnce(u32) -> Option<Image>,
    ) -> bool {
        let Ok((packet, alert)) = tray_wire::live_icon(channel, bytes) else {
            return false;
        };
        let key = packet
            .guid
            .map_or(Key::Window(packet.hwnd, packet.id), Key::Guid);
        if !self.apply(owner, packet, true, raster) {
            return false;
        }
        if let Some(show) = alert
            && let Some(slot) = self.items.iter().find(|i| i.key == key)
        {
            if show && !slot.hidden && slot.art.is_some() {
                self.alert = Some((slot.generation, std::time::Instant::now()));
            } else if self.alert.is_some_and(|(id, _)| id == slot.generation) {
                self.alert = None;
            }
        }
        true
    }

    pub fn take_alert(&mut self) -> Option<Owner> {
        let (generation, time) = self.alert.take()?;
        if time.elapsed() > std::time::Duration::from_secs(3) {
            return None;
        }
        self.visible()
            .find(|s| s.generation == generation)
            .map(|s| s.owner)
    }

    /// The caller selects the event, never the sender. A registration that
    /// changed since the menu opened cannot inherit an activation.
    pub fn event(
        &self,
        selected: &Notification,
        context: bool,
        pos: (i32, i32),
    ) -> Option<(u32, usize, isize)> {
        let slot = self
            .visible()
            .find(|s| s.generation == selected.generation && s.owner == selected.owner)?;
        let message = slot.callback.filter(|m| (0x8000..=0xbfff).contains(m))?;
        if slot.version == 4 {
            let x = i16::try_from(pos.0).ok()? as u16;
            let y = i16::try_from(pos.1).ok()? as u16;
            let position = u32::from(x) | (u32::from(y) << 16);
            // WM_CONTEXTMENU or NIN_SELECT for a keyboard/controller selection.
            let event = if context { 0x007b } else { 0x0400 };
            Some((message, position as usize, (slot.id << 16 | event) as isize))
        } else {
            // Older clients expect their full icon ID and the button release.
            Some((
                message,
                slot.id as usize,
                if context { 0x0205 } else { 0x0202 },
            ))
        }
    }

    pub fn notifications(&self, name: impl Fn(Owner) -> Option<String>) -> Vec<Notification> {
        self.visible()
            .filter_map(|s| {
                let exe = name(s.owner)?;
                let label = display_name(&exe)?;
                Some(Notification {
                    generation: s.generation,
                    owner: s.owner,
                    exe,
                    label,
                    art: s.art.clone()?,
                    interactive: s.callback.is_some(),
                })
            })
            .collect()
    }

    pub fn contains(&self, selected: &Notification) -> bool {
        self.visible()
            .any(|slot| slot.generation == selected.generation && slot.owner == selected.owner)
    }

    fn apply(
        &mut self,
        owner: Owner,
        mut p: Packet,
        interactive: bool,
        raster: impl FnOnce(u32) -> Option<Image>,
    ) -> bool {
        if owner.hwnd != p.hwnd || owner.pid == 0 || owner.tid == 0 || owner.started == 0 {
            return false;
        }
        if !interactive {
            p.callback = None;
            p.tip = None;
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
                if item.version != version && item.callback.is_some() {
                    let Some(next) = self.generation.checked_add(1) else {
                        return false;
                    };
                    self.generation = next;
                    item.generation = next;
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
        // A tooltip-only refresh need not disrupt a press. A different
        // picture or a hide/reveal cycle is a new visual target, even if
        // the program recycles the same HWND, numeric ID and final art.
        let changed = at.is_none_or(|i| {
            let previous = &self.items[i];
            p.hidden.is_some_and(|hidden| hidden != previous.hidden)
                || (p.icon.is_some() && replacement != previous.art)
                || p.callback
                    .is_some_and(|message| (message != 0).then_some(message) != previous.callback)
        });
        if changed {
            let Some(next) = self.generation.checked_add(1) else {
                return false;
            };
            self.generation = next;
        }
        let item = match at {
            Some(i) => &mut self.items[i],
            None => {
                self.items.push(Slot {
                    generation: self.generation,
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
        if changed {
            item.generation = self.generation;
        }
        if let Some(hidden) = p.hidden {
            item.hidden = hidden;
        }
        if p.icon.is_some() {
            item.art = replacement;
        }
        if let Some(message) = p.callback {
            item.callback = (message != 0).then_some(message);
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
        true
    }
}

/// A short-lived registration. A replacement with the same window and
/// numeric icon ID must never inherit an already displayed action.
#[derive(Clone, PartialEq, Eq)]
pub struct Notification {
    generation: u64,
    owner: Owner,
    exe: String,
    pub label: String,
    pub art: Image,
    pub interactive: bool,
}

impl std::fmt::Debug for Notification {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notification").finish_non_exhaustive()
    }
}

pub(crate) fn display_name(exe: &str) -> Option<String> {
    let (name, extension) = exe.rsplit_once('.')?;
    if !extension.eq_ignore_ascii_case("exe") || name.trim().is_empty()
        || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}')) {
        return None;
    }
    Some(name.trim().chars().take(64).collect())
}

impl Notification {
    pub fn owner(&self) -> Owner {
        self.owner
    }
    pub fn matches(&self, window: &crate::desktop::Window) -> bool {
        window.pid == self.owner.pid && window.exe.eq_ignore_ascii_case(&self.exe)
    }
    pub fn from_executable(&self, exe: &str) -> bool {
        self.exe.eq_ignore_ascii_case(exe)
    }
}

// Reproduce the seven messages offline. No native calls or actual handles.
// Layout is written independently from the decoder so offsets are testable.
#[doc(hidden)]
pub fn packets() -> Vec<Vec<u8>> {
    let mut list = Vec::new();
    for (op, id, flags, icon, text) in [
        (0, 7, 7, 1, "Notas"),
        (4, 7, 0, 0, ""),
        (0, 8, 46, 2, "Reloj"),
        (1, 8, 44, 0, "Temporizador"),
        (1, 7, 6, 3, "Notas nuevas"),
        (2, 8, 32, 0, ""),
        (2, 7, 0, 0, ""),
    ] {
        let mut bytes = vec![0; 1484];
        let mut put = |at: usize, n: u32| bytes[at..at + 4].copy_from_slice(&n.to_le_bytes());
        put(0, 0x34753423);
        put(4, op);
        put(8, 956);
        put(12, 4242);
        put(16, id);
        put(20, flags);
        put(24, 0x8000 + 37);
        put(28, icon);
        if id == 8 {
            put(944, 0x899bd09a);
            put(288, u32::from(op == 0));
            put(292, 1);
        }
        if op == 4 {
            put(808, 4);
        }
        for (pair, ch) in bytes[32..288]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(text.encode_utf16())
        {
            pair.copy_from_slice(&ch.to_le_bytes());
        }
        list.push(bytes);
    }
    list
}

#[doc(hidden)]
pub fn artwork(index: u32) -> Option<Image> {
    let (glyph, color) = match index {
        1 => (icons::APP_WINDOW, 0xff70_b6ff),
        2 => (icons::CLOCK, 0xff94_eaca),
        3 => (icons::FOLDER, 0xfffe_c269),
        _ => return None,
    };
    let mut image = Image::new(48, 48, 0);
    let mut c = image.canvas();
    c.fill(Shape::new(0., 0., 48., 48., 13.), color);
    c.icon(glyph, 28., 24., 24., 0xff14_2031);
    Some(image)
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
        let registration = if fixture {
            tray_wire::parse(channel, bytes)
        } else {
            tray_wire::public_icon(channel, bytes)
        };
        let reply = registration.ok().and_then(|packet| {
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

    const APP: Owner = Owner {
        pid: 12,
        tid: 34,
        hwnd: 4242,
        started: 1,
    };

    fn packet(i: usize) -> Packet {
        tray_wire::parse(1, &packets()[i]).unwrap()
    }

    #[test]
    fn public_icon_uses_its_owner_and_an_old_click_never_targets_a_re_registration() {
        let mut book = Book::default();
        let data = packets();
        let name = |_| Some("Example.exe".into());
        assert!(book.receive(APP, 1, &data[0], artwork));
        assert!(book.receive(APP, 1, &data[2], artwork));
        let snapshot = book.notifications(name);
        assert_eq!(snapshot.len(), 1);
        let icon = &snapshot[0];
        assert_eq!(icon.label, "Example");
        assert!(!format!("{icon:?}").contains("Example"));
        assert_eq!(icon.art, artwork(1).unwrap());
        assert!(book.contains(icon));
        assert!(book.receive(APP, 1, &data[4], artwork));
        assert_eq!(book.notifications(name)[0].art, artwork(3).unwrap());
        assert!(!book.contains(icon));
        let mut window = crate::desktop::Window {
            hwnd: 15,
            pid: APP.pid,
            title: String::new(),
            exe: "EXAMPLE.exe".into(),
        };
        assert!(icon.matches(&window));
        window.pid += 1;
        assert!(!icon.matches(&window));
        assert!(book.receive(APP, 1, &data[6], artwork));
        assert!(book.receive(APP, 1, &data[0], artwork));
        assert!(!book.contains(icon));
        assert!(book.contains(&book.notifications(name)[0]));
        for bad in [
            "bad.dll",
            "file.exe\n",
            r"C:\untrusted.exe",
            "a\u{202e}txt.exe",
            ".exe",
        ] {
            assert!(book.notifications(|_| Some(bad.into())).is_empty());
        }
    }

    #[test]
    fn a_hidden_and_restored_image_rejects_the_original_press_but_an_identical_update_does_not() {
        let mut book = Book::default();
        let icons = |book: &Book| book.notifications(|_| Some("Tool.exe".into()));
        assert!(book.apply(APP, packet(0), false, artwork));
        let initial = icons(&book).remove(0);
        let mut change = packet(4);
        change.icon = Some(1);
        assert!(book.apply(APP, change.clone(), false, artwork));
        assert!(book.contains(&initial));
        for hidden in [true, false] {
            change.hidden = Some(hidden);
            assert!(book.apply(APP, change.clone(), false, artwork));
            assert!(!book.contains(&initial));
        }
        let current = icons(&book).remove(0);
        assert!(book.contains(&current));
        assert_eq!(initial.art, current.art);
        assert_ne!(initial, current);
        book.generation = u64::MAX;
        assert!(!book.apply(APP, packet(4), false, artwork));
        assert!(book.contains(&current));
    }

    #[test]
    fn independent_windows_ids_and_versions_survive_a_client_re_registration() {
        let mut book = Book::default();
        let second = Owner {
            hwnd: APP.hwnd + 1,
            ..APP
        };
        for (window, id, version) in [(APP, 7, 3), (second, 7, 4), (APP, 11, 4)] {
            let mut add = packet(0);
            add.id = id;
            add.hwnd = window.hwnd;
            assert!(book.apply(window, add, false, artwork));
            let mut negotiate = packet(1);
            negotiate.id = id;
            negotiate.hwnd = window.hwnd;
            negotiate.version = Some(version);
            assert!(book.apply(window, negotiate, false, artwork));
        }
        let before = book.notifications(|_| Some("Tray.exe".into()));
        assert_eq!(before.len(), 3);
        assert_eq!(book.items[0].version, 3);
        assert_eq!(book.items[1].version, 4);
        assert!(book.apply(APP, packet(6), false, artwork));
        assert!(book.apply(APP, packet(0), false, artwork));
        assert_eq!(book.items[2].version, 0);
        assert!(!book.contains(&before[0]));
        assert!(book.contains(&before[1]));
        assert!(book.contains(&before[2]));
        assert!(book.items.iter().all(|i| i.callback.is_none()));
        let mut version = packet(1);
        let mut wide = packet(0);
        version.id = 65536;
        wide.id = version.id;
        assert!(book.apply(APP, wide, false, artwork));
        assert!(!book.apply(APP, version.clone(), false, artwork));
        version.version = Some(3);
        assert!(book.apply(APP, version, false, artwork));
    }

    #[test]
    fn icon_actions_are_bound_to_the_version_message_and_visible_generation() {
        let mut book = Book::default();
        let mut data = packets();
        let current = |b: &Book| b.notifications(|_| Some("Tool.exe".into())).remove(0);
        assert!(book.receive(APP, 1, &data[0], artwork));
        let old = current(&book);
        assert_eq!(book.event(&old, true, (0, 0)), Some((CALLBACK, 7, 0x205)));
        assert!(book.receive(APP, 1, &data[1], artwork));
        assert_eq!(book.event(&old, true, (0, 0)), None);
        let icon = current(&book);
        assert_eq!(
            book.event(&icon, false, (-2, 6)),
            Some((CALLBACK, 0x6fffe, 0x70400))
        );
        assert_eq!(
            book.event(&icon, true, (1, 2)),
            Some((CALLBACK, 0x20001, 0x7007b))
        );
        assert_eq!(book.event(&icon, true, (1, 40_000)), None);
        let menu = crate::tasks::Menu::tray_icon(icon.clone(), false);
        use crate::tasks::Command::*;
        assert_eq!(menu.entries, [Back, IconSelect, IconMenu]);
        let edit = &mut data[4];
        edit[20..24].copy_from_slice(&1u32.to_le_bytes());
        for id in [0x8010u32, 0x10, 0x400, 0xc000, u32::MAX] {
            edit[24..28].copy_from_slice(&id.to_le_bytes());
            assert!(book.receive(APP, 1, edit, artwork));
            assert!(book.event(&icon, false, (0, 0)).is_none());
            assert_eq!(current(&book).interactive, id == 0x8010);
        }
    }

    #[test]
    fn alerts_are_anonymous_withdrawable_and_cannot_outlive_an_icon() {
        let mut book = Book::default();
        let data = packets();
        let mut msg = data[4].clone();
        msg[20..24].copy_from_slice(&16u32.to_le_bytes());
        assert!(book.receive(APP, 1, &data[0], artwork));
        for clear in [true, false] {
            msg[296..808].fill(0xff);
            assert!(book.receive(APP, 1, &msg, artwork));
            if clear {
                msg[296..298].fill(0);
                assert!(book.receive(APP, 1, &msg, artwork));
            } else {
                assert!(book.receive(APP, 1, &data[6], artwork));
            }
            assert!(book.take_alert().is_none());
        }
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
            Owner { started: 2, ..APP },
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
