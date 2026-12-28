//! Takes a ZIP apart. Whoever made it decides what it says, so no figure in it
//! reserves memory, no name leads out of a folder, and what is wrong in it can
//! only stop it.
use super::{BROKEN, CopyResult, FOREIGN, PROTECTED, error, reserved, valid_name};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    time::{Duration, SystemTime},
};

/// An index longer than this has over half a million files.
const INDEX: u64 = 64 << 20;
/// As far back as Deflate64 looks, which is what Windows itself uses over 2 GB.
/// The usual one looks half as far.
const WINDOW: usize = 1 << 16;
/// How much comes out before it is handed over.
const PIECE: usize = 1 << 18;

pub struct Archive<'a> {
    file: &'a fs::File,
    /// The description of every member, one after another.
    index: Vec<u8>,
    /// What there is in the file before the ZIP.
    before: u64,
}

pub struct Member {
    /// The folders down to it and its own name, all of them legal.
    pub path: Vec<String>,
    pub folder: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    method: u16,
    crc: u32,
    packed: u64,
    at: u64,
}

/// Exactly that much. It takes memory as it is read, not as it is asked for.
fn part(mut file: &fs::File, at: u64, len: u64) -> CopyResult<Vec<u8>> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(at)).map_err(|_| BROKEN)?;
    file.take(len).read_to_end(&mut bytes).map_err(error)?;
    if bytes.len() as u64 != len {
        return Err(BROKEN);
    }
    Ok(bytes)
}

fn number<const N: usize>(bytes: &[u8], at: usize) -> CopyResult<u64> {
    let bytes: &[u8; N] = bytes
        .get(at..)
        .and_then(<[u8]>::first_chunk)
        .ok_or(BROKEN)?;
    Ok(bytes.iter().rfold(0, |n, byte| n << 8 | u64::from(*byte)))
}

/// What the additional data of a member has under that tag.
fn extra(mut bytes: &[u8], tag: u64) -> Option<&[u8]> {
    loop {
        let len = number::<2>(bytes, 2).ok()? as usize;
        let data = bytes.get(4..4 + len)?;
        if number::<2>(bytes, 0) == Ok(tag) {
            return Some(data);
        }
        bytes = &bytes[4 + len..];
    }
}

impl<'a> Archive<'a> {
    pub fn open(file: &'a fs::File) -> CopyResult<Self> {
        let len = file.metadata().map_err(error)?.len();
        // At the very end, except for a comment, it says where the index is.
        let start = len.saturating_sub(20 + 22 + 0xffff);
        let tail = part(file, start, len - start)?;
        let at = tail
            .windows(22)
            .rposition(|end| end.starts_with(b"PK\x05\x06"))
            .ok_or(BROKEN)?;
        let end = &tail[at..];
        let (mut size, mut offset) = (number::<4>(end, 12)?, number::<4>(end, 16)?);
        let mut stop = start + at as u64;
        // Over 4 GB or 65535 files, it says it in another place.
        if let Some(locator) = at.checked_sub(20).map(|from| &tail[from..])
            && locator.starts_with(b"PK\x06\x07")
        {
            stop = number::<8>(locator, 8)?;
            let end = part(file, stop, 56)?;
            if !end.starts_with(b"PK\x06\x06") {
                return Err(BROKEN);
            }
            (size, offset) = (number::<8>(&end, 40)?, number::<8>(&end, 48)?);
        }
        let begin = stop.checked_sub(size).ok_or(BROKEN)?;
        let before = begin.checked_sub(offset).ok_or(BROKEN)?;
        if size > INDEX {
            return Err(FOREIGN);
        }
        Ok(Self {
            file,
            index: part(file, begin, size)?,
            before,
        })
    }

    /// Those that matter, in order, until something is wrong.
    pub fn members(&self) -> impl Iterator<Item = CopyResult<Member>> {
        let mut rest = &self.index[..];
        std::iter::from_fn(move || {
            // It may be signed.
            if rest.is_empty() || rest.starts_with(b"PK\x05\x05") {
                return None;
            }
            let member = self.member(&mut rest);
            if member.is_err() {
                rest = &[];
            }
            Some(member)
        })
        // The folder that they all go in, and what only a Mac understands.
        .filter(|member| {
            !member
                .as_ref()
                .is_ok_and(|m| m.path.first().is_none_or(|name| name == "__MACOSX"))
        })
    }

