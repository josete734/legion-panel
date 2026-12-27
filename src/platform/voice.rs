//! One explicit, bounded phrase. SAPI runs on its own COM apartment, with
//! a private recognizer. Never toggle Windows' system-wide recognition state.
use super::{
    SESSION,
    shell::Job,
    win::{HWND, now},
};
use legion_panel::keyboard::{Failure, Keyboard, Voice};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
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
    if let Some(result) = session.job.poll(now()) {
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
        let source: ISpMMSysAudio = CoCreateInstance(&SpMMAudioIn, None, CLSCTX_INPROC_SERVER)
            .map_err(|_| Failure::Microphone)?;
        // CoCreateInstance selects the default WAVE_MAPPER input.
        check()?;
        recognizer
            .SetInput(&source, true)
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
