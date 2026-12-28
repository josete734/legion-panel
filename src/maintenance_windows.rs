//! No drive enumeration. Inspect only the real Windows volume and the
//! existing per-user LegionPanel directory, pinning parents during cleanup.
use super::*;
use crate::{files, launch};
use std::{
    fs::{self, File},
    io::Read,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::null_mut,
    time::{Duration, SystemTime},
};
use windows_sys::Win32::{
    Foundation::{FILETIME, HANDLE},
    Storage::FileSystem::*,
    System::{SystemInformation::GetSystemWindowsDirectoryW, Threading::*},
};

const WEEK: Duration = Duration::from_secs(7 * 86400);
const MAX_TEMPORARIES: usize = 32;
const MAX_ENTRIES: usize = 128;
type Id = (u64, u128);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ticket {
    folder: Id,
    name: String,
    group: usize,
    file: Id,
    modified: u64,
    created: u64,
    length: u64,
    allocation: u64,
}

pub(crate) fn system_disk() -> Option<u8> {
    let mut buffer = [0u16; 512];
    // SAFETY: all buffers include space for their terminators. Reject
    // redirects before any IO, even if a mapped drive reports fixed media.
    unsafe {
        let n = GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) as usize;
        if !(3..buffer.len()).contains(&n) || buffer[1..3] != [58, 92] {
            return None;
        }
        let letter = u8::try_from(buffer[0]).ok()?.to_ascii_uppercase();
        if !letter.is_ascii_uppercase() {
            return None;
        }
        let device = [letter as u16, 58, 0];
        let root = [letter as u16, 58, 92, 0];
        if QueryDosDeviceW(device.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) == 0 {
            return None;
        }
        let end = buffer.iter().position(|&w| w == 0)?;
        if !files::disk_mapping(&String::from_utf16(&buffer[..end]).ok()?)
            || GetDriveTypeW(root.as_ptr()) != 3
        {
            return None;
        }
        Some(letter)
    }
}

pub(crate) fn space(letter: u8) -> Option<Space> {
    let root = [letter as u16, 58, 92, 0];
    let (mut free, mut total) = (0, 0);
    // SAFETY: one validated local drive only, query space for the user.
    let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, null_mut()) };
    (ok != 0 && total > 0 && free <= total).then_some(Space {
        disk: letter as char,
        free,
        total,
    })
}

pub(crate) fn local_root() -> Option<PathBuf> {
    Some(launch::favorites_path()?.parent()?.to_path_buf())
}

pub(crate) fn pin(dir: &Path, letter: u8) -> Option<(Vec<File>, Id)> {
    let mut parts = dir.components();
    let Component::Prefix(prefix) = parts.next()? else {
        return None;
    };
    if prefix.kind() != Prefix::Disk(letter)
        || parts.next()? != Component::RootDir
        || !parts.all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let chain = files::lock_chain(dir).ok()?;
    let id = files::identity(chain.last()?).ok()?;
    Some((chain, id))
}

/// Read from handles with no delete/write sharing. Refuse all reparse,
/// compressed, encrypted, cloud and non-ordinary attributes. Never hydrate.
pub(crate) fn ordinary(path: &Path, deleting: bool) -> Option<File> {
    let plain = |m: &fs::Metadata| {
        m.is_file() && m.file_attributes() & !(FILE_ATTRIBUTE_NORMAL | FILE_ATTRIBUTE_ARCHIVE) == 0
    };
    if !plain(&fs::symlink_metadata(path).ok()?) {
        return None;
    }
    let file = fs::OpenOptions::new()
        .access_mode(FILE_READ_DATA | FILE_READ_ATTRIBUTES | if deleting { DELETE } else { 0 })
        .share_mode(if deleting { 0 } else { FILE_SHARE_READ })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    if !plain(&file.metadata().ok()?) {
        return None;
    }
    files::identity(&file).ok()?; // also rejects multiple hard links
    Some(file)
}

/// One unnamed, ordinary data stream only. A second stream could hold
/// unrelated data even when the file's visible bytes are identical.
pub(crate) fn allocation(file: &File, length: u64) -> Option<u64> {
    let mut words = [0u64; 64];
    let ptr = words.as_mut_ptr().cast::<FILE_STREAM_INFO>();
    // SAFETY: 8-byte aligned storage is larger than the fixed header and
    // the seven UTF-16 code units compared below. Reject truncated output.
    unsafe {
        if GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStreamInfo,
            ptr.cast(),
            size_of_val(&words) as u32,
        ) == 0
        {
            return None;
        }
        let name = "::$DATA".encode_utf16();
        if (*ptr).NextEntryOffset != 0
            || (*ptr).StreamNameLength != 14
            || (*ptr).StreamSize != length as i64
        {
            return None;
        }
        let start = (&raw const (*ptr).StreamName).cast::<u16>();
        if !std::slice::from_raw_parts(start, 7)
            .iter()
            .copied()
            .eq(name)
        {
            return None;
        }
        u64::try_from((*ptr).StreamAllocationSize).ok()
    }
}

