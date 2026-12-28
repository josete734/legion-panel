//! Reviewed phrases and explicit bounded calls. No wake word, text history,
//! device credentials, or window interaction live in this state machine.
use crate::keyboard::{Failure, Field, Keyboard, MAX_PHRASE, Voice, unsafe_input};

pub const RESPONSE_LIMIT: usize = 720;
pub const WAIT_MS: u64 = 65_000;
pub const SPEAK_MS: u64 = 90_000;
pub const REVIEW_DELAY_MS: u64 = 500;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Phase {
    #[default]
    Idle,
    Listening,
    Choose,
    Conversation,
    Review,
    Pending,
    Stopping,
    Speaking,
    Answer,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Issue {
    #[default]
    Unpaired,
    Unavailable,
    Rejected,
    Network,
    Provider,
    Audio,
    Interrupted,
    Cancelled,
    Aborted,
    Timeout,
    Invalid,
    Speech(Failure),
    Sound,
}
impl Issue {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unpaired => "Vincula la Legion con el Mac mini para consultar a Neo.",
            Self::Unavailable => "No se pudo iniciar el enlace privado con Neo.",
            Self::Rejected => "El mini no aceptó esta sesión de voz.",
            Self::Provider => {
                "Google Live no está disponible. Puedes hablar por turnos con el mini."
            }
            Self::Audio => "Windows no pudo abrir el audio. Revisa los altavoces y el micrófono.",
            Self::Network => "Revisa Tailscale y la conexión del Mac mini.",
            Self::Interrupted => "Conexión perdida. La consulta puede seguir en el mini.",
            Self::Cancelled => "Parado aquí. No se confirmó la cancelación en el mini.",
            Self::Aborted => "El mini ha confirmado la cancelación de la consulta.",
            Self::Timeout => "Sin respuesta a tiempo. La consulta podría continuar.",
            Self::Invalid => "La respuesta no se pudo verificar.",
            Self::Speech(failure) => failure.label(),
            Self::Sound => "No se pudo leer en voz alta. Tienes la respuesta en pantalla.",
        }
    }
}

/// This object is intentionally neither Debug nor serializable.
pub struct Conversation {
    pub call: Call,
    pub caption: String,
    phase: Phase,
    pub capture: Option<Keyboard>,
    question: String,
    answer: String,
    pub issue: Option<Issue>,
    pub read_aloud: bool,
    pub page: usize,
    pub linked: bool,
    pub delay: Option<u64>,
    pub elapsed: u64,
    after: u64,
    submitted: u64,
    generation: u64,
}
impl Default for Conversation {
    fn default() -> Self {
        Self {
            call: Call::default(),
            caption: String::new(),
            phase: Phase::Idle,
            capture: None,
            question: String::new(),
            answer: String::new(),
            issue: None,
            read_aloud: true,
            page: 0,
            linked: false,
            delay: None,
            elapsed: 0,
            after: 0,
            submitted: 0,
            generation: 0,
        }
    }
}

