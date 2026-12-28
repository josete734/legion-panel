//! On-demand speech and calls. SAPI runs on its own COM apartment, with
//! a private recognizer. Never toggle Windows' system-wide recognition state.
use super::{
    SESSION,
    shell::Job,
    win::{HWND, now},
};
use legion_panel::{
    keyboard::{Failure, Keyboard, Voice},
    neo::{Call, Issue},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Media::Speech::*,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
    },
    core::{IUnknown, Interface, PCWSTR, PWSTR, w},
};

const LIMIT_MS: u64 = legion_panel::keyboard::VOICE_SECONDS as u64 * 1_000;
static MICROPHONE: Mutex<()> = Mutex::new(());
static SPEAKER: Mutex<()> = Mutex::new(());
type Phrase = Result<String, Failure>;

pub(super) struct Session {
    job: Job<Phrase>,
    listening: Arc<AtomicBool>,
}

pub(super) fn start(owner: HWND, board: &mut Keyboard) -> Option<Session> {
    if board.voice != Voice::Starting || !super::available_session() {
        board.recognized(Err(Failure::Blocked));
        return None;
    }
    let listening = Arc::new(AtomicBool::new(false));
    let ready = listening.clone();
    let job = Job::start_for(owner, SESSION.id(), LIMIT_MS, move |permitted| {
        let _only = MICROPHONE.try_lock().map_err(|_| Failure::Busy)?;
        // SAFETY: all SAPI objects live and are released on this worker.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|_| Failure::Engine)?;
            let phrase = listen(permitted, &ready);
            CoUninitialize();
            phrase
        }
    });
    let Some(job) = job else {
        board.recognized(Err(Failure::Busy));
        return None;
    };
    Some(Session { job, listening })
}

pub(super) fn poll(current: &mut Option<Session>, board: Option<&mut Keyboard>) -> bool {
    let Some(session) = current.as_ref() else {
        return false;
    };
    let Some(board) = board.filter(|board| board.voice.live()) else {
        *current = None;
        return false;
    };
    if let Some(result) = session.job.poll() {
        let valid =
            session.job.deadline.within(&SESSION, now(), LIMIT_MS) && super::available_session();
        *current = None;
        board.recognized(if valid {
            result.unwrap_or(Err(Failure::Engine))
        } else {
            Err(Failure::Silence)
        });
        return true;
    }
    let elapsed = now().saturating_sub(session.job.deadline.started);
    let remaining = LIMIT_MS.saturating_sub(elapsed).div_ceil(1000) as u8;
    let changed = board.seconds_left != remaining;
    board.seconds_left = remaining;
    if board.voice == Voice::Starting && session.listening.load(Ordering::Acquire) {
        board.voice = Voice::Listening;
        return true;
    }
    changed && board.voice == Voice::Listening
}

pub(super) struct Conversation {
    job: Job<Result<(), Issue>>,
    state: Arc<Mutex<(Call, String)>>,
    skip: Arc<AtomicBool>,
}

impl Conversation {
    pub fn start(owner: HWND, live: bool) -> Option<Self> {
        if !super::available_session() {
            return None;
        }
        let state = Arc::new(Mutex::new((Call::Connecting, String::new())));
        let skip = Arc::new(AtomicBool::new(false));
        let skip_request = skip.clone();
        let next = state.clone();
        let job = Job::start_for(owner, SESSION.id(), 600_000, move |allowed| {
            let _mic = MICROPHONE
                .try_lock()
                .map_err(|_| Issue::Speech(Failure::Busy))?;
            let _speaker = SPEAKER.try_lock().map_err(|_| Issue::Audio)?;
            let set = |status, caption: &str| {
                if let Ok(mut current) = next.lock() {
                    let mut excerpt = caption.chars().take(120).collect::<String>();
                    if excerpt.len() < caption.len() {
                        excerpt.pop();
                        excerpt.push('…');
                    }
                    *current = (status, excerpt);
                }
            };
            if !allowed() {
                return Err(Issue::Cancelled);
            }
            if live {
                return super::duplex::run(allowed, |status| set(status, ""));
            }
            // SAFETY: all SAPI objects are created and dropped on this worker.
            unsafe {
                CoInitializeEx(None, COINIT_MULTITHREADED)
                    .ok()
                    .map_err(|_| Issue::Audio)?;
            }
            let result = turns(allowed, set, &skip_request);
            unsafe {
                CoUninitialize();
            }
            result
        })?;
        Some(Self { job, state, skip })
    }
    pub fn skip(&self) {
        self.skip.store(true, Ordering::Release);
    }
    pub fn poll(&self, state: &mut Call, caption: &mut String) -> Option<Result<(), Issue>> {
        if let Ok(current) = self.state.lock() {
            *state = current.0;
            caption.clone_from(&current.1);
        }
        self.job.poll().map(|r| r.unwrap_or(Err(Issue::Timeout)))
    }
}