struct Checked {
    ticket: Ticket,
    temporary: File,
    // Pin the live version until the disposition is set.
    _live: File,
}

fn check(dir: &Path, folder: Id, name: &str, now: SystemTime, deleting: bool) -> Option<Checked> {
    let group = category(name)?;
    let temporary = ordinary(&dir.join(name), deleting)?;
    let m = temporary.metadata().ok()?;
    if m.len() > MAX_BYTES[group]
        || m.len() == 0
        || now.duration_since(m.modified().ok()?).ok()? <= WEEK
        || now.duration_since(m.created().ok()?).ok()? <= WEEK
    {
        return None;
    }
    let ticket = Ticket {
        folder,
        name: name.into(),
        group,
        file: files::identity(&temporary).ok()?,
        modified: m.last_write_time(),
        created: m.creation_time(),
        length: m.len(),
        allocation: allocation(&temporary, m.len())?,
    };
    let live = ordinary(&dir.join(SAVED[group]), false)?;
    if live.metadata().ok()?.len() != m.len() || files::identity(&live).ok()? == ticket.file {
        return None;
    }
    let mut a = Vec::new();
    let mut b = Vec::new();
    (&temporary).take(m.len() + 1).read_to_end(&mut a).ok()?;
    (&live).take(m.len() + 1).read_to_end(&mut b).ok()?;
    if a.len() as u64 != m.len() || !duplicate(group, &a, &b) {
        return None;
    }
    Some(Checked {
        ticket,
        temporary,
        _live: live,
    })
}

fn inspect(dir: &Path, letter: u8, now: SystemTime, allow: &dyn Fn() -> bool) -> Option<Report> {
    if !allow() {
        return None;
    }
    let mut report = Report {
        space: space(letter),
        ..Default::default()
    };
    let Some((_chain, folder)) = pin(dir, letter) else {
        // A first run has no panel directory. Do not query or create one
        // after any parent failed validation.
        report.limited = true;
        return Some(report);
    };
    let mut inspected = 0;
    for (i, entry) in fs::read_dir(dir).ok()?.enumerate() {
        if i >= MAX_ENTRIES {
            report.limited = true;
            break;
        }
        let entry = entry.ok()?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if category(&name).is_none() {
            continue;
        }
        if inspected >= MAX_TEMPORARIES {
            report.limited = true;
            break;
        }
        inspected += 1;
        if !allow() {
            return None;
        }
        if let Some(item) = check(dir, folder, &name, now, false) {
            let g = &mut report.groups[item.ticket.group];
            g.count += 1;
            g.allocated = g.allocated.checked_add(item.ticket.allocation)?;
            report.tickets.push(item.ticket);
        } else {
            report.protected += 1;
        }
    }
    Some(report)
}

fn clean(
    dir: &Path,
    letter: u8,
    now: SystemTime,
    report: Report,
    groups: u8,
    allow: &dyn Fn() -> bool,
) -> Option<Report> {
    let (_pins, folder) = pin(dir, letter)?;
    let mut result = Outcome {
        before: Some(space(letter)?.free),
        ..Default::default()
    };
    for ticket in report.tickets {
        if groups & (1 << ticket.group) == 0 {
            continue;
        }
        if !allow() {
            return None;
        }
        if ticket.folder == folder
            && let Some(live) = check(dir, folder, &ticket.name, now, true)
            && live.ticket == ticket
            && allow()
            && files::discard(&live.temporary, &dir.join(&ticket.name))
        {
            result.removed += 1;
        } else {
            result.retained += 1;
        }
    }
    let mut report = inspect(dir, letter, now, allow)?;
    report.result = Some(result);
    Some(report)
}

pub fn execute(review: Option<(Report, u8)>, allow: &dyn Fn() -> bool) -> Option<Report> {
    if !allow() {
        return None;
    }
    let letter = system_disk()?;
    let dir = local_root()?;
    let now = SystemTime::now();
    match review {
        None => inspect(&dir, letter, now, allow),
        Some((report, mask)) => clean(&dir, letter, now, report, mask, allow),
    }
}

/// PROCESS_MEMORY_COUNTERS_EX (psapi.h), with only the final field needed.
#[repr(C)]
#[derive(Default)]
struct Counters {
    size: u32,
    faults: u32,
    working_set_quota_pagefile: [usize; 8],
    private: usize,
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn K32GetProcessMemoryInfo(process: HANDLE, counters: *mut Counters, size: u32) -> i32;
}

