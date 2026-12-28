//! Decode only the notification icon envelope observed on Windows 11.
//! This is an undocumented transport. Both WOW64 and x64 send 32-bit handles.
//! Sources include measurements on build 26300 and independent interoperability tests.
//! <https://github.com/NemoKing1210/TrayMirror/blob/47a22d174b7019fcb048ac14bc2d446d6f493d40/spikes/s1/dump/Layout.h>
//! <https://github.com/LiberNT/LiberNT/blob/e11ae00b9bf41ff9fdf6fa5d9e7a111b4102ea94/modules/rostests/apitests/shell32/ShellNotifyIconData.c>
#![forbid(unsafe_code)]

const HEADER: usize = 8;
const PACKED_SIZE: usize = 956;
/// Exact byte count for this lab, including an opaque 260-WCHAR path buffer.
pub const MAX_PACKET: usize = HEADER + PACKED_SIZE + 260 * 2;

const NIF_MESSAGE: u32 = 1;
const NIF_ICON: u32 = 2;
const NIF_TIP: u32 = 4;
const NIF_STATE: u32 = 8;
const NIF_GUID: u32 = 0x20;
const NIS_HIDDEN: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Add,
    Modify,
    Delete,
    SetFocus,
    SetVersion,
}

/// Owned, untrusted values. The window and callback fields do not authenticate
/// the sender. Keep the tooltip out of diagnostics.
#[derive(Clone, PartialEq, Eq)]
pub struct Packet {
    pub op: Operation,
    pub hwnd: u32,
    pub id: u32,
    pub flags: u32,
    /// Opaque bytes in Windows memory order. When present this takes priority over the ID.
    pub guid: Option<[u8; 16]>,
    pub callback: Option<u32>,
    pub icon: Option<u32>,
    pub tip: Option<String>,
    /// None means the hidden bit was not updated.
    pub hidden: Option<bool>,
    pub version: Option<u32>,
}

impl std::fmt::Debug for Packet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Packet")
            .field("op", &self.op)
            .field("flags", &self.flags)
            .field("hidden", &self.hidden)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    WrongChannel,
    WrongLength,
    WrongSignature,
    UnknownOperation,
    WrongStructureSize,
    MissingWindow,
    UnknownFlags,
    MissingGuid,
    InvalidTip,
    UnsupportedVersion,
}

/// Parse the full WM_COPYDATA payload during delivery. Never retain or decode
/// balloon contents or the executable path following the packed structure.
pub fn parse(dw_data: usize, bytes: &[u8]) -> Result<Packet, ParseError> {
    decode(dw_data, bytes, true)
}

/// A public registration needs only identity, image, visibility and version.
/// Skip the text buffer entirely, including malformed or confidential text.
pub(crate) fn public_icon(dw_data: usize, bytes: &[u8]) -> Result<Packet, ParseError> {
    decode(dw_data, bytes, false)
}

/// Only used by the live, supervised receiver. No text, executable path,
/// system message, pointer or registered broadcast is accepted as an action.
pub(crate) fn live_icon(
    dw_data: usize,
    bytes: &[u8],
) -> Result<(Packet, Option<bool>), ParseError> {
    let mut packet = public_icon(dw_data, bytes)?;
    let mut alert = None;
    if matches!(packet.op, Operation::Add | Operation::Modify) {
        if packet.flags & NIF_MESSAGE != 0 {
            let code = u32::from_le_bytes(bytes[24..28].try_into().unwrap());
            // An unsupported replacement must also clear the old action.
            packet.callback = Some(if (0x8000..=0xbfff).contains(&code) {
                code
            } else {
                0
            });
        }
        if packet.flags & 0x10 != 0 {
            // szInfo begins after dwStateMask. Empty means withdraw.
            alert = Some(bytes[296..298] != [0, 0]);
        }
    }
    Ok((packet, alert))
}

