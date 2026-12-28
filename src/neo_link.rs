//! The Talk client and its per-user DPAPI envelope. A setup code
//! only travels on anonymous pipes. Never grant a shell, inherit the caller's
//! Node options, or put credentials or utterances on a process command line.
use crate::{
    desktop, files, keyboard,
    launch::{self, Folder},
    maintenance::windows::{allocation, local_root, ordinary, pin, system_disk},
    neo::Issue,
};
use std::{
    fs::{self, File},
    io::{self, BufRead, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, LocalFree},
    Storage::FileSystem::*,
    System::Threading::CREATE_NO_WINDOW,
};

const CLIENT: &str = include_str!("neo-client.mjs");
const MAX_FILE: u64 = 8192;
const MAX_REPLY: usize = 3584;
const NAME: &str = "neo.dat";
const PROBE: &str =
    "Responde solo con las dos palabras Prueba correcta, sin usar herramientas ni consultar datos.";

#[repr(C)]
struct Blob {
    len: u32,
    data: *mut u8,
}

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CryptProtectData(
        input: *const Blob,
        description: *const u16,
        entropy: *const Blob,
        reserved: *mut (),
        prompt: *mut (),
        flags: u32,
        output: *mut Blob,
    ) -> i32;
    fn CryptUnprotectData(
        input: *const Blob,
        description: *mut *mut u16,
        entropy: *const Blob,
        reserved: *mut (),
        prompt: *mut (),
        flags: u32,
        output: *mut Blob,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn PeekNamedPipe(
        pipe: HANDLE,
        buffer: *mut (),
        size: u32,
        read: *mut u32,
        available: *mut u32,
        remaining: *mut u32,
    ) -> i32;
}

fn erase(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: this is a live byte of an exclusively borrowed slice. Keep
        // the overwrite even when the allocation is about to be released.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
}

struct Device(Vec<u8>);
impl Drop for Device {
    fn drop(&mut self) {
        erase(&mut self.0);
    }
}

fn dpapi(bytes: &[u8], protect: bool) -> Option<Vec<u8>> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_FILE {
        return None;
    }
    let input = Blob {
        len: bytes.len() as u32,
        data: bytes.as_ptr().cast_mut(),
    };
    let mut output = Blob {
        len: 0,
        data: null_mut(),
    };
    // SAFETY: the input lives through the call and DPAPI allocates the
    // output via LocalAlloc. UI_FORBIDDEN only, never LOCAL_MACHINE.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null_mut(),
                null_mut(),
                1,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null_mut(),
                null_mut(),
                1,
                &mut output,
            )
        };
        if ok == 0 || output.data.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts_mut(output.data, output.len as usize);
        let copy = (data.len() as u64 <= MAX_FILE).then(|| data.to_vec());
        erase(data);
        LocalFree(output.data.cast());
        copy
    }
}

fn encoded(bytes: &[u8]) -> bool {
    (16..=2048).contains(&bytes.len())
        && bytes
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn path(create: bool) -> Option<(Vec<File>, PathBuf)> {
    let root = local_root()?;
    let drive = system_disk()?;
    let _parent = pin(root.parent()?, drive)?;
    if create && !root.try_exists().ok()? {
        fs::create_dir(&root).ok()?;
    }
    Some((pin(&root, drive)?.0, root.join(NAME)))
}

fn envelope(path: &Path) -> Option<(File, usize)> {
    let file = ordinary(path, false)?;
    let len = file.metadata().ok()?.len();
    if !(1..=MAX_FILE).contains(&len) {
        return None;
    }
    allocation(&file, len)?;
    Some((file, len as usize))
}

fn load_at(path: &Path) -> Option<Device> {
    let (mut file, len) = envelope(path)?;
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes).ok()?;
    let data = Device(dpapi(&bytes, false)?);
    encoded(&data.0).then_some(data)
}

fn save_new(path: &Path, data: &[u8]) -> Option<()> {
    if !encoded(data) {
        return None;
    }
    let protected = dpapi(data, true)?;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(FILE_GENERIC_WRITE | DELETE)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    if files::identity(&file).is_err()
        || file.write_all(&protected).is_err()
        || file.sync_all().is_err()
    {
        files::discard(&file, path);
        return None;
    }
    drop(file);
    (load_at(path)?.0.as_slice() == data).then_some(())
}

