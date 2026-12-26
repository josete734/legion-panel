//! Local WMI brightness for a single active display. Call on an MTA worker,
//! never in the window procedure. A zero delta reads without writing.

fn target(current: u8, levels: &[u8], delta: i8) -> Option<u8> {
    if !(-100..=100).contains(&delta)
        || !levels.contains(&current)
        || levels.iter().any(|&v| v > 100)
    {
        return None;
    }
    let goal = current.saturating_add_signed(delta).min(100);
    // Some firmware advertises sparse or unsorted levels. Always make
    // progress in the requested direction unless already at the boundary.
    Some(
        levels
            .iter()
            .copied()
            .filter(|&v| (delta > 0 && v > current) || (delta < 0 && v < current))
            .min_by_key(|&v| (v.abs_diff(goal), v.abs_diff(current)))
            .unwrap_or(current),
    )
}

#[cfg(windows)]
pub use system::change;

#[cfg(windows)]
mod system {
    use super::target;
    use std::{ptr::null_mut, sync::Mutex};
    use windows::Win32::System::{
        Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
        },
        Ole::{
            SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetElemsize, SafeArrayGetLBound,
            SafeArrayGetUBound,
        },
        Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE},
        Variant::{VARIANT, VT_ARRAY, VT_BSTR, VT_I4, VT_UI1, VT_UI4},
        Wmi::{
            IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_CONNECT_USE_MAX_WAIT,
            WBEM_FLAG_ENSURE_LOCATABLE, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
            WBEM_FLAG_RETURN_WBEM_COMPLETE, WBEM_S_FALSE, WbemLocator,
        },
    };
    use windows::core::{BSTR, IUnknown, PCWSTR, Param, w};

    const READ: &str = "SELECT * FROM WmiMonitorBrightness WHERE Active = TRUE";
    const WRITE: &str = "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE";
    static BUSY: Mutex<()> = Mutex::new(());

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: this guard is created after successful initialization on this worker.
            unsafe { CoUninitialize() };
        }
    }

    /// WMI needs this on each proxy, also on the one that brings the rows: by
    /// default a program lets it know who asks, but not act on their behalf.
    fn trust(proxy: impl Param<IUnknown>) -> Option<()> {
        // SAFETY: the calling worker owns COM. Use the existing local identity
        // and set only this proxy's blanket, never process-wide COM security.
        unsafe {
            CoSetProxyBlanket(
                proxy,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
            .ok()
        }
    }

    fn connect() -> Option<IWbemServices> {
        let empty = BSTR::new();
        // SAFETY: the calling worker owns COM and every string outlives the call.
        unsafe {
            let locator: IWbemLocator =
                CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
            let service = locator
                .ConnectServer(
                    &BSTR::from(r"ROOT\WMI"),
                    &empty,
                    &empty,
                    &empty,
                    WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
                    &empty,
                    None,
                )
                .ok()?;
            trust(&service)?;
            Some(service)
        }
    }

    fn single(service: &IWbemServices, query: &str) -> Option<IWbemClassObject> {
        let mut rows = [None, None];
        let mut count = 0;
        // SAFETY: two owned output slots and a writable count. WBEM_S_FALSE
        // confirms end of enumeration. A timeout with one row is ambiguous.
        let result = unsafe {
            let cursor = service
                .ExecQuery(
                    &BSTR::from("WQL"),
                    &BSTR::from(query),
                    WBEM_FLAG_FORWARD_ONLY
                        | WBEM_FLAG_RETURN_IMMEDIATELY
                        | WBEM_FLAG_ENSURE_LOCATABLE,
                    None,
                )
                .ok()?;
            trust(&cursor)?;
            cursor.Next(1000, &mut rows, &mut count)
        };
        if result.0 != WBEM_S_FALSE.0 || count != 1 {
            return None;
        }
        rows[0].take()
    }

    fn get(row: &IWbemClassObject, key: PCWSTR) -> Option<VARIANT> {
        let mut value = VARIANT::default();
        // SAFETY: keys are static NUL-terminated UTF-16. The VARIANT is owned
        // and automatically cleared after its contents have been copied.
        unsafe { row.Get(key, 0, &mut value, None, None).ok()? };
        Some(value)
    }

    fn text(row: &IWbemClassObject, key: PCWSTR) -> Option<BSTR> {
        let value = get(row, key)?;
        if value.vt() != VT_BSTR {
            return None;
        }
        let string = BSTR::try_from(&value).ok()?;
        (!string.is_empty() && !string.contains(&0)).then_some(string)
    }

    fn number(row: &IWbemClassObject, key: PCWSTR) -> Option<u32> {
        let value = get(row, key)?;
        if !matches!(value.vt(), VT_UI1 | VT_I4 | VT_UI4) {
            return None;
        }
        u32::try_from(&value).ok()
    }

    fn levels(row: &IWbemClassObject) -> Option<Vec<u8>> {
        let expected = number(row, w!("Levels"))?;
        let values = get(row, w!("Level"))?;
        if !(1..=101).contains(&expected) || values.vt() != (VT_ARRAY | VT_UI1) {
            return None;
        }
        // SAFETY: the variant is a non-byref array of bytes. Retain the owner
        // and verify rank, element size and bounds before copying each byte.
        unsafe {
            let array = values.Anonymous.Anonymous.Anonymous.parray;
            if array.is_null() || SafeArrayGetDim(array) != 1 || SafeArrayGetElemsize(array) != 1 {
                return None;
            }
            let start = SafeArrayGetLBound(array, 1).ok()?;
            let end = SafeArrayGetUBound(array, 1).ok()?;
            if end.checked_sub(start)? != (expected - 1) as i32 {
                return None;
            }
            let mut result = Vec::with_capacity(expected as usize);
            for index in start..=end {
                let mut byte: u8 = 0;
                SafeArrayGetElement(array, &index, (&raw mut byte).cast()).ok()?;
                result.push(byte);
            }
            Some(result)
        }
    }

    fn read(service: &IWbemServices) -> Option<(BSTR, u8, Vec<u8>)> {
        let row = single(service, READ)?;
        let name = text(&row, w!("InstanceName"))?;
        let current = u8::try_from(number(&row, w!("CurrentBrightness"))?).ok()?;
        let supported = levels(&row)?;
        target(current, &supported, 0)?;
        Some((name, current, supported))
    }

    fn set(
        service: &IWbemServices,
        path: &BSTR,
        value: u8,
        permitted: impl Fn() -> bool,
    ) -> Option<()> {
        let mut class = None;
        let mut signature = None;
        let mut result = None;
        let method = BSTR::from("WmiSetBrightness");
        // SAFETY: class and method names are fixed. Spawn the provider's own
        // input object and pass typed values. WMI maps CIM_UINT32 to VT_I4.
        unsafe {
            service
                .GetObject(
                    &BSTR::from("WmiMonitorBrightnessMethods"),
                    WBEM_FLAG_RETURN_WBEM_COMPLETE,
                    None,
                    Some(&mut class),
                    None,
                )
                .ok()?;
            class?
                .GetMethod(w!("WmiSetBrightness"), 0, &mut signature, null_mut())
                .ok()?;
            let params = signature?.SpawnInstance(0).ok()?;
            params.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0).ok()?;
            params
                .Put(w!("Brightness"), 0, &VARIANT::from(value), 0)
                .ok()?;
            // Revalidate after the potentially slow WMI lookups.
            if !permitted() {
                return None;
            }
            service
                .ExecMethod(
                    path,
                    &method,
                    WBEM_FLAG_RETURN_WBEM_COMPLETE,
                    None,
                    &params,
                    Some(&mut result),
                    None,
                )
                .ok()?;
        }
        // Some drivers obey without answering. The level is read again anyway.
        let refused = result
            .and_then(|r| number(&r, w!("ReturnValue")))
            .is_some_and(|code| code != 0);
        (!refused).then_some(())
    }

    pub fn change(delta: i8, permitted: impl Fn() -> bool) -> Option<u8> {
        let _busy = BUSY.try_lock().ok()?;
        if !permitted() {
            return None;
        }
        // SAFETY: every successful initialization is balanced on this worker
        // after dropping the WMI service, method objects and query results.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()? };
        let _apartment = Apartment;
        let service = connect()?;
        let (name, current, supported) = read(&service)?;
        let desired = target(current, &supported, delta)?;
        if desired == current {
            return Some(current);
        }
        let methods = single(&service, WRITE)?;
        if text(&methods, w!("InstanceName"))? != name {
            return None;
        }
        // Use the provider's relative path rather than building WQL from device data.
        let path = text(&methods, w!("__RELPATH"))?;
        set(&service, &path, desired, permitted)?;
        let (actual_name, actual, _) = read(&service)?;
        (actual_name == name).then_some(actual)
    }
}

