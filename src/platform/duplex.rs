//! WinMM, PCM16 mono 24 kHz. All device calls happen on one dedicated worker.
//! The driver callback only acknowledges ownership transfer with one atomic.
use legion_panel::{
    neo::{Call, Issue, PACKET, decode_audio, encode_audio},
    neo_link::Stream,
};
use std::{
    collections::VecDeque,
    ptr::NonNull,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows::{
    Win32::Media::{Audio::*, MM_WIM_DATA, MM_WOM_DONE},
    core::PSTR,
};

#[repr(C)]
struct Packet {
    header: WAVEHDR,
    returned: AtomicBool,
    pcm: [u8; PACKET],
}

unsafe extern "system" fn completed(_: usize, msg: u32, _: usize, header: usize, _: usize) {
    if matches!(msg, MM_WIM_DATA | MM_WOM_DONE) && header != 0 {
        // SAFETY: WAVEHDR is the first field. The worker keeps this allocation
        // live until the driver returns it and unprepare succeeds.
        unsafe {
            (*(header as *const Packet))
                .returned
                .store(true, Ordering::Release);
        }
    }
}

const SIZE: u32 = size_of::<WAVEHDR>() as u32;

#[derive(Clone, Copy)]
enum Device {
    Input(HWAVEIN),
    Output(HWAVEOUT),
}
struct Slot {
    data: NonNull<Packet>,
    device: Device,
}
impl Slot {
    fn new(device: Device, audio: &[u8]) -> Result<Self, Issue> {
        if audio.is_empty() || audio.len() > PACKET {
            return Err(Issue::Invalid);
        }
        let mut p = Box::new(Packet {
            header: WAVEHDR::default(),
            returned: AtomicBool::new(false),
            pcm: [0; PACKET],
        });
        p.pcm[..audio.len()].copy_from_slice(audio);
        p.header.dwBufferLength = audio.len() as u32;
        // SAFETY: the pair of addresses remains stable across queue moves.
        unsafe {
            let ptr = Box::into_raw(p);
            (*ptr).header.lpData = PSTR(std::ptr::addr_of_mut!((*ptr).pcm).cast());
            let h = ptr.cast();
            let prepared = match device {
                Device::Input(d) => waveInPrepareHeader(d, h, SIZE),
                Device::Output(d) => waveOutPrepareHeader(d, h, SIZE),
            };
            if prepared != 0 {
                drop(Box::from_raw(ptr));
                return Err(Issue::Audio);
            }
            let slot = Self {
                data: NonNull::new_unchecked(ptr),
                device,
            };
            let queued = match device {
                Device::Input(d) => waveInAddBuffer(d, h, SIZE),
                Device::Output(d) => waveOutWrite(d, h, SIZE),
            };
            if queued != 0 {
                (*ptr).returned.store(true, Ordering::Release);
                return Err(Issue::Audio);
            }
            Ok(slot)
        }
    }
    fn ready(&self) -> bool {
        // SAFETY: the callback writes only this atomic. Do not construct a
        // shared reference to the header or samples while owned by WinMM.
        unsafe { (*self.data.as_ptr()).returned.load(Ordering::Acquire) }
    }
    fn capture(&mut self) -> Result<String, Issue> {
        let Device::Input(d) = self.device else {
            return Err(Issue::Audio);
        };
        if !self.ready() {
            return Err(Issue::Audio);
        }
        // SAFETY: the callback returned the entire allocation. Requeue it
        // only after copying the completed buffer.
        unsafe {
            let p = self.data.as_ptr();
            if (*p).header.dwBytesRecorded != PACKET as u32 {
                return Err(Issue::Audio);
            }
            let frame = encode_audio(&(*p).pcm);
            (*p).header.dwBytesRecorded = 0;
            (*p).returned.store(false, Ordering::Release);
            if waveInAddBuffer(d, p.cast(), SIZE) != 0 {
                (*p).returned.store(true, Ordering::Release);
                return Err(Issue::Audio);
            }
            Ok(frame)
        }
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        // SAFETY: never free driver-owned memory, even on failed reset.
        if !self.ready() {
            return;
        }
        unsafe {
            let h = self.data.as_ptr().cast();
            let status = match self.device {
                Device::Input(d) => waveInUnprepareHeader(d, h, SIZE),
                Device::Output(d) => waveOutUnprepareHeader(d, h, SIZE),
            };
            if status == 0 {
                drop(Box::from_raw(self.data.as_ptr()));
            }
        }
    }
}
struct Devices {
    mic: HWAVEIN,
    speaker: HWAVEOUT,
    input: VecDeque<Slot>,
    output: VecDeque<Slot>,
    pending: VecDeque<Vec<u8>>,
    marks: VecDeque<(u64, String)>,
    submitted: u64,
    played: u64,
}
impl Devices {
    fn open(allow: &dyn Fn() -> bool) -> Result<Self, Issue> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: 24000,
            nAvgBytesPerSec: 48000,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let cb = Some(completed as *const () as usize);
        let mut d = Self {
            mic: HWAVEIN::default(),
            speaker: HWAVEOUT::default(),
            input: VecDeque::new(),
            output: VecDeque::new(),
            pending: VecDeque::new(),
            marks: VecDeque::new(),
            submitted: 0,
            played: 0,
        };
        // SAFETY: callback ABI is shared by waveIn and waveOut. No request
        // ever opens an input endpoint before the user and relay are ready.
        unsafe {
            if !allow()
                || waveOutOpen(
                    Some(&mut d.speaker),
                    WAVE_MAPPER,
                    &format,
                    cb,
                    None,
                    CALLBACK_FUNCTION,
                ) != 0
                || !allow()
                || waveInOpen(
                    Some(&mut d.mic),
                    WAVE_MAPPER,
                    &format,
                    cb,
                    None,
                    CALLBACK_FUNCTION,
                ) != 0
            {
                return Err(Issue::Audio);
            }
            for _ in 0..6 {
                d.input
                    .push_back(Slot::new(Device::Input(d.mic), &[0; PACKET])?);
            }
            if !allow() || waveInStart(d.mic) != 0 {
                return Err(Issue::Audio);
            }
        }
        Ok(d)
    }
    fn handle(&mut self, line: String) -> Result<(), Issue> {
        if line == "clear" {
            if unsafe { waveOutReset(self.speaker) } != 0 {
                return Err(Issue::Audio);
            }
            self.output.clear();
            self.pending.clear();
            self.marks.clear();
            self.played = self.submitted;
        } else if let Some(data) = line.strip_prefix("pcm ") {
            // The provider generates faster than playback. Buffer up to a
            // minute in userspace and lend at most eight packets to WinMM.
            if self.pending.len() >= 3000 {
                return Err(Issue::Interrupted);
            }
            self.pending.push_back(decode_audio(data)?);
            self.submitted += 1;
        } else if let Some(n) = line.strip_prefix("mark ")
            && n.parse::<u32>().is_ok()
            && self.marks.len() < 4096
        {
            self.marks.push_back((self.submitted, line));
        } else {
            return Err(Issue::Invalid);
        }
        Ok(())
    }
    fn step(&mut self, stream: &Stream, allow: &dyn Fn() -> bool) -> Result<(), Issue> {
        while self.output.front().is_some_and(Slot::ready) {
            self.output.pop_front();
            self.played += 1;
        }
        while self.output.len() < 8 {
            let Some(frame) = self.pending.pop_front() else {
                break;
            };
            self.output
                .push_back(Slot::new(Device::Output(self.speaker), &frame)?);
        }
        while self
            .marks
            .front()
            .is_some_and(|(seq, _)| *seq <= self.played)
        {
            if let Some((_, line)) = self.marks.pop_front() {
                stream.post(line)?;
            }
        }
        for _ in 0..self.input.len() {
            if !self.input.front().is_some_and(Slot::ready) {
                break;
            }
            let mut slot = self.input.pop_front().ok_or(Issue::Audio)?;
            let frame = slot.capture()?;
            self.input.push_back(slot);
            if !allow() {
                return Err(Issue::Cancelled);
            }
            stream.post(frame)?;
        }
        Ok(())
    }
}
impl Drop for Devices {
    fn drop(&mut self) {
        // Stop capture first. Reset returns pending buffers via callbacks.
        unsafe {
            if !self.mic.is_invalid() {
                waveInReset(self.mic);
                self.input.clear();
                waveInClose(self.mic);
            }
            if !self.speaker.is_invalid() {
                waveOutReset(self.speaker);
                self.output.clear();
                waveOutClose(self.speaker);
            }
        }
    }
}

