//! Local hardware status. Independent of Explorer and its notification area.
use crate::{icons, network::Link};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bluetooth {
    On,
    Off,
    Disabled,
    #[default]
    Unknown,
}

impl Bluetooth {
    pub fn label(self) -> &'static str {
        match self {
            Self::On => "Activado",
            Self::Off => "Desactivado",
            Self::Disabled => "No disponible",
            Self::Unknown => "Ver ajustes",
        }
    }

    pub fn glyph(self) -> char {
        match self {
            Self::On | Self::Unknown => icons::BLUETOOTH,
            Self::Off | Self::Disabled => icons::BLUETOOTH_OFF,
        }
    }

    #[cfg(any(test, windows))]
    fn combine(radios: impl Iterator<Item = Self>) -> Self {
        radios
            .max_by_key(|r| match r {
                Self::On => 3,
                Self::Unknown => 2,
                Self::Off => 1,
                Self::Disabled => 0,
            })
            .unwrap_or_default()
    }
}

impl Details {
    pub fn network_title(&self) -> &'static str {
        match self.internet {
            Some(true) => "Con Internet",
            Some(false) => "Sin Internet",
            None => "Red",
        }
    }
}

impl Link {
    pub fn label(self) -> &'static str {
        match self {
            Self::WiFi => "Wi-Fi",
            Self::Ethernet => "Ethernet",
            Self::Other => "Red local",
            Self::Disconnected => "Sin conexión",
            Self::Unknown => "Ver ajustes",
        }
    }

    pub fn glyph(self) -> char {
        match self {
            Self::WiFi => icons::WIFI,
            Self::Disconnected => icons::WIFI_OFF,
            _ => icons::GLOBE,
        }
    }

    pub fn connected(self) -> bool {
        matches!(self, Self::Ethernet | Self::WiFi | Self::Other)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Power {
    pub plugged: Option<bool>,
    pub remaining: Option<u32>,
}

impl Power {
    pub fn label(self, status: Option<(u8, bool)>) -> String {
        let Some((level, charging)) = status else {
            return "Ver energía".into();
        };
        let mut line = format!("{level} %");
        if charging {
            line.push_str(" · Cargando");
        } else if self.plugged == Some(true) {
            line.push_str(" · Enchufada");
        } else if self.plugged == Some(false)
            && let Some(seconds @ 60..=359999) = self.remaining
        {
            let (h, m) = (seconds / 3600, seconds / 60 % 60);
            if h == 0 {
                line.push_str(&format!(" · ~{m} min"));
            } else {
                line.push_str(&format!(" · ~{h} h {m:02}"));
            }
        }
        line
    }
}

/// No network names or device IDs. The speaker label lives only on the open page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub link: Link,
    pub internet: Option<bool>,
    pub bluetooth: Bluetooth,
    pub output: Option<String>,
    pub power: Power,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Signals {
    pub link: Link,
    pub sound: Option<(u8, bool)>,
}

pub fn speaker(volume: Option<(u8, bool)>) -> char {
    match volume {
        Some((_, true) | (0, false)) => icons::VOLUME_X,
        Some((1..=49, false)) => icons::VOLUME_1,
        Some(_) => icons::VOLUME_2,
        None => icons::VOLUME,
    }
}

#[cfg(windows)]
fn radio(permitted: &dyn Fn() -> bool) -> Option<Bluetooth> {
    use std::time::{Duration, Instant};
    use windows::Devices::Radios::{Radio, RadioKind, RadioState};
    let limit = Instant::now() + Duration::from_millis(650);
    let op = Radio::GetRadiosAsync().ok()?;
    if !crate::media::wait(
        limit,
        || Some(op.Status().ok()?.0),
        || {
            let _ = op.Cancel();
        },
    ) || !permitted()
    {
        return None;
    }
    let devices = op.GetResults().ok()?;
    let count = devices.Size().ok()?;
    if count > 64 {
        return None;
    }
    Some(Bluetooth::combine((0..count).filter_map(|i| {
        let Ok(device) = devices.GetAt(i) else {
            return Some(Bluetooth::Unknown);
        };
        match device.Kind() {
            Ok(RadioKind::Bluetooth) => (),
            Ok(_) => return None,
            Err(_) => return Some(Bluetooth::Unknown),
        }
        Some(match device.State() {
            Ok(RadioState::On) => Bluetooth::On,
            Ok(RadioState::Off) => Bluetooth::Off,
            Ok(RadioState::Disabled) => Bluetooth::Disabled,
            _ => Bluetooth::Unknown,
        })
    })))
}

#[cfg(windows)]
pub fn details(permitted: &dyn Fn() -> bool) -> Details {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut result = Details::default();
    if !permitted() {
        return result;
    }
    let mut p = SYSTEM_POWER_STATUS::default();
    // SAFETY: unshared local output, no device settings are changed.
    if unsafe { GetSystemPowerStatus(&mut p) } != 0 {
        result.power = Power {
            plugged: (p.ACLineStatus <= 1).then_some(p.ACLineStatus == 1),
            remaining: (p.BatteryLifeTime != u32::MAX).then_some(p.BatteryLifeTime),
        };
    }
    result.link = crate::network::read();
    if let Some(_apartment) = crate::media::apartment()
        && permitted()
    {
        result.internet = crate::network::internet();
        result.output = crate::audio::output_name();
        result.bluetooth = radio(permitted).unwrap_or_default();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reachability_is_independent_of_physical_link() {
        let mut d = Details {
            link: Link::WiFi,
            ..Details::default()
        };
        assert_eq!(d.network_title(), "Red");
        d.internet = Some(false);
        assert!(d.link.connected());
        assert_eq!(d.network_title(), "Sin Internet");
        d.internet = Some(true);
        assert_eq!(d.network_title(), "Con Internet");
    }
    #[test]
    fn unavailable_does_not_claim_off_or_disconnected() {
        assert_ne!(Link::Unknown.glyph(), Link::Disconnected.glyph());
        assert_ne!(Bluetooth::Unknown.label(), Bluetooth::Off.label());
        assert_eq!(Bluetooth::combine([].into_iter()), Bluetooth::Unknown);
        assert_eq!(
            Bluetooth::combine([Bluetooth::Off, Bluetooth::Unknown].into_iter()),
            Bluetooth::Unknown
        );
        assert_eq!(
            Bluetooth::combine([Bluetooth::Unknown, Bluetooth::On].into_iter()),
            Bluetooth::On
        );
        assert!(!Link::Unknown.connected());
        assert!(Link::Ethernet.connected());
        assert_ne!(speaker(None), speaker(Some((0, false))));
        assert_eq!(speaker(Some((51, true))), icons::VOLUME_X);
    }

    #[test]
    fn estimates_are_only_shown_on_battery_with_a_known_lifetime() {
        let s = Some((67, false));
        let p = Power {
            plugged: Some(false),
            remaining: Some(3810),
        };
        assert_eq!(p.label(s), "67 % · ~1 h 03");
        assert_eq!(p.label(Some((67, true))), "67 % · Cargando");
        assert_eq!(
            Power {
                plugged: Some(true),
                ..p
            }
            .label(s),
            "67 % · Enchufada"
        );
        assert_eq!(Power { plugged: None, ..p }.label(s), "67 %");
        for remaining in [None, Some(0), Some(59), Some(u32::MAX)] {
            assert_eq!(Power { remaining, ..p }.label(s), "67 %");
        }
        assert_eq!(
            Power {
                remaining: Some(125),
                ..p
            }
            .label(s),
            "67 % · ~2 min"
        );
    }
}