    fn member(&self, rest: &mut &[u8]) -> CopyResult<Member> {
        let head = *rest;
        if !head.starts_with(b"PK\x01\x02") {
            return Err(BROKEN);
        }
        let mut after = head.get(46..).ok_or(BROKEN)?;
        let mut next = |len_at| {
            let len = number::<2>(head, len_at)? as usize;
            let (data, left) = after.split_at_checked(len).ok_or(BROKEN)?;
            after = left;
            Ok(data)
        };
        let (name, extras, _) = (next(28)?, next(30)?, next(32)?);
        *rest = after;
        // Its content, or the index itself.
        if number::<2>(head, 8)? & (1 | 1 << 13) != 0 {
            return Err(PROTECTED);
        }
        let method = number::<2>(head, 10)? as u16;
        if !matches!(method, 0 | 8 | 9) {
            return Err(FOREIGN);
        }
        // Only what does not fit in its place is here, and in this order.
        let mut long = extra(extras, 1).unwrap_or_default();
        let mut figure = |at| {
            let short = number::<4>(head, at)?;
            if short != u64::from(u32::MAX) {
                return Ok(short);
            }
            let value = number::<8>(long, 0)?;
            long = &long[8..];
            Ok(value)
        };
        let (size, packed, at) = (figure(24)?, figure(20)?, figure(42)?);
        let folder = name.ends_with(b"/") || name.ends_with(b"\\");
        let path = path(name, extras);
        if path.is_empty() && !folder {
            return Err(BROKEN);
        }
        Ok(Member {
            path,
            folder,
            size,
            modified: modified(head, extras),
            method,
            crc: number::<4>(head, 16)? as u32,
            packed,
            at: self.before.wrapping_add(at),
        })
    }

    /// Hands it over in pieces, never more than it said it was. It is only good
    /// if this ends well.
    pub fn read(
        &self,
        member: &Member,
        keep: &mut dyn FnMut(&[u8]) -> CopyResult<()>,
    ) -> CopyResult<()> {
        let head = part(self.file, member.at, 30)?;
        if !head.starts_with(b"PK\x03\x04") {
            return Err(BROKEN);
        }
        let skip = 30 + number::<2>(&head, 26)? + number::<2>(&head, 28)?;
        let mut input = self.file;
        input
            .seek(SeekFrom::Start(member.at + skip))
            .map_err(error)?;
        let mut input = input.take(member.packed);
        let (mut sum, mut left) = (0, member.size);
        let mut check = |piece: &[u8]| {
            left = left.checked_sub(piece.len() as u64).ok_or(BROKEN)?;
            sum = crc(sum, piece);
            keep(piece)
        };
        if member.method == 0 {
            let mut piece = vec![0; PIECE];
            loop {
                match input.read(&mut piece).map_err(error)? {
                    0 => break,
                    n => check(&piece[..n])?,
                }
            }
        } else {
            inflate(input, member.method == 9, &mut check)?;
        }
        if left != 0 || sum != member.crc {
            return Err(BROKEN);
        }
        Ok(())
    }
}