pub(super) fn run(allow: &dyn Fn() -> bool, status: impl Fn(Call)) -> Result<(), Issue> {
    let mut stream = Stream::start(allow)?;
    let start = Instant::now();
    loop {
        if !allow() {
            return Err(Issue::Cancelled);
        }
        if let Some(line) = stream.next_line()? {
            if line != "ready" {
                return Err(Issue::Interrupted);
            }
            break;
        }
        if start.elapsed() > Duration::from_secs(22) {
            return Err(Issue::Timeout);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let mut devices = Devices::open(allow)?;
    status(Call::Live);
    while allow() {
        for _ in 0..12 {
            let Some(line) = stream.next_line()? else {
                break;
            };
            if line == "closed" {
                return Ok(());
            }
            devices.handle(line)?;
        }
        devices.step(&stream, allow)?;
        std::thread::sleep(Duration::from_millis(8));
    }
    Err(Issue::Cancelled)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buffered_reply_keeps_its_marks_without_touching_a_device() {
        let mut audio = Devices {
            mic: HWAVEIN::default(),
            speaker: HWAVEOUT::default(),
            input: VecDeque::new(),
            output: VecDeque::new(),
            pending: VecDeque::new(),
            marks: VecDeque::new(),
            played: 0,
            submitted: 0,
        };
        let frame = encode_audio(&[42; PACKET]);
        for i in 1..=3000 {
            audio.handle(frame.clone()).unwrap();
            audio.handle(format!("mark {i}")).unwrap();
            assert_eq!(audio.marks.back().unwrap().0, i);
        }
        assert!(audio.output.is_empty());
        assert_eq!(audio.pending.len(), 3000);
        assert_eq!(audio.handle(frame), Err(Issue::Interrupted));
        assert_eq!(audio.submitted, 3000);
    }
}