impl Conversation {
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn question(&self) -> &str {
        &self.question
    }
    pub fn answer(&self) -> &str {
        &self.answer
    }
    pub fn controls(&self) -> usize {
        match self.phase {
            Phase::Idle => 4 + usize::from(self.linked),
            Phase::Choose => 3,
            Phase::Conversation => 1 + usize::from(self.call == Call::Speaking),
            Phase::Listening | Phase::Pending | Phase::Stopping => 1,
            Phase::Review => 3,
            Phase::Answer | Phase::Speaking => 2 + usize::from(self.pages().len() > 1),
            Phase::Failed => 2,
        }
    }
    pub fn clear(&mut self) {
        *self = Self {
            linked: self.linked,
            read_aloud: self.read_aloud,
            generation: self.generation.wrapping_add(1),
            ..Self::default()
        };
    }
    pub fn choose(&mut self) {
        if self.phase == Phase::Idle && self.linked {
            self.phase = Phase::Choose;
        }
    }
    pub fn begin(&mut self, now: u64) -> bool {
        if self.phase != Phase::Choose || !self.linked {
            return false;
        }
        self.phase = Phase::Conversation;
        self.submitted = now;
        true
    }
    pub fn listen(&mut self) -> Option<&mut Keyboard> {
        if self.phase != Phase::Idle {
            return None;
        }
        self.clear();
        let mut capture = Keyboard::new(Field::Question, "");
        capture.voice = Voice::Starting;
        self.phase = Phase::Listening;
        self.capture = Some(capture);
        self.capture.as_mut()
    }
    pub fn finish_listening(&mut self, now: u64) -> bool {
        if self.phase != Phase::Listening || self.capture.as_ref().is_none_or(|b| b.voice.live()) {
            return false;
        }
        let capture = self.capture.take().unwrap();
        match capture.voice {
            Voice::Review(text) => self.review(&text, now),
            Voice::Failed(cause) => self.fail(Issue::Speech(cause)),
            _ => self.fail(Issue::Speech(Failure::Unclear)),
        }
        true
    }
    pub fn review(&mut self, text: &str, now: u64) {
        if !matches!(self.phase, Phase::Listening | Phase::Idle | Phase::Review) {
            return;
        }
        self.clear();
        let trimmed = text.trim();
        if trimmed.is_empty()
            || text.chars().any(unsafe_input)
            || !crate::canvas::can_review(trimmed)
        {
            self.fail(Issue::Speech(Failure::Unclear));
        } else if trimmed.chars().count() > MAX_PHRASE {
            self.fail(Issue::Speech(Failure::Long));
        } else {
            self.question = trimmed.to_owned();
            self.phase = Phase::Review;
            self.after = now.saturating_add(REVIEW_DELAY_MS);
        }
    }
    /// There is exactly one path out to transport. A second press, a stale
    /// response, or a button held from the keyboard cannot start a second turn.
    pub fn submit(&mut self, now: u64) -> Option<(u64, String)> {
        if self.phase != Phase::Review || self.question.is_empty() || now < self.after {
            return None;
        }
        if !self.linked {
            self.fail(Issue::Unpaired);
            return None;
        }
        self.phase = Phase::Pending;
        self.submitted = now;
        self.generation = self.generation.wrapping_add(1);
        Some((self.generation, std::mem::take(&mut self.question)))
    }
    /// Let an unpaired device test local input and output explicitly.
    pub fn local_reading(&mut self, now: u64) -> bool {
        if self.linked
            || self.phase != Phase::Review
            || self.question.is_empty()
            || now < self.after
        {
            return false;
        }
        self.answer = std::mem::take(&mut self.question);
        self.phase = Phase::Speaking;
        true
    }
    pub fn progress(&mut self, now: u64) -> bool {
        if !matches!(self.phase, Phase::Pending | Phase::Conversation) {
            return false;
        }
        let next = now.saturating_sub(self.submitted) / 1000;
        if next <= self.elapsed {
            return false;
        }
        self.elapsed = next;
        true
    }
    pub fn stop_waiting(&mut self) {
        if self.phase == Phase::Pending {
            self.phase = Phase::Stopping;
        }
    }
    pub fn receive(&mut self, id: u64, now: u64, result: Result<String, Issue>) -> bool {
        if id != self.generation {
            return false;
        }
        if self.phase == Phase::Stopping {
            self.fail(if result == Err(Issue::Aborted) {
                Issue::Aborted
            } else {
                Issue::Cancelled
            });
            return true;
        }
        if self.phase != Phase::Pending {
            return false;
        }
        if now.checked_sub(self.submitted).is_none_or(|t| t >= WAIT_MS) {
            self.fail(Issue::Timeout);
            return true;
        }
        match result.and_then(plain_answer) {
            Ok(answer) => {
                self.delay = Some(now - self.submitted);
                self.answer = answer;
                self.phase = if self.read_aloud {
                    Phase::Speaking
                } else {
                    Phase::Answer
                };
            }
            Err(error) => self.fail(error),
        }
        true
    }
    pub fn fail(&mut self, issue: Issue) {
        self.clear();
        self.phase = Phase::Failed;
        self.issue = Some(issue);
    }
    pub fn stop_speaking(&mut self, failed: bool) {
        if self.phase == Phase::Speaking {
            self.phase = Phase::Answer;
            self.issue = failed.then_some(Issue::Sound);
        }
    }
    pub fn replay(&mut self) -> bool {
        if self.phase != Phase::Answer || self.answer.is_empty() {
            return false;
        }
        self.phase = Phase::Speaking;
        self.issue = None;
        true
    }
    pub fn pages(&self) -> Vec<&str> {
        let mut text = self.answer();
        let mut pages = Vec::new();
        while !text.is_empty() {
            // Split on a word when possible. All offsets are UTF-8 boundaries.
            let end = match text.char_indices().nth(90) {
                Some((max, _)) => text[..max]
                    .rfind(' ')
                    .filter(|&p| p >= max / 2)
                    .map_or(max, |p| p + 1),
                None => text.len(),
            };
            pages.push(&text[..end]);
            text = &text[end..];
        }
        pages
    }
    pub fn step(&mut self, forward: bool) {
        let count = self.pages().len();
        if count > 0 {
            self.page = (self.page + if forward { 1 } else { count - 1 }) % count;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Call {
    #[default]
    Connecting,
    Preparing,
    Listening,
    Waiting,
    Speaking,
    Live,
}

pub const TURN_LIMIT: usize = 500;

pub fn turn_allowed(text: &str) -> bool {
    !text.trim().is_empty()
        && !text.chars().any(unsafe_input)
        && text.chars().count() <= TURN_LIMIT
        && crate::canvas::can_review(text)
}

pub fn end_phrase(text: &str) -> bool {
    matches!(
        text.trim()
            .trim_end_matches(['.', '!', '?'])
            .to_lowercase()
            .as_str(),
        "parar conversación" | "terminar conversación" | "neo para" | "neo, para"
    )
}

pub const PACKET: usize = 960;
pub fn encode_audio(bytes: &[u8; PACKET]) -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut s = String::with_capacity(PACKET * 2 + 4);
    s.push_str("pcm ");
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 15) as usize] as char);
    }
    s
}
pub fn decode_audio(hex: &str) -> Result<Vec<u8>, Issue> {
    if hex.is_empty() || hex.len() > PACKET * 2 || !hex.len().is_multiple_of(4) || !hex.is_ascii() {
        return Err(Issue::Invalid);
    }
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| {
            let digit = |b: u8| match b {
                b'0'..=b'9' => Ok(b - b'0'),
                b'a'..=b'f' => Ok(b - b'a' + 10),
                _ => Err(Issue::Invalid),
            };
            Ok((digit(p[0])? << 4) | digit(p[1])?)
        })
        .collect()
}

