//! Current Windows media session: a polling watcher while the panel is visible
//! and one-shot transport commands. No subscriptions; every async operation has a
//! deadline. Everything runs on MTA threads: thumbnail reads can hang on an STA.
#![cfg_attr(not(any(windows, test)), allow(dead_code))]

use crate::canvas::Image;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_millis(1500);
/// Side of the square cover, in pixels.
pub const ART: u32 = 384;
const MAX_TEXT: usize = 200;
/// The first read of a new track plus three retries: titles arrive before covers.
const ART_TRIES: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Toggle,
    Next,
    Previous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playback {
    Playing,
    Paused,
    Stopped,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    /// Whatever `Command::Toggle` can currently do.
    pub play_pause: bool,
    pub next: bool,
    pub previous: bool,
}

/// All times in 100 ns ticks; `updated` is a Windows FILETIME (since 1601 UTC).
#[derive(Clone, Copy, Debug)]
pub struct Timeline {
    pub start: i64,
    pub end: i64,
    pub position: i64,
    pub updated: i64,
    pub rate: f64,
}

impl Timeline {
    /// (elapsed, total) at `now`, or None when there is no usable length.
    pub fn at(&self, now: i64, playing: bool) -> Option<(Duration, Duration)> {
        let length = self.end.checked_sub(self.start).filter(|l| *l > 0)?;
        let mut position = self.position;
        if playing && self.updated > 0 {
            let rate = if self.rate.is_finite() && self.rate > 0.0 {
                self.rate
            } else {
                1.0
            };
            let age = now.saturating_sub(self.updated).max(0);
            position = position.saturating_add((age as f64 * rate) as i64);
        }
        let elapsed = position.saturating_sub(self.start).clamp(0, length);
        let ticks = |t: i64| Duration::from_nanos((t as u64).saturating_mul(100));
        Some((ticks(elapsed), ticks(length)))
    }
}

pub fn filetime_now() -> i64 {
    const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    UNIX_EPOCH_TICKS + (since.as_nanos() / 100) as i64
}

#[derive(Clone, Debug)]
pub struct Playing {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub state: Playback,
    pub controls: Controls,
    pub timeline: Option<Timeline>,
    /// ART x ART, center-cropped. None: missing or not ready yet.
    pub art: Option<Arc<Image>>,
}

/// Whether `new` shows something different from `old`. A timeline refresh that
/// agrees with what the UI already extrapolates from `old` is not a change.
fn changed(old: Option<&Playing>, new: Option<&Playing>, now: i64) -> bool {
    const SLACK: Duration = Duration::from_millis(1500);
    let (Some(a), Some(b)) = (old, new) else {
        return old.is_some() != new.is_some();
    };
    let playing = b.state == Playback::Playing;
    let at = |p: &Playing| p.timeline.and_then(|t| t.at(now, playing));
    let moved = match (at(a), at(b)) {
        (Some((e1, t1)), Some((e2, t2))) => e1.abs_diff(e2) > SLACK || t1.abs_diff(t2) > SLACK,
        (x, y) => x != y,
    };
    moved
        || (a.state, a.controls) != (b.state, b.controls)
        || (&a.app, &a.title, &a.artist) != (&b.app, &b.title, &b.artist)
        || a.art != b.art
}