fn turns(
    allowed: &dyn Fn() -> bool,
    set: impl Fn(Call, &str),
    skip: &AtomicBool,
) -> Result<(), Issue> {
    use legion_panel::{neo, neo_link};
    let id =
        unsafe { windows::Win32::System::Com::CoCreateGuid() }.map_err(|_| Issue::Unavailable)?;
    let dialog = format!("{id:?}").to_ascii_lowercase();
    neo_link::verify_link(allowed)?;
    let speaker = output().map_err(|_| Issue::Audio)?;
    let mut misses = 0;
    while allowed() {
        set(Call::Preparing, "");
        let start = Instant::now();
        let ready = AtomicBool::new(false);
        let announced = std::cell::Cell::new(false);
        let listening = || {
            if ready.load(Ordering::Acquire) && !announced.replace(true) {
                set(Call::Listening, "");
            }
            allowed() && start.elapsed() < Duration::from_millis(LIMIT_MS)
        };
        let phrase = match listen(&listening, &ready).and_then(|phrase| {
            neo::turn_allowed(&phrase)
                .then_some(phrase)
                .ok_or(Failure::Unclear)
        }) {
            Ok(phrase) => phrase,
            Err(Failure::Silence | Failure::Unclear) if misses < 2 && allowed() => {
                misses += 1;
                continue;
            }
            Err(error) => return Err(Issue::Speech(error)),
        };
        misses = 0;
        if !allowed() || neo::end_phrase(&phrase) {
            return Ok(());
        }
        set(Call::Waiting, &phrase);
        let reply = neo_link::turn(&dialog, &phrase, allowed)?;
        if !allowed() {
            return Ok(());
        }
        skip.store(false, Ordering::Release);
        set(Call::Speaking, &reply);
        if !say(&speaker, &reply, &|| {
            allowed() && !skip.load(Ordering::Acquire)
        }) && allowed()
            && !skip.load(Ordering::Acquire)
        {
            return Err(Issue::Audio);
        }
        // Avoid feeding the very end of playback to the next recognizer.
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}

fn engine() -> windows::core::Result<ISpObjectToken> {
    // SAFETY: only existing tokens are enumerated. The optional LCID ranks
    // Spanish (Spain) first, leaving Windows' default as a fallback.
    unsafe {
        let category: ISpObjectTokenCategory =
            CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_INPROC_SERVER)?;
        category.SetId(SPCAT_RECOGNIZERS, false)?;
        category
            .EnumTokens(PCWSTR::null(), w!("Language=C0A"))?
            .Item(0)
    }
}

fn listen(permitted: &dyn Fn() -> bool, ready: &AtomicBool) -> Phrase {
    recognize(permitted, ready, true, || {
        // SAFETY: this is the SAPI microphone path. SpMMAudioIn selects
        // WAVE_MAPPER. The in-memory test never instantiates it.
        let source: ISpMMSysAudio =
            unsafe { CoCreateInstance(&SpMMAudioIn, None, CLSCTX_INPROC_SERVER) }
                .map_err(|_| Failure::Microphone)?;
        source.cast().map_err(|_| Failure::Microphone)
    })
}

