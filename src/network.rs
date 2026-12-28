//! Physical link and Windows' independent Internet indication. No app probes.

/// Aggregate IPv4/IPv6 reachability. Never attribute a VPN route to a
/// particular adapter, and never describe a missing reading as an outage.
#[cfg(windows)]
pub fn internet() -> Option<bool> {
    use windows::Win32::{
        Networking::NetworkListManager::{
            INetworkListManager, NLM_CONNECTIVITY_IPV4_INTERNET, NLM_CONNECTIVITY_IPV6_INTERNET,
            NetworkListManager,
        },
        System::Com::{CLSCTX_ALL, CoCreateInstance},
    };
    // SAFETY: the tray worker has initialized its COM apartment. No network
    // names, URLs, credentials or per-application traffic are queried.
    unsafe {
        let manager: INetworkListManager =
            CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).ok()?;
        let flags = manager.GetConnectivity().ok()?.0;
        Some((flags & (NLM_CONNECTIVITY_IPV4_INTERNET.0 | NLM_CONNECTIVITY_IPV6_INTERNET.0)) != 0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    WiFi,
    Ethernet,
    Other,
    Disconnected,
    #[default]
    Unknown,
}

#[cfg(any(windows, test))]
fn indication(flags: u8, kind: Link, up: Option<bool>, connected: Option<bool>) -> Option<Link> {
    // MIB_IF_ROW2.InterfaceAndOperStatusFlags (netioapi.h). Virtual switches
    // can report Ethernet even when the host has no physical link.
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 1 << 1;
    const NO_MEDIA: u8 = 1 << 4;
    const ENDPOINT: u8 = 1 << 7;
    if flags & (HARDWARE | FILTER | ENDPOINT) != HARDWARE {
        return None;
    }
    Some(match (up, connected) {
        _ if flags & NO_MEDIA != 0 => Link::Disconnected,
        (Some(false), _) | (_, Some(false)) => Link::Disconnected,
        (Some(true), Some(true)) => kind,
        _ => Link::Unknown,
    })
}

#[cfg(any(windows, test))]
fn preferred(links: impl Iterator<Item = Link>) -> Link {
    // Stable display priority when docked. This does not select a route.
    links
        .max_by_key(|link| match link {
            Link::Ethernet => 4,
            Link::WiFi => 3,
            Link::Other => 2,
            Link::Unknown => 1,
            Link::Disconnected => 0,
        })
        .unwrap_or(Link::Unknown)
}

#[cfg(windows)]
pub fn read() -> Link {
    use windows_sys::Win32::NetworkManagement::{IpHelper::*, Ndis as ndis};

    fn sample(row: &MIB_IF_ROW2) -> Option<Link> {
        let kind = match row.Type {
            IF_TYPE_SOFTWARE_LOOPBACK | IF_TYPE_TUNNEL => return None,
            IF_TYPE_IEEE80211 => Link::WiFi,
            IF_TYPE_ETHERNET_CSMACD => Link::Ethernet,
            _ => Link::Other,
        };
        let up = match row.OperStatus {
            _ if row.AdminStatus == ndis::NET_IF_ADMIN_STATUS_DOWN => Some(false),
            ndis::IfOperStatusUp => Some(true),
            ndis::IfOperStatusDown
            | ndis::IfOperStatusLowerLayerDown
            | ndis::IfOperStatusNotPresent => Some(false),
            _ => None,
        };
        let connected = match row.MediaConnectState {
            ndis::MediaConnectStateConnected => Some(true),
            ndis::MediaConnectStateDisconnected => Some(false),
            _ => None,
        };
        indication(
            row.InterfaceAndOperStatusFlags._bitfield,
            kind,
            up,
            connected,
        )
    }

    let mut table = std::ptr::null_mut();
    // SAFETY: IP Helper supplies one allocation with NumEntries aligned rows.
    // Borrow the variable-length array in place and release the table once.
    unsafe {
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return Link::Unknown;
        }
        let rows = std::slice::from_raw_parts(
            (&raw const (*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        );
        let link = preferred(rows.iter().filter_map(sample));
        FreeMibTable(table.cast());
        link
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_filters_and_endpoint_devices_do_not_imply_a_link() {
        for flags in [0, 0x04, 0x03, 0x81] {
            assert_eq!(
                indication(flags, Link::Ethernet, Some(true), Some(true)),
                None
            );
        }
        assert_eq!(preferred(std::iter::empty()), Link::Unknown);
    }

    #[test]
    fn both_local_signals_must_be_positive() {
        let wifi = |up, media| indication(1, Link::WiFi, up, media);
        assert_eq!(wifi(Some(true), Some(true)), Some(Link::WiFi));
        assert_eq!(wifi(None, Some(true)), Some(Link::Unknown));
        assert_eq!(wifi(Some(true), None), Some(Link::Unknown));
        assert_eq!(wifi(None, Some(false)), Some(Link::Disconnected));
        assert_eq!(wifi(Some(false), Some(true)), Some(Link::Disconnected));
        assert_eq!(
            indication(0x11, Link::WiFi, Some(true), Some(true)),
            Some(Link::Disconnected)
        );
    }

    #[test]
    fn display_priority_is_independent_of_enumeration_order() {
        use Link::*;
        let links = [Disconnected, Unknown, Other, WiFi, Ethernet];
        for (index, &link) in links.iter().enumerate() {
            let candidates = links[..=index].iter().copied();
            assert_eq!(preferred(candidates.clone()), link);
            assert_eq!(preferred(candidates.rev()), link);
        }
    }
}