/// The upper half of the letters of MS-DOS in Western Europe.
const DOS: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐\
└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u{ad}±‗¾¶§÷¸°¨·¹³²■\u{a0}";
/// A Mac writes the accent apart. Here it would be another name.
const ACCENTS: [(char, &str, &str); 7] = [
    ('\u{300}', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
    ('\u{301}', "aeiouyAEIOUY", "áéíóúýÁÉÍÓÚÝ"),
    ('\u{302}', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
    ('\u{303}', "anoANO", "ãñõÃÑÕ"),
    ('\u{308}', "aeiouyAEIOU", "äëïöüÿÄËÏÖÜ"),
    ('\u{30a}', "aA", "åÅ"),
    ('\u{327}', "cC", "çÇ"),
];

fn path(raw: &[u8], extras: &[u8]) -> Vec<String> {
    // Some write it in the letters of the machine and add it here in full.
    let unicode = extra(extras, 0x7075).and_then(|data| {
        let same = data.first() == Some(&1) && number::<4>(data, 1) == Ok(crc(0, raw).into());
        std::str::from_utf8(data.get(5..).filter(|_| same)?).ok()
    });
    // There is a flag to tell these two apart, that a Mac leaves out.
    let name = match unicode.or_else(|| std::str::from_utf8(raw).ok()) {
        Some(name) => name.to_owned(),
        None => raw
            .iter()
            .map(|&byte| match byte.checked_sub(128) {
                Some(n) => DOS.chars().nth(n.into()).unwrap_or('_'),
                None => byte.into(),
            })
            .collect(),
    };
    let mut whole = String::with_capacity(name.len());
    for c in name.chars() {
        let letter = ACCENTS.iter().find(|row| row.0 == c).and_then(|row| {
            let at = row.1.chars().position(|bare| whole.ends_with(bare))?;
            row.2.chars().nth(at)
        });
        if letter.is_some() {
            whole.pop();
        }
        whole.push(letter.unwrap_or(c));
    }
    whole
        .split(['/', '\\'])
        .filter(|name| !matches!(*name, "" | "."))
        .map(legal)
        .collect()
}

/// As close as Windows allows. «..» is one more name that it does not.
fn legal(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if reserved(c) { '_' } else { c })
        .collect();
    let name = name.replace(".{", "_{");
    let name = name
        .trim_start()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if name.starts_with('.') || valid_name(name) {
        name.into()
    } else {
        format!("_{name}")
    }
}

fn modified(head: &[u8], extras: &[u8]) -> Option<SystemTime> {
    let since = |start: SystemTime, seconds, nanos| {
        (seconds > 0).then(|| start.checked_add(Duration::new(seconds, nanos)))?
    };
    // That of Windows, in tenths of a microsecond since 1601.
    let exact = || {
        let ticks = number::<8>(extra(extra(extras, 10)?.get(4..)?, 1)?, 0).ok()?;
        let seconds = (ticks / 10_000_000).checked_sub(11_644_473_600)?;
        since(
            SystemTime::UNIX_EPOCH,
            seconds,
            (ticks % 10_000_000) as u32 * 100,
        )
    };
    // That of the others, of which the Finder still writes the older one. They
    // only reach 2038.
    let round = || {
        let new = extra(extras, 0x5455).filter(|data| data.first().is_some_and(|n| n & 1 != 0));
        let (data, at) = match new {
            Some(data) => (data, 1),
            None => (extra(extras, 0x5855)?, 4),
        };
        let seconds = number::<4>(data, at).ok().filter(|n| n >> 31 == 0)?;
        since(SystemTime::UNIX_EPOCH, seconds, 0)
    };
    // That of MS-DOS, on the clock of whoever made it.
    let local = || {
        let (time, date) = (number::<2>(head, 12).ok()?, number::<2>(head, 14).ok()?);
        let field = |from: u64, at: u32, bits: u32| (from >> at & ((1 << bits) - 1)) as u16;
        super::super::moment([
            1980 + field(date, 9, 7),
            field(date, 5, 4),
            field(date, 0, 5),
            field(time, 11, 5),
            field(time, 5, 6),
            field(time, 0, 5) * 2,
        ])
    };
    exact().or_else(round).or_else(local)
}

/// Eight bytes at once: the row says how many come after.
static CRC: [[u32; 256]; 8] = {
    let mut rows = [[0; 256]; 8];
    let mut at = 0;
    while at < 8 * 256 {
        let (row, byte) = (at / 256, at % 256);
        rows[row][byte] = if row == 0 {
            let mut crc = byte as u32;
            let mut bit = 0;
            while bit < 8 {
                crc = (crc >> 1) ^ (0xedb8_8320 * (crc & 1));
                bit += 1;
            }
            crc
        } else {
            let crc = rows[row - 1][byte];
            crc >> 8 ^ rows[0][crc as usize & 255]
        };
        at += 1;
    }
    rows
};

/// Goes on from that of what came before, which at the start is 0.
fn crc(before: u32, bytes: &[u8]) -> u32 {
    let (eights, rest) = bytes.as_chunks::<8>();
    let mut crc = !before;
    for eight in eights {
        let next = u64::from_le_bytes(*eight) ^ u64::from(crc);
        crc = (0..8).fold(0, |crc, n| {
            crc ^ CRC[7 - n][(next >> (8 * n)) as usize & 255]
        });
    }
    for byte in rest {
        crc = crc >> 8 ^ CRC[0][(crc as u8 ^ byte) as usize];
    }
    !crc
}

/// What comes in, bit by bit, from the lowest of each byte.
struct Bits<R> {
    input: R,
    buffer: Vec<u8>,
    at: usize,
    len: usize,
    hold: u64,
    count: u32,
}

impl<R: Read> Bits<R> {
    /// At least 56, unless there are no more.
    fn fill(&mut self) -> CopyResult<()> {
        if let Some(next) = self.buffer[self.at..self.len].first_chunk() {
            // Those above the count will come again, and will be the same.
            self.hold |= u64::from_le_bytes(*next) << self.count;
            let whole = (63 - self.count) / 8;
            self.at += whole as usize;
            self.count += whole * 8;
            return Ok(());
        }
        while self.count <= 56 {
            if self.at == self.len {
                self.len = self.input.read(&mut self.buffer).map_err(error)?;
                self.at = 0;
                if self.len == 0 {
                    break;
                }
            }
            self.hold |= u64::from(self.buffer[self.at]) << self.count;
            self.at += 1;
            self.count += 8;
        }
        Ok(())
    }

    fn skip(&mut self, n: u32) -> CopyResult<()> {
        self.count = self.count.checked_sub(n).ok_or(BROKEN)?;
        self.hold >>= n;
        Ok(())
    }

    /// Up to 16.
    fn take(&mut self, n: u32) -> CopyResult<usize> {
        if self.count < n {
            self.fill()?;
        }
        let value = self.hold & ((1 << n) - 1);
        self.skip(n)?;
        Ok(value as usize)
    }
}

const FAST: u32 = 10;

/// Which symbol each run of bits stands for. The most used have the shortest,
/// and those are looked up at once.
struct Codes {
    /// By the next bits: the symbol, and in the lowest four how many are its own.
    fast: [u16; 1 << FAST],
    /// How many there are of each length.
    count: [usize; 16],
    /// By length and value.
    symbols: [u16; 288],
}

impl Codes {
    /// From the length of each symbol, which is under 16. Up to 288. If they do
    /// not make sense neither will what comes out, and it will not add up.
    fn new(lengths: &[u8]) -> Self {
        let mut codes = Self {
            fast: [0; 1 << FAST],
            count: [0; 16],
            symbols: [0; 288],
        };
        for &len in lengths.iter().filter(|len| **len != 0) {
            codes.count[usize::from(len)] += 1;
        }
        let (mut code, mut index) = (0_usize, 0);
        for len in 1..16 {
            code <<= 1;
            let symbols = (0..).zip(lengths).filter(|(_, l)| usize::from(**l) == len);
            for (symbol, _) in symbols {
                codes.symbols[index] = symbol;
                if len <= FAST as usize {
                    let first = code.reverse_bits() >> (usize::BITS as usize - len);
                    for entry in codes.fast[first..].iter_mut().step_by(1 << len) {
                        *entry = symbol << 4 | len as u16;
                    }
                }
                (code, index) = (code + 1, index + 1);
            }
        }
        codes
    }

    fn read<R: Read>(&self, bits: &mut Bits<R>) -> CopyResult<usize> {
        if bits.count < 15 {
            bits.fill()?;
        }
        let known = self.fast[bits.hold as usize & ((1 << FAST) - 1)];
        if known != 0 {
            bits.skip(u32::from(known & 15))?;
            return Ok(usize::from(known >> 4));
        }
        // Those of each length go after those of the one before.
        let (mut code, mut first, mut index) = (0, 0, 0);
        for len in 1..16 {
            code = code << 1 | (bits.hold >> (len - 1)) as usize & 1;
            first <<= 1;
            let count = self.count[len];
            if code < first + count {
                bits.skip(len as u32)?;
                return Ok(self.symbols[index + code - first].into());
            }
            (first, index) = (first + count, index + count);
        }
        Err(BROKEN)
    }
}

struct Output<'a> {
    /// What may still be repeated, and after it what has not been handed over.
    data: Vec<u8>,
    fresh: usize,
    keep: &'a mut dyn FnMut(&[u8]) -> CopyResult<()>,
}