fn recognize(
    permitted: &dyn Fn() -> bool,
    ready: &AtomicBool,
    allow_format_change: bool,
    input: impl FnOnce() -> Result<IUnknown, Failure>,
) -> Phrase {
    let check = || permitted().then_some(()).ok_or(Failure::Silence);
    check()?;
    // SAFETY: private, synchronous in-process objects on the worker apartment.
    // Event objects are released before the context. No stream is kept.
    unsafe {
        let recognizer: ISpRecognizer =
            CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_INPROC_SERVER)
                .map_err(|_| Failure::Engine)?;
        recognizer
            .SetRecognizer(&engine().map_err(|_| Failure::Engine)?)
            .map_err(|_| Failure::Engine)?;
        recognizer
            .SetRecoState(SPRST_INACTIVE)
            .map_err(|_| Failure::Engine)?;
        check()?;
        let source = input()?;
        check()?;
        recognizer
            .SetInput(&source, allow_format_change)
            .map_err(|_| Failure::Microphone)?;
        let context = recognizer
            .CreateRecoContext()
            .map_err(|_| Failure::Engine)?;
        context.SetNotifyWin32Event().map_err(|_| Failure::Engine)?;
        // SPFEI requires the two reserved check bits even with a small mask.
        let mask = [
            SPEI_RESERVED1,
            SPEI_RESERVED2,
            SPEI_RECOGNITION,
            SPEI_FALSE_RECOGNITION,
            SPEI_END_SR_STREAM,
        ]
        .into_iter()
        .fold(0u64, |mask, id| mask | (1u64 << id.0));
        context
            .SetInterest(mask, mask)
            .map_err(|_| Failure::Engine)?;
        let grammar = context.CreateGrammar(1).map_err(|_| Failure::Engine)?;
        grammar
            .LoadDictation(PCWSTR::null(), SPLO_STATIC)
            .map_err(|_| Failure::Engine)?;
        check()?;
        grammar
            .SetDictationState(SPRS_ACTIVE)
            .map_err(|_| Failure::Engine)?;
        let result = (|| {
            check()?;
            recognizer
                .SetRecoState(SPRST_ACTIVE)
                .map_err(|_| Failure::Microphone)?;
            ready.store(true, Ordering::Release);
            loop {
                check()?;
                context
                    .WaitForNotifyEvent(100)
                    .map_err(|_| Failure::Microphone)?;
                let mut event = SPEVENT::default();
                let mut fetched = 0;
                context
                    .GetEvents(1, &mut event, &mut fetched)
                    .map_err(|_| Failure::Engine)?;
                if fetched == 1 {
                    let result = decode(event);
                    check()?;
                    return result;
                }
            }
        })();
        let _ = grammar.SetDictationState(SPRS_INACTIVE);
        let _ = recognizer.SetRecoState(SPRST_INACTIVE_WITH_PURGE);
        result
    }
}

fn decode(event: SPEVENT) -> Phrase {
    let id = SPEVENTENUM(event._bitfield & 0xffff);
    let kind = SPEVENTLPARAMTYPE(event._bitfield >> 16);
    let raw = event.lParam.0 as *mut std::ffi::c_void;
    // SAFETY: GetEvents transfers one reference for OBJECT/TOKEN and a
    // CoTaskMem allocation for STRING/POINTER, as in SpClearEvent.
    unsafe {
        if raw.is_null() || !matches!(kind, SPET_LPARAM_IS_OBJECT | SPET_LPARAM_IS_TOKEN) {
            if matches!(kind, SPET_LPARAM_IS_POINTER | SPET_LPARAM_IS_STRING) {
                CoTaskMemFree(Some(raw));
            }
            return Err(if id == SPEI_END_SR_STREAM {
                Failure::Microphone
            } else {
                Failure::Unclear
            });
        }
        let object = IUnknown::from_raw(raw);
        if id != SPEI_RECOGNITION || kind != SPET_LPARAM_IS_OBJECT {
            return Err(Failure::Unclear);
        }
        let phrase: ISpRecoResult = object.cast().map_err(|_| Failure::Unclear)?;
        let mut words = PWSTR::null();
        phrase
            .GetText(0, u32::MAX, true, &mut words, None)
            .map_err(|_| Failure::Unclear)?;
        if words.is_null() {
            return Err(Failure::Unclear);
        }
        let value = words.to_string().map_err(|_| Failure::Unclear);
        CoTaskMemFree(Some(words.0.cast()));
        value
    }
}

pub(super) fn speak(owner: HWND, text: &str) -> Option<Job<bool>> {
    let text = text.to_owned();
    Job::start_for(
        owner,
        SESSION.id(),
        legion_panel::neo::SPEAK_MS,
        move |permitted| {
            let Ok(_only) = SPEAKER.try_lock() else {
                return false;
            };
            // SAFETY: this worker owns its COM apartment and all voice objects.
            // Input never selects an engine, file or XML document.
            unsafe {
                if !permitted() || CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    return false;
                }
                let result = output().is_ok_and(|voice| say(&voice, &text, permitted));
                CoUninitialize();
                result
            }
        },
    )
}

fn output() -> windows::core::Result<ISpVoice> {
    // SAFETY: the calling worker has initialized COM. Prefer existing
    // Spanish SAPI voices. Never change the system default or install one.
    unsafe {
        let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_INPROC_SERVER)?;
        let category: ISpObjectTokenCategory =
            CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_INPROC_SERVER)?;
        category.SetId(SPCAT_VOICES, false)?;
        let token = category
            .EnumTokens(PCWSTR::null(), w!("Language=C0A"))?
            .Item(0)?;
        voice.SetVoice(&token)?;
        Ok(voice)
    }
}

