//! Application icons and friendly names, fetched on one worker thread so that a
//! slow shell extension or a hung window never blocks the UI. Memory only. What
//! Start lists is read on another one.

use legion_panel::canvas::Image;

const SIZE: usize = 256;
const LIMIT: usize = 2048;

fn sane(w: usize, h: usize) -> bool {
    (1..=LIMIT).contains(&w) && (1..=LIMIT).contains(&h)
}

/// `mask` is the AND mask of an icon, whose colour bitmap is stored straight.
/// Shell bitmaps do not document their format, so it is detected.
fn premultiply(px: &mut [u32], mask: Option<&[u32]>) {
    if px.iter().all(|p| p >> 24 == 0) {
        match mask {
            Some(mask) => {
                for (p, m) in px.iter_mut().zip(mask) {
                    *p = if m & 0x00ff_ffff == 0 {
                        *p | 0xff00_0000
                    } else {
                        0
                    };
                }
            }
            // All zeros is a picture that never came, not a black one.
            None if px.iter().all(|&p| p == 0) => {}
            None => px.iter_mut().for_each(|p| *p |= 0xff00_0000),
        }
        return;
    }
    let straight = mask.is_some()
        || px.iter().any(|p| {
            let [b, g, r, a] = p.to_le_bytes();
            r.max(g).max(b) > a
        });
    if straight {
        for p in px {
            let [b, g, r, a] = p.to_le_bytes();
            let mul = |c: u8| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
            *p = u32::from_le_bytes([mul(b), mul(g), mul(r), a]);
        }
    }
}

/// Crops transparent padding and caps the size. `None` if nothing is visible.
fn fit(image: Image) -> Option<Image> {
    let Image { w, h, ref px } = image;
    if !sane(w, h) || px.len() != w * h {
        return None;
    }
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (i, _) in px.iter().enumerate().filter(|(_, p)| *p >> 24 > 12) {
        let (x, y) = (i % w, i / w);
        (left, top) = (left.min(x), top.min(y));
        (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
    }
    if right == 0 {
        return None;
    }
    let side = (right - left).max(bottom - top);
    let image = if side * 100 < w.max(h) * 92 {
        // Source coordinate of the square's first column or row; may be negative.
        let x0 = left as isize - ((side - (right - left)) / 2) as isize;
        let y0 = top as isize - ((side - (bottom - top)) / 2) as isize;
        let at = |i: usize| {
            let x = usize::try_from(x0 + (i % side) as isize).ok()?;
            let y = usize::try_from(y0 + (i / side) as isize).ok()?;
            (x < w && y < h).then(|| px[y * w + x])
        };
        Image {
            w: side,
            h: side,
            px: (0..side * side).map(|i| at(i).unwrap_or(0)).collect(),
        }
    } else {
        image
    };
    Some(shrink(image))
}

/// Box filter; averaging is correct because the pixels are premultiplied.
fn shrink(image: Image) -> Image {
    let long = image.w.max(image.h);
    if long <= SIZE {
        return image;
    }
    let (w, h) = (
        (image.w * SIZE / long).max(1),
        (image.h * SIZE / long).max(1),
    );
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut n) = ([0u32; 4], 0);
            for sy in y * image.h / h..(y + 1) * image.h / h {
                for sx in x * image.w / w..(x + 1) * image.w / w {
                    let c = image.px[sy * image.w + sx].to_le_bytes();
                    for (s, c) in sum.iter_mut().zip(c) {
                        *s += u32::from(c);
                    }
                    n += 1;
                }
            }
            px.push(u32::from_le_bytes(sum.map(|s| ((s + n / 2) / n) as u8)));
        }
    }
    Image { w, h, px }
}

#[cfg(windows)]
pub use os::{Icons, Source, applications, process_path};

