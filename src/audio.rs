//! Default Windows playback volume. The host initializes COM on the calling
//! UI thread with COINIT_APARTMENTTHREADED and owns its matching CoUninitialize.
//! Each operation opens the current output device and releases it before returning.

trait Endpoint {
    fn sample(&self) -> Option<(f32, bool)>;
    fn set_level(&self, value: f32) -> Option<()>;
    fn set_muted(&self, muted: bool) -> Option<()>;
}

enum Command {
    Read,
    Step(i8),
    Toggle,
}

fn status(device: &impl Endpoint) -> Option<(u8, bool)> {
    let (value, muted) = device.sample()?;
    if !(0.0..=1.0).contains(&value) {
        return None;
    }
    Some(((value * 100.0).round() as u8, muted))
}

fn apply(
    device: Option<impl Endpoint>,
    command: Command,
    permitted: impl FnOnce() -> bool,
) -> Option<(u8, bool)> {
    let device = device?;
    let (level, muted) = status(&device)?;
    match command {
        Command::Read => return Some((level, muted)),
        Command::Step(delta) => {
            let target = level.saturating_add_signed(delta).min(100);
            if level == target {
                return Some((level, muted));
            }
            if !permitted() {
                return None;
            }
            device.set_level(f32::from(target) / 100.0)?;
        }
        Command::Toggle => {
            if !permitted() {
                return None;
            }
            device.set_muted(!muted)?;
        }
    }
    // Read the same endpoint back, including hardware-specific quantization.
    status(&device)
}

#[cfg(windows)]
mod system {
    use super::Endpoint;
    use std::ptr::null;
    use windows::Win32::{
        Media::Audio::{
            Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
            eRender,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    };

    pub(super) fn output() -> Option<IAudioEndpointVolume> {
        // SAFETY: the calling UI thread owns the COM apartment. All returned
        // interfaces are owned windows-rs values local to this operation.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER).ok()?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
            device.Activate(CLSCTX_INPROC_SERVER, None).ok()
        }
    }

    impl Endpoint for IAudioEndpointVolume {
        fn sample(&self) -> Option<(f32, bool)> {
            // SAFETY: self is live on the calling apartment for both queries.
            unsafe {
                Some((
                    self.GetMasterVolumeLevelScalar().ok()?,
                    self.GetMute().ok()?.as_bool(),
                ))
            }
        }

        fn set_level(&self, value: f32) -> Option<()> {
            // SAFETY: the scalar is in [0, 1]. The event context is optional.
            unsafe { self.SetMasterVolumeLevelScalar(value, null()).ok() }
        }

        fn set_muted(&self, muted: bool) -> Option<()> {
            // SAFETY: no context is required when no listener is registered.
            unsafe { self.SetMute(muted, null()).ok() }
        }
    }
}

#[cfg(windows)]
pub fn read() -> Option<(u8, bool)> {
    apply(system::output(), Command::Read, || true)
}

/// Adjust in percentage points, preserving mute.
#[cfg(windows)]
pub fn step(delta: i8, permitted: impl FnOnce() -> bool) -> Option<(u8, bool)> {
    apply(system::output(), Command::Step(delta), permitted)
}

#[cfg(windows)]
pub fn toggle(permitted: impl FnOnce() -> bool) -> Option<(u8, bool)> {
    apply(system::output(), Command::Toggle, permitted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    #[cfg(windows)]
    fn core_audio_abi() {
        use std::mem::{offset_of, size_of};
        use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume_Vtbl as Volume;
        use windows::core::{GUID, IUnknown_Vtbl};
        let word = size_of::<usize>();
        assert_eq!(size_of::<GUID>(), 16);
        assert_eq!(offset_of!(IUnknown_Vtbl, Release), 2 * word);
        assert_eq!(offset_of!(Volume, SetMasterVolumeLevelScalar), 7 * word);
        assert_eq!(offset_of!(Volume, GetMasterVolumeLevelScalar), 9 * word);
        assert_eq!(offset_of!(Volume, SetMute), 14 * word);
        assert_eq!(offset_of!(Volume, GetMute), 15 * word);
    }

    #[derive(Default)]
    struct Fake {
        level: Cell<f32>,
        muted: Cell<bool>,
        releases: Cell<u32>,
        disconnected: Cell<bool>,
    }

    struct Handle<'a>(&'a Fake);
    impl Drop for Handle<'_> {
        fn drop(&mut self) {
            self.0.releases.set(self.0.releases.get() + 1);
        }
    }
    impl Endpoint for Handle<'_> {
        fn sample(&self) -> Option<(f32, bool)> {
            (!self.0.disconnected.get()).then_some((self.0.level.get(), self.0.muted.get()))
        }

        fn set_level(&self, level: f32) -> Option<()> {
            // Simulate hardware rounding to even percentages.
            self.0.level.set((level * 50.0).round() / 50.0);
            Some(())
        }

        fn set_muted(&self, muted: bool) -> Option<()> {
            self.0.muted.set(muted);
            Some(())
        }
    }

    #[test]
    fn device_readback_preserves_mute_clamps_steps_and_releases_once() {
        let fake = Fake::default();
        fake.level.set(0.5);
        fake.muted.set(true);
        let run = |cmd| apply(Some(Handle(&fake)), cmd, || true);
        assert_eq!(run(Command::Read), Some((50, true)));
        assert_eq!(run(Command::Step(5)), Some((56, true)));
        assert_eq!(run(Command::Step(i8::MIN)), Some((0, true)));
        assert_eq!(run(Command::Toggle), Some((0, false)));
        assert_eq!(run(Command::Step(i8::MAX)), Some((100, false)));
        assert_eq!(fake.releases.get(), 5);
    }

    #[test]
    fn unavailable_device_is_not_dereferenced() {
        assert_eq!(apply(None::<Handle>, Command::Toggle, || true), None);
        let fake = Fake::default();
        fake.disconnected.set(true);
        assert_eq!(apply(Some(Handle(&fake)), Command::Toggle, || true), None);
        assert!(!fake.muted.get());
        assert_eq!(fake.releases.get(), 1);
    }

    #[test]
    fn invalid_volume_prevents_changes() {
        let fake = Fake::default();
        for level in [f32::NAN, -0.01, 1.01, f32::INFINITY] {
            fake.level.set(level);
            assert_eq!(apply(Some(Handle(&fake)), Command::Toggle, || true), None);
            assert!(!fake.muted.get());
        }
    }

    #[test]
    fn focus_lost_during_lookup_cannot_change_volume_or_mute() {
        let fake = Fake::default();
        fake.level.set(0.7);
        for cmd in [Command::Toggle, Command::Step(5), Command::Step(-5)] {
            assert_eq!(apply(Some(Handle(&fake)), cmd, || false), None);
            assert_eq!(fake.level.get(), 0.7);
            assert!(!fake.muted.get());
        }
        assert_eq!(fake.releases.get(), 3);
    }
}
