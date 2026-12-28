//! Setup accepts no destination or silent install switch. Its resource is a
//! fixed sequence of length-prefixed byte slices, with no supplied paths.
use crate::distribution::{CONTENTS, manifest_matches};
use std::ffi::OsString;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MANIFEST: &str = "SHA256SUMS.txt";
const MAX_FILE: usize = 16 << 20;
const HEADER: &[u8] = b"LPSET01\0";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Mode {
    Ask,
    Verify,
}

pub fn mode(mut args: impl Iterator<Item = OsString>) -> Option<Mode> {
    match args.next() {
        None => Some(Mode::Ask),
        Some(arg) if arg == "--comprobar" && args.next().is_none() => Some(Mode::Verify),
        _ => None,
    }
}

/// Every directory component used by setup is either fixed or round-trips
/// through this parser. Never derive paths from a shortcut or a manifest.
pub fn version(value: &str) -> bool {
    let mut parts = value.split('.');
    (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|s| s.parse::<u16>().is_ok_and(|n| n.to_string() == s))
    }) && parts.next().is_none()
}

fn guide(data: &[u8], release: &str) -> bool {
    data.starts_with(format!("LEGION PANEL {release} ").as_bytes())
}

pub struct Bundle<'a> {
    pub(crate) release: &'a str,
    entries: [&'a [u8]; CONTENTS.len()],
    manifest: &'a [u8],
}

impl<'a> Bundle<'a> {
    pub fn parse(
        raw: &'a [u8],
        release: &'a str,
        digest: impl Fn(&[u8]) -> Option<[u8; 32]>,
    ) -> Option<Self> {
        if !version(release) {
            return None;
        }
        let mut bytes = raw.strip_prefix(HEADER)?;
        let mut next = |limit| {
            let (n, rest) = bytes.split_at_checked(4)?;
            let n = u32::from_le_bytes(n.try_into().ok()?) as usize;
            if !(1..=limit).contains(&n) {
                return None;
            }
            let (entry, rest) = rest.split_at_checked(n)?;
            bytes = rest;
            Some(entry)
        };
        let manifest = next(4096)?;
        let mut entries = [&[][..]; CONTENTS.len()];
        for (name, entry) in CONTENTS.iter().zip(&mut entries) {
            *entry = next(MAX_FILE)?;
            if *name == "LEEME.txt" && !guide(entry, release) {
                return None;
            }
        }
        let data = Self {
            release,
            entries,
            manifest,
        };
        (bytes.is_empty()
            && manifest_matches(std::str::from_utf8(manifest).ok()?, |name| {
                digest(data.file(name)?)
            }))
        .then_some(data)
    }