#[cfg(windows)]
mod os {
    use super::{Image, fit, premultiply, sane};
    use legion_panel::{
        desktop::{self, Window},
        launch::{self, App, Installed},
    };
    use std::{
        collections::{HashMap, HashSet},
        ptr::null_mut,
        rc::Rc,
        sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            Foundation::{HWND as ComHwnd, SIZE},
            Storage::EnhancedStorage::{
                PKEY_AppUserModel_ID, PKEY_Link_Arguments, PKEY_Link_TargetParsingPath,
            },
            System::Com::{
                COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx,
                StructuredStorage::PropVariantToStringAlloc,
            },
            UI::Shell::{
                BHID_EnumItems, IEnumShellItems, IShellItem, IShellItem2, IShellItemImageFactory,
                PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
                SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
                SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
            },
        },
        core::{Interface, PCWSTR, PWSTR},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HWND},
        Graphics::Gdi::{
            BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
            GetObjectW, HBITMAP, ReleaseDC,
        },
        Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, GetFileVersionInfoSizeW,
            GetFileVersionInfoW, VerQueryValueW,
        },
        System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
        UI::Shell::{
            SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
        },
        UI::WindowsAndMessaging::{
            DestroyIcon, DispatchMessageW, GCLP_HICON, GetClassLongPtrW, GetIconInfo,
            GetWindowThreadProcessId, HICON, ICON_BIG, ICON_SMALL2, ICONINFO, MSG, PM_REMOVE,
            PeekMessageW, PostMessageW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW,
            WM_GETICON,
        },
    };

    const APPS: &str = r"shell:AppsFolder\";

    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub enum Source {
        Running,
        Signals,
        Task {
            hwnd: isize,
            pid: u32,
        },
        /// Absolute exe or folder path, or `shell:AppsFolder\<AUMID>`.
        Item(String),
        FileType(&'static str),
        Window {
            hwnd: isize,
            pid: u32,
        },
    }

    pub struct Found {
        pub name: Option<String>,
        pub icon: Option<Rc<Image>>,
    }

    enum Reply {
        Running(Vec<Window>),
        Signals(legion_panel::tray::Signals),
        New(Source, Option<String>, Option<Image>),
        /// Same result as an item already sent, so the pixels are shared.
        Same(Source, String),
    }

    /// Name and "has an icon" of each item the UI already holds.
    type Known = HashMap<String, (Option<String>, bool)>;

    pub struct Icons {
        pub signals: legion_panel::tray::Signals,
        running: Option<Vec<Window>>,
        hwnd: isize,
        message: u32,
        worker: Option<(Sender<Source>, Receiver<Reply>)>,
        pending: HashSet<Source>,
        found: HashMap<Source, Found>,
    }

    impl Icons {
        pub fn new(hwnd: HWND, message: u32) -> Self {
            Self {
                running: None,
                signals: Default::default(),
                hwnd: hwnd as isize,
                message,
                worker: None,
                pending: HashSet::new(),
                found: HashMap::new(),
            }
        }

        pub fn ask(&mut self, source: &Source) {
            if self.found.contains_key(source) || self.pending.contains(source) {
                return;
            }
            if self.worker.is_none() {
                self.worker = self.start();
            }
            if let Some((requests, _)) = &self.worker {
                if requests.send(source.clone()).is_ok() {
                    self.pending.insert(source.clone());
                } else {
                    // A failed COM startup must not strand every later icon.
                    self.disconnect();
                }
            }
        }

        fn start(&self) -> Option<(Sender<Source>, Receiver<Reply>)> {
            let (requests, inbox) = mpsc::channel();
            let (outbox, replies) = mpsc::channel();
            let known = self
                .found
                .iter()
                .filter_map(|(source, f)| match source {
                    Source::Item(key) => Some((key.clone(), (f.name.clone(), f.icon.is_some()))),
                    Source::Window { .. }
                    | Source::FileType(_)
                    | Source::Running
                    | Source::Signals
                    | Source::Task { .. } => None,
                })
                .collect();
            let (hwnd, message) = (self.hwnd, self.message);
            // Never joined: it ends when its channels are dropped.
            std::thread::Builder::new()
                .name("icons".into())
                .spawn(move || {
                    work(inbox, known, |reply| {
                        let sent = outbox.send(reply).is_ok();
                        if sent {
                            // SAFETY: posting passes no pointers; a stale handle only fails.
                            unsafe { PostMessageW(hwnd as HWND, message, 0, 0) };
                        }
                        sent
                    })
                })
                .ok()?;
            Some((requests, replies))
        }

        /// True if there is something new.
        pub fn poll(&mut self) -> bool {
            self.settle(Duration::ZERO)
        }

        /// Gives the worker a moment to answer everything.
        pub fn settle(&mut self, limit: Duration) -> bool {
            let end = Instant::now() + limit;
            let mut new = false;
            while let Some((_, replies)) = &self.worker {
                let left = end.saturating_duration_since(Instant::now());
                let wait = if self.pending.is_empty() {
                    Duration::ZERO
                } else {
                    left
                };
                let reply = match replies.recv_timeout(wait) {
                    Ok(reply) => reply,
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => {
                        self.disconnect();
                        break;
                    }
                };
                let (source, found) = match reply {
                    Reply::Signals(signals) => {
                        self.pending.remove(&Source::Signals);
                        self.signals = signals;
                        continue;
                    }
                    Reply::Running(tasks) => {
                        self.pending.remove(&Source::Running);
                        self.running = Some(tasks);
                        continue;
                    }
                    Reply::New(source, name, icon) => {
                        let icon = icon.map(Rc::new);
                        (source, Found { name, icon })
                    }
                    Reply::Same(source, key) => {
                        let Some(item) = self.found.get(&Source::Item(key)) else {
                            self.pending.remove(&source);
                            continue;
                        };
                        let found = Found {
                            name: item.name.clone(),
                            icon: item.icon.clone(),
                        };
                        (source, found)
                    }
                };
                self.pending.remove(&source);
                self.found.insert(source, found);
                new = true;
            }
            new
        }

        pub fn get(&self, source: &Source) -> Option<&Found> {
            self.found.get(source)
        }

        pub fn take_running(&mut self) -> Option<Vec<Window>> {
            self.running.take()
        }

        pub fn keep_tasks(&mut self, current: &[Window]) {
            self.found.retain(|source, _| match source {
                Source::Task { hwnd, pid } => {
                    current.iter().any(|w| w.hwnd == *hwnd && w.pid == *pid)
                }
                _ => true,
            });
        }

        fn disconnect(&mut self) {
            self.worker = None;
            self.pending.clear();
        }

        /// The worker remembers cache keys, so discard that generation too.
        /// Leave window and task images intact. Pins may use either source.
        pub fn compact(&mut self, sources: &[[Option<Source>; 2]], favorites: &[usize]) -> usize {
            self.poll();
            self.disconnect();
            let pinned: HashSet<_> = favorites
                .iter()
                .filter_map(|&i| sources.get(i))
                .flatten()
                .flatten()
                .collect();
            let mut removed = 0;
            self.found.retain(|source, found| {
                let keep = match source {
                    Source::Item(_) => pinned.contains(source),
                    Source::FileType(_) => false,
                    _ => true,
                };
                removed += usize::from(!keep && found.icon.is_some());
                keep
            });
            self.pending.shrink_to_fit();
            self.found.shrink_to_fit();
            removed
        }

        /// The queue and late results of the worker die with its channels, a stuck
        /// one is left behind, and no idle COM apartment outlives the panel. What
        /// the bar shows stays, so that it comes back whole.
        pub fn retire(&mut self) {
            self.poll();
            self.disconnect();
            self.found.retain(|source, found| match source {
                // A missing image may become available on the next open.
                Source::Task { .. } | Source::Item(_) => found.icon.is_some(),
                _ => false,
            });
        }

        pub fn forget_windows(&mut self) {
            self.retire();
            self.running = None;
            self.signals = Default::default();
            self.keep_tasks(&[]);
        }
    }

    fn work(requests: Receiver<Source>, mut known: Known, send: impl Fn(Reply) -> bool) {
        // SAFETY: first COM call of this thread, balanced below.
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
            return;
        }
        loop {
            pump();
            let source = match requests.recv_timeout(Duration::from_millis(50)) {
                Ok(source) => source,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            let sent = match &source {
                Source::Signals => {
                    let signals = if legion_panel::rescue::windows::permitted() {
                        legion_panel::tray::Signals {
                            link: legion_panel::network::read(),
                            sound: legion_panel::audio::read(),
                        }
                    } else {
                        Default::default()
                    };
                    send(Reply::Signals(signals))
                }
                Source::Running => send(Reply::Running(desktop::running())),
                &Source::Task { hwnd, pid } => {
                    // No titles, app paths or shell extensions for the live bar.
                    let handle = hwnd as HWND;
                    let owned = || {
                        let mut owner = 0;
                        unsafe { GetWindowThreadProcessId(handle, &mut owner) != 0 && owner == pid }
                    };
                    let icon = if owned() && legion_panel::rescue::windows::permitted() {
                        window_icon(handle).filter(|_| owned())
                    } else {
                        None
                    };
                    send(Reply::New(source.clone(), None, icon))
                }
                Source::FileType(kind) => {
                    send(Reply::New(source.clone(), None, file_type_icon(kind)))
                }
                Source::Item(key) => {
                    lookup(key, &mut known, &send) && send(Reply::Same(source.clone(), key.clone()))
                }
                &Source::Window { hwnd, pid } => {
                    window(source.clone(), hwnd as HWND, pid, &mut known, &send)
                }
            };
            if !sent {
                break;
            }
        }
        // SAFETY: balances the successful initialisation; all COM objects are gone.
        unsafe { CoUninitialize() };
    }

    #[test]
    fn compact_discards_browsed_images_and_stale_replies_but_keeps_live_and_pinned_images() {
        let mut icons = Icons::new(null_mut(), 0);
        let (send, receive) = mpsc::channel();
        let (write, read) = mpsc::channel();
        icons.worker = Some((send, read));
        let make = || Found {
            name: None,
            icon: Some(Rc::new(Image::new(128, 128, 0xffaa_bbcc))),
        };
        let sources: Vec<_> = (0..100)
            .map(|i| [Some(Source::Item(format!("app-{i}"))), None])
            .collect();
        let mut weak = Vec::new();
        for id in sources.iter().flatten().flatten() {
            let item = make();
            weak.push(Rc::downgrade(item.icon.as_ref().unwrap()));
            icons.found.insert(id.clone(), item);
        }
        let task = Source::Task { hwnd: 2, pid: 3 };
        let visible = Source::Window { hwnd: 4, pid: 5 };
        for id in [task.clone(), visible.clone(), Source::FileType("pdf")] {
            icons.found.insert(id, make());
        }
        icons.pending.insert(Source::Signals);
        assert_eq!(icons.compact(&sources, &[0, 99, usize::MAX]), 99);
        assert!(icons.pending.is_empty() && icons.worker.is_none());
        assert_eq!(weak.iter().filter(|w| w.upgrade().is_some()).count(), 2);
        assert!(weak[0].upgrade().is_some() && weak[99].upgrade().is_some());
        assert!(icons.get(&task).is_some() && icons.get(&visible).is_some());
        assert!(write.send(Reply::Running(vec![])).is_err());
        assert!(receive.recv().is_err());
        assert_eq!(icons.compact(&sources, &[0, 99]), 0);
    }

    #[test]
    fn a_dead_worker_does_not_leave_images_pending_forever() {
        let mut icons = Icons::new(null_mut(), 0);
        let (send, receive) = mpsc::channel();
        let (write, read) = mpsc::channel();
        icons.worker = Some((send, read));
        icons.ask(&Source::Signals);
        assert!(icons.pending.contains(&Source::Signals));
        drop((receive, write));
        assert!(!icons.poll());
        assert!(icons.worker.is_none() && icons.pending.is_empty());
    }

    /// COM and shell extensions may create windows on an STA thread; left unpumped
    /// they stall whoever sends to them, broadcasts included.
    fn pump() {
        let mut message = MSG::default();
        // SAFETY: message is a valid output and is dispatched only once filled.
        unsafe {
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
    }

    /// Makes sure the UI has the item. False once nobody is listening.
    fn lookup(key: &str, known: &mut Known, send: &impl Fn(Reply) -> bool) -> bool {
        if known.contains_key(key) {
            return true;
        }
        let (name, icon) = item(key);
        known.insert(key.into(), (name.clone(), icon.is_some()));
        send(Reply::New(Source::Item(key.into()), name, icon))
    }

    fn window(
        source: Source,
        hwnd: HWND,
        pid: u32,
        known: &mut Known,
        send: &impl Fn(Reply) -> bool,
    ) -> bool {
        let owned = || {
            let mut owner = 0;
            // SAFETY: owner is a valid output; stale handles yield zero.
            unsafe { GetWindowThreadProcessId(hwnd, &mut owner) != 0 && owner == pid }
        };
        if !owned() {
            return send(Reply::New(source, None, None));
        }
        let aumid = aumid(hwnd);
        let path = process_path(pid).filter(|_| owned());
        let framed = path.as_deref().is_some_and(|p| {
            p.rsplit('\\')
                .next()
                .is_some_and(|n| n.eq_ignore_ascii_case("ApplicationFrameHost.exe"))
        });
        // Chromium marks installed web apps with "_crx_"; their exe is the browser's.
        let web_app = aumid.as_deref().is_some_and(|id| id.contains("_crx_"));
        let packaged = framed || web_app || aumid.as_deref().is_some_and(|id| id.contains('!'));
        let mut name = None;
        let app = aumid.filter(|_| packaged).map(|id| format!("{APPS}{id}"));
        // The host's or the browser's own icon would be the wrong one.
        let exe = path.filter(|_| !framed && !web_app);
        for key in app.into_iter().chain(exe) {
            if !lookup(&key, known, send) {
                return false;
            }
            let Some((found, has_icon)) = known.get(&key) else {
                continue;
            };
            if *has_icon {
                return send(Reply::Same(source, key));
            }
            name = name.or_else(|| found.clone());
        }
        let icon = window_icon(hwnd).filter(|_| owned());
        send(Reply::New(source, name, icon))
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// Takes ownership of a string allocated by the shell.
    fn take(p: PWSTR) -> Option<String> {
        // SAFETY: p is a NUL-terminated COM allocation, read once and then freed.
        unsafe {
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0.cast()));
            s.filter(|s| !s.is_empty())
        }
    }

    fn open(path: &[u16]) -> Option<IShellItem> {
        assert_eq!(path.last(), Some(&0));
        // SAFETY: path is NUL-terminated and outlives the call.
        unsafe { SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None::<&IBindCtx>) }.ok()
    }

    /// Everything that can be opened, read on a thread of its own because
    /// Windows takes a while. Nothing arrives if Windows does not list it.
    pub fn applications() -> Option<Receiver<Vec<App>>> {
        let (outbox, inbox) = mpsc::channel();
        let read = move || {
            // SAFETY: first COM call of this thread, balanced below.
            if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
                return;
            }
            if let Some(installed) = start_menu() {
                let _ = outbox.send(launch::catalog(installed));
            }
            // SAFETY: balances the successful initialisation; all COM objects are gone.
            unsafe { CoUninitialize() };
        };
        let thread = std::thread::Builder::new().name("applications".into());
        thread.spawn(read).ok().map(|_| inbox)
    }

    fn start_menu() -> Option<Vec<Installed>> {
        let folder = open(&wide("shell:AppsFolder"))?;
        // SAFETY: the folder is alive and the interface matches the handler.
        let items: IEnumShellItems =
            unsafe { folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems) }.ok()?;
        let mut all = Vec::new();
        loop {
            pump();
            let mut slot = [None];
            // SAFETY: one writable slot; the count is optional when asking for one.
            unsafe { items.Next(&mut slot, None) }.ok()?;
            let [Some(item)] = slot else {
                return Some(all);
            };
            all.extend(entry(&item));
        }
    }

    fn entry(item: &IShellItem) -> Option<Installed> {
        // SAFETY: plain values and static keys; take frees every string.
        unsafe {
            let more = item.cast::<IShellItem2>().ok();
            let text = |key| take(more.as_ref()?.GetString(key).ok()?);
            Some(Installed {
                name: take(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)?,
                id: take(item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok()?)?,
                path: text(&PKEY_Link_TargetParsingPath),
                options: text(&PKEY_Link_Arguments),
            })
        }
    }

    fn item(key: &str) -> (Option<String>, Option<Image>) {
        let path = wide(key);
        let Some(item) = open(&path) else {
            return (None, None);
        };
        let exe = !key.starts_with("shell:") && key.to_ascii_lowercase().ends_with(".exe");
        let name = exe.then(|| description(&path)).flatten().or_else(|| {
            // SAFETY: the returned string is owned by us and freed by take.
            take(unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?)
        });
        let icon = item.cast::<IShellItemImageFactory>().ok().and_then(|f| {
            // Some shell providers supply only small icon sizes.
            [256, 64, 32].into_iter().find_map(|side| {
                let size = SIZE { cx: side, cy: side };
                // SAFETY: plain value arguments; the bitmap is ours to delete.
                let bitmap =
                    unsafe { f.GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) }.ok()?;
                let pixels = read(bitmap.0);
                // SAFETY: the bitmap is not selected anywhere and not used again.
                unsafe { DeleteObject(bitmap.0) };
                let mut image = pixels?;
                premultiply(&mut image.px, None);
                fit(image)
            })
        });
        (name, icon)
    }

    /// Raw top-down 32-bit pixels of a bitmap.
    fn read(bitmap: HBITMAP) -> Option<Image> {
        let mut info = BITMAP::default();
        let bytes = size_of::<BITMAP>() as i32;
        // SAFETY: info is writable for exactly the size passed.
        if unsafe { GetObjectW(bitmap, bytes, (&raw mut info).cast()) } == 0 {
            return None;
        }
        let w = usize::try_from(info.bmWidth).ok()?;
        let h = info.bmHeight.unsigned_abs() as usize;
        if !sane(w, h) {
            return None;
        }
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u32; w * h];
        // SAFETY: px holds h rows of w 32-bit pixels, as the header requests;
        // the screen DC is released right after use.
        let lines = unsafe {
            let dc = GetDC(null_mut());
            let lines = GetDIBits(
                dc,
                bitmap,
                0,
                h as u32,
                px.as_mut_ptr().cast(),
                &mut header,
                DIB_RGB_COLORS,
            );
            ReleaseDC(null_mut(), dc);
            lines
        };
        (lines == h as i32).then_some(Image { w, h, px })
    }

    fn file_type_icon(kind: &str) -> Option<Image> {
        let (name, attrs) = if kind == "folder" {
            (wide("Folder"), FILE_ATTRIBUTE_DIRECTORY)
        } else {
            (wide(&format!("File.{kind}")), FILE_ATTRIBUTE_NORMAL)
        };
        let mut info = SHFILEINFOW::default();
        // SAFETY: name is terminated and info is an owned output buffer.
        // USEFILEATTRIBUTES asks for an association, without opening a file.
        let result = unsafe {
            SHGetFileInfoW(
                name.as_ptr(),
                attrs,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
            )
        };
        let handle = info.hIcon;
        if handle.is_null() {
            return None;
        }
        let image = (result != 0).then(|| convert(handle)).flatten();
        // SAFETY: SHGFI_ICON returned an owned copy, and convert only borrows it.
        unsafe {
            DestroyIcon(handle);
        }
        image
    }

    /// The caller retains ownership of the icon.
    fn convert(icon: HICON) -> Option<Image> {
        let mut info = ICONINFO::default();
        // SAFETY: info is a valid output; an invalid handle only fails.
        if unsafe { GetIconInfo(icon, &mut info) } == 0 {
            return None;
        }
        // Monochrome icons have no colour bitmap and are not worth showing.
        let color = (!info.hbmColor.is_null())
            .then(|| read(info.hbmColor))
            .flatten();
        let mask = read(info.hbmMask);
        // SAFETY: GetIconInfo created both copies for us; deleting null only fails.
        unsafe {
            DeleteObject(info.hbmColor);
            DeleteObject(info.hbmMask);
        }
        let (mut color, mask) = (color?, mask?);
        if (color.w, color.h) != (mask.w, mask.h) {
            return None;
        }
        premultiply(&mut color.px, Some(&mask.px));
        fit(color)
    }

    fn window_icon(hwnd: HWND) -> Option<Image> {
        for kind in [ICON_BIG, ICON_SMALL2] {
            let mut icon = 0usize;
            // SAFETY: WM_GETICON carries no pointers, icon is a valid output and
            // the timeout bounds a hung owner.
            let ok = unsafe {
                SendMessageTimeoutW(
                    hwnd,
                    WM_GETICON,
                    kind as usize,
                    0,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    100,
                    &mut icon,
                )
            };
            if ok != 0
                && let Some(image) = convert(icon as HICON)
            {
                return Some(image);
            }
        }
        // SAFETY: reads a class value; a stale handle yields zero.
        convert(unsafe { GetClassLongPtrW(hwnd, GCLP_HICON) } as HICON)
    }

    fn aumid(hwnd: HWND) -> Option<String> {
        // SAFETY: a stale handle only makes these COM calls fail; take frees the string.
        unsafe {
            let store: IPropertyStore = SHGetPropertyStoreForWindow(ComHwnd(hwnd)).ok()?;
            let value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
            take(PropVariantToStringAlloc(&value).ok()?)
        }
    }

    pub fn process_path(pid: u32) -> Option<String> {
        let mut out = vec![0u16; 32768];
        let mut len = out.len() as u32;
        // SAFETY: out holds len UTF-16 units and the process handle is closed here.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let ok =
                QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, out.as_mut_ptr(), &mut len);
            CloseHandle(process);
            if ok == 0 {
                return None;
            }
        }
        String::from_utf16(out.get(..len as usize)?).ok()
    }

    /// `FileDescription` of the first language in the version resource.
    fn description(path: &[u16]) -> Option<String> {
        // SAFETY: path is NUL-terminated.
        let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), null_mut()) };
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        // SAFETY: data is writable for size bytes.
        if unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
            return None;
        }
        let query = |key: &str| {
            let key = wide(key);
            let (mut p, mut len) = (null_mut(), 0u32);
            // SAFETY: data is a version block and key is NUL-terminated.
            let ok =
                unsafe { VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut p, &mut len) };
            (ok != 0 && !p.is_null()).then_some((p.cast::<u8>().cast_const(), len as usize))
        };
        let (p, len) = query(r"\VarFileInfo\Translation")?;
        if len < 4 {
            return None;
        }
        // SAFETY: at least four bytes inside data, possibly unaligned.
        let [lang, page] = unsafe { p.cast::<[u16; 2]>().read_unaligned() };
        let (p, len) = query(&format!(
            r"\StringFileInfo\{lang:04x}{page:04x}\FileDescription"
        ))?;
        // The resource is untrusted: never read past the block, whatever len says.
        let start = (p as usize).checked_sub(data.as_ptr() as usize)?;
        let text = data.get(start..)?;
        let units: Vec<u16> = text
            .as_chunks::<2>()
            .0
            .iter()
            .take(len)
            .map(|&c| u16::from_le_bytes(c))
            .take_while(|&c| c != 0)
            .collect();
        let s = String::from_utf16_lossy(&units).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(side: usize, from: usize, to: usize) -> Image {
        let px = (0..side * side)
            .map(|i| {
                let inside = (from..to).contains(&(i % side)) && (from..to).contains(&(i / side));
                if inside { 0xff10_2030 } else { 0 }
            })
            .collect();
        Image {
            w: side,
            h: side,
            px,
        }
    }

    #[test]
    fn straight_alpha_is_premultiplied_and_premultiplied_is_kept() {
        let mut straight = [0x80ff_8000, 0x8010_1010];
        premultiply(&mut straight, None);
        assert_eq!(straight, [0x8080_4000, 0x8008_0808]);
        let mut pre = [0x8080_4000, 0];
        premultiply(&mut pre, None);
        assert_eq!(pre, [0x8080_4000, 0]);
        // An icon is straight even when no channel proves it.
        let mut icon = [0x8010_1010];
        premultiply(&mut icon, Some(&[0]));
        assert_eq!(icon, [0x8008_0808]);
    }

    #[test]
    fn missing_alpha_uses_the_mask_or_is_opaque() {
        let mut icon = [0x0011_2233, 0x0044_5566];
        premultiply(&mut icon, Some(&[0, 0x00ff_ffff]));
        assert_eq!(icon, [0xff11_2233, 0]);
        let mut bitmap = [0x0011_2233];
        premultiply(&mut bitmap, None);
        assert_eq!(bitmap, [0xff11_2233]);
        let mut nothing = [0; 4];
        premultiply(&mut nothing, None);
        assert_eq!(nothing, [0; 4]);
    }

    #[test]
    fn padding_is_trimmed_only_when_large() {
        let small = fit(square(256, 0, 48)).unwrap();
        assert_eq!((small.w, small.h), (48, 48));
        assert!(small.px.iter().all(|&p| p == 0xff10_2030));
        assert_eq!(fit(square(100, 3, 97)).unwrap().w, 100);
        assert_eq!(fit(square(16, 0, 0)), None);
        // A wide shape is centred in a square that sticks out of the source.
        let mut wide = square(10, 0, 0);
        wide.px[..4].fill(0xff00_0000);
        let out = fit(wide).unwrap();
        assert_eq!((out.w, out.h), (4, 4));
        assert_eq!(out.px[4..8], [0xff00_0000; 4]);
        assert_eq!(out.px.iter().filter(|&&p| p != 0).count(), 4);
    }

    #[cfg(windows)]
    #[test]
    fn an_icon_that_did_not_come_is_asked_for_on_the_next_open() {
        let mut icons = Icons::new(std::ptr::null_mut(), 0);
        // No window has that handle.
        let source = Source::Task { hwnd: 1, pid: 7 };
        icons.ask(&source);
        icons.settle(std::time::Duration::from_secs(10));
        assert!(icons.get(&source).is_some_and(|found| found.icon.is_none()));
        icons.retire();
        assert!(icons.get(&source).is_none());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "for the console: cargo test -- --ignored --nocapture. It opens nothing"]
    fn reads_the_start_menu() {
        let start = std::time::Instant::now();
        let apps = applications().unwrap().recv().unwrap();
        println!("{} in {:?}", apps.len(), start.elapsed());
        let mut icons = Icons::new(std::ptr::null_mut(), 0);
        let sources: Vec<_> = apps
            .iter()
            .map(|app| app.icon_sources().map(|key| key.map(Source::Item)))
            .collect();
        for source in sources.iter().flatten().flatten() {
            icons.ask(source);
        }
        icons.settle(std::time::Duration::from_secs(20));
        // Match the panel's primary/fallback lookup. Report counts only,
        // even in an uncaptured run on someone's personal machine.
        let requested = sources
            .iter()
            .filter(|pair| pair.iter().any(Option::is_some))
            .count();
        let found = sources
            .iter()
            .filter(|pair| {
                pair.iter()
                    .flatten()
                    .any(|key| icons.get(key).is_some_and(|item| item.icon.is_some()))
            })
            .count();
        println!(
            "icons: {found}/{requested}, built-in symbols: {}, took {:?}",
            apps.len() - requested,
            start.elapsed()
        );
        assert!(apps.iter().any(|app| !app.known()));
        // The tools of Windows that the filter lets through by their program.
        let sources: Vec<_> = apps
            .iter()
            .filter_map(|app| app.source())
            .map(|s| s.to_lowercase())
            .collect();
        for id in [
            "39f3b85b-63fb-0256-8a0a-aac177410d28",
            "microsoft.windows.controlpanel",
            r"\cmd.exe",
            r"\msinfo32.exe",
        ] {
            assert!(sources.iter().any(|s| s.contains(id)), "{id}");
        }
        assert!(found > 0 && found <= requested);
    }

    #[test]
    fn sizes_are_limited() {
        let big = fit(square(768, 0, 768)).unwrap();
        assert_eq!((big.w, big.h, big.px.len()), (256, 256, 256 * 256));
        assert!(big.px.iter().all(|&p| p == 0xff10_2030));
        assert!(!sane(0, 1) && !sane(1, LIMIT + 1) && sane(LIMIT, 1));
        let lying = Image {
            w: 4,
            h: 4,
            px: vec![0; 3],
        };
        assert_eq!(fit(lying), None);
    }
}
