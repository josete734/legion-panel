//! Application icons for an explicitly selected alternative desktop. The
//! receiver has its own queue so a stalled UI cannot hold the tray class
//! during recovery. No sender-supplied path or label is used. Activation
//! requires a separate user action on a freshly verified registration.
use crate::{
    area::Listing,
    desktop,
    rescue::{
        Desktop,
        windows::{self as rescue, Guardian, TrayStop},
    },
    shell_policy::{self, Policy},
    tray_host::{Book, Notification, Owner},
    tray_image, tray_wire,
};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, WAIT_FAILED},
        System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW},
        UI::WindowsAndMessaging::*,
    },
    core::{PCWSTR, w},
};

const CLASS: PCWSTR = w!("Shell_TrayWnd");
type Shared = Arc<Mutex<Book>>;
thread_local! {
    static INBOX: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

/// Only a real package selection and two independently absent Explorer
/// surfaces qualify. Never run just because Explorer is restarting.
fn eligible(policy: Policy, desktop: Desktop, guardian: bool, active: bool) -> bool {
    policy == Policy::Package && desktop == Desktop::Absent && guardian && active
}

fn allowed(guardian: &Guardian) -> bool {
    let policy = shell_policy::configuration();
    policy == Policy::Package
        && shell_policy::system_build().is_some()
        && eligible(
            policy,
            rescue::inspect(),
            guardian.alive(),
            rescue::recovery_permitted(),
        )
}

fn exclusive(host: HWND) -> bool {
    let mut pid = 0;
    // SAFETY: immutable queries. A second tray or a shell window ends ownership.
    unsafe {
        !host.is_null()
            && GetShellWindow().is_null()
            && FindWindowW(CLASS, null()) == host
            && FindWindowExW(null_mut(), host, CLASS, null()).is_null()
            && GetWindowThreadProcessId(host, &mut pid) != 0
            && pid == std::process::id()
    }
}

fn member(target: HWND) -> bool {
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
        // SAFETY: EnumWindows runs synchronously on the current thread.
        let (target, found) = unsafe { &mut *(data as *mut (HWND, bool)) };
        *found |= hwnd == *target;
        1
    }
    let mut pair = (target, false);
    if unsafe { EnumWindows(Some(visit), (&raw mut pair) as LPARAM) } == 0 {
        return false;
    }
    if pair.1 {
        return true;
    }
    // EnumWindows excludes message-only clients. Search the current
    // desktop's HWND_MESSAGE children directly. A child of a regular
    // window or an unknown desktop must not pass this check.
    let mut previous = null_mut();
    for _ in 0..1024 {
        let next = unsafe { FindWindowExW(HWND_MESSAGE, previous, null(), null()) };
        if next.is_null() || next == previous {
            return false;
        }
        if next == target {
            return true;
        }
        previous = next;
    }
    false
}

fn owner(hwnd: HWND) -> Option<Owner> {
    let mut pid = 0;
    let mut check = 0;
    // A client handle is only a hint, never permission to call into the
    // client. Check the process lifetime as well as the window and thread.
    let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if tid == 0 || pid == 0 || pid == std::process::id() || !member(hwnd) {
        return None;
    }
    let started = desktop::process_start(pid)?;
    desktop::session_executable(pid)?;
    (unsafe { GetWindowThreadProcessId(hwnd, &mut check) } == tid && pid == check).then_some(
        Owner {
            pid,
            tid,
            hwnd: hwnd as u32,
            started,
        },
    )
}

fn valid(saved: Owner) -> bool {
    owner(saved.hwnd as i32 as isize as HWND) == Some(saved)
}