impl Output<'_> {
    fn flush(&mut self) -> CopyResult<()> {
        (self.keep)(&self.data[self.fresh..])?;
        self.data.drain(..self.data.len().saturating_sub(WINDOW));
        self.fresh = self.data.len();
        Ok(())
    }

    fn repeat(&mut self, distance: usize, mut len: usize) -> CopyResult<()> {
        let from = self.data.len().checked_sub(distance).ok_or(BROKEN)?;
        while len > 0 {
            // It may go on with what it has just written.
            let n = len.min(self.data.len() - from);
            self.data.extend_from_within(from..from + n);
            len -= n;
        }
        Ok(())
    }
}

/// Deflate, as in RFC 1951, or its `large` variant.
fn inflate(
    input: impl Read,
    large: bool,
    keep: &mut dyn FnMut(&[u8]) -> CopyResult<()>,
) -> CopyResult<()> {
    let mut bits = Bits {
        input,
        buffer: vec![0; 1 << 16],
        at: 0,
        len: 0,
        hold: 0,
        count: 0,
    };
    let mut out = Output {
        data: Vec::with_capacity(WINDOW + PIECE + (1 << 17)),
        fresh: 0,
        keep,
    };
    let mut blocks = 0_u64;
    loop {
        let last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => {
                bits.skip(bits.count % 8)?;
                let (len, inverse) = (bits.take(16)?, bits.take(16)?);
                if len ^ inverse != 0xffff {
                    return Err(BROKEN);
                }
                for _ in 0..len {
                    out.data.push(bits.take(8)? as u8);
                }
            }
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                let codes = [Codes::new(&lengths), Codes::new(&[5; 32])];
                block(&mut bits, &codes, large, &mut out)?;
            }
            2 => {
                let codes = described(&mut bits)?;
                block(&mut bits, &codes, large, &mut out)?;
            }
            _ => return Err(BROKEN),
        }
        // Even one with nothing in it takes its time, and it may be cancelled.
        blocks += 1;
        if last || blocks.is_multiple_of(1024) || out.data.len() >= WINDOW + PIECE {
            out.flush()?;
        }
        if last {
            return Ok(());
        }
    }
}

