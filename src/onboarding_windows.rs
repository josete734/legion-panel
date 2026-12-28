//! Installed copies remember only that the assistant was dismissed. All
//! readings and audio are transient. Hardware enumeration never activates
//! an audio stream. File trials use new, delete-on-close NTFS files only.
use super::{Endpoint, Equipment};
use crate::{
    distribution, files, installer,
    launch::{self, Folder},
    maintenance::windows as local,
    neo_link, rescue, shell_policy, startup,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eMultimedia, eRender},
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
};
use windows_sys::Win32::{Storage::FileSystem::*, UI::WindowsAndMessaging::*};

const MARKER: &str = "bienvenida-v1.dat";
const DISMISSED: &[u8] = b"LegionPanel/Welcome/1\n";

fn seen(root: &Path, disk: u8) -> bool {
    let Some(_pins) = local::pin(root, disk) else {
        return false;
    };
    let Some(mut f) = local::ordinary(&root.join(MARKER), false) else {
        return false;
    };
    let mut buffer = [0; DISMISSED.len()];
    let len = DISMISSED.len() as u64;
    f.metadata().is_ok_and(|m| m.len() == len)
        && local::allocation(&f, len).is_some()
        && f.read_exact(&mut buffer).is_ok()
        && buffer == DISMISSED
}

pub fn first_run() -> Result<bool, &'static str> {
    Ok(installer::windows::installed()?
        && !local::local_root()
            .zip(local::system_disk())
            .is_some_and(|(path, disk)| seen(&path, disk)))
}

pub fn dismiss(permitted: &dyn Fn() -> bool) -> bool {
    match installer::windows::installed() {
        Ok(false) => return true,
        Err(_) => return false,
        Ok(true) => {}
    }
    local::local_root()
        .zip(local::system_disk())
        .is_some_and(|(root, disk)| mark(&root, disk, permitted).is_some())
}

fn mark(root: &Path, disk: u8, permitted: &dyn Fn() -> bool) -> Option<()> {
    if seen(root, disk) {
        return Some(());
    }
    let _parent = local::pin(root.parent()?, disk)?;
    if !permitted() {
        return None;
    }
    if !root.try_exists().ok()? {
        fs::create_dir(root).ok()?;
    }
    let _pins = local::pin(root, disk)?;
    let path = root.join(MARKER);
    if !permitted() {
        return None;
    }
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(FILE_GENERIC_WRITE | DELETE)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&path)
        .ok()?;
    if files::identity(&file).is_err()
        || !permitted()
        || file.write_all(DISMISSED).is_err()
        || file.sync_all().is_err()
    {
        files::discard(&file, &path);
        return None;
    }
    drop(file);
    seen(root, disk).then_some(())
}

fn digitizer(flags: u32, points: i32) -> Option<u32> {
    (flags & NID_READY != 0
        && flags & (NID_INTEGRATED_TOUCH | NID_EXTERNAL_TOUCH) != 0
        && points > 0)
        .then_some(points as u32)
}
pub fn touch() -> Option<u32> {
    // SAFETY: capability flags only. No driver, hook or calibration changes.
    unsafe {
        digitizer(
            GetSystemMetrics(SM_DIGITIZER) as u32,
            GetSystemMetrics(SM_MAXIMUMTOUCHES),
        )
    }
}

fn endpoints() -> (Endpoint, Endpoint) {
    // SAFETY: balance only a successful initialization. All enumerator
    // interfaces are released on this worker before the apartment closes.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return (Endpoint::Unknown, Endpoint::Unknown);
        }
        let result = if let Ok(devices) = CoCreateInstance::<_, IMMDeviceEnumerator>(
            &MMDeviceEnumerator,
            None,
            CLSCTX_INPROC_SERVER,
        ) {
            let device = |flow| match devices.GetDefaultAudioEndpoint(flow, eMultimedia) {
                Ok(_) => Endpoint::Found,
                Err(e) if e.code().0 == 0x80070490_u32 as i32 => Endpoint::Missing,
                Err(_) => Endpoint::Unknown,
            };
            (device(eCapture), device(eRender))
        } else {
            (Endpoint::Unknown, Endpoint::Unknown)
        };
        CoUninitialize();
        result
    }
}

fn temporary(path: &Path) -> Option<File> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_DELETE_ON_CLOSE)
        .open(path)
        .ok()
}

fn trial(folder: &Path, disk: u8, tag: &str, permitted: &dyn Fn() -> bool) -> Option<()> {
    let _pins = local::pin(folder, disk)?;
    let path = |suffix: &str| folder.join(format!("LegionPanel-{tag}.{suffix}"));
    let (a, b, c) = (path("source"), path("part"), path("verified"));
    let bytes = [0x5a_u8; 32 * 1024];
    if !permitted() {
        return None;
    }
    let mut source = temporary(&a)?;
    let original = files::identity(&source).ok()?;
    source.write_all(&bytes).ok()?;
    source.sync_all().ok()?;
    source.rewind().ok()?;
    if !permitted() {
        return None;
    }
    let mut copy = temporary(&b)?;
    let receipt = files::identity(&copy).ok()?;
    if receipt == original || std::io::copy(&mut source, &mut copy).ok()? != bytes.len() as u64 {
        return None;
    }
    copy.sync_all().ok()?;
    if !permitted() {
        return None;
    }
    files::rename(&copy, &b, &c).ok()?;
    copy.rewind().ok()?;
    let mut actual = [0; 32 * 1024];
    copy.read_exact(&mut actual).ok()?;
    if actual != bytes || files::identity(&copy).ok()? != receipt {
        return None;
    }
    drop(copy);
    drop(source);
    (permitted()
        && [a, b, c].into_iter().all(|p| {
            fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        }))
    .then_some(())
}