fn decode(dw_data: usize, bytes: &[u8], fixture: bool) -> Result<Packet, ParseError> {
    if dw_data != 1 {
        return Err(ParseError::WrongChannel);
    }
    if bytes.len() != MAX_PACKET {
        return Err(ParseError::WrongLength);
    }
    // All offsets are fixed, in bytes from the first signature byte. The
    // input may be unaligned and its contents never determine a read offset.
    let word = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    if word(0) != 0x3475_3423 {
        return Err(ParseError::WrongSignature);
    }
    let op = match word(4) {
        0 => Operation::Add,
        1 => Operation::Modify,
        2 => Operation::Delete,
        3 => Operation::SetFocus,
        4 => Operation::SetVersion,
        _ => return Err(ParseError::UnknownOperation),
    };
    if word(8) != PACKED_SIZE as u32 {
        return Err(ParseError::WrongStructureSize);
    }
    let hwnd = word(12);
    if hwnd == 0 {
        return Err(ParseError::MissingWindow);
    }
    let flags = word(20);
    if flags & !0xff != 0 {
        return Err(ParseError::UnknownFlags);
    }
    let guid = if flags & NIF_GUID != 0 {
        let mut guid = [0; 16];
        guid.copy_from_slice(&bytes[944..960]);
        if guid == [0; 16] {
            return Err(ParseError::MissingGuid);
        }
        Some(guid)
    } else {
        None
    };
    // The version field shares storage with a balloon timeout.
    let version = if op == Operation::SetVersion {
        match word(808) {
            v @ (0 | 3 | 4) => Some(v),
            _ => return Err(ParseError::UnsupportedVersion),
        }
    } else {
        None
    };
    // Applications may reuse the same structure for control operations.
    let updates = matches!(op, Operation::Add | Operation::Modify);
    let has = |flag| updates && flags & flag != 0;
    let tip = if fixture && has(NIF_TIP) {
        let (units, _) = bytes[32..288].as_chunks::<2>();
        let end = units
            .iter()
            .position(|&n| n == [0; 2])
            .ok_or(ParseError::InvalidTip)?;
        let text = char::decode_utf16(units[..end].iter().copied().map(u16::from_le_bytes));
        Some(
            text.collect::<Result<_, _>>()
                .map_err(|_| ParseError::InvalidTip)?,
        )
    } else {
        None
    };
    Ok(Packet {
        op,
        hwnd,
        id: word(16),
        flags,
        guid,
        callback: (fixture && has(NIF_MESSAGE)).then(|| word(24)),
        icon: has(NIF_ICON).then(|| word(28)),
        tip,
        hidden: (has(NIF_STATE) && word(292) & NIS_HIDDEN != 0)
            .then(|| word(288) & NIS_HIDDEN != 0),
        version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    // Independent wire values, no native types or host-dependent sizes.
    fn sample(op: u32, flags: u32) -> [u8; 1484] {
        let mut bytes = [0; 1484];
        bytes[..4].copy_from_slice(&[0x23, 0x34, 0x75, 0x34]);
        put(&mut bytes, 4, op);
        put(&mut bytes, 8, 956);
        put(&mut bytes, 12, 0x8123_4567);
        put(&mut bytes, 16, 0xfedc_ba98);
        put(&mut bytes, 20, flags);
        bytes
    }

    #[test]
    fn wow64_and_x64_share_the_same_unaligned_wire_format() {
        let mut bytes = sample(0, 0xff);
        put(&mut bytes, 24, 0x8007);
        put(&mut bytes, 28, 0xabcd_1234);
        let (tip, _) = bytes[32..288].as_chunks_mut::<2>();
        for (pair, unit) in tip.iter_mut().zip("Café 🌱".encode_utf16()) {
            *pair = unit.to_le_bytes();
        }
        put(&mut bytes, 288, 3);
        put(&mut bytes, 292, 1);
        put(&mut bytes, 808, 10_000);
        let guid = *b"Example-Icon-001";
        bytes[944..960].copy_from_slice(&guid);
        let mut unaligned = [0; 1485];
        unaligned[1..].copy_from_slice(&bytes);
        let expected = Packet {
            op: Operation::Add,
            hwnd: 0x8123_4567,
            id: 0xfedc_ba98,
            flags: 0xff,
            guid: Some(guid),
            callback: Some(0x8007),
            icon: Some(0xabcd_1234),
            tip: Some("Café 🌱".into()),
            hidden: Some(true),
            version: None,
        };
        assert_eq!(parse(1, &unaligned[1..]), Ok(expected.clone()));
        assert!(!format!("{expected:?}").contains("Café"));
        bytes[296..808].fill(0xff);
        bytes[812..944].fill(0xff);
        bytes[960..].fill(0xff);
        assert_eq!(parse(1, &bytes), Ok(expected));
    }

    #[test]
    fn non_fixture_packets_never_decode_text_or_callback_messages() {
        let mut bytes = sample(0, NIF_TIP | NIF_MESSAGE | NIF_ICON);
        bytes[32..288].fill(0xff);
        put(&mut bytes, 24, 0x8001);
        put(&mut bytes, 28, 77);
        assert!(parse(1, &bytes).is_err());
        let registration = public_icon(1, &bytes).unwrap();
        assert_eq!(
            (registration.tip, registration.callback, registration.icon),
            (None, None, Some(77))
        );
    }

    #[test]
    fn partial_updates_distinguish_omitted_values_from_explicit_clears() {
        let mut bytes = sample(1, 0);
        bytes[24..].fill(0xff);
        let p = parse(1, &bytes).unwrap();
        assert_eq!(p.op, Operation::Modify);
        assert_eq!(
            (p.callback, p.icon, p.tip, p.hidden, p.guid),
            (None, None, None, None, None)
        );

        let mut bytes = sample(1, 0x0e);
        put(&mut bytes, 288, 2);
        put(&mut bytes, 292, 1);
        let p = parse(1, &bytes).unwrap();
        assert_eq!(p.icon, Some(0));
        assert_eq!(p.tip.as_deref(), Some(""));
        assert_eq!(p.hidden, Some(false));
        put(&mut bytes, 292, 2);
        assert_eq!(parse(1, &bytes).unwrap().hidden, None);
        put(&mut bytes, 292, 1);
        put(&mut bytes, 20, 0);
        assert_eq!(parse(1, &bytes).unwrap().hidden, None);
    }

    #[test]
    fn control_operations_only_use_identity_and_negotiated_version() {
        for (code, op) in [
            (2, Operation::Delete),
            (3, Operation::SetFocus),
            (4, Operation::SetVersion),
        ] {
            let mut bytes = sample(code, 0x2f);
            bytes[24..].fill(0xff);
            put(&mut bytes, 808, 4);
            let p = parse(1, &bytes).unwrap();
            assert_eq!(p.op, op);
            assert_eq!(p.guid, Some([0xff; 16]));
            assert_eq!(
                (p.callback, p.icon, p.tip, p.hidden),
                (None, None, None, None)
            );
            assert_eq!(p.version, (code == 4).then_some(4));
        }
    }

    #[test]
    fn version_is_never_inferred_from_an_add_or_modify_timeout() {
        for v in [0, 3, 4] {
            let mut bytes = sample(4, 0);
            put(&mut bytes, 808, v);
            assert_eq!(parse(1, &bytes).unwrap().version, Some(v));
            put(&mut bytes, 4, 1);
            assert_eq!(parse(1, &bytes).unwrap().version, None);
        }
        let mut bytes = sample(4, 0);
        put(&mut bytes, 808, 5);
        assert_eq!(parse(1, &bytes), Err(ParseError::UnsupportedVersion));
    }

    #[test]
    fn tip_is_strictly_bounded_to_128_utf16_units_including_terminator() {
        let mut bytes = sample(0, 4);
        bytes[32..288].fill(1);
        assert_eq!(parse(1, &bytes), Err(ParseError::InvalidTip));
        bytes[286..288].fill(0);
        let tip = parse(1, &bytes).unwrap().tip.unwrap();
        assert_eq!(tip.encode_utf16().count(), 127);
        bytes[32..34].copy_from_slice(&0xd800u16.to_le_bytes());
        assert_eq!(parse(1, &bytes), Err(ParseError::InvalidTip));
        bytes[34..36].copy_from_slice(&0xdc00u16.to_le_bytes());
        bytes[32..34].fill(0);
        assert_eq!(parse(1, &bytes).unwrap().tip.as_deref(), Some(""));
    }

    #[test]
    fn rejects_every_truncation_and_unrecognized_extension() {
        let bytes = sample(0, 0);
        for length in 0..bytes.len() {
            assert_eq!(parse(1, &bytes[..length]), Err(ParseError::WrongLength));
        }
        let mut extended = bytes.to_vec();
        extended.push(0);
        assert_eq!(parse(1, &extended), Err(ParseError::WrongLength));
    }

    #[test]
    fn rejects_other_channels_native_sizes_and_invalid_identities() {
        for channel in [0, 2, 3, usize::MAX] {
            assert_eq!(parse(channel, &sample(0, 0)), Err(ParseError::WrongChannel));
        }
        for (offset, value, error) in [
            (0, 0, ParseError::WrongSignature),
            (4, 5, ParseError::UnknownOperation),
            (8, 952, ParseError::WrongStructureSize),
            (8, 976, ParseError::WrongStructureSize),
            (8, u32::MAX, ParseError::WrongStructureSize),
            (12, 0, ParseError::MissingWindow),
            (20, 0x100, ParseError::UnknownFlags),
            (20, 0x20, ParseError::MissingGuid),
        ] {
            let mut bytes = sample(0, 0);
            put(&mut bytes, offset, value);
            assert_eq!(parse(1, &bytes), Err(error));
        }
    }
}