    pub fn file(&self, name: &str) -> Option<&'a [u8]> {
        if name == MANIFEST {
            return Some(self.manifest);
        }
        Some(self.entries[CONTENTS.iter().position(|&s| s == name)?])
    }

    pub fn release(&self) -> &str {
        self.release
    }

    pub fn size(&self) -> u64 {
        self.entries.iter().map(|b| b.len() as u64).sum::<u64>() + self.manifest.len() as u64
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    pub number: String,
    pub manifest: [u8; 32],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Receipt {
    pub owner: Release,
    pub previous: Option<Release>,
}

impl Receipt {
    pub fn encode(&self) -> Vec<u8> {
        let mut data = b"LPINSTALL\x01".to_vec();
        for r in std::iter::once(&self.owner).chain(self.previous.iter()) {
            data.push(r.number.len() as u8);
            data.extend(r.number.as_bytes());
            data.extend(r.manifest);
        }
        data
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        fn take(bytes: &mut &[u8]) -> Option<Release> {
            let (&n, rest) = bytes.split_first()?;
            let (name, rest) = rest.split_at_checked(n as usize)?;
            let (hash, rest) = rest.split_at_checked(32)?;
            let number = std::str::from_utf8(name).ok()?;
            if !version(number) {
                return None;
            }
            *bytes = rest;
            Some(Release {
                number: number.into(),
                manifest: hash.try_into().ok()?,
            })
        }
        let mut bytes = data.strip_prefix(b"LPINSTALL\x01")?;
        let owner = take(&mut bytes)?;
        let previous = if bytes.is_empty() {
            None
        } else {
            Some(take(&mut bytes)?)
        };
        (bytes.is_empty() && previous.as_ref().is_none_or(|p| p.number != owner.number))
            .then_some(Self { owner, previous })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Install,
    Activate,
    Open,
    Revert,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub active: Option<Release>,
    pub present: Option<Receipt>,
    pub prior: Option<Release>,
}

impl State {
    pub fn selected(&self) -> bool {
        self.present
            .as_ref()
            .is_some_and(|r| self.active.as_ref() == Some(&r.owner))
    }

    pub fn choices(&self) -> Vec<Choice> {
        use Choice::*;
        if self.present.is_none() {
            return vec![Install];
        }
        let mut actions = vec![if self.selected() { Open } else { Activate }];
        if self.selected() && self.prior.is_some() {
            actions.push(Revert);
        }
        actions.push(Remove);
        actions
    }

    /// Retiring an inactive version must leave the current link alone.
    pub fn after_removal(&self) -> Option<&Release> {
        if self.selected() {
            self.prior.as_ref()
        } else {
            self.active.as_ref()
        }
    }
}

#[cfg(windows)]
#[path = "installer_windows.rs"]
pub mod windows;

#[cfg(test)]
mod tests {
    use super::*;
    fn release(s: &str) -> Release {
        Release {
            number: s.into(),
            manifest: [s.len() as u8; 32],
        }
    }

    #[test]
    fn only_a_double_click_can_offer_changes() {
        assert_eq!(mode(std::iter::empty()), Some(Mode::Ask));
        assert_eq!(mode(["--comprobar".into()].into_iter()), Some(Mode::Verify));
        for s in [
            "--instalar",
            "--silent",
            "--comprobar ",
            "--target",
            "uninstall",
            "",
        ] {
            assert_eq!(mode([s.into()].into_iter()), None);
            assert_eq!(mode(["--comprobar".into(), s.into()].into_iter()), None);
        }
    }

    #[test]
    fn no_user_path_is_a_version() {
        assert!(version(VERSION) && version("65535.0.99"));
        for s in [
            "1",
            "1.2",
            "1.2.",
            ".5.0",
            "1.2.3.4",
            "1.0.0 ",
            "0.00.1",
            "00.1.1",
            "+0.1.2",
            "0.-1.0",
            "0.1.65536",
            "0.1.0:stream",
            "../0.1.0",
            "0.1.0\0",
            "1.2.3\\..",
            "\\\\x\\y",
            "2.3.4/",
            "1.0.1\r\n",
            "一.0.1",
        ] {
            assert!(!version(s), "{s:?}");
        }
    }

    #[test]
    fn only_exact_receipts_can_refer_to_one_other_version() {
        let mut receipt = Receipt {
            owner: release("0.17.0"),
            previous: None,
        };
        let first = receipt.encode();
        for cut in 0..first.len() {
            assert_eq!(Receipt::decode(&first[..cut]), None);
        }
        assert_eq!(Receipt::decode(&first), Some(receipt.clone()));
        receipt.previous = Some(release("0.16.0"));
        let mut bytes = receipt.encode();
        assert_eq!(Receipt::decode(&bytes), Some(receipt.clone()));
        bytes.push(0);
        assert!(Receipt::decode(&bytes).is_none());
        for v in ["0.17.0", "../0.0.1", "C:\\", "x", "0.1.0:foo"] {
            receipt.previous = Some(release(v));
            assert!(Receipt::decode(&receipt.encode()).is_none());
        }
    }

    #[test]
    fn an_inactive_version_cannot_remove_or_revert_the_active_one() {
        use Choice::*;
        let owner = release("0.17.0");
        let prior = release("0.16.0");
        let mut s = State {
            active: Some(prior.clone()),
            present: None,
            prior: None,
        };
        assert_eq!(s.choices(), [Install]);
        s.present = Some(Receipt {
            owner: owner.clone(),
            previous: Some(prior.clone()),
        });
        assert_eq!(s.choices(), [Activate, Remove]);
        assert_eq!(s.after_removal(), Some(&prior));
        s.active = Some(owner);
        assert_eq!(s.choices(), [Open, Remove]);
        assert_eq!(s.after_removal(), None);
        s.prior = Some(prior.clone());
        assert_eq!(s.choices(), [Open, Revert, Remove]);
        assert_eq!(s.after_removal(), Some(&prior));
        s.active = None;
        assert_eq!(s.choices(), [Activate, Remove]);
        assert_eq!(s.after_removal(), None);
    }

    #[test]
    fn payload_is_bounded_complete_ordered_and_bound_to_its_version() {
        fn digest(b: &[u8]) -> Option<[u8; 32]> {
            Some([b.last().copied()?; 32])
        }
        let contents: Vec<_> = (0..CONTENTS.len())
            .map(|i| format!("LEGION PANEL {VERSION} {i:X}"))
            .collect();
        let text: String = CONTENTS
            .iter()
            .zip(&contents)
            .map(|(name, data)| {
                format!(
                    "{}  {name}\n",
                    format!("{:02x}", data.as_bytes().last().unwrap()).repeat(32)
                )
            })
            .collect();
        let mut raw = HEADER.to_vec();
        for entry in std::iter::once(&text).chain(&contents) {
            raw.extend((entry.len() as u32).to_le_bytes());
            raw.extend(entry.as_bytes());
        }
        let parse = |b: &[u8]| Bundle::parse(b, VERSION, digest).is_some();
        let payload = Bundle::parse(&raw, VERSION, digest).unwrap();
        assert_eq!(payload.release(), VERSION);
        assert!(payload.file("../LEEME.txt").is_none());
        assert_eq!(
            payload.size() as usize,
            raw.len() - HEADER.len() - 4 * (CONTENTS.len() + 1)
        );
        assert!(Bundle::parse(&raw, "0.0.0", digest).is_none());
        assert!(Bundle::parse(&raw, VERSION, |_| None).is_none());
        for cut in 0..raw.len() {
            assert!(!parse(&raw[..cut]));
        }
        for i in [
            0,
            HEADER.len(),
            HEADER.len() + 3,
            HEADER.len() + 4,
            raw.len() - 1,
        ] {
            raw[i] ^= 0x80;
            assert!(!parse(&raw));
            raw[i] ^= 0x80;
        }
        raw.push(0);
        assert!(!parse(&raw));
    }
}