/// A failed metadata read must not blank what is already on screen.
fn keep_metadata(playing: &mut Playing, shown: Option<&Playing>) {
    if let Some(shown) = shown.filter(|s| s.app == playing.app) {
        playing.title.clone_from(&shown.title);
        playing.artist.clone_from(&shown.artist);
        playing.art.clone_from(&shown.art);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transport {
    Play,
    Pause,
    Flip,
}

/// What Toggle does, shared by the button state and the command itself.
fn toggle_action(state: Playback, play: bool, pause: bool, flip: bool) -> Option<Transport> {
    match state {
        Playback::Playing if pause => Some(Transport::Pause),
        Playback::Paused | Playback::Stopped if play => Some(Transport::Play),
        Playback::Playing | Playback::Paused | Playback::Stopped if flip => Some(Transport::Flip),
        _ => None,
    }
}

/// Titles and artists come from other apps and web pages.
fn clean(text: &str) -> String {
    let kept: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect();
    kept.trim().to_owned()
}

#[derive(Default)]
struct Track {
    app: String,
    title: String,
    artist: String,
    album: String,
}

/// Encoded size and decoded pixels, which together identify a cover.
type Cover = (u64, Arc<Image>);

/// Decides when to read the cover and whether what was read belongs to the track.
#[derive(Default)]
struct ArtPolicy {
    track: Option<Track>,
    tries: u8,
    /// Reading fast after a command, long before a slow cover can arrive.
    settling: bool,
    same_album: bool,
    /// Last cover read before this track, and last cover read at all.
    previous: Option<Cover>,
    latest: Option<Cover>,
    shown: Option<Arc<Image>>,
}

impl ArtPolicy {
    /// Once per poll. True: read the cover and pass the result to `offer`.
    fn begin(&mut self, track: Track) -> bool {
        // An artist that arrives after the title does not make a new track.
        let same = self.track.as_ref().is_some_and(|t| {
            t.app == track.app
                && t.title == track.title
                && (t.artist == track.artist || t.artist.is_empty())
        });
        if !same {
            let old = self.track.as_ref().filter(|t| t.app == track.app);
            self.same_album =
                !track.album.is_empty() && old.is_some_and(|t| t.album == track.album);
            self.previous = self.latest.clone();
            self.shown = None;
            self.tries = ART_TRIES;
        }
        self.track = Some(track);
        self.tries > 0
    }

    fn offer(&mut self, cover: Option<Cover>) {
        if !self.settling {
            self.tries = self.tries.saturating_sub(1);
        }
        let Some((size, mut image)) = cover else {
            return;
        };
        // Keep one allocation per picture so that unchanged covers compare cheaply.
        if let Some((_, latest)) = &self.latest
            && *latest == image
        {
            image = Arc::clone(latest);
        }
        let stale = self
            .previous
            .as_ref()
            .is_some_and(|(s, i)| *s == size && *i == image);
        self.latest = Some((size, Arc::clone(&image)));
        // The old cover again is only believable for the same album or once
        // the retries are over.
        if !stale || self.shown.is_none() && (self.same_album || self.tries == 0) {
            self.shown = Some(image);
        }
    }
}

/// Scaled size whose short side is ART, plus the centered crop origin.
/// None for empty, huge or very elongated sources (untrusted input).
fn cover(width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let (short, long) = (width.min(height), width.max(height));
    if short == 0 || long > 8192 || long / short >= 4 {
        return None;
    }
    let scale = |side: u32| (side * ART + short / 2) / short;
    let (w, h) = (scale(width), scale(height));
    Some((w, h, (w - ART) / 2, (h - ART) / 2))
}

// Both kinds of operation are IAsyncOperation<T>. Avoid installing a completion
// handler or waiting forever when an external player's transport service stalls.
pub(crate) fn wait(
    limit: Instant,
    mut status: impl FnMut() -> Option<i32>,
    cancel: impl FnOnce(),
) -> bool {
    const STARTED: i32 = 0;
    const COMPLETED: i32 = 1;
    while Instant::now() < limit {
        match status() {
            Some(COMPLETED) if Instant::now() < limit => return true,
            Some(STARTED) => std::thread::sleep(Duration::from_millis(10)),
            _ => break,
        }
    }
    cancel();
    false
}

fn dispatch<T>(
    limit: Instant,
    permitted: impl FnOnce() -> bool,
    send: impl FnOnce() -> T,
) -> Option<T> {
    // Both WinRT calls and the host's final permission check can take time.
    (Instant::now() < limit && permitted() && Instant::now() < limit).then(send)
}

/// WIC can succeed with an empty raster after reading just IHDR. Check
/// framing before allocating a decoder. The codec still owns pixel validation.
fn photo_framed(mut bytes: &[u8], png: bool) -> bool {
    if !png {
        // Only accept complete, single JPEG streams for this preview.
        return bytes.starts_with(b"\xff\xd8\xff")
            && bytes.ends_with(b"\xff\xd9")
            && bytes.windows(2).any(|p| p == b"\xff\xda");
    }
    let Some(rest) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        return false;
    };
    bytes = rest;
    let mut image = false;
    let mut ended_data = false;
    for index in 0..4096 {
        let Some(header) = bytes.get(..8) else {
            return false;
        };
        let len = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        let Some(rest) = len.checked_add(12).and_then(|n| bytes.get(n..)) else {
            return false;
        };
        let kind = &header[4..];
        if index == 0 && kind != b"IHDR" {
            return false;
        }
        match kind {
            b"IHDR" if index != 0 || len != 13 => return false,
            b"IDAT" if ended_data => return false,
            b"IDAT" => image |= len != 0,
            b"IEND" => return image && len == 0 && rest.is_empty(),
            _ => ended_data |= image,
        }
        bytes = rest;
    }
    false
}

/// Cap the source as well as the raster kept by the panel. Scaling never
/// stretches a panorama or expands a small image in the decoder.
fn scaled_photo(w: u32, h: u32) -> Option<(u32, u32)> {
    if w == 0 || h == 0 || w > 8192 || h > 8192 || w * h > 40_000_000 {
        return None;
    }
    let span = w.max(h).max(1024);
    let scale = |v: u32| ((v * 1024 + span / 2) / span).max(1);
    Some((scale(w), scale(h)))
}

#[cfg(windows)]
pub use system::{Watch, send};
#[cfg(windows)]
pub(crate) use system::{apartment, decode_photo};

#[cfg(windows)]
mod system {
    use super::*;
    use std::sync::Once;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::thread;
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapBounds, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat,
        BitmapTransform, ColorManagementMode, ExifOrientationMode,
    };
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Win32::System::Com::CoIncrementMTAUsage;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

    const POLL: Duration = Duration::from_secs(1);
    /// Players take a moment to report the effect of a command.
    const SETTLE: Duration = Duration::from_millis(120);
    const SETTLE_READS: u32 = 4;
    const TICK: Duration = Duration::from_millis(100);
    const MAX_ENCODED: u64 = 16 << 20;

    /// IAsyncOperation<T> lives in windows-future, which is not a direct
    /// dependency, so this is a macro instead of a generic function.
    macro_rules! finish {
        ($op:expr, $limit:expr) => {{
            let op = $op.ok()?;
            if !wait(
                $limit,
                || Some(op.Status().ok()?.0),
                || {
                    let _ = op.Cancel();
                },
            ) {
                return None;
            }
            op.GetResults().ok()?
        }};
    }

    pub(crate) struct Apartment;

    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: constructed only after successful RoInitialize on this thread.
            unsafe { RoUninitialize() };
        }
    }

    pub(crate) fn apartment() -> Option<Apartment> {
        static KEEP_MTA: Once = Once::new();
        // windows-rs caches activation factories for the whole process; keep the
        // MTA alive so they survive the last RoUninitialize.
        KEEP_MTA.call_once(|| {
            // SAFETY: no preconditions; the cookie is deliberately never released.
            let _ = unsafe { CoIncrementMTAUsage() };
        });
        // SAFETY: the returned guard owns the matching uninitialization, even for S_FALSE.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.ok()?;
        Some(Apartment)
    }

    fn manager(limit: Instant) -> Option<Manager> {
        Some(finish!(Manager::RequestAsync(), limit))
    }

    /// Some(None): nothing is playing, which WinRT reports as a null session.
    fn current(manager: &Manager) -> Option<Option<Session>> {
        match manager.GetCurrentSession() {
            Ok(session) => Some(Some(session)),
            Err(e) if e.code().is_ok() => Some(None),
            Err(_) => None,
        }
    }

    /// Every call may hand out a new proxy, so the player tells them apart.
    fn still_current(manager: &Manager, session: &Session) -> bool {
        let player = |s: &Session| s.SourceAppUserModelId().ok();
        let now = current(manager).flatten();
        now.is_some_and(|now| player(&now).is_some() && player(&now) == player(session))
    }

    fn state_and_controls(session: &Session) -> Option<(Playback, Option<Transport>, Controls)> {
        let info = session.GetPlaybackInfo().ok()?;
        let c = info.Controls().ok()?;
        let on = |v: windows::core::Result<bool>| v.unwrap_or(false);
        let state = match info.PlaybackStatus().ok()? {
            Status::Playing => Playback::Playing,
            Status::Paused => Playback::Paused,
            Status::Stopped => Playback::Stopped,
            _ => Playback::Other,
        };
        let toggle = toggle_action(
            state,
            on(c.IsPlayEnabled()),
            on(c.IsPauseEnabled()),
            on(c.IsPlayPauseToggleEnabled()),
        );
        let controls = Controls {
            play_pause: toggle.is_some(),
            next: on(c.IsNextEnabled()),
            previous: on(c.IsPreviousEnabled()),
        };
        Some((state, toggle, controls))
    }

    fn timeline(session: &Session) -> Option<Timeline> {
        let t = session.GetTimelineProperties().ok()?;
        // A null IReference surfaces as Err.
        let rate = session
            .GetPlaybackInfo()
            .and_then(|i| i.PlaybackRate())
            .and_then(|r| r.Value())
            .unwrap_or(1.0);
        let timeline = Timeline {
            start: t.StartTime().ok()?.Duration,
            end: t.EndTime().ok()?.Duration,
            position: t.Position().ok()?.Duration,
            updated: t.LastUpdatedTime().ok()?.UniversalTime,
            rate,
        };
        (timeline.end > timeline.start).then_some(timeline)
    }

    fn properties(session: &Session, limit: Instant) -> Option<Properties> {
        Some(finish!(session.TryGetMediaPropertiesAsync(), limit))
    }

    /// Local photos use an explicit system codec and bounded, in-memory input.
    /// No shell thumbnail handlers or third-party preview plug-ins.
    pub(crate) fn decode_photo(bytes: &[u8], png: bool) -> Option<(Arc<Image>, u32, u32)> {
        use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
        if bytes.len() as u64 > MAX_ENCODED || !photo_framed(bytes, png) {
            return None;
        }
        let _apartment = apartment()?;
        let limit = Instant::now() + TIMEOUT;
        let stream = InMemoryRandomAccessStream::new().ok()?;
        let writer = DataWriter::CreateDataWriter(&stream).ok()?;
        writer.WriteBytes(bytes).ok()?;
        if finish!(writer.StoreAsync(), limit) as usize != bytes.len() {
            return None;
        }
        writer.DetachStream().ok()?;
        stream.Seek(0).ok()?;
        let codec = if png {
            BitmapDecoder::PngDecoderId()
        } else {
            BitmapDecoder::JpegDecoderId()
        }
        .ok()?;
        let decoder = finish!(BitmapDecoder::CreateWithIdAsync(codec, &stream), limit);
        let (w, h) = (decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?);
        let (sw, sh) = scaled_photo(w, h)?;
        let (width, height) = (
            decoder.OrientedPixelWidth().ok()?,
            decoder.OrientedPixelHeight().ok()?,
        );
        if (width, height) != (w, h) && (width, height) != (h, w) {
            return None;
        }
        let transform = BitmapTransform::new().ok()?;
        transform.SetScaledWidth(sw).ok()?;
        transform.SetScaledHeight(sh).ok()?;
        transform
            .SetInterpolationMode(BitmapInterpolationMode::Fant)
            .ok()?;
        let data = finish!(
            decoder.GetPixelDataTransformedAsync(
                BitmapPixelFormat::Bgra8,
                BitmapAlphaMode::Premultiplied,
                &transform,
                ExifOrientationMode::RespectExifOrientation,
                ColorManagementMode::ColorManageToSRgb,
            ),
            limit
        );
        let pixels = data.DetachPixelData().ok()?;
        let (dw, dh) = if width == w { (sw, sh) } else { (sh, sw) };
        if pixels.len() != (dw * dh * 4) as usize {
            return None;
        }
        let image = Image {
            w: dw as usize,
            h: dh as usize,
            px: pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&p| u32::from_le_bytes(p))
                .collect(),
        };
        Some((Arc::new(image), width, height))
    }

    #[test]
    fn jpeg_preview_rotates_the_raster_and_reports_display_dimensions() {
        use windows::Graphics::Imaging::BitmapEncoder;
        use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
        fn sample() -> Option<Vec<u8>> {
            let stream = InMemoryRandomAccessStream::new().ok()?;
            let limit = Instant::now() + Duration::from_secs(3);
            let codec = BitmapEncoder::JpegEncoderId().ok()?;
            let encoder = finish!(BitmapEncoder::CreateAsync(codec, &stream), limit);
            let pixels = [0x30, 0x70, 0x90, 0xff].repeat(40 * 20);
            encoder
                .SetPixelData(
                    BitmapPixelFormat::Bgra8,
                    BitmapAlphaMode::Ignore,
                    40,
                    20,
                    96.,
                    96.,
                    &pixels,
                )
                .ok()?;
            finish!(encoder.FlushAsync(), limit);
            stream.Seek(0).ok()?;
            let size = u32::try_from(stream.Size().ok()?).ok()?;
            let reader = DataReader::CreateDataReader(&stream).ok()?;
            if finish!(reader.LoadAsync(size), limit) != size {
                return None;
            }
            let mut jpeg = vec![0; size as usize];
            reader.ReadBytes(&mut jpeg).ok()?;
            Some(jpeg)
        }
        let _mta = apartment().unwrap();
        let mut jpeg = sample().unwrap();
        let (image, w, h) = decode_photo(&jpeg, false).unwrap();
        assert_eq!((image.w, image.h, w, h), (40, 20, 40, 20));
        // A little-endian APP1 EXIF block containing orientation 6.
        let exif = b"\xff\xe1\x00\x22Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        jpeg.splice(2..2, exif.iter().copied());
        let (image, w, h) = decode_photo(&jpeg, false).unwrap();
        assert_eq!((image.w, image.h, w, h), (20, 40, 20, 40));
        assert!(decode_photo(&jpeg[..jpeg.len() - 2], false).is_none());
    }

    fn artwork(properties: &Properties, limit: Instant) -> Option<Cover> {
        let reference = properties.Thumbnail().ok()?;
        let stream = finish!(reference.OpenReadAsync(), limit);
        let size = stream.Size().ok()?;
        if size == 0 || size > MAX_ENCODED {
            return None;
        }
        let decoder = finish!(BitmapDecoder::CreateAsync(&stream), limit);
        let (w, h, x, y) = cover(decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?)?;
        let transform = BitmapTransform::new().ok()?;
        transform.SetScaledWidth(w).ok()?;
        transform.SetScaledHeight(h).ok()?;
        transform
            .SetInterpolationMode(BitmapInterpolationMode::Fant)
            .ok()?;
        // Crop is applied after scaling, so it is in scaled coordinates.
        transform
            .SetBounds(BitmapBounds {
                X: x,
                Y: y,
                Width: ART,
                Height: ART,
            })
            .ok()?;
        let data = finish!(
            decoder.GetPixelDataTransformedAsync(
                BitmapPixelFormat::Bgra8,
                BitmapAlphaMode::Premultiplied,
                &transform,
                ExifOrientationMode::IgnoreExifOrientation,
                ColorManagementMode::ColorManageToSRgb,
            ),
            limit
        );
        let bytes = data.DetachPixelData().ok()?;
        let side = ART as usize;
        if bytes.len() != side * side * 4 {
            return None;
        }
        let (pixels, _) = bytes.as_chunks::<4>();
        let px = pixels.iter().map(|&p| u32::from_le_bytes(p)).collect();
        let image = Image {
            w: side,
            h: side,
            px,
        };
        Some((size, Arc::new(image)))
    }

    /// None: could not read, keep what is on screen. Some(None): nothing is playing.
    fn read(
        manager: &Manager,
        art: &mut ArtPolicy,
        shown: Option<&Playing>,
        alive: &impl Fn() -> bool,
    ) -> Option<Option<Playing>> {
        let limit = Instant::now() + TIMEOUT;
        let Some(session) = current(manager)? else {
            return Some(None);
        };
        let (state, _, controls) = state_and_controls(&session)?;
        // Missing metadata must not hide the transport controls.
        let properties = properties(&session, limit);
        let text = |v: windows::core::Result<windows::core::HSTRING>| {
            v.map(|s| clean(&s.to_string_lossy())).unwrap_or_default()
        };
        let mut playing = Playing {
            app: text(session.SourceAppUserModelId()),
            title: properties
                .as_ref()
                .map_or_else(String::new, |p| text(p.Title())),
            artist: properties
                .as_ref()
                .map_or_else(String::new, |p| text(p.Artist())),
            state,
            controls,
            timeline: timeline(&session),
            art: None,
        };
        if properties.is_none() {
            keep_metadata(&mut playing, shown);
        }
        if playing.title.is_empty()
            && playing.artist.is_empty()
            && !matches!(state, Playback::Playing | Playback::Paused)
        {
            return Some(None);
        }
        // A failed metadata read is not a new track: leave the policy alone.
        if let Some(properties) = properties {
            let track = Track {
                app: playing.app.clone(),
                title: playing.title.clone(),
                artist: playing.artist.clone(),
                album: text(properties.AlbumTitle()),
            };
            if art.begin(track) && alive() {
                // Separate budget: slow artwork must not cost us the text.
                art.offer(artwork(&properties, Instant::now() + TIMEOUT));
            }
            playing.art = art.shown.clone();
        }
        // Discard a mix of two sessions or a session that vanished meanwhile.
        (still_current(manager, &session) && alive()).then_some(Some(playing))
    }

    #[derive(Default)]
    struct Signals {
        stop: AtomicBool,
        nudge: AtomicBool,
    }

    fn watch(
        values: mpsc::Sender<Option<Playing>>,
        signals: &Signals,
        wake: impl Fn(),
        permitted: impl Fn() -> bool,
    ) {
        let Some(_apartment) = apartment() else {
            return;
        };
        let alive = || !signals.stop.load(Ordering::Acquire) && permitted();
        let mut art = ArtPolicy::default();
        let mut sent: Option<Playing> = None;
        let mut told = false;
        let mut known = None;
        let mut soon = 0u32;
        while alive() {
            // A manager whose service went away only fails: ask for another one.
            known = known.or_else(|| manager(Instant::now() + TIMEOUT));
            art.settling = soon > 0;
            let found = known
                .as_ref()
                .and_then(|m| read(m, &mut art, sent.as_ref(), &alive));
            match found {
                // The first answer always counts, even if it is that nothing plays.
                Some(playing)
                    if !told || changed(sent.as_ref(), playing.as_ref(), filetime_now()) =>
                {
                    told = true;
                    if values.send(playing.clone()).is_err() {
                        return;
                    }
                    wake();
                    sent = playing;
                }
                Some(_) => {}
                None => known = None,
            }
            let due = Instant::now() + if soon > 0 { SETTLE } else { POLL };
            soon = soon.saturating_sub(1);
            while Instant::now() < due && alive() {
                if signals.nudge.swap(false, Ordering::AcqRel) {
                    soon = SETTLE_READS;
                    break;
                }
                thread::park_timeout(TICK.min(due.saturating_duration_since(Instant::now())));
            }
        }
    }

    /// One worker thread while the panel is visible.
    pub struct Watch {
        signals: Arc<Signals>,
        worker: thread::Thread,
        values: mpsc::Receiver<Option<Playing>>,
        now: Option<Playing>,
    }

    impl Watch {
        /// `wake` runs on the worker after each change; `permitted` false ends it.
        pub fn start(
            wake: impl Fn() + Send + 'static,
            permitted: impl Fn() -> bool + Send + 'static,
        ) -> Option<Self> {
            let (sender, values) = mpsc::channel();
            let signals = Arc::new(Signals::default());
            let shared = Arc::clone(&signals);
            let handle = thread::Builder::new()
                .name("media-watch".into())
                .spawn(move || watch(sender, &shared, wake, permitted))
                .ok()?;
            Some(Self {
                signals,
                worker: handle.thread().clone(),
                values,
                now: None,
            })
        }

        /// Never blocks. True when `now` changed.
        pub fn poll(&mut self) -> bool {
            let mut changed = false;
            while let Ok(playing) = self.values.try_recv() {
                self.now = playing;
                changed = true;
            }
            changed
        }

        /// None: nothing is playing.
        pub fn now(&self) -> Option<&Playing> {
            self.now.as_ref()
        }

        /// Read again soon, for instance after a command was sent.
        pub fn nudge(&self) {
            self.signals.nudge.store(true, Ordering::Release);
            self.worker.unpark();
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            // Never join: the worker may be inside a call into a stalled player.
            self.signals.stop.store(true, Ordering::Release);
            self.worker.unpark();
        }
    }

    fn command(wanted: Command, limit: Instant, permitted: impl Fn() -> bool) -> Option<bool> {
        let manager = manager(limit)?;
        let session = current(&manager)??;
        let (_, toggle, controls) = state_and_controls(&session)?;
        let trigger = match wanted {
            Command::Next if controls.next => Session::TrySkipNextAsync,
            Command::Previous if controls.previous => Session::TrySkipPreviousAsync,
            Command::Toggle => match toggle? {
                Transport::Pause => Session::TryPauseAsync,
                Transport::Play => Session::TryPlayAsync,
                Transport::Flip => Session::TryTogglePlayPauseAsync,
            },
            _ => return None,
        };
        // The target may have disappeared or changed while obtaining controls.
        if !still_current(&manager, &session) {
            return None;
        }
        let request = dispatch(limit, permitted, || trigger(&session))?;
        Some(finish!(request, Instant::now() + TIMEOUT))
    }

    /// Blocks up to the deadlines. True means the player accepted the request,
    /// not that its state has changed yet.
    pub fn send(wanted: Command, permitted: impl Fn() -> bool) -> bool {
        let limit = Instant::now() + TIMEOUT;
        if !permitted() {
            return false;
        }
        let Some(_apartment) = apartment() else {
            return false;
        };
        command(wanted, limit, permitted).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_only_images_and_partial_streams_are_not_photos() {
        let image = include_bytes!("../assets/legion-panel.png");
        assert!(photo_framed(image, true));
        for n in [0, 7, 33, 48, image.len() - 12, image.len() - 1] {
            assert!(!photo_framed(&image[..n], true));
        }
        assert!(!photo_framed(image, false));
        let mut bad = *image;
        bad[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(!photo_framed(&bad, true));
        assert!(!photo_framed(b"\xff\xd8\xff\xd9", false));
        assert!(!photo_framed(b"\xff\xd8\xff\xda\x00", false));
    }

    #[test]
    fn photo_scaling_limits_source_and_output_without_changing_proportions() {
        assert_eq!(scaled_photo(0, 1), None);
        assert_eq!(scaled_photo(9000, 1), None);
        assert_eq!(scaled_photo(8192, 8192), None);
        assert_eq!(scaled_photo(4096, 3072), Some((1024, 768)));
        assert_eq!(scaled_photo(1, 8192), Some((1, 1024)));
        assert_eq!(scaled_photo(12, 40), Some((12, 40)));
    }
    use std::cell::Cell;

    const S: i64 = 10_000_000;

    #[test]
    fn completion_does_not_cancel() {
        let states = &mut [0, 1].into_iter();
        assert!(wait(
            Instant::now() + TIMEOUT,
            || states.next(),
            || panic!("already complete")
        ));
    }

    #[test]
    fn errors_and_missing_status_stop_waiting() {
        for status in [None, Some(2), Some(3), Some(99)] {
            let cancelled = Cell::new(false);
            assert!(!wait(
                Instant::now() + TIMEOUT,
                || status,
                || cancelled.set(true)
            ));
            assert!(cancelled.get());
        }
    }

    #[test]
    fn expired_request_cannot_send_even_if_status_is_complete() {
        let cancelled = Cell::new(false);
        let expired = Instant::now();
        assert!(!wait(expired, || Some(1), || cancelled.set(true)));
        assert!(cancelled.get());
        assert!(dispatch(expired, || true, || panic!("late action")).is_none());
    }

    #[test]
    fn revoked_permission_cancels_the_prepared_command() {
        let deadline = Instant::now() + TIMEOUT;
        assert!(dispatch(deadline, || false, || panic!("revoked action")).is_none());
        assert_eq!(dispatch(deadline, || true, || 7), Some(7));
    }

    fn timeline() -> Timeline {
        Timeline {
            start: 0,
            end: 100 * S,
            position: 10 * S,
            updated: 1000 * S,
            rate: 1.0,
        }
    }

    #[test]
    fn position_extrapolates_only_while_playing_and_stays_in_range() {
        let t = Timeline {
            rate: 2.0,
            ..timeline()
        };
        let secs = |now, playing| t.at(now, playing).map(|(p, _)| p.as_secs());
        assert_eq!(secs(1005 * S, true), Some(20));
        assert_eq!(secs(1005 * S, false), Some(10));
        assert_eq!(secs(999 * S, true), Some(10));
        assert_eq!(secs(9000 * S, true), Some(100));
        assert!(Timeline { end: 0, ..t }.at(0, true).is_none());
    }

    #[test]
    fn cover_crops_the_long_side_and_rejects_hostile_shapes() {
        assert_eq!(cover(300, 300), Some((384, 384, 0, 0)));
        assert_eq!(cover(1280, 720), Some((683, 384, 149, 0)));
        assert_eq!(cover(720, 1280), Some((384, 683, 0, 149)));
        assert_eq!(cover(0, 10), None);
        assert_eq!(cover(8000, 100), None);
        assert_eq!(cover(9000, 9000), None);
    }

    #[test]
    fn text_is_stripped_and_capped() {
        assert_eq!(clean(" a\u{0}b\r\nc\u{9b} "), "abc");
        assert_eq!(clean(&"ñ".repeat(500)).chars().count(), MAX_TEXT);
    }

    #[test]
    fn failed_metadata_keeps_the_same_apps_text_and_cover() {
        let playing = |app: &str, title: &str, art| super::Playing {
            app: app.into(),
            title: title.into(),
            artist: title.into(),
            state: Playback::Paused,
            controls: Controls::default(),
            timeline: None,
            art,
        };
        let shown = playing("a", "one", picture(1).map(|c| c.1));
        for (app, kept) in [("a", "one"), ("b", "")] {
            let mut next = playing(app, "", None);
            keep_metadata(&mut next, Some(&shown));
            assert_eq!((&*next.title, &*next.artist), (kept, kept));
            assert_eq!(next.art.is_some(), app == "a");
        }
    }

    #[test]
    fn toggle_prefers_the_explicit_action() {
        use Playback::*;
        assert_eq!(
            toggle_action(Playing, true, true, true),
            Some(Transport::Pause)
        );
        assert_eq!(
            toggle_action(Paused, true, true, true),
            Some(Transport::Play)
        );
        assert_eq!(
            toggle_action(Stopped, false, true, true),
            Some(Transport::Flip)
        );
        assert_eq!(toggle_action(Playing, true, false, false), None);
        assert_eq!(toggle_action(Other, true, true, true), None);
    }

    fn picture(value: u32) -> Option<Cover> {
        let image = Image {
            w: 1,
            h: 1,
            px: vec![value],
        };
        Some((u64::from(value), Arc::new(image)))
    }

    fn track(app: &str, title: &str, artist: &str, album: &str) -> Track {
        Track {
            app: app.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
        }
    }

    fn shown(art: &ArtPolicy) -> Option<u32> {
        art.shown.as_ref().map(|i| i.px[0])
    }

    /// Plays track one with cover 1, then moves to the given track.
    fn after_first(app: &str, next: Track) -> ArtPolicy {
        let mut art = ArtPolicy::default();
        assert!(art.begin(track(app, "one", "a", "x")));
        art.offer(picture(1));
        assert_eq!(shown(&art), Some(1));
        assert!(art.begin(next));
        assert_eq!(shown(&art), None);
        art
    }

    /// Offers the same answer until the policy stops asking; returns the reads.
    fn exhaust(art: &mut ArtPolicy, app: &str, answer: u32) -> u8 {
        let mut reads = 0;
        loop {
            reads += 1;
            art.offer(picture(answer));
            let t = art.track.as_ref().unwrap();
            let again = track(app, &t.title, &t.artist, &t.album);
            if !art.begin(again) {
                return reads;
            }
        }
    }

    #[test]
    fn late_cover_replaces_nothing_never_the_previous_one() {
        let mut art = after_first("Spotify.exe", track("Spotify.exe", "two", "b", "y"));
        art.offer(picture(1));
        assert_eq!(shown(&art), None);
        art.offer(None);
        art.offer(picture(2));
        assert_eq!(shown(&art), Some(2));
        art.offer(picture(1));
        assert_eq!(shown(&art), Some(2));
        assert!(!art.begin(track("Spotify.exe", "two", "b", "y")));
    }

    #[test]
    fn repeated_cover_is_believed_once_the_retries_are_over() {
        let mut art = after_first("Spotify.exe", track("Spotify.exe", "two", "b", "y"));
        art.offer(picture(1));
        assert_eq!(shown(&art), None);
        assert_eq!(exhaust(&mut art, "Spotify.exe", 1), ART_TRIES - 1);
        assert_eq!(shown(&art), Some(1));
    }

    #[test]
    fn fast_reads_after_a_command_do_not_use_up_the_tries() {
        let mut art = after_first("Spotify.exe", track("Spotify.exe", "two", "b", "y"));
        art.settling = true;
        for _ in 0..2 * ART_TRIES {
            art.offer(picture(1));
        }
        assert_eq!(shown(&art), None);
        art.settling = false;
        assert!(art.begin(track("Spotify.exe", "two", "b", "y")));
        art.offer(picture(2));
        assert_eq!(shown(&art), Some(2));
    }

    #[test]
    fn same_album_keeps_its_cover_at_once() {
        let mut art = after_first("chrome.exe", track("chrome.exe", "two", "b", "x"));
        art.offer(picture(1));
        assert_eq!(shown(&art), Some(1));
    }

    #[test]
    fn artist_arriving_late_is_the_same_track() {
        let mut art = ArtPolicy::default();
        assert!(art.begin(track("Chrome", "one", "", "")));
        art.offer(picture(1));
        assert!(art.begin(track("Chrome", "one", "a", "")));
        assert_eq!(shown(&art), Some(1));
    }

    #[test]
    fn only_visible_differences_are_changes() {
        let base = Playing {
            app: "app".into(),
            title: "one".into(),
            artist: "a".into(),
            state: Playback::Playing,
            controls: Controls::default(),
            timeline: Some(timeline()),
            art: None,
        };
        let now = 1005 * S;
        let with = |edit: fn(&mut Playing)| {
            let mut next = base.clone();
            edit(&mut next);
            changed(Some(&base), Some(&next), now)
        };
        assert!(!with(|_| {}));
        // A refresh one second off the extrapolated position.
        assert!(!with(|p| {
            p.timeline = Some(Timeline {
                position: 16 * S,
                updated: 1005 * S,
                ..timeline()
            })
        }));
        assert!(with(|p| {
            p.timeline = Some(Timeline {
                position: 60 * S,
                updated: 1005 * S,
                ..timeline()
            })
        }));
        assert!(with(|p| p.timeline = None));
        assert!(with(|p| p.state = Playback::Paused));
        assert!(with(|p| p.title = "two".into()));
        assert!(with(|p| p.controls.next = true));
        assert!(with(|p| p.art = picture(1).map(|c| c.1)));
        assert!(changed(None, Some(&base), now));
        assert!(changed(Some(&base), None, now));
        assert!(!changed(None, None, now));
    }
}