/// Reject posted messages and same-thread calls before touching either
/// pointer. USER32 marshals these two buffers for a synchronous transfer.
unsafe fn receive(
    from: HWND,
    data: LPARAM,
    book: &Shared,
    identify: impl FnOnce(HWND) -> Option<Owner>,
) -> bool {
    if data == 0 || from.is_null() || unsafe { InSendMessageEx(null()) } & ISMEX_SEND == 0 {
        return false;
    }
    let Some(sender) = identify(from) else {
        return false;
    };
    // SAFETY: WM_COPYDATA's buffers are read-only and live only for this call.
    let data = unsafe { (data as *const COPYDATASTRUCT).read_unaligned() };
    if data.dwData != 1 || data.cbData as usize != tray_wire::MAX_PACKET || data.lpData.is_null() {
        return false;
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), tray_wire::MAX_PACKET) };
    let Ok(mut entries) = book.try_lock() else {
        return false;
    };
    entries.receive(sender, data.dwData, bytes, |icon| {
        tray_image::rasterize(icon as i32 as isize)
    })
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg != WM_COPYDATA {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    if !exclusive(hwnd) || !rescue::recovery_permitted() {
        return 0;
    }
    INBOX.with(|slot| {
        let Ok(current) = slot.try_borrow() else {
            return 0;
        };
        let Some(book) = current.as_ref() else {
            return 0;
        };
        // SAFETY: called directly by USER32 for WM_COPYDATA.
        isize::from(unsafe { receive(wp as HWND, lp, book, owner) })
    })
}

pub struct Host {
    reader: Reader,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

#[derive(Clone)]
pub struct Reader {
    handle: isize,
    book: Shared,
}

impl Reader {
    pub fn read(&self, permit: &dyn Fn() -> bool) -> Listing {
        if !permit() || !exclusive(self.handle as HWND) {
            return Listing::Unavailable;
        }
        let Ok(entries) = self.book.lock().map(|b| b.clone()) else {
            return Listing::Unavailable;
        };
        let icons = entries.notifications(|source| {
            if !permit() || !valid(source) {
                return None;
            }
            desktop::session_executable(source.pid)
        });
        if !permit() || !exclusive(self.handle as HWND) {
            return Listing::Unavailable;
        }
        Listing::Native(icons, entries.unshown())
    }

    pub fn current(&self, icon: &Notification) -> bool {
        let source = icon.owner();
        exclusive(self.handle as HWND)
            && valid(source)
            && desktop::session_executable(source.pid).is_some_and(|exe| icon.from_executable(&exe))
            && self.book.try_lock().is_ok_and(|b| b.contains(icon))
            && exclusive(self.handle as HWND)
    }

    pub fn activate(
        &self,
        icon: &Notification,
        menu: bool,
        pos: (i32, i32),
        permitted: impl Fn() -> bool,
    ) -> bool {
        if !permitted() || !self.current(icon) {
            return false;
        }
        let Some((code, wp, lp)) = self
            .book
            .try_lock()
            .ok()
            .and_then(|b| b.event(icon, menu, pos))
        else {
            return false;
        };
        let target = icon.owner();
        if !permitted() || !self.current(icon) {
            return false;
        }
        // No callback on receipt, no synchronous blocking of the foreground
        // thread, no pointer arguments and no change to the message filter.
        unsafe { PostMessageW(target.hwnd as i32 as isize as HWND, code, wp, lp) != 0 }
    }