fn sample_copy(disk: u8, permitted: &dyn Fn() -> bool) -> Option<()> {
    let temp = launch::known_folder(Folder::Local)?.join("Temp");
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    trial(
        &temp,
        disk,
        &format!("{}-{time}", std::process::id()),
        permitted,
    )
}

pub fn scan(permitted: &dyn Fn() -> bool) -> Option<Equipment> {
    if !permitted() {
        return None;
    }
    let package = match installer::windows::installed() {
        Ok(true) => true,
        Ok(false) => distribution::current_package(),
        Err(_) => false,
    };
    if !permitted() {
        return None;
    }
    let build = shell_policy::system_build();
    let explorer = shell_policy::configuration() == shell_policy::Policy::Default
        && rescue::windows::inspect() == rescue::Desktop::Ready;
    let startup = startup::settle(None, permitted).unwrap_or_default();
    if !permitted() {
        return None;
    }
    let disk = local::system_disk();
    let free = disk.and_then(local::space).map(|s| s.free);
    let local_copy = disk.and_then(|d| sample_copy(d, permitted)).is_some();
    if !permitted() {
        return None;
    }
    let (microphone, speaker) = endpoints();
    let paired = neo_link::linked();
    let runtime = neo_link::runtime_present();
    permitted().then_some(Equipment {
        build,
        package,
        explorer,
        startup,
        free,
        local_copy,
        microphone,
        speaker,
        paired,
        runtime,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, path::PathBuf};
    fn scratch() -> (PathBuf, u8) {
        let disk = local::system_disk().unwrap();
        let base = std::env::temp_dir();
        let _hold = local::pin(&base, disk).unwrap();
        let folder = base.join(format!(
            "LP-welcome-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&folder).unwrap();
        (folder, disk)
    }

    #[test]
    fn touch_readiness_requires_a_touch_capable_digitizer_not_just_a_pen() {
        for flag in [
            0,
            NID_READY,
            NID_READY | NID_EXTERNAL_PEN,
            NID_READY | NID_INTEGRATED_PEN,
            NID_EXTERNAL_TOUCH,
            NID_MULTI_INPUT,
        ] {
            assert_eq!(digitizer(flag, 10), None);
        }
        for kind in [NID_EXTERNAL_TOUCH, NID_INTEGRATED_TOUCH] {
            assert_eq!(digitizer(NID_READY | kind, 10), Some(10));
            assert_eq!(digitizer(NID_READY | kind, 0), None);
            assert_eq!(digitizer(NID_READY | kind, -1), None);
        }
    }

    #[test]
    fn user_acknowledgement_is_idempotent_and_never_overwrites_a_foreign_file() {
        let (root, disk) = scratch();
        let file = root.join(MARKER);
        assert!(!seen(&root, disk));
        assert_eq!(mark(&root, disk, &|| false), None);
        assert!(!file.exists());
        fs::write(&file, b"private").unwrap();
        assert_eq!(mark(&root, disk, &|| true), None);
        assert!(!seen(&root, disk));
        assert_eq!(fs::read(&file).unwrap(), b"private");
        fs::remove_file(&file).unwrap();
        let calls = Cell::new(0);
        assert_eq!(
            mark(&root, disk, &|| {
                let n = calls.get();
                calls.set(n + 1);
                n != 2
            }),
            None
        );
        assert!(!file.exists());
        mark(&root, disk, &|| true).unwrap();
        assert!(seen(&root, disk));
        mark(&root, disk, &|| panic!("no second write")).unwrap();
        assert_eq!(fs::read(&file).unwrap(), DISMISSED);
        fs::remove_file(file).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn file_test_checks_the_renamed_object_and_leaves_no_files_on_cancel() {
        let (root, disk) = scratch();
        for n in 0..=4 {
            let count = Cell::new(0);
            let result = trial(&root, disk, "demo", &|| {
                let i = count.get();
                count.set(i + 1);
                i < n
            });
            assert_eq!(result.is_some(), n == 4, "gate {n}");
            assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        }
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn file_trial_never_replaces_a_preexisting_file_at_any_stage() {
        let (root, disk) = scratch();
        for name in ["source", "part", "verified"] {
            let path = root.join(format!("LegionPanel-collision.{name}"));
            fs::write(&path, b"untouched").unwrap();
            assert!(trial(&root, disk, "collision", &|| true).is_none());
            assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
            assert_eq!(fs::read(&path).unwrap(), b"untouched");
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn a_cancelled_scan_has_no_automatic_fallback() {
        assert!(scan(&|| false).is_none());
    }
}