/// Presence only. Unprotecting the device key happens on the worker.
pub fn linked() -> bool {
    let Some((_parents, file)) = path(false) else {
        return false;
    };
    envelope(&file).is_some()
}

/// Read-only, no subprocess, microphone, token or network access.
pub fn runtime_present() -> bool {
    let Some(dir) = launch::known_folder(Folder::Programs).map(|p| p.join("nodejs")) else {
        return false;
    };
    let Some(_pins) = system_disk().and_then(|d| pin(&dir, d)) else {
        return false;
    };
    ordinary(&dir.join("node.exe"), false).is_some()
}

struct Link(Child);
impl Link {
    fn start() -> Option<Self> {
        let dir = launch::known_folder(Folder::Programs)?.join("nodejs");
        let _parents = pin(&dir, system_disk()?)?;
        let exe = dir.join("node.exe");
        let _file = ordinary(&exe, false)?;
        let child = Command::new(exe)
            .env_clear()
            .env("SystemRoot", launch::known_folder(Folder::Windows)?)
            .current_dir(dir)
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "--no-warnings",
                "--no-addons",
                "--input-type=module",
                "--eval",
                CLIENT,
                "legion-voice",
                env!("CARGO_PKG_VERSION"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        Some(Self(child))
    }
    fn write(&mut self, data: &[u8]) -> Option<()> {
        if data.is_empty() || data.len() > 2048 || data.contains(&b'\n') || data.contains(&b'\r') {
            return None;
        }
        let input = self.0.stdin.as_mut()?;
        input.write_all(data).ok()?;
        input.write_all(b"\n").ok()
    }
    fn stop(&mut self) {
        self.0.stdin.take(); // EOF requests cancel even if the caller disappears.
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1500) {
            if !matches!(self.0.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    fn line(&mut self, allow: &dyn Fn() -> bool, seconds: u64) -> Result<String, Issue> {
        self.response(allow, &|| false, seconds)
    }
    fn response(
        &mut self,
        allow: &dyn Fn() -> bool,
        stop: &dyn Fn() -> bool,
        seconds: u64,
    ) -> Result<String, Issue> {
        let start = Instant::now();
        let mut bytes = Vec::new();
        let mut cancelling = None;
        loop {
            if !allow() {
                self.stop();
                return Err(Issue::Cancelled);
            }
            if start.elapsed() >= Duration::from_secs(seconds) {
                self.stop();
                return Err(Issue::Timeout);
            }
            if stop() {
                self.0.stdin.take();
                if cancelling.get_or_insert_with(Instant::now).elapsed()
                    > Duration::from_millis(1800)
                {
                    return Err(Issue::Cancelled);
                }
            }
            let pipe = self.0.stdout.as_mut().ok_or(Issue::Unavailable)?;
            let mut size = 0;
            // SAFETY: the pipe stays owned by the child handle here.
            // Only query available bytes, never block the UI on a read.
            let ok = unsafe {
                PeekNamedPipe(
                    pipe.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut size,
                    null_mut(),
                )
            };
            if ok == 0 {
                return Err(Issue::Interrupted);
            }
            if size > 0 {
                if size as usize + bytes.len() > MAX_REPLY {
                    return Err(Issue::Invalid);
                }
                let offset = bytes.len();
                bytes.resize(offset + size as usize, 0);
                pipe.read_exact(&mut bytes[offset..])
                    .map_err(|_| Issue::Interrupted)?;
                if bytes.last() == Some(&b'\n') {
                    bytes.pop();
                    if bytes.contains(&b'\n') || bytes.contains(&b'\r') {
                        return Err(Issue::Invalid);
                    }
                    return String::from_utf8(bytes).map_err(|_| Issue::Invalid);
                }
            } else {
                std::thread::sleep(Duration::from_millis(75));
            }
        }
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        self.0.stdin.take();
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

/// The process may start slowly. Recheck the live session and any stop
/// request before each input line, especially before credentials or text.
fn request(
    question: Option<&str>,
    device: Device,
    permitted: &dyn Fn() -> bool,
    mut send: impl FnMut(&[u8]) -> Option<()>,
) -> Result<(), Issue> {
    let mut write = |bytes: &[u8]| {
        if !permitted() {
            return Err(Issue::Cancelled);
        }
        send(bytes).ok_or(Issue::Unavailable)
    };
    write(if question.is_some() { b"ask" } else { b"check" })?;
    write(&device.0)?;
    drop(device);
    if let Some(text) = question {
        write(text.as_bytes())?;
    }
    Ok(())
}

fn exchange(
    question: Option<&str>,
    allow: &dyn Fn() -> bool,
    stop: &dyn Fn() -> bool,
) -> Result<String, Issue> {
    if !allow() || stop() {
        return Err(Issue::Cancelled);
    }
    if question.is_some_and(|q| {
        q.trim().is_empty()
            || q.chars().any(keyboard::unsafe_input)
            || q.chars().count() > keyboard::MAX_PHRASE
            || !crate::canvas::can_review(q)
    }) {
        return Err(Issue::Invalid);
    }
    let permitted = || allow() && !stop();
    let (_parents, file) = path(false).ok_or(Issue::Unpaired)?;
    if !permitted() {
        return Err(Issue::Cancelled);
    }
    let device = load_at(&file).ok_or(Issue::Unpaired)?;
    if !permitted() {
        return Err(Issue::Cancelled);
    }
    let mut link = Link::start().ok_or(Issue::Unavailable)?;
    request(question, device, &permitted, |bytes| link.write(bytes))?;
    link.response(allow, stop, 63)
}

fn connect_live(probe: bool, allow: &dyn Fn() -> bool) -> Result<Link, Issue> {
    let (_parents, file) = path(false).ok_or(Issue::Unpaired)?;
    if !allow() {
        return Err(Issue::Cancelled);
    }
    let device = load_at(&file).ok_or(Issue::Unpaired)?;
    let mut link = Link::start().ok_or(Issue::Unavailable)?;
    if !allow() {
        return Err(Issue::Cancelled);
    }
    link.write(if probe { b"live-check" } else { b"live" })
        .ok_or(Issue::Unavailable)?;
    if !allow() {
        return Err(Issue::Cancelled);
    }
    link.write(&device.0).ok_or(Issue::Unavailable)?;
    Ok(link)
}

/// Each opt-in conversation has one random, short-lived context. No history
/// file is written on the handheld. The gateway may retain session history.
pub fn turn(dialog: &str, question: &str, allow: &dyn Fn() -> bool) -> Result<String, Issue> {
    if !allow() || !crate::neo::turn_allowed(question) {
        return Err(Issue::Invalid);
    }
    let (_parents, file) = path(false).ok_or(Issue::Unpaired)?;
    let device = load_at(&file).ok_or(Issue::Unpaired)?;
    let mut link = Link::start().ok_or(Issue::Unavailable)?;
    for line in [
        b"turn".as_slice(),
        &device.0,
        dialog.as_bytes(),
        question.as_bytes(),
    ] {
        if !allow() {
            return Err(Issue::Cancelled);
        }
        link.write(line).ok_or(Issue::Unavailable)?;
    }
    drop(device);
    let response = link.line(allow, 63)?;
    crate::neo::plain_answer(
        response
            .strip_prefix("ok ")
            .map(str::to_owned)
            .ok_or_else(|| classify(&response))?,
    )
}

/// Only the worker owns the pipes. Bound both directions, and never let a
/// blocked stdin write delay microphone shutdown.
pub struct Stream {
    link: Link,
    tx: Option<std::sync::mpsc::SyncSender<String>>,
    buffer: Vec<u8>,
    stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Stream {
    pub fn start(allow: &dyn Fn() -> bool) -> Result<Self, Issue> {
        let mut link = connect_live(false, allow)?;
        let mut input = link.0.stdin.take().ok_or(Issue::Unavailable)?;
        let (tx, rx) = std::sync::mpsc::sync_channel::<String>(32);
        let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancelled = stopped.clone();
        std::thread::Builder::new()
            .name("talk-writer".into())
            .spawn(move || {
                while let Ok(line) = rx.recv() {
                    if cancelled.load(std::sync::atomic::Ordering::Acquire)
                        || writeln!(input, "{line}").is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|_| Issue::Unavailable)?;
        Ok(Self {
            link,
            tx: Some(tx),
            buffer: Vec::new(),
            stopped,
        })
    }
    pub fn post(&self, line: String) -> Result<(), Issue> {
        if line.len() > 2048 || line.contains(['\n', '\r']) {
            return Err(Issue::Invalid);
        }
        self.tx
            .as_ref()
            .ok_or(Issue::Cancelled)?
            .try_send(line)
            .or_else(|error| match error {
                std::sync::mpsc::TrySendError::Full(frame) if frame.starts_with("pcm ") => Ok(()),
                _ => Err(Issue::Interrupted),
            })
    }
    pub fn next_line(&mut self) -> Result<Option<String>, Issue> {
        if !self.buffer.contains(&b'\n') {
            let pipe = self.link.0.stdout.as_mut().ok_or(Issue::Interrupted)?;
            let mut size = 0;
            // SAFETY: this worker owns the only reader, so the subsequent
            // read cannot block waiting for someone else's data.
            if unsafe {
                PeekNamedPipe(
                    pipe.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut size,
                    null_mut(),
                )
            } == 0
            {
                return Err(Issue::Interrupted);
            }
            if size == 0 {
                return Ok(None);
            }
            let mut chunk = [0; 8192];
            let n = chunk.len().min(size as usize);
            pipe.read_exact(&mut chunk[..n])
                .map_err(|_| Issue::Interrupted)?;
            self.buffer.extend_from_slice(&chunk[..n]);
        }
        let Some(end) = self.buffer.iter().position(|&b| b == b'\n') else {
            if self.buffer.len() > 2048 {
                return Err(Issue::Invalid);
            }
            return Ok(None);
        };
        if end > 2048 {
            return Err(Issue::Invalid);
        }
        let mut bytes = self.buffer.drain(..=end).collect::<Vec<_>>();
        bytes.pop();
        let line = String::from_utf8(bytes).map_err(|_| Issue::Invalid)?;
        if line == "error model" {
            return Err(Issue::Provider);
        }
        if line.starts_with("error ") {
            return Err(classify(&line));
        }
        Ok(Some(line))
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        // Discard the unsent tail instead of draining the capture queue.
        self.stopped
            .store(true, std::sync::atomic::Ordering::Release);
        self.tx.take();
        self.link.stop();
    }
}

fn classify(line: &str) -> Issue {
    match line {
        "error unavailable" => Issue::Unavailable,
        "error network" => Issue::Network,
        "error timeout" => Issue::Timeout,
        "error interrupted" => Issue::Interrupted,
        "error cancelled" => Issue::Cancelled,
        "error aborted" => Issue::Aborted,
        "error pairing" | "error scope" | "error rejected" | "error denied" | "error handshake"
        | "error target" | "error consult" | "error model" | "error busy" => Issue::Rejected,
        _ => Issue::Invalid,
    }
}

/// Authenticate the already-paired device. Never issue an agent turn.
pub fn verify_link(allow: &dyn Fn() -> bool) -> Result<(), Issue> {
    let line = exchange(None, allow, &|| false)?;
    if line.strip_prefix("ready ").is_some_and(public_id) {
        Ok(())
    } else {
        Err(classify(&line))
    }
}

pub fn ask(
    question: &str,
    allow: &dyn Fn() -> bool,
    stop: &dyn Fn() -> bool,
) -> Result<String, Issue> {
    let line = exchange(Some(question), allow, stop)?;
    line.strip_prefix("ok ")
        .map(str::to_owned)
        .ok_or_else(|| classify(&line))
}

fn public_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit())
}
fn status(line: &str) -> &'static str {
    // Never relay an unexpected diagnostic, chat answer, or credential.
    match line {
        "error network" => "network",
        "error pairing" => "pairing",
        "error scope" => "scope",
        "error rejected" => "rejected",
        "error timeout" => "timeout",
        "error unavailable" => "unavailable",
        "error interrupted" => "interrupted",
        "error denied" => "denied",
        "error target" => "target",
        "error handshake" => "handshake",
        "error consult" => "consult",
        "error model" => "model",
        "error busy" => "busy",
        _ => "invalid",
    }
}
fn input() -> Option<String> {
    let mut line = String::new();
    io::stdin().lock().take(2050).read_line(&mut line).ok()?;
    line.strip_suffix('\n')?
        .strip_suffix('\r')
        .or_else(|| line.strip_suffix('\n'))
        .map(str::to_owned)
}

fn pair() -> Option<String> {
    let (_parents, file) = path(true)?;
    if file.try_exists().ok()? {
        return Some("exists".into());
    }
    let url = input()?;
    let code = Device(input()?.into_bytes());
    if !url.starts_with("wss://") || url.len() > 180 || !encoded(&code.0) || !desktop::allowed() {
        return None;
    }
    let mut link = Link::start()?;
    link.write(b"pair")?;
    link.write(url.as_bytes())?;
    if !desktop::allowed() {
        return None;
    }
    link.write(&code.0)?;
    drop(code);
    let mut line = link.line(&desktop::allowed, 18).ok()?;
    if let Some(pending) = line.strip_prefix("pending ") {
        let (id, request) = pending.split_once(' ')?;
        if !public_id(id)
            || request.len() != 36
            || !request.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        {
            return None;
        }
        writeln!(io::stdout(), "pending {id} {request}").ok()?;
        io::stdout().flush().ok()?;
        if input()? != "approved" || !desktop::allowed() {
            return None;
        }
        link.write(b"approved")?;
        line = link.line(&desktop::allowed, 18).ok()?;
    }
    let Some(paired) = line.strip_prefix("paired ") else {
        return Some(status(&line).to_owned());
    };
    let (id, data) = paired.split_once(' ')?;
    if !public_id(id) || save_new(&file, data.as_bytes()).is_none() {
        return Some("storage".into());
    }
    Some(format!("linked {id}"))
}

fn cli(flag: &str) -> Option<String> {
    if !desktop::allowed() {
        return Some("excluded".into());
    }
    match flag {
        "--neo-status" => {
            if !runtime_present() {
                return Some("unavailable".into());
            }
            Some(if linked() { "present" } else { "absent" }.into())
        }
        "--neo-pair" => pair(),
        "--neo-turn-check" => {
            if input()? != "two-test-questions" {
                return None;
            }
            let guid = unsafe { windows::Win32::System::Com::CoCreateGuid() }.ok()?;
            let dialog = format!("{guid:?}").to_ascii_lowercase();
            for (i, prompt) in [
                "Para esta prueba, recuerda la palabra cobre. Responde solo con esa palabra.",
                "¿Cuál era la palabra de prueba de este diálogo? Responde solo con la palabra.",
            ]
            .into_iter()
            .enumerate()
            {
                let result = turn(&dialog, prompt, &desktop::allowed);
                match result {
                    Ok(text)
                        if text
                            .trim_matches(|c: char| !c.is_alphabetic())
                            .eq_ignore_ascii_case("cobre") => {}
                    Ok(_) => return Some(format!("unexpected-answer-{}", i + 1)),
                    Err(e) => return Some(format!("turn-{}-{e:?}", i + 1)),
                }
            }
            Some("verified".into())
        }
        "--neo-live-check" => {
            if input()? != "one-silent-frame" {
                return None;
            }
            // The helper cannot access the microphone. Send 20 ms of zeros,
            // require the relay's append and close acknowledgments.
            let result = connect_live(true, &desktop::allowed)
                .and_then(|mut link| link.line(&desktop::allowed, 28));
            Some(match result {
                Ok(line) if line == "verified" => line,
                Ok(line) => status(&line).into(),
                Err(Issue::Unpaired) => "absent".into(),
                Err(Issue::Timeout) => "timeout".into(),
                _ => "unavailable".into(),
            })
        }
        "--neo-check" | "--neo-probe" => {
            let probe = flag == "--neo-probe";
            if input()?
                != (if probe {
                    "one-test-question"
                } else {
                    "verify-only"
                })
            {
                return None;
            }
            let result = exchange(probe.then_some(PROBE), &desktop::allowed, &|| false);
            let line = match result {
                Ok(line) => line,
                Err(Issue::Unpaired) => return Some("absent".into()),
                Err(Issue::Unavailable) => return Some("unavailable".into()),
                Err(Issue::Timeout) => return Some("timeout".into()),
                Err(Issue::Interrupted) => return Some("interrupted".into()),
                _ => return None,
            };
            if !probe && line.strip_prefix("ready ").is_some_and(public_id) {
                return Some(line);
            }
            if probe && let Some(text) = line.strip_prefix("ok ") {
                let exact = text
                    .trim_matches(|c: char| !c.is_alphabetic())
                    .eq_ignore_ascii_case("Prueba correcta");
                return Some(
                    if exact {
                        "verified"
                    } else {
                        "unexpected-answer"
                    }
                    .into(),
                );
            }
            Some(status(&line).into())
        }
        _ => None,
    }
}

pub fn command(flag: &str) -> i32 {
    let result = cli(flag).unwrap_or_else(|| "failed".into());
    let ok = matches!(result.as_str(), "present" | "absent" | "verified")
        || result.starts_with("linked ")
        || result.starts_with("ready ");
    if writeln!(io::stdout(), "{result}").is_err() {
        return 2;
    }
    if ok { 0 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dpapi_envelope_reopens_under_this_account_and_refuses_overwrite() {
        let dir = std::env::temp_dir().join(format!("lp-neo-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join(NAME);
        let dummy = b"disposable-noncredential";
        assert!(save_new(&file, dummy).is_some());
        assert!(save_new(&file, b"other-test-account").is_none());
        assert!(load_at(&file).is_some_and(|v| v.0 == dummy));
        let stored = fs::read(&file).unwrap();
        assert!(!stored.windows(dummy.len()).any(|s| s == dummy));
        assert!(dpapi(&stored[..stored.len() / 2], false).is_none());
        fs::write(file.with_file_name("neo.dat:other"), b"unrelated").unwrap();
        assert!(envelope(&file).is_none());
        assert!(load_at(&file).is_none());
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn cancellation_blocks_each_later_line_and_check_never_receives_text() {
        use std::cell::Cell;
        for question in [None, Some("only after confirmation")] {
            let expected = if question.is_some() { 3 } else { 2 };
            for allowed in 0..=expected {
                let sent = Cell::new(0);
                let mut lines = Vec::new();
                let result = request(
                    question,
                    Device(b"test only".to_vec()),
                    &|| sent.get() < allowed,
                    |line| {
                        lines.push(line.to_vec());
                        sent.set(sent.get() + 1);
                        Some(())
                    },
                );
                assert_eq!(sent.get(), allowed);
                if allowed == expected {
                    assert_eq!(result, Ok(()));
                } else {
                    assert_eq!(result, Err(Issue::Cancelled));
                }
                if question.is_none() {
                    assert!(lines.iter().all(|l| l == b"check" || l == b"test only"));
                } else if allowed < 3 {
                    assert!(!lines.iter().any(|l| l == b"only after confirmation"));
                }
            }
        }
        assert_eq!(
            request(Some("not delivered"), Device(vec![1]), &|| true, |_| None),
            Err(Issue::Unavailable)
        );
    }

    #[test]
    fn the_optional_node_worker_fails_closed_before_opening_a_socket() {
        if !launch::known_folder(Folder::Programs)
            .unwrap()
            .join("nodejs/node.exe")
            .exists()
        {
            return;
        }
        let mut link = Link::start().unwrap();
        link.write(b"check").unwrap();
        link.write(b"disposable-test-identity").unwrap();
        assert!(matches!(link.line(&|| true, 6), Ok(msg) if msg == "error invalid"));
    }
    #[test]
    fn cancellation_and_invalid_text_stop_before_lookup_and_never_echo_diagnostics() {
        assert_eq!(ask("hello", &|| false, &|| false), Err(Issue::Cancelled));
        assert_eq!(ask("hello", &|| true, &|| true), Err(Issue::Cancelled));
        assert_eq!(
            ask("unsafe\nreview", &|| true, &|| false),
            Err(Issue::Invalid)
        );
        assert_eq!(status("error Token or reply"), "invalid");
        assert_eq!(status("ok Some text"), "invalid");
    }
}