/// The codes of a block that brings its own, themselves in code.
fn described<R: Read>(bits: &mut Bits<R>) -> CopyResult<[Codes; 2]> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let (values, all) = (bits.take(5)? + 257, bits.take(5)? + 1);
    let all = values + all;
    let mut lengths = [0; 19];
    for &at in &ORDER[..bits.take(4)? + 4] {
        lengths[at] = bits.take(3)? as u8;
    }
    let codes = Codes::new(&lengths);
    let mut lengths = Vec::with_capacity(512);
    while lengths.len() < all {
        let (value, times) = match codes.read(bits)? {
            16 => (*lengths.last().ok_or(BROKEN)?, 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            len => (len as u8, 1),
        };
        lengths.resize(lengths.len() + times, value);
    }
    if lengths.len() > all {
        return Err(BROKEN);
    }
    let (values, distances) = lengths.split_at(values);
    Ok([Codes::new(values), Codes::new(distances)])
}

fn block<R: Read>(
    bits: &mut Bits<R>,
    [values, distances]: &[Codes; 2],
    large: bool,
    out: &mut Output<'_>,
) -> CopyResult<()> {
    loop {
        if out.data.len() >= WINDOW + PIECE {
            out.flush()?;
        }
        let value = values.read(bits)?;
        let len = match value {
            0..256 => {
                out.data.push(value as u8);
                continue;
            }
            256 => return Ok(()),
            257..265 => value - 254,
            265..285 => {
                let (n, more) = (value - 257, (value - 261) / 4);
                ((4 + n % 4) << more) + 3 + bits.take(more as u32)?
            }
            285 if large => 3 + bits.take(16)?,
            285 => 258,
            _ => return Err(BROKEN),
        };
        let distance = match distances.read(bits)? {
            n @ 0..4 => n + 1,
            n if n < 30 || large => {
                let more = n / 2 - 1;
                ((2 + n % 2) << more) + 1 + bits.take(more as u32)?
            }
            _ => return Err(BROKEN),
        };
        out.repeat(distance, len)?;
    }
}

/// Made by hand, so that they can also lie.
#[cfg(test)]
pub(super) mod made {
    use super::crc;

    #[derive(Clone)]
    pub struct Member {
        pub name: Vec<u8>,
        pub flags: u64,
        pub method: u64,
        pub data: Vec<u8>,
        pub size: u64,
        pub crc: u64,
        pub extras: Vec<u8>,
    }

    pub fn member(name: impl AsRef<[u8]>, data: impl AsRef<[u8]>) -> Member {
        let data = data.as_ref();
        Member {
            name: name.as_ref().into(),
            flags: 0,
            method: 0,
            data: data.into(),
            size: data.len() as u64,
            crc: crc(0, data).into(),
            extras: Vec::new(),
        }
    }

    /// Each of the numbers in that many bytes.
    pub fn put(to: &mut Vec<u8>, len: usize, numbers: &[u64]) {
        for number in numbers {
            to.extend(&number.to_le_bytes()[..len]);
        }
    }