    pub fn take_alert(&self) -> Option<String> {
        let sender = self.book.try_lock().ok()?.take_alert()?;
        if !valid(sender) || !exclusive(self.handle as HWND) {
            return None;
        }
        let exe = desktop::session_executable(sender.pid)?;
        crate::tray_host::display_name(&exe)
    }
}

impl Host {
    pub fn start(guardian: &Guardian, panel: isize) -> Option<Self> {
        if !allowed(guardian) {
            return None;
        }
        let parent = guardian.pid();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&stop);
        let (ready, receive) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("tray".into())
            .spawn(move || {
                let Some(guardian) = Guardian::attach(parent) else {
                    return;
                };
                let Some(release) = TrayStop::listen(parent) else {
                    return;
                };
                if !allowed(&guardian) || cancel.load(Ordering::Acquire) {
                    return;
                }
                // The thread owns this one unshown window for its entire life.
                let module = unsafe { GetModuleHandleW(null()) };
                let class = WNDCLASSW {
                    hInstance: module,
                    lpfnWndProc: Some(procedure),
                    lpszClassName: CLASS,
                    ..Default::default()
                };
                if module.is_null() || unsafe { RegisterClassW(&class) } == 0 {
                    return;
                }
                if allowed(&guardian) && release.running() && !cancel.load(Ordering::Acquire) {
                    let hwnd = unsafe {
                        CreateWindowExW(
                            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                            CLASS,
                            null(),
                            WS_POPUP,
                            0,
                            0,
                            1,
                            1,
                            null_mut(),
                            null_mut(),
                            module,
                            null(),
                        )
                    };
                    if !hwnd.is_null() {
                        let book = Arc::new(Mutex::new(Book::default()));
                        INBOX.with(|slot| *slot.borrow_mut() = Some(Arc::clone(&book)));
                        if exclusive(hwnd)
                            && release.running()
                            && guardian.alive()
                            && rescue::recovery_permitted()
                            && shell_policy::configuration() == Policy::Package
                            && !cancel.load(Ordering::Acquire)
                            && ready
                                .send(Reader {
                                    handle: hwnd as isize,
                                    book: Arc::clone(&book),
                                })
                                .is_ok()
                        {
                            pump(hwnd, panel, &guardian, &book, &cancel, &release);
                        }
                        INBOX.with(|slot| slot.borrow_mut().take());
                        // Only this thread can destroy the receiver. WM_CLOSE may
                        // already have done so during the supervisor's rescue.
                        if unsafe { IsWindow(hwnd) } != 0 {
                            unsafe {
                                DestroyWindow(hwnd);
                            }
                        }
                    }
                }
                unsafe {
                    UnregisterClassW(CLASS, module);
                }
            })
            .ok()?;
        let Ok(reader) = receive.recv_timeout(Duration::from_secs(2)) else {
            stop.store(true, Ordering::Release);
            let _ = worker.join();
            return None;
        };
        Some(Self {
            reader,
            stop,
            worker: Some(worker),
        })
    }

    pub fn reader(&self) -> Option<Reader> {
        exclusive(self.reader.handle as HWND).then(|| self.reader.clone())
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn pump(
    hwnd: HWND,
    panel: isize,
    guardian: &Guardian,
    book: &Shared,
    stop: &AtomicBool,
    release: &TrayStop,
) {
    // The documented shell-restart notification is sent only after the
    // selected replacement has acquired an otherwise empty tray.
    let created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if created != 0 && exclusive(hwnd) && !stop.load(Ordering::Acquire) && release.running() {
        unsafe {
            PostMessageW(HWND_BROADCAST, created, 0, 0);
        }
    }
    let mut verify = Instant::now() + Duration::from_secs(2);
    let mut healthy = Instant::now();
    while !stop.load(Ordering::Acquire) && release.running() && guardian.alive() && exclusive(hwnd)
    {
        if Instant::now() >= verify {
            if !desktop::allowed() || shell_policy::configuration() != Policy::Package {
                break;
            }
            if rescue::responsive(panel) {
                healthy = Instant::now();
            } else if healthy.elapsed() >= Duration::from_secs(9) {
                break;
            }
            if let Ok(mut entries) = book.try_lock() {
                entries.prune(valid);
            }
            verify = Instant::now() + Duration::from_secs(2);
        }
        // SAFETY: no borrowed handles, only this thread's message queue.
        unsafe {
            if MsgWaitForMultipleObjectsEx(0, null(), 250, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
                == WAIT_FAILED
            {
                break;
            }
            for _ in 0..64 {
                let mut msg = MSG::default();
                if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                if msg.message == WM_QUIT {
                    return;
                }
                DispatchMessageW(&msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_selected_package_with_a_guardian_and_no_shell_qualifies() {
        for p in [Policy::Default, Policy::Other, Policy::Package] {
            for d in [Desktop::Ready, Desktop::Absent, Desktop::Partial] {
                assert_eq!(
                    eligible(p, d, true, true),
                    p == Policy::Package && d == Desktop::Absent
                );
                assert!(!eligible(p, d, false, true));
                assert!(!eligible(p, d, true, false));
            }
        }
    }
}

#[cfg(test)]
#[path = "tray_integration.rs"]
mod integration;