pub(crate) fn plain_answer(text: String) -> Result<String, Issue> {
    if text.len() > 16_384
        || text
            .chars()
            .any(|c| unsafe_input(c) && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(Issue::Invalid);
    }
    let mut plain = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if plain.is_empty() {
        return Err(Issue::Invalid);
    }
    if let Some((end, _)) = plain.char_indices().nth(RESPONSE_LIMIT) {
        plain.truncate(end);
        plain.push('…');
    }
    Ok(plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_audio_keeps_every_sample_and_rejects_bad_frames() {
        let data = std::array::from_fn(|i| (i % 256) as u8);
        let packet = encode_audio(&data);
        assert!(packet.len() < 2048);
        assert_eq!(decode_audio(&packet[4..]).unwrap(), data);
        for bad in ["", "00", "031", "gg00", "🦊", &"00".repeat(PACKET + 2)] {
            assert_eq!(decode_audio(bad), Err(Issue::Invalid));
        }
    }

    #[test]
    fn a_live_call_needs_its_own_choice_and_never_arms_on_r3_or_review() {
        let mut c = Conversation::default();
        c.choose();
        assert_eq!(c.phase(), Phase::Idle);
        c.linked = true;
        assert!(!c.begin(0));
        c.choose();
        assert!(c.begin(0));
        assert!(c.listen().is_none());
        assert!(c.submit(1000).is_none());
        assert!(c.progress(2900));
        assert_eq!(c.elapsed, 2);
        c.clear();
        assert!(!c.begin(3000));
        assert!(end_phrase("Terminar conversación."));
        assert!(!end_phrase("¿Cómo puedo terminar conversación?"));
        assert!(!turn_allowed("Hola\noculto"));
        assert!(turn_allowed(&"A".repeat(134)));
        assert!(turn_allowed(&"á".repeat(TURN_LIMIT)));
        assert!(!turn_allowed(&"A".repeat(TURN_LIMIT + 1)));
    }
    fn linked() -> Conversation {
        Conversation {
            linked: true,
            ..Default::default()
        }
    }
    #[test]
    fn listening_never_submits_and_enter_cannot_bypass_review() {
        let mut c = linked();
        c.listen().unwrap().recognized(Ok(" ¿Qué hora es? ".into()));
        assert!(c.submit(500).is_none());
        assert!(c.finish_listening(600));
        assert_eq!(c.question(), "¿Qué hora es?");
        assert!(!c.finish_listening(800));
        assert!(c.submit(1099).is_none());
        let (id, question) = c.submit(1100).unwrap();
        assert_eq!(question, "¿Qué hora es?");
        assert!(c.submit(1200).is_none());
        assert!(c.question().is_empty());
        c.clear();
        assert!(!c.receive(id, 1220, Ok("Respuesta tardía".into())));
        assert_eq!(c.phase(), Phase::Idle);
        assert!(c.answer().is_empty());
    }
    #[test]
    fn unreviewable_or_missing_input_never_leaves_the_device() {
        for text in [
            "",
            "  ",
            "uno\notro",
            "\u{202e}b",
            "📷",
            &"a".repeat(MAX_PHRASE + 1),
        ] {
            let mut c = linked();
            c.review(text, 0);
            assert!(c.submit(600).is_none());
            assert_eq!(c.phase(), Phase::Failed);
        }
        let mut c = Conversation::default();
        c.review("¿Hola?", 0);
        assert!(c.submit(700).is_none());
        assert_eq!(c.issue, Some(Issue::Unpaired));
        assert!(c.question().is_empty());
    }
    #[test]
    fn unpaired_rehearsal_never_initiates_a_query_or_plays_automatically() {
        let mut c = Conversation::default();
        c.review("¿Me oyes?", 10);
        assert_eq!(c.phase(), Phase::Review);
        assert!(!c.local_reading(509));
        assert!(c.local_reading(510));
        assert_eq!(c.phase(), Phase::Speaking);
        assert_eq!(c.delay, None);
        assert!(c.submit(800).is_none());
        c.stop_speaking(false);
        assert_eq!(c.controls(), 2);
        c.clear();
        c.linked = true;
        c.review("¿Me oyes?", 1000);
        assert!(!c.local_reading(1500));
        assert_eq!(c.phase(), Phase::Review);
    }

    #[test]
    fn a_stop_fences_even_an_answer_already_in_transit() {
        for (result, expected) in [
            (Err(Issue::Aborted), Issue::Aborted),
            (Ok("Ya".into()), Issue::Cancelled),
            (Err(Issue::Timeout), Issue::Cancelled),
        ] {
            let mut c = linked();
            c.review("¿Hola?", 0);
            let (id, _) = c.submit(500).unwrap();
            assert!(!c.progress(1499));
            assert!(c.progress(1500));
            assert!(!c.progress(1800));
            c.stop_waiting();
            assert!(!c.progress(3000));
            assert!(!c.receive(id + 1, 3200, Err(Issue::Aborted)));
            assert!(c.receive(id, 3300, result));
            assert_eq!(c.issue, Some(expected));
            assert!(c.answer().is_empty());
        }
    }
    #[test]
    fn late_or_wrong_replies_do_not_trigger_speech() {
        let mut c = linked();
        c.review("hola", 0);
        let (old, _) = c.submit(500).unwrap();
        c.clear();
        c.review("otra", 600);
        let (current, _) = c.submit(1200).unwrap();
        assert!(!c.receive(old, 1500, Ok("anterior".into())));
        assert_eq!(c.phase(), Phase::Pending);
        assert!(c.receive(current, 1200 + WAIT_MS, Ok("fuera de plazo".into())));
        assert_eq!(c.issue, Some(Issue::Timeout));
        assert!(!c.replay());
    }
    #[test]
    fn answers_stay_bounded_readable_and_can_be_silenced() {
        let mut c = linked();
        c.read_aloud = false;
        c.review("prueba", 0);
        let (id, _) = c.submit(500).unwrap();
        assert!(c.receive(id, 900, Ok("Fácil de leer. ".repeat(120))));
        assert_eq!(c.phase(), Phase::Answer);
        assert_eq!(c.delay, Some(400));
        assert!(c.answer().ends_with('…'));
        assert_eq!(c.answer().chars().count(), RESPONSE_LIMIT + 1);
        assert_eq!(c.pages().concat(), c.answer());
        c.step(false);
        assert_eq!(c.page + 1, c.pages().len());
        assert!(c.replay());
        c.stop_speaking(false);
        assert_eq!(c.phase(), Phase::Answer);
        c.clear();
        assert!(!c.read_aloud);
        assert!(plain_answer("mal\u{202e}texto".into()).is_err());
    }
}