#[derive(Default)]
pub struct Meter {
    last: Option<(u64, u64)>,
}
impl Meter {
    pub fn sample(&mut self, time: u64) -> Usage {
        let mut counters = Counters {
            size: size_of::<Counters>() as u32,
            ..Default::default()
        };
        let mut times = [FILETIME::default(); 4];
        let ticks = |v: FILETIME| ((v.dwHighDateTime as u64) << 32) | v.dwLowDateTime as u64;
        // SAFETY: only the current process pseudo-handle, with live,
        // non-overlapping outputs and an explicitly sized C structure.
        unsafe {
            let process = GetCurrentProcess();
            let private = (K32GetProcessMemoryInfo(process, &mut counters, counters.size) != 0)
                .then_some(counters.private as u64);
            let ok = GetProcessTimes(
                process,
                &mut times[0],
                &mut times[1],
                &mut times[2],
                &mut times[3],
            );
            let current =
                (ok != 0).then(|| (time, ticks(times[2]).saturating_add(ticks(times[3]))));
            let cpu = self
                .last
                .zip(current)
                .and_then(|(a, b)| cpu_share(a, b, GetActiveProcessorCount(u16::MAX)));
            self.last = current;
            Usage { private, cpu }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DATA: &[u8] = b"v1 1 1 0 0 0 0 0 0 0 0\n";
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let id = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir =
                std::env::temp_dir().join(format!("lp-maintenance-{}-{id}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            let owner = Self(dir);
            fs::write(owner.0.join(SAVED[0]), DATA).unwrap();
            owner
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    fn later() -> SystemTime {
        SystemTime::now() + WEEK + Duration::from_secs(60)
    }

    #[test]
    fn explicit_cleanup_skips_current_writes_links_streams_and_nonduplicates() {
        let root = Scratch::new();
        let dir = &root.0;
        let disk = system_disk().unwrap();
        let p = |i| dir.join(format!("appearance.{i}.new"));
        for i in 1..=4 {
            fs::write(p(i), DATA).unwrap();
        }
        fs::write(dir.join("appearance.3.new:other"), b"keep me").unwrap();
        fs::hard_link(p(2), dir.join("other.txt")).unwrap();
        fs::write(p(4), b"v1 0 0 0\n").unwrap();
        fs::write(dir.join("unrelated.tmp"), DATA).unwrap();
        fs::write(
            dir.join("favorites.7.tmp"),
            b"legion-panel-favorites-v1\nid\n",
        )
        .unwrap();
        fs::write(dir.join(SAVED[1]), b"legion-panel-favorites-v1\nid\n").unwrap();
        assert_eq!(
            inspect(dir, disk, SystemTime::now(), &|| true)
                .unwrap()
                .selected(7)
                .count,
            0
        );
        let now = later();
        let r = inspect(dir, disk, now, &|| true).unwrap();
        assert!(r.space.is_some_and(|s| s.total > 0));
        assert_eq!(r.selected(7).count, 2, "{r:?}");
        assert_eq!(r.protected, 3);
        let after = clean(dir, disk, now, r, 1, &|| true).unwrap();
        assert_eq!(after.result.as_ref().unwrap().removed, 1);
        assert!(!p(1).exists());
        assert_eq!(fs::read(dir.join(SAVED[0])).unwrap(), DATA);
        for i in 2..=4 {
            assert!(p(i).is_file());
        }
        assert!(dir.join("favorites.7.tmp").exists());
        assert_eq!(
            fs::read(dir.join("appearance.3.new:other")).unwrap(),
            b"keep me"
        );
        assert!(dir.join("unrelated.tmp").exists());
        assert_eq!(after.selected(7).count, 1);
    }

    #[test]
    fn reviewed_identity_must_survive_until_disposition() {
        let root = Scratch::new();
        let dir = &root.0;
        let disk = system_disk().unwrap();
        let path = dir.join("appearance.47.new");
        fs::write(&path, DATA).unwrap();
        let now = later();
        let original = inspect(dir, disk, now, &|| true).unwrap();
        assert_eq!(original.selected(7).count, 1);
        assert!(clean(dir, disk, now, original.clone(), 1, &|| false).is_none());
        fs::rename(&path, dir.join("old.txt")).unwrap();
        fs::write(&path, DATA).unwrap();
        let result = clean(dir, disk, now, original, 1, &|| true).unwrap();
        assert_eq!(result.result.as_ref().unwrap().removed, 0);
        assert_eq!(result.result.as_ref().unwrap().retained, 1);
        assert_eq!(fs::read(&path).unwrap(), DATA);
        fs::write(dir.join(SAVED[0]), b"v1 keep me\n").unwrap();
        let after = clean(dir, disk, now, result, 1, &|| true).unwrap();
        assert_eq!(after.result.unwrap().removed, 0);
        assert_eq!(fs::read(path).unwrap(), DATA);
    }

    #[test]
    fn native_meter_reads_only_its_own_process() {
        let mut meter = Meter::default();
        let first = meter.sample(0);
        assert!(first.private.is_some_and(|n| n > 0));
        assert_eq!(first.cpu, None);
        assert!(meter.sample(1200).cpu.is_some_and(|n| n <= 1000));
    }
}