fn say(voice: &ISpVoice, text: &str, permitted: &dyn Fn() -> bool) -> bool {
    if text.is_empty()
        || text.chars().count() > legion_panel::neo::RESPONSE_LIMIT + 1
        || text.chars().any(legion_panel::keyboard::unsafe_input)
    {
        return false;
    }
    let words: Vec<_> = text.encode_utf16().chain([0]).collect();
    let flags = (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32;
    // SAFETY: words includes a trailing NUL and is owned through the wait.
    // The projected WaitUntilDone erases S_FALSE, which means timeout,
    // so inspect its HRESULT directly. Purge on cancellation or failure.
    unsafe {
        if !permitted() || voice.Speak(PCWSTR(words.as_ptr()), flags, None).is_err() {
            return false;
        }
        while permitted() {
            let hr = (voice.vtable().WaitUntilDone)(voice.as_raw(), 50);
            if hr.0 == 0 {
                return true;
            }
            if hr.0 != 1 {
                break;
            }
        }
        let _ = voice.Speak(PCWSTR::null(), flags | SPF_PURGEBEFORESPEAK.0 as u32, None);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Foundation::HGLOBAL,
        Media::Audio::{WAVE_FORMAT_PCM, WAVEFORMATEX},
        System::Com::{
            STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET, StructuredStorage::CreateStreamOnHGlobal,
        },
    };

    #[test]
    #[ignore = "requires installed SAPI voices, writes to RAM only"]
    fn speech_renders_plain_text_to_memory_without_opening_a_speaker_or_microphone() {
        // SAFETY: the memory stream is explicitly bound before synthesis.
        // A failure aborts the test instead of falling back to speakers.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            {
                let voice = output().unwrap();
                let stream: ISpStream =
                    CoCreateInstance(&SpStream, None, CLSCTX_INPROC_SERVER).unwrap();
                let buffer = CreateStreamOnHGlobal(HGLOBAL::default(), true).unwrap();
                let wave = WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_PCM as u16,
                    nChannels: 1,
                    nSamplesPerSec: 16_000,
                    nAvgBytesPerSec: 32_000,
                    nBlockAlign: 2,
                    wBitsPerSample: 16,
                    cbSize: 0,
                };
                const WAVE_FORMAT: windows::core::GUID =
                    windows::core::GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);
                stream.SetBaseStream(&buffer, &WAVE_FORMAT, &wave).unwrap();
                voice.SetOutput(&stream, false).unwrap();
                assert!(!say(&voice, "Sin permiso", &|| false));
                assert!(!say(&voice, "Texto\0oculto", &|| true));
                let start = std::time::Instant::now();
                assert!(say(&voice, "Prueba de voz de la consola.", &|| start
                    .elapsed()
                    .as_secs()
                    < 8));
                let mut status = STATSTG::default();
                buffer.Stat(&mut status, STATFLAG_NONAME).unwrap();
                assert!(status.cbSize > 3200);
                eprintln!("In-memory SAPI output, {} PCM bytes", status.cbSize);
                drop(voice);
                // Feed the recognizer this exact PCM stream, including
                // trailing silence, with no fallback to the default device.
                let silence = [0u8; 32000];
                buffer
                    .Write(silence.as_ptr().cast(), silence.len() as u32, None)
                    .ok()
                    .unwrap();
                buffer.Seek(0, STREAM_SEEK_SET, None).unwrap();
                let playback: ISpStream =
                    CoCreateInstance(&SpStream, None, CLSCTX_INPROC_SERVER).unwrap();
                playback
                    .SetBaseStream(&buffer, &WAVE_FORMAT, &wave)
                    .unwrap();
                let start = std::time::Instant::now();
                let ready = AtomicBool::new(false);
                let result = recognize(&|| start.elapsed().as_secs() < 12, &ready, false, || {
                    playback.cast().map_err(|_| Failure::Engine)
                })
                .expect("SAPI could not recognize the synthetic stream");
                assert!(ready.load(Ordering::Acquire));
                let words = result.to_lowercase();
                let matching = ["prueba", "voz", "consola"]
                    .iter()
                    .filter(|word| words.contains(**word))
                    .count();
                eprintln!("Recognized {matching}/3 reference words from the in-memory stream");
                assert!(matching >= 2);
            }
            CoUninitialize();
        }
    }
}
