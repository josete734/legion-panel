//! Shared keyboard for the panel and the non-activating Windows palette.
//! The floating instance has no copy of the destination's text.
use crate::{input::Action, layout::Rect};

pub const FIRST: usize = 80;
pub const TEXT: usize = FIRST + COUNT;
pub const RESTORE: usize = FIRST + 39;
pub const CLEAR: usize = FIRST + 40;
pub const CLOSE: usize = CLEAR + 1;
pub const SYSTEM: usize = CLEAR + 2;
pub const POSITION: usize = CLEAR + 3;
pub const ACCEPT: usize = CLEAR + 4;
pub const DISCARD: usize = CLEAR + 5;
pub const LIMIT: usize = DISCARD + 1;
pub const MICROPHONE: usize = 31;
pub const MAX_PHRASE: usize = 120;
pub const VOICE_SECONDS: u8 = 15;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Library,
    Files,
    Name,
    Question,
    External,
}

impl Field {
    pub fn limit(self) -> usize {
        match self {
            Self::Library | Self::Files => 32,
            Self::Name | Self::Question | Self::External => MAX_PHRASE,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layer {
    #[default]
    Letters,
    Numbers,
    Symbols,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Char(char),
    Shift,
    Accent,
    Numbers,
    Letters,
    Symbols,
    Erase,
    Voice,
    Space,
    Left,
    Right,
    Done,
}

impl Cap {
    pub fn name(self, field: Field) -> String {
        match self {
            Self::Char(c) => return c.to_string(),
            Self::Accent => "Vocales con tilde",
            Self::Shift => "Mayúsculas",
            Self::Numbers => "Números y signos",
            Self::Letters => "Letras",
            Self::Symbols => "Más símbolos",
            Self::Erase => "Borrar carácter anterior",
            Self::Voice => "Dictar por voz",
            Self::Space => "Espacio",
            Self::Left => "Cursor a la izquierda",
            Self::Right => "Cursor a la derecha",
            Self::Done => match field {
                Field::External => "Intro",
                Field::Name => "Revisar nombre",
                Field::Question => "Revisar pregunta",
                _ => "Ver resultados",
            },
        }
        .to_owned()
    }
    pub fn repeats(self) -> bool {
        matches!(
            self,
            Self::Char(_) | Self::Space | Self::Erase | Self::Left | Self::Right
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Engine,
    Microphone,
    Silence,
    Unclear,
    Busy,
    Long,
    Blocked,
    SystemKeyboard,
}

impl Failure {
    pub fn label(self) -> &'static str {
        match self {
            Self::Engine => "Falta un motor de voz compatible en Windows.",
            Self::Microphone => "Revisa el micrófono y sus permisos en Windows.",
            Self::Silence => "No se oyó nada. Vuelve a pulsar el micrófono.",
            Self::Unclear => "No se entendió. Prueba con una frase corta.",
            Self::Busy => "El micrófono está ocupado. Vuelve a intentarlo.",
            Self::Long => "No cabe el texto. Prueba con una frase más corta.",
            Self::Blocked => "La aplicación no ha aceptado la entrada.",
            Self::SystemKeyboard => "Windows no abrió su teclado. Prueba Legion L + B.",
        }
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub enum Voice {
    #[default]
    Idle,
    Starting,
    Listening,
    Review(String),
    Failed(Failure),
}

impl Voice {
    pub fn live(&self) -> bool {
        matches!(self, Self::Starting | Self::Listening)
    }
    pub fn modal(&self) -> bool {
        self.live() || matches!(self, Self::Review(_))
    }
}

#[derive(PartialEq, Eq, Debug)]
pub enum Effect {
    Stay,
    Edit,
    Close,
    Done,
    System,
    Position,
    StartVoice,
    StopVoice,
    Result(bool),
    /// Only returned by the floating instance after an explicit press.
    Write(String),
    Stroke(Cap),
}

/// Editing shortcuts are local to the panel. They never turn into key
/// combinations in other applications.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditKey {
    SelectAll,
    Home,
    End,
    Delete,
    UndoClear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub index: usize,
    /// Edges in hundredths of the row.
    pub left: i32,
    pub right: i32,
}

impl Slot {
    pub fn at(index: usize) -> Option<Self> {
        const EDGES: [i32; 9] = [0, 12, 22, 31, 57, 66, 75, 84, 100];
        let col = index % 10;
        let (left, right) = match index {
            0..30 => (col as i32 * 10, col as i32 * 10 + 10),
            30..38 => (EDGES[col], EDGES[col + 1]),
            _ => return None,
        };
        Some(Self { index, left, right })
    }
    fn center(self) -> i32 {
        self.left + self.right
    }
}

pub const COUNT: usize = 38;

#[derive(Debug)]
pub struct Keyboard {
    pub field: Field,
    pub layer: Layer,
    pub shifted: bool,
    pub accent: bool,
    pub selected: usize,
    pub voice: Voice,
    pub text: String,
    /// Scalar index, never a byte offset.
    pub cursor: usize,
    all: bool,
    pub use_phrase: bool,
    pub seconds_left: u8,
    cleared: Option<(String, usize)>,
}

impl Keyboard {
    pub fn new(field: Field, current: &str) -> Self {
        let text = if field == Field::External {
            String::new()
        } else {
            current.to_owned()
        };
        Self {
            field,
            layer: Layer::Letters,
            shifted: false,
            accent: false,
            selected: 14,
            voice: Voice::Idle,
            cursor: text.chars().count(),
            all: false,
            text,
            use_phrase: false,
            seconds_left: VOICE_SECONDS,
            cleared: None,
        }
    }

    pub fn cap(&self, index: usize) -> Option<Cap> {
        use Cap::*;
        const BOTTOM: [Cap; 8] = [
            Numbers,
            Voice,
            Char(','),
            Space,
            Char('.'),
            Left,
            Right,
            Done,
        ];
        if index >= 30 {
            return if index == 30 && self.layer != Layer::Letters {
                Some(Letters)
            } else {
                BOTTOM.get(index - 30).copied()
            };
        }
        let (line, ending) = match self.layer {
            Layer::Letters => ("qwertyuiopasdfghjklñ", "zxcvbnm"),
            Layer::Numbers => ("1234567890-/:;()€&@\"", ".,?!'_%"),
            Layer::Symbols => ("[]{}#%^*+=\\|~<>$£¥·§", "¿¡ü\u{60}°ºª"),
        };
        if index == 20 {
            return Some(match self.layer {
                Layer::Letters => Shift,
                Layer::Numbers => Symbols,
                Layer::Symbols => Numbers,
            });
        }
        if index == 29 {
            return Some(Erase);
        }
        if index == 28 {
            return Some(match self.layer {
                Layer::Letters => Accent,
                Layer::Numbers => Char('¡'),
                Layer::Symbols => Char('Ü'),
            });
        }
        let mut ch = if index < 20 {
            line.chars().nth(index)?
        } else {
            ending.chars().nth(index - 21)?
        };
        if self.accent && self.layer == Layer::Letters {
            ch = match ch {
                'a' => 'á',
                'e' => 'é',
                'i' => 'í',
                'o' => 'ó',
                'u' => 'ú',
                _ => ch,
            };
        }
        if self.shifted && self.layer == Layer::Letters {
            ch = ch.to_uppercase().next()?;
        }
        Some(Char(ch))
    }

    pub fn can_restore(&self) -> bool {
        self.cleared.is_some() && self.text.is_empty()
    }

    pub fn all_selected(&self) -> bool {
        self.all
    }

    pub fn edit(&mut self, key: EditKey) -> Effect {
        if self.field == Field::External || self.voice.modal() {
            return Effect::Stay;
        }
        self.voice = Voice::Idle;
        match key {
            EditKey::SelectAll => {
                self.cursor = self.text.chars().count();
                self.all = self.cursor != 0;
            }
            EditKey::Home | EditKey::End => {
                self.all = false;
                self.cursor = if key == EditKey::Home {
                    0
                } else {
                    self.text.chars().count()
                };
            }
            EditKey::Delete if self.all => return self.press(CLEAR),
            EditKey::Delete if self.byte_cursor() < self.text.len() => {
                self.text.remove(self.byte_cursor());
                return Effect::Edit;
            }
            EditKey::Delete => {}
            EditKey::UndoClear => return self.press(RESTORE),
        }
        Effect::Stay
    }

    pub fn byte_cursor(&self) -> usize {
        self.text
            .char_indices()
            .nth(self.cursor)
            .map_or(self.text.len(), |(n, _)| n)
    }

    fn move_focus(&mut self, action: Action) {
        let i = self.selected;
        let row = i / 10;
        let col = i % 10;
        let len = if row == 3 { 8 } else { 10 };
        self.selected = match action {
            Action::Left => row * 10 + (col + len - 1) % len,
            Action::Right => row * 10 + (col + 1) % len,
            Action::Up | Action::Down => {
                let next = (row + if action == Action::Up { 3 } else { 1 }) % 4;
                let x = Slot::at(i).expect("key in row").center();
                (next * 10..next * 10 + 10)
                    .filter_map(Slot::at)
                    .min_by_key(|s| s.center().abs_diff(x))
                    .expect("nonempty row")
                    .index
            }
            _ => i,
        }
    }

    pub fn pad(&mut self, action: Action) -> Effect {
        use Action::*;
        if matches!(self.voice, Voice::Review(_)) {
            return match action {
                Left | Right | Up | Down => {
                    self.use_phrase = !self.use_phrase;
                    Effect::Stay
                }
                Confirm => self.press(if self.use_phrase { ACCEPT } else { DISCARD }),
                Back => self.press(DISCARD),
                _ => Effect::Stay,
            };
        }
        if self.voice.live() {
            return if matches!(action, Back | Confirm) {
                self.press(DISCARD)
            } else {
                Effect::Stay
            };
        }
        match action {
            Left | Right | Up | Down => {
                self.move_focus(action);
                Effect::Stay
            }
            Confirm => self.press(FIRST + self.selected),
            Back => Effect::Close,
            Context => self.apply(Cap::Erase),
            Help => self.apply(Cap::Space),
            PrevTab | NextTab => Effect::Result(action == NextTab),
            PrevPage => self.apply(Cap::Shift),
            NextPage => Effect::Done,
        }
    }

    pub fn press(&mut self, id: usize) -> Effect {
        if id == CLOSE {
            return if self.voice.modal() {
                self.press(DISCARD)
            } else {
                Effect::Close
            };
        }
        if id == DISCARD || (self.voice.live() && id == FIRST + MICROPHONE) {
            self.voice = Voice::Idle;
            return Effect::StopVoice;
        }
        if self.voice.live() {
            return Effect::Stay;
        }
        if let Voice::Review(phrase) = &self.voice {
            if id != ACCEPT {
                return Effect::Stay;
            }
            let mut phrase = phrase.clone();
            self.voice = Voice::Idle;
            if self.field == Field::External {
                return Effect::Write(phrase);
            }
            if self.all {
                return self.insert(&phrase);
            }
            let (before, after) = self.text.split_at(self.byte_cursor());
            if before.ends_with(char::is_alphanumeric) && phrase.starts_with(char::is_alphanumeric)
            {
                phrase.insert(0, ' ');
            }
            if after.starts_with(char::is_alphanumeric) && phrase.ends_with(char::is_alphanumeric) {
                phrase.push(' ');
            }
            return self.insert(&phrase);
        }
        match id {
            TEXT if self.field != Field::External => {
                return self.edit(if self.all {
                    EditKey::End
                } else {
                    EditKey::SelectAll
                });
            }
            SYSTEM => return Effect::System,
            POSITION if self.field == Field::External => return Effect::Position,
            RESTORE if self.field != Field::External && self.can_restore() => {
                if let Some((text, cursor)) = self.cleared.take() {
                    self.text = text;
                    self.cursor = cursor;
                    self.voice = Voice::Idle;
                    return Effect::Edit;
                }
            }
            CLEAR if self.field != Field::External && !self.text.is_empty() => {
                self.voice = Voice::Idle;
                self.all = false;
                self.cleared = Some((std::mem::take(&mut self.text), self.cursor));
                self.cursor = 0;
                return Effect::Edit;
            }
            _ => {}
        }
        let Some(index) = id.checked_sub(FIRST) else {
            return Effect::Stay;
        };
        let Some(cap) = self.cap(index) else {
            return Effect::Stay;
        };
        self.selected = index;
        self.apply(cap)
    }

    pub fn apply(&mut self, cap: Cap) -> Effect {
        if self.voice.modal() {
            return Effect::Stay;
        }
        self.voice = Voice::Idle;
        match cap {
            Cap::Voice => {
                self.use_phrase = false;
                self.seconds_left = VOICE_SECONDS;
                self.voice = Voice::Starting;
                return Effect::StartVoice;
            }
            Cap::Shift if self.layer == Layer::Letters => self.shifted = !self.shifted,
            Cap::Accent => self.accent = !self.accent,
            Cap::Numbers | Cap::Letters | Cap::Symbols | Cap::Shift => {
                self.shifted = false;
                self.accent = false;
                self.layer = match cap {
                    Cap::Numbers => Layer::Numbers,
                    Cap::Symbols => Layer::Symbols,
                    _ => Layer::Letters,
                }
            }
            Cap::Char(ch) => {
                self.shifted = false;
                self.accent = false;
                return self.insert(&ch.to_string());
            }
            Cap::Space => return self.insert(" "),
            _ if self.field == Field::External => return Effect::Stroke(cap),
            Cap::Erase if self.all => return self.press(CLEAR),
            Cap::Erase => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.text.remove(self.byte_cursor());
                    return Effect::Edit;
                }
            }
            Cap::Left | Cap::Right if self.all => {
                self.all = false;
                if cap == Cap::Left {
                    self.cursor = 0;
                }
            }
            Cap::Left => self.cursor = self.cursor.saturating_sub(1),
            Cap::Right => self.cursor = (self.cursor + 1).min(self.text.chars().count()),
            Cap::Done => return Effect::Done,
        }
        Effect::Stay
    }

    fn insert(&mut self, text: &str) -> Effect {
        if text.is_empty() || text.chars().any(unsafe_input) {
            return Effect::Stay;
        }
        if self.field == Field::External {
            return Effect::Write(text.to_owned());
        }
        if (self.cursor == 0 || self.all) && text.starts_with(char::is_whitespace) {
            return Effect::Stay;
        }
        let count = text.chars().count();
        let retained = if self.all {
            0
        } else {
            self.text.chars().count()
        };
        if retained + count > self.field.limit() {
            self.voice = Voice::Failed(Failure::Long);
            return Effect::Stay;
        }
        self.cleared = None;
        if self.all {
            self.all = false;
            self.text.clear();
            self.cursor = 0;
        }
        self.text.insert_str(self.byte_cursor(), text);
        self.cursor += count;
        Effect::Edit
    }

    /// Results never submit a search, launch an app or write into another
    /// window. The user must explicitly review and insert a phrase first.
    pub fn recognized(&mut self, result: Result<String, Failure>) {
        if !self.voice.live() {
            return;
        }
        self.use_phrase = false;
        self.voice = match result {
            Err(issue) => Voice::Failed(issue),
            Ok(s)
                if s.trim().is_empty()
                    || s.chars().any(unsafe_input)
                    || !crate::canvas::can_review(&s) =>
            {
                Voice::Failed(Failure::Unclear)
            }
            Ok(s) if s.trim().chars().count() > self.field.limit() => Voice::Failed(Failure::Long),
            Ok(s) => Voice::Review(s.trim().to_owned()),
        };
    }
}

pub fn unsafe_input(c: char) -> bool {
    c.is_control()
        || matches!(c,'\u{ad}'|'\u{61c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')
}

/// Coordinates are relative to the virtual desktop, including negative
/// positions on monitors to the left of the primary display.
pub fn bounds(work: Rect, w: i32, h: i32, top: bool) -> Rect {
    let margin = (h / 22).max(4);
    let y = if top {
        work.y + margin
    } else {
        work.bottom() - h - margin
    };
    Rect::new(work.x + (work.w - w) / 2, y, w, h)
}

/// Pick an edge once on open. Do not follow the cursor while typing, which
/// would move the keys under the user's fingers or undo a manual choice.
pub fn prefer_top(work: Rect, w: i32, h: i32, caret: Option<Rect>) -> bool {
    let Some(caret) = caret.map(|r| r.intersect(work)).filter(|r| r.h > 0) else {
        return false;
    };
    let overlaps = |top| bounds(work, w, h, top).inset(-(h / 28)).intersect(caret).h > 0;
    overlaps(false) && !overlaps(true)
}

/// A short lift from the nearest edge and a fade. Once settled the
/// platform reuses the same bitmap and stops its motion timer.
pub const REVEAL_MS: u64 = 165;
pub fn reveal(elapsed: u64, height: i32, top: bool) -> (i32, u8) {
    let t = (elapsed as f32 / REVEAL_MS as f32).clamp(0., 1.);
    let direction = if top { -1. } else { 1. };
    let remaining = (1. - t).powi(3);
    let offset = (height as f32 * 0.115 * direction * remaining).round() as i32;
    (offset, (255. * (1. - remaining)).round() as u8)
}

/// A floating keyboard belongs to one focused control on one desktop.
/// Identity is checked again after a gesture and just before delivery.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Destination {
    pub window: isize,
    pub process: u32,
    pub thread: u32,
    pub focus: isize,
    pub session: usize,
}

impl Destination {
    pub fn accepts(self, current: Option<Self>, modifiers: bool) -> bool {
        !modifiers
            && self.window != 0
            && self.process != 0
            && self.thread != 0
            && self.focus != 0
            && current == Some(self)
    }
}

/// No accelerators or implicit Enter. Keep the platform adapter limited to
/// these four explicit keys and a single bounded sequence of UTF-16 units.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Output {
    Unicode(u16),
    Backspace,
    Left,
    Right,
    Enter,
}

pub fn outgoing(effect: &Effect) -> Option<Vec<Output>> {
    match effect {
        Effect::Write(text)
            if !text.is_empty()
                && text.chars().count() <= MAX_PHRASE
                && !text.chars().any(unsafe_input) =>
        {
            Some(text.encode_utf16().map(Output::Unicode).collect())
        }
        Effect::Stroke(Cap::Erase) => Some(vec![Output::Backspace]),
        Effect::Stroke(Cap::Left) => Some(vec![Output::Left]),
        Effect::Stroke(Cap::Right) => Some(vec![Output::Right]),
        Effect::Stroke(Cap::Done) => Some(vec![Output::Enter]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_only_moves_when_the_other_edge_really_frees_the_caret() {
        for (x, y, w, h) in [
            (0, 0, 1920, 1200),
            (-1200, -180, 1200, 1920),
            (12, 42, 800, 480),
        ] {
            let work = Rect::new(x, y, w, h);
            let (width, height) = (w * 3 / 4, h / 3);
            let prefer = |caret| prefer_top(work, width, height, caret);
            let at = |a, b| Some(Rect::new(x + a, y + b, 1, 23));
            assert!(prefer(at(w / 2, h * 4 / 5)));
            assert!(!prefer(at(w / 2, h / 6)));
            assert!(!prefer(at(0, h * 4 / 5)));
            assert!(!prefer(at(w + 1, h * 4 / 5)));
            assert!(!prefer(at(w / 2, h + 1)));
            assert!(!prefer(Some(work)));
            assert!(!prefer(None));
            for top in [true, false] {
                let area = bounds(work, width, height, top);
                assert_eq!(area.intersect(work), area);
            }
        }
    }

    #[test]
    fn every_layer_has_named_keys_and_all_are_reachable() {
        let mut b = Keyboard::new(Field::Library, "");
        for layer in [Layer::Letters, Layer::Numbers, Layer::Symbols] {
            b.layer = layer;
            let mut seen = [false; COUNT];
            b.selected = 0;
            for _ in 0..4 {
                let row = b.selected / 10;
                for _ in 0..if row == 3 { 8 } else { 10 } {
                    seen[b.selected] = true;
                    let name = b.cap(b.selected).unwrap().name(b.field);
                    assert!(!name.is_empty());
                    assert!(crate::canvas::can_review(&name), "missing glyph in {name}");
                    assert!(
                        Slot::at(b.selected).unwrap().left < Slot::at(b.selected).unwrap().right
                    );
                    b.pad(Action::Right);
                }
                b.pad(Action::Down);
            }
            assert!(seen.iter().all(|&v| v));
            assert_eq!(b.cap(MICROPHONE), Some(Cap::Voice));
            assert!(b.cap(COUNT).is_none());
        }
    }

    #[test]
    fn tapping_the_field_selects_or_collapses_without_mutating_the_text() {
        let mut b = Keyboard::new(Field::Name, "España 📷");
        b.apply(Cap::Left);
        assert_eq!(b.press(TEXT), Effect::Stay);
        assert!(b.all_selected());
        assert_eq!(b.press(TEXT), Effect::Stay);
        assert!(!b.all_selected());
        assert_eq!((b.cursor, b.text.as_str()), (8, "España 📷"));
        b.press(TEXT);
        b.apply(Cap::Char('Ñ'));
        assert_eq!(b.text, "Ñ");
        b.press(CLEAR);
        b.press(TEXT);
        assert!(b.can_restore() && !b.all_selected());
        b.press(RESTORE);
        b.apply(Cap::Voice);
        b.press(TEXT);
        assert!(b.voice.live() && !b.all_selected());
        let mut external = Keyboard::new(Field::External, "");
        assert_eq!(external.press(TEXT), Effect::Stay);
    }

    #[test]
    fn selection_is_unicode_safe_and_only_replaced_by_a_valid_edit() {
        let mut b = Keyboard::new(Field::Name, "España 📷");
        b.edit(EditKey::SelectAll);
        assert!(b.all_selected());
        b.apply(Cap::Left);
        assert!(!b.all_selected());
        assert_eq!(b.cursor, 0);
        b.edit(EditKey::Delete);
        b.edit(EditKey::End);
        b.apply(Cap::Left);
        b.edit(EditKey::Delete);
        assert_eq!(b.text, "spaña ");
        b.edit(EditKey::SelectAll);
        b.edit(EditKey::Delete);
        assert!(b.text.is_empty());
        b.edit(EditKey::UndoClear);
        assert_eq!(b.text, "spaña ");
        b.edit(EditKey::SelectAll);
        assert_eq!(b.apply(Cap::Char('\n')), Effect::Stay);
        assert!(b.all_selected());
        assert_eq!(b.text, "spaña ");
        b.apply(Cap::Char('Á'));
        assert_eq!(b.text, "Á");
        assert!(!b.all_selected());
        b.edit(EditKey::Home);
        assert_eq!(b.cursor, 0);
    }

    #[test]
    fn a_review_preserves_selection_and_external_shortcuts_are_inert() {
        let mut b = Keyboard::new(Field::Library, &"a".repeat(32));
        b.edit(EditKey::SelectAll);
        b.apply(Cap::Voice);
        b.recognized(Ok("Música".into()));
        b.edit(EditKey::Delete);
        assert_eq!(b.text.len(), 32);
        assert_eq!(b.press(ACCEPT), Effect::Edit);
        assert_eq!((b.text.as_str(), b.cursor), ("Música", 6));
        assert!(!b.all_selected());
        let mut external = Keyboard::new(Field::External, "hidden");
        for key in [
            EditKey::SelectAll,
            EditKey::Delete,
            EditKey::Home,
            EditKey::End,
            EditKey::UndoClear,
        ] {
            assert_eq!(external.edit(key), Effect::Stay);
        }
        assert!(!external.all_selected());
        assert!(external.text.is_empty());
    }

    #[test]
    fn cursor_edits_unicode_and_shift_and_accents_apply_once() {
        let mut b = Keyboard::new(Field::Name, "📷ñ");
        b.apply(Cap::Left);
        b.press(FIRST + 20);
        b.press(FIRST + 28);
        b.press(FIRST + 10);
        assert_eq!(b.text, "📷Áñ");
        assert!(!b.accent && !b.shifted);
        b.press(FIRST + 29);
        b.apply(Cap::Erase);
        assert_eq!(b.text, "ñ");
        b.apply(Cap::Right);
        b.pad(Action::Help);
        b.press(FIRST + 19);
        assert_eq!(b.text, "ñ ñ");
        b.press(CLEAR);
        assert_eq!((b.text, b.cursor), (String::new(), 0));
    }

    #[test]
    fn undo_clear_restores_the_original_position_and_expires_on_the_next_edit() {
        let mut b = Keyboard::new(Field::Name, "España");
        b.apply(Cap::Left);
        b.press(CLEAR);
        assert!(b.can_restore());
        assert_eq!(b.press(RESTORE), Effect::Edit);
        assert_eq!(b.cursor, 5);
        assert_eq!(b.text, "España");
        b.press(CLEAR);
        b.apply(Cap::Char('n'));
        b.apply(Cap::Erase);
        assert!(!b.can_restore());
        assert_eq!(b.press(RESTORE), Effect::Stay);
    }

    #[test]
    fn an_invisible_phrase_cannot_be_approved() {
        for phrase in ["pru\u{200b}eba", "sin\u{202e}texto", "mirar\u{10ffff}"] {
            let mut k = Keyboard::new(Field::External, "");
            k.apply(Cap::Voice);
            k.recognized(Ok(phrase.into()));
            assert_eq!(k.voice, Voice::Failed(Failure::Unclear));
            assert_eq!(k.press(ACCEPT), Effect::Stay);
        }
    }

    #[test]
    fn a_late_or_unconfirmed_transcript_cannot_do_anything() {
        for field in [Field::Library, Field::Files, Field::Name, Field::External] {
            let mut b = Keyboard::new(field, "");
            assert_eq!(b.press(FIRST + MICROPHONE), Effect::StartVoice);
            assert_eq!(b.press(DISCARD), Effect::StopVoice);
            b.recognized(Ok("abandonado".into()));
            assert_eq!(b.voice, Voice::Idle);
            assert_eq!(b.press(ACCEPT), Effect::Stay);
            b.apply(Cap::Voice);
            b.recognized(Ok("prueba".into()));
            assert_eq!(b.apply(Cap::Done), Effect::Stay);
            assert_eq!(b.pad(Action::Confirm), Effect::StopVoice);
            assert!(b.text.is_empty());
            b.apply(Cap::Voice);
            b.recognized(Ok("hola\nmundo".into()));
            assert_eq!(b.voice, Voice::Failed(Failure::Unclear));
        }
    }

    #[test]
    fn speech_is_inserted_at_the_cursor_without_auto_submission() {
        let mut b = Keyboard::new(Field::Files, "viaje");
        b.apply(Cap::Voice);
        b.recognized(Ok("de verano".into()));
        assert_eq!(b.text, "viaje");
        b.pad(Action::Right);
        assert_eq!(b.pad(Action::Confirm), Effect::Edit);
        assert_eq!(b.text, "viaje de verano");
        b.apply(Cap::Voice);
        b.recognized(Ok("a".repeat(26)));
        assert_eq!(b.press(ACCEPT), Effect::Stay);
        assert_eq!(b.voice, Voice::Failed(Failure::Long));
        assert_eq!(b.text, "viaje de verano");
    }

    #[test]
    fn floating_keys_never_store_typed_text_or_send_return_after_voice() {
        let mut b = Keyboard::new(Field::External, "ignored");
        assert_eq!(b.press(FIRST + 19), Effect::Write("ñ".into()));
        assert_eq!(b.apply(Cap::Erase), Effect::Stroke(Cap::Erase));
        b.apply(Cap::Voice);
        b.recognized(Ok("  buenos días  ".into()));
        assert_eq!(b.press(ACCEPT), Effect::Write("buenos días".into()));
        assert_eq!(b.press(ACCEPT), Effect::Stay);
        assert!(b.text.is_empty() && b.cursor == 0);
    }

    #[test]
    fn floating_reveal_is_symmetric_monotone_and_stops() {
        let mut last = (100, 0);
        for t in 0..=REVEAL_MS {
            let below = reveal(t, 700, false);
            let above = reveal(t, 700, true);
            assert_eq!(above, (-below.0, below.1));
            assert!(below.0 <= last.0 && below.1 >= last.1);
            last = below;
        }
        assert_eq!(last, (0, 255));
        assert_eq!(reveal(u64::MAX, 700, false), last);
    }

    #[test]
    fn other_controls_processes_sessions_and_held_modifiers_reject_delivery() {
        let saved = Destination {
            window: 40,
            process: 2,
            thread: 17,
            focus: 41,
            session: 8,
        };
        assert!(saved.accepts(Some(saved), false));
        assert!(!saved.accepts(Some(saved), true));
        assert!(!saved.accepts(None, false));
        for other in [
            Destination {
                window: 43,
                ..saved
            },
            Destination {
                process: 9,
                ..saved
            },
            Destination {
                thread: 16,
                ..saved
            },
            Destination { focus: 42, ..saved },
            Destination {
                session: 10,
                ..saved
            },
            Destination { focus: 0, ..saved },
        ] {
            assert!(!saved.accepts(Some(other), false));
        }
    }

    #[test]
    fn outgoing_text_is_one_bounded_unicode_batch_and_never_a_shortcut() {
        let s = "España 🦋";
        let keys = outgoing(&Effect::Write(s.into())).unwrap();
        assert_eq!(
            keys,
            s.encode_utf16().map(Output::Unicode).collect::<Vec<_>>()
        );
        for text in [
            "",
            "one\rtwo",
            "\u{202e}a",
            "a\nb",
            "\t",
            &"a".repeat(MAX_PHRASE + 1),
        ] {
            assert_eq!(outgoing(&Effect::Write(text.into())), None);
        }
        assert_eq!(outgoing(&Effect::Done), None);
        assert_eq!(outgoing(&Effect::Stroke(Cap::Voice)), None);
        assert_eq!(
            outgoing(&Effect::Stroke(Cap::Done)),
            Some(vec![Output::Enter])
        );
    }
}
