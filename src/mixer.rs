//! Per-application audio on the default multimedia output. A row is a
//! snapshot, never an index into a newly enumerated list of audio sessions.
use crate::launch::App;

/// Windows instance IDs may contain paths. Keep them out of labels, state
/// files, diagnostics and debug output. They expire with the current page.
#[derive(Clone, PartialEq, Eq)]
struct Identity {
    device: String,
    instance: String,
    pid: u32,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Channel {
    id: Identity,
    pub name: String,
    image: String,
    pub level: u8,
    pub muted: bool,
    pub playing: bool,
}

impl Channel {
    pub fn catalog_icon(&self, apps: &[App]) -> Option<usize> {
        (!self.image.is_empty()).then(|| {
            apps.iter()
                .position(|a| self.image.eq_ignore_ascii_case(&a.exe))
        })?
    }

    pub fn window_icon(&self, windows: &[crate::desktop::Window]) -> Option<usize> {
        windows
            .iter()
            .position(|w| w.pid == self.id.pid && w.exe.eq_ignore_ascii_case(&self.image))
    }

    fn same(&self, other: &Self) -> bool {
        self.id == other.id
            && !self.image.is_empty()
            && self.image.eq_ignore_ascii_case(&other.image)
    }

    pub fn description(&self) -> String {
        if self.muted {
            format!("{} · Silencio", self.name)
        } else {
            self.name.clone()
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub enum Listing {
    #[default]
    Loading,
    Unavailable,
    Ready(Vec<Channel>),
}

impl Listing {
    pub fn channels(&self) -> &[Channel] {
        match self {
            Self::Ready(rows) => rows,
            _ => &[],
        }
    }
    pub fn at(&self, index: usize) -> Option<&Channel> {
        self.channels().get(index)
    }
    pub fn count(&self) -> usize {
        match self {
            Self::Loading => 0,
            _ => self.channels().len().max(1),
        }
    }
    pub fn update(&mut self, changed: &Channel) -> bool {
        let Self::Ready(rows) = self else {
            return false;
        };
        let Some(row) = rows.iter_mut().find(|row| row.same(changed)) else {
            return false;
        };
        row.level = changed.level;
        row.muted = changed.muted;
        row.playing = changed.playing;
        true
    }
    #[cfg(any(test, not(windows)))]
    pub fn demo() -> Self {
        Self::Ready(
            [
                ("Música", "music.exe", 68, false),
                ("Navegador", "browser.exe", 35, false),
                ("Reproductor", "player.exe", 52, true),
                ("Llamadas", "call.exe", 80, false),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (name, image, level, muted))| Channel {
                id: Identity {
                    device: "headphones".into(),
                    instance: format!("voice-{i}"),
                    pid: 100 + i as u32,
                },
                name: name.into(),
                image: image.into(),
                level,
                muted,
                playing: i < 2,
            })
            .collect(),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Step(i8),
    Toggle,
}

/// One operation at a time. Consecutive level taps for the same session may
/// share a write. Never merge across a direction, mute or target change.
#[derive(Default)]
pub struct Queue(std::collections::VecDeque<(Channel, Change)>);

impl Queue {
    pub fn push(&mut self, channel: &Channel, change: Change) -> bool {
        if let Change::Step(by) = change
            && let Some((last, Change::Step(previous))) = self.0.back_mut()
            && last.same(channel)
            && previous.signum() == by.signum()
        {
            *previous = previous.saturating_add(by).clamp(-100, 100);
            return true;
        }
        if self.0.len() >= 12 {
            return false;
        }
        self.0.push_back((channel.clone(), change));
        true
    }

    pub fn pop(&mut self) -> Option<(Channel, Change)> {
        self.0.pop_front()
    }
}

#[cfg(any(test, windows))]
fn app_name(image: &str, display: Option<String>) -> Option<String> {
    // The Windows audio engine may own a session that isn't flagged as
    // system sounds. It isn't an application the user should adjust.
    if image.eq_ignore_ascii_case("audiodg.exe") {
        return None;
    }
    let stem = image
        .rsplit_once('.')
        .filter(|(_, suffix)| suffix.eq_ignore_ascii_case("exe"))
        .map_or(image, |(stem, _)| stem);
    display
        .filter(|s| !s.trim_start().starts_with('@'))
        .and_then(|s| crate::audio::output_label(&s))
        .or_else(|| crate::audio::output_label(stem))
}

#[cfg(any(test, windows))]
fn ordered(mut rows: Vec<Channel>) -> Listing {
    rows.sort_by_cached_key(|row| (!row.playing, row.name.to_lowercase()));
    // Multiple sessions of the same app may legitimately coexist.
    let mut counts = std::collections::HashMap::<String, usize>::new();
    for row in &mut rows {
        let n = counts.entry(row.name.to_lowercase()).or_default();
        *n += 1;
        if *n > 1 {
            row.name.push_str(&format!(" · {n}"));
        }
    }
    Listing::Ready(rows)
}

#[cfg(any(test, windows))]
fn change_level(
    saved: &Channel,
    mut current: Channel,
    volume: impl crate::audio::Endpoint,
    change: Change,
    permitted: impl FnOnce() -> bool,
) -> Option<Channel> {
    use crate::audio::{Command, apply};
    if !saved.same(&current) {
        return None;
    }
    let command = match change {
        Change::Step(by) => Command::Step(by),
        Change::Toggle => Command::Toggle,
    };
    (current.level, current.muted) = apply(Some(volume), command, permitted)?;
    Some(current)
}

#[cfg(windows)]
pub use native::{change, list};

#[cfg(windows)]
mod native {
    use super::*;
    use crate::{audio, desktop};
    use std::ptr::null;
    use windows::{
        Win32::{
            Media::Audio::{
                AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl,
                IAudioSessionControl2, IAudioSessionManager2, ISimpleAudioVolume,
            },
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
        },
        core::{Interface, PWSTR},
    };

    impl audio::Endpoint for ISimpleAudioVolume {
        fn sample(&self) -> Option<(f32, bool)> {
            unsafe { Some((self.GetMasterVolume().ok()?, self.GetMute().ok()?.as_bool())) }
        }
        fn set_level(&self, value: f32) -> Option<()> {
            unsafe { self.SetMasterVolume(value, null()).ok() }
        }
        fn set_muted(&self, muted: bool) -> Option<()> {
            unsafe { self.SetMute(muted, null()).ok() }
        }
    }

    fn take(p: PWSTR) -> Option<String> {
        if p.is_null() {
            return None;
        }
        // SAFETY: the three Core Audio getters here transfer one task-memory
        // string to the caller, including when a display name is empty.
        unsafe {
            let value = p.to_string().ok();
            CoTaskMemFree(Some(p.0.cast()));
            value.filter(|s| !s.is_empty())
        }
    }

    fn device_id() -> Option<String> {
        unsafe { take(audio::default_device()?.GetId().ok()?) }
    }

    fn session(
        control: IAudioSessionControl,
        device: &str,
    ) -> Option<(Channel, ISimpleAudioVolume)> {
        let info: IAudioSessionControl2 = control.cast().ok()?;
        // SAFETY: these interfaces belong to the same worker apartment.
        unsafe {
            let state = info.GetState().ok()?;
            if state == AudioSessionStateExpired || info.IsSystemSoundsSession().0 != 1 {
                return None;
            }
            let pid = info.GetProcessId().ok()?;
            if pid == 0 || pid == std::process::id() {
                return None;
            }
            let image = desktop::session_executable(pid)?;
            let instance = take(info.GetSessionInstanceIdentifier().ok()?)?;
            let name = app_name(&image, info.GetDisplayName().ok().and_then(take))?;
            let volume: ISimpleAudioVolume = control.cast().ok()?;
            let (level, muted) = audio::status(&volume)?;
            let id = Identity {
                device: device.to_owned(),
                instance,
                pid,
            };
            Some((
                Channel {
                    id,
                    name,
                    image,
                    level,
                    muted,
                    playing: state == AudioSessionStateActive,
                },
                volume,
            ))
        }
    }

    fn with_sessions<T>(
        permitted: &dyn Fn() -> bool,
        work: impl FnOnce(Vec<(Channel, ISimpleAudioVolume)>) -> Option<T>,
    ) -> Option<T> {
        if !permitted() {
            return None;
        }
        // SAFETY: the worker initializes COM, then releases all enumerators,
        // controls and volume objects before uninitializing on this thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let result = (|| {
                let output = audio::default_device()?;
                let id = take(output.GetId().ok()?)?;
                let manager: IAudioSessionManager2 =
                    output.Activate(CLSCTX_INPROC_SERVER, None).ok()?;
                let sessions = manager.GetSessionEnumerator().ok()?;
                let count = sessions.GetCount().ok()?;
                let mut channels = vec![];
                for index in 0..count.min(256) {
                    if index % 16 == 0 && !permitted() {
                        return None;
                    }
                    if let Ok(control) = sessions.GetSession(index)
                        && let Some(row) = session(control, &id)
                    {
                        channels.push(row);
                    }
                }
                if !permitted() || device_id().as_deref() != Some(&id) {
                    return None;
                }
                work(channels)
            })();
            CoUninitialize();
            result
        }
    }

    pub fn list(permitted: &dyn Fn() -> bool) -> Listing {
        with_sessions(permitted, |all| {
            Some(ordered(all.into_iter().map(|(row, _)| row).collect()))
        })
        .unwrap_or(Listing::Unavailable)
    }

    pub fn change(
        saved: &Channel,
        change: Change,
        permitted: &dyn Fn() -> bool,
    ) -> Option<Channel> {
        with_sessions(permitted, |all| {
            let (current, volume) = all.into_iter().find(|(row, _)| saved.same(row))?;
            change_level(saved, current, volume, change, || {
                device_id().as_deref() == Some(&saved.id.device) && permitted()
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    #[derive(Default)]
    struct Volume {
        level: Cell<f32>,
        muted: Cell<bool>,
        writes: Cell<u32>,
    }
    impl crate::audio::Endpoint for &Volume {
        fn sample(&self) -> Option<(f32, bool)> {
            Some((self.level.get(), self.muted.get()))
        }
        fn set_level(&self, value: f32) -> Option<()> {
            self.writes.set(self.writes.get() + 1);
            self.level.set(value);
            Some(())
        }
        fn set_muted(&self, value: bool) -> Option<()> {
            self.writes.set(self.writes.get() + 1);
            self.muted.set(value);
            Some(())
        }
    }

    #[test]
    fn only_application_labels_are_shown_in_the_mixer() {
        assert_eq!(app_name("AudioDG.EXE", Some("Sound".into())), None);
        assert_eq!(app_name("audiodg.exe", None), None);
        assert_eq!(
            app_name("Player.EXE", Some(" @resource".into())).as_deref(),
            Some("Player")
        );
        assert_eq!(
            app_name("app.exe", Some("Música".into())).as_deref(),
            Some("Música")
        );
        assert_eq!(
            app_name("app.exe", Some(r"C:\users\example".into())).as_deref(),
            Some("app")
        );
    }

    #[test]
    fn only_the_same_session_output_and_owner_can_receive_a_change() {
        let volume = Volume::default();
        let demo = Listing::demo();
        let row = demo.at(0).unwrap();
        for field in 0..5 {
            let mut other = row.clone();
            match field {
                0 => other.id.pid += 1,
                1 => other.id.device.push('1'),
                2 => other.id.instance.push('2'),
                3 => other.image.push('3'),
                _ => {}
            }
            let allowed = field != 4;
            assert!(change_level(row, other, &volume, Change::Toggle, || allowed).is_none());
        }
        assert_eq!(volume.writes.get(), 0);
    }

    #[test]
    fn levels_use_fresh_values_preserve_mute_and_keep_rows_in_place() {
        let volume = Volume::default();
        volume.level.set(0.98);
        volume.muted.set(true);
        let mut demo = Listing::demo();
        let row = demo.at(0).unwrap().clone();
        let mut changed =
            change_level(&row, row.clone(), &volume, Change::Step(5), || true).unwrap();
        assert_eq!((changed.level, changed.muted), (100, true));
        assert!(demo.update(&changed));
        assert_eq!(demo.at(1).unwrap().level, 35);
        changed = change_level(&row, changed, &volume, Change::Toggle, || true).unwrap();
        assert!(!changed.muted);
        changed.id.instance.push('1');
        assert!(!demo.update(&changed));
        assert!(demo.at(0).unwrap().muted);
    }

    #[test]
    fn repeated_taps_coalesce_without_reordering_mutes_or_apps() {
        let demo = Listing::demo();
        let (a, b) = (demo.at(0).unwrap(), demo.at(1).unwrap());
        let mut queue = Queue::default();
        for _ in 0..40 {
            assert!(queue.push(a, Change::Step(-5)));
        }
        for (row, change) in [
            (a, Change::Step(5)),
            (b, Change::Step(5)),
            (b, Change::Toggle),
            (b, Change::Step(5)),
        ] {
            assert!(queue.push(row, change));
        }
        for (row, change) in [
            (a, Change::Step(-100)),
            (a, Change::Step(5)),
            (b, Change::Step(5)),
            (b, Change::Toggle),
            (b, Change::Step(5)),
        ] {
            let (current, command) = queue.pop().unwrap();
            assert!(row.same(&current));
            assert_eq!(change, command);
        }
        assert!(queue.pop().is_none());
    }

    #[test]
    fn empty_failure_and_multiple_sessions_of_one_app_are_distinct() {
        assert_eq!(Listing::Loading.count(), 0);
        assert_eq!(Listing::Unavailable.count(), 1);
        assert_eq!(ordered(vec![]).count(), 1);
        let mut rows = Listing::demo().channels().to_vec();
        rows[0].name = "Music".into();
        rows[1].name = "Music".into();
        rows[0].playing = false;
        let sorted = ordered(rows);
        assert_eq!(sorted.at(0).unwrap().name, "Music");
        assert!(sorted.channels().iter().any(|r| r.name == "Music · 2"));
        assert!(!sorted.at(0).unwrap().same(sorted.at(1).unwrap()));
    }
}