#[cfg(test)]
mod tests {
    use super::target;

    #[test]
    fn exact_five_point_steps_and_boundaries() {
        let levels: Vec<_> = (0..=100).collect();
        for current in 0u8..=100 {
            assert_eq!(target(current, &levels, 0), Some(current));
            assert_eq!(target(current, &levels, 5), Some((current + 5).min(100)));
            assert_eq!(target(current, &levels, 35), Some((current + 35).min(100)));
            assert_eq!(
                target(current, &levels, -5),
                Some(current.saturating_sub(5))
            );
        }
    }

    #[test]
    fn coarse_firmware_levels_always_progress_in_the_requested_direction() {
        let levels = [80, 10, 100, 25, 50];
        assert_eq!(target(25, &levels, 5), Some(50));
        assert_eq!(target(50, &levels, -5), Some(25));
        assert_eq!(target(10, &levels, -5), Some(10));
        assert_eq!(target(100, &levels, 5), Some(100));
        assert_eq!(target(20, &[0, 20, 23, 27, 30], 5), Some(23));
    }

    #[test]
    fn inconsistent_firmware_or_invalid_delta_fails_closed() {
        assert_eq!(target(20, &[], 5), None);
        assert_eq!(target(15, &[10, 20], 5), None);
        assert_eq!(target(20, &[10, 20, 250], 5), None);
        assert_eq!(target(20, &[10, 20], i8::MIN), None);
    }

    /// Only reads. For the console itself, with `--ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a built-in screen"]
    fn reads_the_built_in_screen() {
        let level = super::change(0, || true);
        println!("brightness: {level:?}");
        assert!(level.is_some());
    }
}