    /// The `large` ones say their figures in the other place.
    pub fn zip(members: &[Member], large: bool) -> Vec<u8> {
        // 31 December 2024 at 23:59:58.
        let clock = [23 << 11 | 59 << 5 | 29, 44 << 9 | 12 << 5 | 31];
        let (mut zip, mut index) = (Vec::new(), Vec::new());
        for m in members {
            let (at, packed) = (zip.len() as u64, m.data.len() as u64);
            let (mut extras, mut figures) = (m.extras.clone(), [packed, m.size, at]);
            if large {
                put(&mut extras, 2, &[1, 24]);
                put(&mut extras, 8, &[m.size, packed, at]);
                figures = [u32::MAX.into(); 3];
            }
            zip.extend(b"PK\x03\x04");
            put(&mut zip, 2, &[20, m.flags, m.method, clock[0], clock[1]]);
            put(&mut zip, 4, &[m.crc, packed, m.size]);
            put(&mut zip, 2, &[m.name.len() as u64, 3]);
            zip.extend(m.name.iter().chain(b"any").chain(&m.data));
            index.extend(b"PK\x01\x02");
            put(&mut index, 2, &[20, 20, m.flags, m.method]);
            put(&mut index, 2, &clock);
            put(&mut index, 4, &[m.crc, figures[0], figures[1]]);
            put(&mut index, 2, &[m.name.len() as u64, extras.len() as u64]);
            put(&mut index, 2, &[0; 3]);
            put(&mut index, 4, &[0, figures[2]]);
            index.extend(m.name.iter().chain(&extras));
        }
        let (count, size, at) = (members.len() as u64, index.len() as u64, zip.len() as u64);
        zip.extend(index);
        if large {
            let end = zip.len() as u64;
            zip.extend(b"PK\x06\x06");
            put(&mut zip, 8, &[44]);
            put(&mut zip, 4, &[45 << 16 | 45, 0, 0]);
            put(&mut zip, 8, &[count, count, size, at]);
            zip.extend(b"PK\x06\x07");
            put(&mut zip, 4, &[0]);
            put(&mut zip, 8, &[end]);
            put(&mut zip, 4, &[1]);
        }
        zip.extend(b"PK\x05\x06");
        put(&mut zip, 2, &[0, 0, count, count]);
        let last = [size, at].map(|n| if large { u32::MAX.into() } else { n });
        put(&mut zip, 4, &last);
        put(&mut zip, 2, &[0]);
        zip
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::CANCELLED,
        made::{Member as Made, member, put, zip},
        *,
    };
    use std::{
        io::Write,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct Disk(PathBuf, fs::File);
    impl Disk {
        fn new(bytes: &[u8]) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("legion-panel-zip-{}-{n}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let options = &mut fs::File::options();
            let file = options.read(true).write(true).create_new(true).open(&path);
            let mut disk = Self(path, file.unwrap());
            disk.set(bytes);
            disk
        }
        fn set(&mut self, bytes: &[u8]) {
            self.1.set_len(0).unwrap();
            self.1.seek(SeekFrom::Start(0)).unwrap();
            self.1.write_all(bytes).unwrap();
        }
        fn read(&self) -> CopyResult<Vec<(String, Vec<u8>)>> {
            let archive = Archive::open(&self.1)?;
            let one = |member: CopyResult<Member>| {
                let (member, mut data) = (member?, Vec::new());
                archive.read(&member, &mut |piece| {
                    data.extend(piece);
                    Ok(())
                })?;
                Ok((member.path.join("/"), data))
            };
            archive.members().map(one).collect()
        }
        fn dates(&self) -> Vec<Option<SystemTime>> {
            let archive = Archive::open(&self.1).unwrap();
            archive.members().map(|m| m.unwrap().modified).collect()
        }
    }
    impl Drop for Disk {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    fn read(members: &[Made]) -> CopyResult<Vec<(String, Vec<u8>)>> {
        Disk::new(&zip(members, false)).read()
    }

    fn unhex(text: &str) -> Vec<u8> {
        let digits: Vec<_> = text.chars().filter_map(|c| c.to_digit(16)).collect();
        let pairs = digits.chunks(2);
        pairs.map(|pair| (pair[0] << 4 | pair[1]) as u8).collect()
    }

    /// With each kind of block, with codes of every length and with the farthest
    /// repetitions. All from zlib but the last, that another program reads alike.
    fn compressed() -> Vec<(Made, Vec<u8>)> {
        const FIXED: &str =
            "4b4c4a4a4e4e4e01815428484306e9d840064190491ec8a215c81e642067a480dc513030c0d1
            c9d985540c00";
        const LENGTHS: &str =
            "05c1c98124490e0441dae26064a72bc3013355febf2bf2bffffefbf7efdfdfdfdfdfdfeff7fb
            fd7ebfdff77ddff77ddff77ddf77ce39e79c73ce39e79c73ce39676666666666
            6666666666666666666666667777777777777777777777777777777777777777
            7777777777777793244992244992244992244992244992244992244992244992
            2449922449922449d2b66ddbb66ddbb66ddbb66ddbb66ddbb66ddbb66ddbb66d
            dbb66ddbb66ddbb66ddbb66ddbb66ddbb66ddbb66ddbb66ddbb66ddbb66d0b00
            0000000000000000000000000000000000000000000000000000000000000000
            00000000000000000000000000000000000000000000000080aaaaaaaaaaaaaa
            aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
            aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
            aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaad7fdbcd7fdbcd7fdbc
            d7fdbcd7fdbcd7fdbcd7fdbcd7fdbcd7fdbcd7fdbcd7fdbcd7fdbcd7fdbcff07";
        const FAR: &str =
            "cb494dcfcccf6318e5e104a30300af881bed527f3fdc6897fafbe146bbd4df0f37daa5fe7eb8
            9cd4f4ccfc3c86512e75309a00f0cb5400";
        // One «a», two «b», three «c», five «d»…
        let (mut letters, mut times) = (Vec::new(), (1, 2));
        for letter in b'a'..b'n' {
            letters.extend(std::iter::repeat_n(letter, times.0));
            times = (times.1, times.0 + times.1);
        }
        // And some of the same length.
        letters.extend(b"ABCD".repeat(13));
        let mut far = Vec::new();
        for zeros in [&[40_000][..], &[39_994; 6], &[0, 60_000, 6]].concat() {
            far.extend(b"legion");
            far.resize(far.len() + zeros, 0);
        }
        let whole = [&[1, 13, 4, 242, 251][..], &letters].concat();
        let streams = [
            (8, whole, &letters),
            (8, unhex(FIXED), &letters),
            (8, unhex(LENGTHS), &letters),
            (9, unhex(FAR), &far),
        ];
        let made = streams.into_iter().map(|(method, data, content)| {
            let made = member("x", content);
            let made = Made {
                method,
                data,
                ..made
            };
            (made, content.clone())
        });
        made.collect()
    }

    #[test]
    fn everything_comes_out_as_it_went_in() {
        let (mut members, mut contents): (Vec<_>, Vec<_>) = compressed().into_iter().unzip();
        members.push(member("x", b"as it is"));
        contents.push(b"as it is".into());
        members.push(member("x", b""));
        contents.push(Vec::new());
        for large in [false, true] {
            let made = zip(&members, large);
            // A program may come first, and a comment after.
            let mut after = made.clone();
            let end = after.len() - 2;
            after.splice(end.., [vec![5, 0], b"PK\x05\x06.".into()].concat());
            let mut all = vec![made.clone(), after];
            if !large {
                all.push([&b"MZ and so on"[..], &made].concat());
            }
            for bytes in all {
                let read = Disk::new(&bytes).read().unwrap();
                let read: Vec<_> = read.into_iter().map(|(_, data)| data).collect();
                assert!(read == contents, "large: {large}");
            }
        }
    }

    #[test]
    fn no_name_leads_out_of_the_folder_or_is_one_that_windows_does_not_take() {
        for (raw, expected) in [
            (&b"a/b/c.txt"[..], "a/b/c.txt"),
            (b"a\\b/./c.txt", "a/b/c.txt"),
            (b"../..\\..\\Windows/x.dll", "_/_/_/Windows/x.dll"),
            (b"/C:/Windows//x.dll", "C_/Windows/x.dll"),
            (b"\\\\?\\C:\\x.dll", "_/C_/x.dll"),
            (b"x.txt:hidden.exe", "x.txt_hidden.exe"),
            (b"CON/aux.txt/com1", "_CON/_aux.txt/_com1"),
            (b"end. . / start/...", "end/start/_"),
            (b"Desktop.ini", "_Desktop.ini"),
            (b"x.{21EC2020-3AEA}", "x_{21EC2020-3AEA}"),
            (b".gitignore", ".gitignore"),
            ("fac\u{202e}fdp.exe".as_bytes(), "fac_fdp.exe"),
            ("Árbol/niño 🙂".as_bytes(), "Árbol/niño 🙂"),
            // As a Mac writes it, and as MS-DOS did.
            ("Cancio\u{301}n n\u{303}u".as_bytes(), "Canción ñu"),
            (b"A\xa4o \xb5rbol", "Año Árbol"),
        ] {
            assert_eq!(path(raw, &[]).join("/"), expected);
            for name in path(raw, &[]) {
                assert!(valid_name(&name) || name == ".gitignore");
            }
        }
        // In full, but only if it is about that same name.
        let mut extras = Vec::new();
        put(&mut extras, 2, &[0x7075, 5 + 5]);
        put(&mut extras, 1, &[1]);
        put(&mut extras, 4, &[crc(0, b"???").into()]);
        extras.extend("日a".as_bytes().iter().chain(b"b"));
        assert_eq!(path(b"???", &extras), ["日ab"]);
        assert_eq!(path(b"x??", &extras), ["x__"]);
        // What only a Mac understands stays inside.
        let mac = [member("__MACOSX/._a", "x"), member("a", "y")];
        assert_eq!(read(&mac).unwrap(), [("a".into(), b"y".into())]);
    }

    #[test]
    fn it_has_the_date_of_the_original() {
        let at = |secs| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
        let local = super::super::super::moment([2024, 12, 31, 23, 59, 58]);
        assert!(local.is_some());
        let with = |tag, data: &[u8]| {
            let mut made = member("a", "");
            put(&mut made.extras, 2, &[0xcafe, 1]);
            put(&mut made.extras, 1, &[0]);
            put(&mut made.extras, 2, &[tag, data.len() as u64]);
            made.extras.extend(data);
            made
        };
        let mut windows = Vec::new();
        put(&mut windows, 4, &[0]);
        put(&mut windows, 2, &[1, 24]);
        put(&mut windows, 8, &[133_444_736_015_000_000, 0, 0]);
        let mut finder = Vec::new();
        put(&mut finder, 4, &[1, 1_700_000_001]);
        let mut unix = vec![1];
        put(&mut unix, 4, &[1_700_000_003]);
        // Without it, and from before 1970.
        let (mut none, mut old) = (unix.clone(), vec![1]);
        none[0] = 2;
        put(&mut old, 4, &[u32::MAX.into()]);
        let members = [
            with(10, &windows),
            with(0x5855, &finder),
            with(0x5455, &unix),
            with(0x5455, &none),
            with(0x5455, &old),
            with(0x5455, &unix[..3]),
            member("a", ""),
        ];
        let half = at(1_700_000_001).map(|t| t + Duration::from_millis(500));
        assert_eq!(
            Disk::new(&zip(&members, false)).dates(),
            [
                half,
                at(1_700_000_001),
                at(1_700_000_003),
                local,
                local,
                local,
                local
            ]
        );
    }

    #[test]
    fn what_cannot_come_out_whole_says_why() {
        let good = member("a", "content");
        let but = |change: fn(&mut Made)| {
            let mut made = good.clone();
            change(&mut made);
            read(&[member("first", "x"), made]).unwrap_err()
        };
        assert_eq!(but(|made| made.flags = 1), PROTECTED);
        assert_eq!(but(|made| made.flags = 1 << 13), PROTECTED);
        assert_eq!(but(|made| made.method = 93), FOREIGN);
        assert_eq!(but(|made| made.crc ^= 1), BROKEN);
        assert_eq!(but(|made| made.size -= 1), BROKEN);
        assert_eq!(but(|made| made.size += 1), BROKEN);
        assert_eq!(but(|made| made.method = 8), BROKEN);
        assert_eq!(but(|made| made.name.clear()), BROKEN);
        // Cut anywhere, it is never taken for a whole one.
        for (made, _) in compressed() {
            for len in 0..made.data.len().min(400) {
                let mut cut = made.clone();
                cut.data.truncate(len);
                assert_eq!(read(&[cut]), Err(BROKEN));
            }
            let whole = zip(&[made], false);
            for len in (0..whole.len()).rev().step_by(7) {
                assert_eq!(Disk::new(&whole[..len]).read(), Err(BROKEN));
            }
        }
        // It does not hand over more than it said there was.
        let (mut bomb, _) = compressed().pop().unwrap();
        bomb.size = 1000;
        let disk = Disk::new(&zip(&[bomb], false));
        let archive = Archive::open(&disk.1).unwrap();
        let bomb = archive.members().next().unwrap().unwrap();
        let mut keep = |_: &[u8]| panic!("it is over");
        assert_eq!(archive.read(&bomb, &mut keep), Err(BROKEN));
    }

    #[test]
    fn it_stops_when_told_even_if_nothing_comes_out() {
        // Four blocks that only say that they are over, again and again.
        let nothing = [2, 8, 32, 128, 0].repeat(40_000);
        let mut rest = &nothing[..];
        let stop = inflate(&mut rest, false, &mut |_| Err(CANCELLED));
        assert_eq!(stop, Err(CANCELLED));
        assert!(!rest.is_empty());
    }

    /// The panel would close with it.
    #[test]
    fn no_damage_makes_it_fail_in_any_other_way() {
        // Always the same, so that it can be repeated.
        let mut seed = 0x1e61_0171_u64;
        let mut random = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as usize
        };
        let mut members: Vec<_> = compressed().into_iter().map(|(made, _)| made).collect();
        members.push(member("Fotos/niño/a.txt", "as it is"));
        let whole = [zip(&members, false), zip(&members, true)];
        let mut disk = Disk::new(&[]);
        for turn in 0..5_000 {
            let mut bytes = whole[turn % 2].clone();
            for _ in 0..=random(4) {
                let at = random(bytes.len());
                match random(4) {
                    0 => bytes[at] ^= 1 << random(8),
                    1 => bytes[at] = u8::MAX,
                    2 => bytes[at] = random(256) as u8,
                    _ => {
                        bytes.remove(at);
                    }
                }
            }
            disk.set(&bytes);
            let Ok(archive) = Archive::open(&disk.1) else {
                continue;
            };
            for member in archive.members() {
                let Ok(member) = member else { break };
                assert!(member.path.iter().all(|name| legal(name) == *name));
                let mut size = 0;
                let done = archive.read(&member, &mut |piece| {
                    size += piece.len() as u64;
                    Ok(())
                });
                assert!(size == member.size || size < member.size && done.is_err());
            }
            let noise: Vec<_> = (0..random(600)).map(|_| random(256) as u8).collect();
            let _ = inflate(&noise[..], turn % 2 == 0, &mut |_| Ok(()));
        }
    }
}
