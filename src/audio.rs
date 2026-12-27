//! Default Windows playback device. Callers initialize COM on their own
//! thread and keep the apartment alive until the operation returns.
//! Each operation opens the current output device and releases it before returning.

pub(crate) trait Endpoint {
    fn sample(&self) -> Option<(f32, bool)>;
    fn set_level(&self, value: f32) -> Option<()>;
    fn set_muted(&self, muted: bool) -> Option<()>;
}

pub(crate) enum Command {
    Read,
    Step(i8),
    Toggle,
}

pub(crate) fn status(device: &impl Endpoint) -> Option<(u8, bool)> {
    let (value, muted) = device.sample()?;
    if !(0.0..=1.0).contains(&value) {
        return None;
    }
    Some(((value * 100.0).round() as u8, muted))
}

pub(crate) fn apply(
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
            // As with the volume keys, turning it up brings the sound back.
            let unmute = muted && delta > 0;
            if level == target && !unmute {
                return Some((level, muted));
            }
            if !permitted() {
                return None;
            }
            if level != target {
                device.set_level(f32::from(target) / 100.0)?;
            }
            if unmute {
                device.set_muted(false)?;
            }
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

pub(crate) fn output_label(text: &str) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
            )
        })
        .filter(|c| !c.is_control() || c.is_whitespace())
        .collect();
    let name = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // Reject paths and endpoint identifiers before truncating. S/PDIF is a valid label.
    if name.is_empty()
        || name.contains(['\\', '{', '}'])
        || name.starts_with('/')
        || name.contains(":/")
        || (name.len() == 36 && name.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
    {
        return None;
    }
    Some(name.chars().take(64).collect())
}

#[cfg(windows)]
mod system {
    use super::Endpoint;
    use std::ptr::null;
    use windows::Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::{
            DEVICE_STATE_ACTIVE, Endpoints::IAudioEndpointVolume, IMMDevice, IMMDeviceEnumerator,
            MMDeviceEnumerator, eMultimedia, eRender,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CoCreateInstance, STGM_READ,
                StructuredStorage::PropVariantToString,
            },
            Variant::VT_LPWSTR,
        },
    };

    pub(crate) fn default_device() -> Option<IMMDevice> {
        // SAFETY: the calling thread owns the COM apartment. All returned
        // interfaces are owned windows-rs values local to this operation.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER).ok()?;
            devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()
        }
    }

    pub(super) fn output() -> Option<IAudioEndpointVolume> {
        // SAFETY: the device stays on the calling COM apartment.
        unsafe { default_device()?.Activate(CLSCTX_INPROC_SERVER, None).ok() }
    }

    /// Friendly name of the active multimedia output, if available.
    pub fn output_name() -> Option<String> {
        let device = default_device()?;
        let mut buffer = [0u16; 256];
        // SAFETY: the device, read-only store and owned PROPVARIANT stay on
        // the calling apartment. The conversion receives the full buffer length.
        unsafe {
            if device.GetState().ok()? != DEVICE_STATE_ACTIVE {
                return None;
            }
            let store = device.OpenPropertyStore(STGM_READ).ok()?;
            let value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
            if value.vt() != VT_LPWSTR {
                return None;
            }
            PropVariantToString(&value, &mut buffer).ok()?;
        }
        let end = buffer.iter().position(|&unit| unit == 0)?;
        super::output_label(&String::from_utf16(&buffer[..end]).ok()?)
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
pub(crate) use system::default_device;
#[cfg(windows)]
pub use system::output_name;

#[cfg(windows)]
pub fn read() -> Option<(u8, bool)> {
    apply(system::output(), Command::Read, || true)
}

/// Adjust in percentage points. Only turning it up ends a mute.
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
    fn output_name_is_a_bounded_single_line() {
        assert_eq!(
            output_label("  \u{202e}Salida\t S/PDIF\n (音声)\u{2069} ").as_deref(),
            Some("Salida S/PDIF (音声)")
        );
        assert_eq!(output_label(&"🎧".repeat(90)), Some("🎧".repeat(64)));
    }

    #[test]
    fn output_name_rejects_empty_labels_paths_and_device_ids() {
        for value in [
            " \t\u{200b}\0",
            r"C:\Audio\driver.dll",
            r"SWD\MMDEVAPI\speakers",
            "C:/Audio/driver.dll",
            "{0.0.0.00000000}.{a45c254e-df1c-4efd-8020-67d146a850e0}",
            "a45c254e-df1c-4efd-8020-67d146a850e0",
            &format!("{}\\hidden", "a".repeat(64)),
        ] {
            assert_eq!(output_label(value), None);
        }
    }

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
    fn device_readback_clamps_steps_ends_mute_only_upwards_and_releases_once() {
        let fake = Fake::default();
        fake.level.set(0.5);
        fake.muted.set(true);
        let run = |cmd| apply(Some(Handle(&fake)), cmd, || true);
        assert_eq!(run(Command::Read), Some((50, true)));
        assert_eq!(run(Command::Step(-5)), Some((46, true)));
        assert_eq!(run(Command::Step(0)), Some((46, true)));
        assert_eq!(run(Command::Step(5)), Some((52, false)));
        assert_eq!(run(Command::Step(i8::MIN)), Some((0, false)));
        assert_eq!(run(Command::Step(i8::MAX)), Some((100, false)));
        // Already at the top, there is still a mute to end.
        assert_eq!(run(Command::Toggle), Some((100, true)));
        assert_eq!(run(Command::Step(5)), Some((100, false)));
        assert_eq!(fake.releases.get(), 8);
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
        for muted in [false, true] {
            fake.level.set(0.7);
            fake.muted.set(muted);
            for cmd in [Command::Toggle, Command::Step(5), Command::Step(-5)] {
                assert_eq!(apply(Some(Handle(&fake)), cmd, || false), None);
                assert_eq!((fake.level.get(), fake.muted.get()), (0.7, muted));
            }
        }
        assert_eq!(fake.releases.get(), 6);
    }
}
