//! Visible buttons in Explorer's notification area. A listing never invokes
//! anything. Only plain data crosses the boundary of the worker apartment.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    App,
    Overflow,
    QuickSettings,
    Notifications,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Explorer {
    tray: isize,
    root: isize,
    classic: bool,
    pid: u32,
    started: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Identity {
    explorer: Explorer,
    runtime: Vec<i32>,
    stamp: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub label: String,
    pub kind: Kind,
    pub menu_only: bool,
    complete: bool,
    identity: Option<Identity>,
}

impl Entry {
    /// Artwork hint only. Invocation always uses the independently checked UIA identity.
    pub fn catalog_icon(&self, apps: &[crate::launch::App]) -> Option<usize> {
        if self.kind != Kind::App || !self.complete {
            return None;
        }
        let mut matches = apps
            .iter()
            .enumerate()
            .filter(|(_, app)| app.name.eq_ignore_ascii_case(&self.label));
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Listing {
    #[default]
    Loading,
    NoExplorer,
    Unavailable,
    Ready(Vec<Entry>),
    Native(
        Vec<crate::tray_host::Notification>,
        crate::tray_host::Unshown,
    ),
}

/// A refresh may reorder, remove, or re-create a button. A row number,
/// display name, PID or icon on its own is never a stable selection.
pub enum Selection {
    Windows(Entry),
    Native(crate::tray_host::Notification),
}

impl Listing {
    pub fn selection(&self, index: usize) -> Option<Selection> {
        match self {
            Self::Ready(rows) => rows
                .get(index)
                .filter(|item| item.identity.is_some())
                .cloned()
                .map(Selection::Windows),
            Self::Native(rows, _) => rows.get(index).cloned().map(Selection::Native),
            _ => None,
        }
    }

    pub fn position(&self, selection: Option<Selection>) -> usize {
        match (self, selection) {
            (Self::Ready(rows), Some(Selection::Windows(item))) => {
                rows.iter().position(|row| row == &item)
            }
            (Self::Native(rows, _), Some(Selection::Native(item))) => {
                rows.iter().position(|row| row == &item)
            }
            _ => None,
        }
        .unwrap_or(0)
    }
}

fn label(kind: Kind, app: &str) -> String {
    match kind {
        Kind::App => app,
        Kind::Overflow => "Iconos ocultos",
        Kind::QuickSettings => "Ajustes rápidos",
        Kind::Notifications => "Notificaciones",
    }
    .to_owned()
}

pub fn demo() -> Listing {
    Listing::Ready(
        [
            (Kind::Overflow, ""),
            (Kind::App, "Nube azul"),
            (Kind::App, "Mando portátil"),
            (Kind::QuickSettings, ""),
            (Kind::Notifications, ""),
        ]
        .into_iter()
        .map(|(kind, name)| Entry {
            label: label(kind, name),
            kind,
            menu_only: false,
            complete: true,
            identity: None,
        })
        .collect(),
    )
}

#[cfg(any(windows, test))]
mod buttons {
    use super::*;
    use std::{
        hash::{BuildHasher, RandomState},
        sync::LazyLock,
    };

    pub(super) const LIMIT: usize = 24;
    // Both the native provider query and local validation use this allowlist.
    pub(super) const IDS: &[(&str, Kind)] = &[
        ("NotifyItemIcon", Kind::App),
        ("ChevronIconView", Kind::Overflow),
        ("ControlCenterButton", Kind::QuickSettings),
        ("NotificationCenterButton", Kind::Notifications),
    ];
    pub(super) const CLASSES: &[(&str, Kind)] = &[
        ("SystemTray.NotifyIconView", Kind::App),
        ("NotifyIconView", Kind::App),
        ("SystemTray.ChevronIconView", Kind::Overflow),
        ("ChevronIconView", Kind::Overflow),
    ];

    pub(super) fn role(id: &str, class: &str) -> Option<Kind> {
        let by_id = IDS.iter().find(|(s, _)| id == *s).map(|p| p.1);
        let by_class = CLASSES.iter().find(|(s, _)| class == *s).map(|p| p.1);
        match (by_id, by_class) {
            (Some(a), Some(b)) if a != b => None,
            (_, Some(kind)) => Some(kind),
            (kind, _) if matches!(class, "" | "Button") => kind,
            (Some(kind @ (Kind::QuickSettings | Kind::Notifications)), _)
                if matches!(class, "OmniButton" | "SystemTray.OmniButton") =>
            {
                Some(kind)
            }
            _ => None,
        }
    }

    // A blank class and ID alone never identify a tray icon. The Win32
    // provider exposes *virtual* buttons as direct toolbar children. Only
    // the verified notification toolbar may use this narrow alternative.
    pub(super) fn button_role(owner: Explorer, id: &str, class: &str) -> Option<Kind> {
        if owner.classic {
            return (owner.root != owner.tray && id.is_empty() && class.is_empty())
                .then_some(Kind::App);
        }
        role(id, class)
    }

    fn excluded(text: &str) -> bool {
        let compact: String = text
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        ["legionpanel", "cometa", "allyneo"]
            .iter()
            .any(|s| compact.contains(s))
    }

    fn printable(c: &char) -> bool {
        !c.is_control()
            && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}')
    }

    pub(super) fn entry(
        explorer: Explorer,
        runtime: Vec<i32>,
        id: &str,
        class: &str,
        name: &str,
    ) -> Option<Entry> {
        let kind = button_role(explorer, id, class)?;
        if !(2..=32).contains(&runtime.len())
            || runtime.iter().all(|part| *part == 0)
            || excluded(name)
            || excluded(id)
        {
            return None;
        }
        let first = name
            .split(['\r', '\n', '\u{85}', '\u{2028}', '\u{2029}'])
            .next()?;
        let clean: String = first.chars().filter(printable).collect();
        let short: String = clean.trim().chars().take(48).collect();
        let short = short.trim_end();
        if !crate::canvas::legible(short) {
            return None;
        }
        // Detect even changes beyond the displayed line without retaining
        // full tooltips or application-specific automation IDs in the listing.
        static KEY: LazyLock<RandomState> = LazyLock::new(RandomState::new);
        let stamp = KEY.hash_one((id, class, name));
        Some(Entry {
            label: label(kind, short),
            kind,
            menu_only: false,
            complete: name.trim() == short,
            identity: Some(Identity {
                explorer,
                runtime,
                stamp,
            }),
        })
    }

    // If the provider reused a runtime ID during enumeration or two controls
    // would look identical, omit both instead of picking an arbitrary one.
    pub(super) fn unique<T>(items: Vec<(Entry, T)>) -> Vec<(Entry, T)> {
        let mut keep = vec![true; items.len()];
        let mut labels = std::collections::HashMap::new();
        let mut runtime_ids = std::collections::HashMap::new();
        for (i, (item, _)) in items.iter().enumerate() {
            let Some(id) = &item.identity else {
                keep[i] = false;
                continue;
            };
            for other in [
                labels.insert(item.label.to_lowercase(), i),
                runtime_ids.insert(&id.runtime, i),
            ]
            .into_iter()
            .flatten()
            {
                keep[other] = false;
                keep[i] = false;
            }
        }
        items
            .into_iter()
            .zip(keep)
            .filter_map(|(item, ok)| ok.then_some(item))
            .take(LIMIT)
            .collect()
    }

    pub(super) fn activate(
        selected: &Entry,
        current: &Entry,
        permitted: &dyn Fn() -> bool,
        invoke: impl FnOnce() -> bool,
    ) -> bool {
        selected.identity.is_some() && selected == current && permitted() && invoke()
    }
}

#[cfg(windows)]
pub use native::{invoke, read};

#[cfg(windows)]
mod native {
    use super::{buttons::*, *};
    use crate::rescue::{Desktop, windows as shell};
    use std::{
        ptr::{null, null_mut},
        sync::Mutex,
    };
    use windows::{
        Win32::{
            Foundation::HWND,
            System::{
                Com::{
                    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                    CoUninitialize, SAFEARRAY,
                },
                Ole::{
                    SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetElemsize,
                    SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayGetVartype,
                },
                Variant::{VARIANT, VT_I4},
            },
            UI::Accessibility::*,
        },
        core::BSTR,
    };
    use windows_sys::{
        Win32::{
            Foundation::{HWND as RawWindow, POINT, RECT},
            Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint},
            UI::WindowsAndMessaging::{
                FindWindowExW, GetWindowRect, GetWindowThreadProcessId, IsChild, IsWindowVisible,
            },
        },
        core::w,
    };

    /// Follow only the two known Win32 paths below TrayNotifyWnd.
    /// No generic toolbar search elsewhere on the taskbar.
    fn toolbar(area: RawWindow, pid: u32) -> Option<RawWindow> {
        let child = |parent, class| {
            let mut actual = 0;
            // SAFETY: class names below are static UTF-16 strings. Verify
            // every intermediate HWND and refuse an ambiguous sibling.
            unsafe {
                let hwnd = FindWindowExW(parent, null_mut(), class, null());
                (!hwnd.is_null()
                    && FindWindowExW(parent, hwnd, class, null()).is_null()
                    && GetWindowThreadProcessId(hwnd, &mut actual) != 0
                    && actual == pid
                    && IsWindowVisible(hwnd) != 0)
                    .then_some(hwnd)
            }
        };
        let direct = child(area, w!("ToolbarWindow32"));
        let nested =
            child(area, w!("SysPager")).and_then(|pager| child(pager, w!("ToolbarWindow32")));
        direct.xor(nested)
    }

    fn explorer() -> Option<Explorer> {
        let (tray, pid) = shell::explorer_tray()?;
        let bar = tray as RawWindow;
        // SAFETY: only follow direct children of the verified taskbar. An
        // all-XAML taskbar may expose these controls directly under the bar.
        unsafe {
            let area = FindWindowExW(bar, null_mut(), w!("TrayNotifyWnd"), null());
            let mut root = if area.is_null() {
                bar
            } else {
                let bridge = FindWindowExW(
                    area,
                    null_mut(),
                    w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                    null(),
                );
                if bridge.is_null() { area } else { bridge }
            };
            let mut owner = 0;
            if GetWindowThreadProcessId(root, &mut owner) == 0
                || owner != pid
                || IsWindowVisible(root) == 0
                || (root != bar && IsChild(bar, root) == 0)
            {
                return None;
            }
            let classic = if root == area
                && !area.is_null()
                && let Some(toolbar) = toolbar(area, pid)
            {
                root = toolbar;
                true
            } else {
                false
            };
            // A shell restart can recycle both an HWND and a numeric PID.
            let started = crate::desktop::process_start(pid)?;
            Some(Explorer {
                tray,
                root: root as isize,
                classic,
                pid,
                started,
            })
        }
    }

    struct Runtime(*mut SAFEARRAY);
    impl Drop for Runtime {
        fn drop(&mut self) {
            // SAFETY: each successful GetRuntimeId transfers one array.
            let _ = unsafe { SafeArrayDestroy(self.0) };
        }
    }

    fn runtime_id(button: &IUIAutomationElement) -> Option<Vec<i32>> {
        // SAFETY: keep the array alive through every read. Only accept a
        // one-dimensional array of bounded, signed 32-bit runtime ID parts.
        unsafe {
            let p = button.GetRuntimeId().ok()?;
            if p.is_null() {
                return None;
            }
            let _array = Runtime(p);
            if SafeArrayGetDim(p) != 1
                || SafeArrayGetElemsize(p) != 4
                || SafeArrayGetVartype(p).ok()? != VT_I4
            {
                return None;
            }
            let first = SafeArrayGetLBound(p, 1).ok()?;
            let last = SafeArrayGetUBound(p, 1).ok()?;
            if !(1..32).contains(&last.checked_sub(first)?) {
                return None;
            }
            (first..=last)
                .map(|i| {
                    let mut part = 0i32;
                    SafeArrayGetElement(p, &i, (&raw mut part).cast()).ok()?;
                    Some(part)
                })
                .collect()
        }
    }

    fn filter(uia: &IUIAutomation2, owner: Explorer) -> Option<IUIAutomationCondition> {
        // SAFETY: all VARIANTs are typed and live throughout the call.
        // Match tray-specific selectors at the provider, before requesting
        // any name. Never enumerate general taskbar buttons or window titles.
        unsafe {
            let mut condition = if owner.classic {
                // TreeScope_Children of the verified toolbar only.
                uia.CreateTrueCondition().ok()?
            } else {
                let mut selectors = Vec::new();
                for (property, names) in [
                    (UIA_AutomationIdPropertyId, IDS),
                    (UIA_ClassNamePropertyId, CLASSES),
                ] {
                    for &(s, _) in names {
                        selectors.push(Some(
                            uia.CreatePropertyCondition(property, &VARIANT::from(s))
                                .ok()?,
                        ));
                    }
                }
                uia.CreateOrConditionFromNativeArray(&selectors).ok()?
            };
            for (property, value) in [
                (
                    UIA_ProcessIdPropertyId,
                    VARIANT::from(i32::try_from(owner.pid).ok()?),
                ),
                (
                    UIA_ControlTypePropertyId,
                    VARIANT::from(UIA_ButtonControlTypeId.0),
                ),
                (UIA_IsEnabledPropertyId, VARIANT::from(true)),
                (UIA_IsOffscreenPropertyId, VARIANT::from(false)),
            ] {
                let required = uia.CreatePropertyCondition(property, &value).ok()?;
                condition = uia.CreateAndCondition(&condition, &required).ok()?;
            }
            Some(condition)
        }
    }

    fn text(s: BSTR, limit: usize) -> Option<String> {
        if s.len() > limit || s.contains(&0) {
            return None;
        }
        String::from_utf16(&s).ok()
    }

    enum DirectAction {
        Invoke(IUIAutomationInvokePattern),
        Expand(IUIAutomationExpandCollapsePattern),
    }

    fn sample(owner: Explorer, button: &IUIAutomationElement) -> Option<(Entry, DirectAction)> {
        // SAFETY: the button belongs to this worker's apartment. Recheck
        // provider state after discovery, including the actual on-screen area.
        unsafe {
            if button.CurrentProcessId().ok()? as u32 != owner.pid
                || button.CurrentControlType().ok()? != UIA_ButtonControlTypeId
                || !button.CurrentIsEnabled().ok()?.as_bool()
                || button.CurrentIsOffscreen().ok()?.as_bool()
            {
                return None;
            }
            let mut bar = RECT::default();
            let rect = button.CurrentBoundingRectangle().ok()?;
            let center = POINT {
                x: rect.left.midpoint(rect.right),
                y: rect.top.midpoint(rect.bottom),
            };
            if rect.left >= rect.right
                || rect.top >= rect.bottom
                || GetWindowRect(owner.tray as RawWindow, &mut bar) == 0
                || !(bar.left..bar.right).contains(&center.x)
                || !(bar.top..bar.bottom).contains(&center.y)
                || MonitorFromPoint(center, MONITOR_DEFAULTTONULL).is_null()
            {
                return None;
            }
            let id = text(button.CurrentAutomationId().ok()?, 128)?;
            let class = text(button.CurrentClassName().ok()?, 128)?;
            button_role(owner, &id, &class)?;
            if owner.classic {
                let mut toolbar = RECT::default();
                if !button.CurrentNativeWindowHandle().ok()?.0.is_null()
                    || GetWindowRect(owner.root as RawWindow, &mut toolbar) == 0
                    || !(toolbar.left..toolbar.right).contains(&center.x)
                    || !(toolbar.top..toolbar.bottom).contains(&center.y)
                {
                    return None;
                }
            }
            // Choose one pattern during discovery. A failed invocation
            // must never turn into a second action. ShowContextMenu can
            // target an ancestor, so only use the button's own expander.
            let pattern = if let Ok(invoke) = button.GetCurrentPatternAs(UIA_InvokePatternId) {
                DirectAction::Invoke(invoke)
            } else {
                let can_invoke = button
                    .GetCurrentPropertyValue(UIA_IsInvokePatternAvailablePropertyId)
                    .ok()?;
                if bool::try_from(&can_invoke).ok()? {
                    return None;
                }
                let expander: IUIAutomationExpandCollapsePattern = button
                    .GetCurrentPatternAs(UIA_ExpandCollapsePatternId)
                    .ok()?;
                if expander.CurrentExpandCollapseState().ok()? != ExpandCollapseState_Collapsed {
                    return None;
                }
                DirectAction::Expand(expander)
            };
            let runtime = runtime_id(button)?;
            let name = text(button.CurrentName().ok()?, 512)?;
            let mut item = entry(owner, runtime, &id, &class, &name)?;
            item.menu_only = matches!(pattern, DirectAction::Expand(_));
            Some((item, pattern))
        }
    }

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: this worker owns one successful call to CoInitializeEx.
            unsafe { CoUninitialize() };
        }
    }

    fn with_buttons<T>(
        owner: Explorer,
        permitted: &dyn Fn() -> bool,
        use_buttons: impl FnOnce(Vec<(Entry, IUIAutomationElement)>) -> Option<T>,
    ) -> Option<T> {
        static BUSY: Mutex<()> = Mutex::new(());
        let _busy = BUSY.try_lock().ok()?;
        if !permitted() {
            return None;
        }
        // SAFETY: only the dedicated worker initializes and uses these COM
        // objects. All interfaces drop before the apartment, even on errors.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let _apartment = Apartment;
            let uia: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            uia.SetAutoSetFocus(false).ok()?;
            uia.SetConnectionTimeout(500).ok()?;
            uia.SetTransactionTimeout(500).ok()?;
            let root = uia.ElementFromHandle(HWND(owner.root as RawWindow)).ok()?;
            if root.CurrentProcessId().ok()? as u32 != owner.pid {
                return None;
            }
            let scope = if owner.classic {
                if root.CurrentControlType().ok()? != UIA_ToolBarControlTypeId
                    || root.CurrentNativeWindowHandle().ok()?.0 as isize != owner.root
                    || text(root.CurrentClassName().ok()?, 128)? != "ToolbarWindow32"
                {
                    return None;
                }
                TreeScope_Children
            } else {
                TreeScope_Descendants
            };
            let buttons = root.FindAll(scope, &filter(&uia, owner)?).ok()?;
            let count = usize::try_from(buttons.Length().ok()?).ok()?;
            if count > 2 * LIMIT {
                return None;
            }
            let mut items = Vec::new();
            for i in 0..count {
                if !permitted() {
                    return None;
                }
                let button = buttons.GetElement(i as i32).ok()?;
                if let Some((item, _)) = sample(owner, &button) {
                    items.push((item, button));
                }
            }
            if explorer()? != owner || !permitted() {
                return None;
            }
            use_buttons(unique(items))
        }
    }

    pub fn read(permitted: &dyn Fn() -> bool) -> Listing {
        if !permitted() {
            return Listing::Unavailable;
        }
        let Some(owner) = explorer() else {
            return if permitted() && shell::inspect() == Desktop::Absent {
                Listing::NoExplorer
            } else {
                Listing::Unavailable
            };
        };
        with_buttons(owner, permitted, |items| {
            Some(Listing::Ready(
                items.into_iter().map(|(item, _)| item).collect(),
            ))
        })
        .unwrap_or(Listing::Unavailable)
    }

    pub fn invoke(selected: &Entry, permitted: &dyn Fn() -> bool) -> bool {
        let Some(identity) = &selected.identity else {
            return false;
        };
        let owner = identity.explorer;
        if !permitted() || explorer() != Some(owner) {
            return false;
        }
        with_buttons(owner, permitted, |items| {
            let (_, button) = items.into_iter().find(|(item, _)| item == selected)?;
            let (current, pattern) = sample(owner, &button)?;
            if explorer()? != owner {
                return None;
            }
            // SAFETY: use only the freshly matched element's own pattern.
            // Never retry a timeout: the provider may have accepted the call.
            Some(activate(selected, &current, permitted, || unsafe {
                match pattern {
                    DirectAction::Invoke(action) => action.Invoke().is_ok(),
                    DirectAction::Expand(action) => {
                        action.CurrentExpandCollapseState() == Ok(ExpandCollapseState_Collapsed)
                            && permitted()
                            && action.Expand().is_ok()
                    }
                }
            }))
        })
        .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::{buttons::*, *};

    const SHELL: Explorer = Explorer {
        tray: 100,
        root: 101,
        classic: false,
        pid: 3,
        started: 4,
    };

    fn app(index: i32, name: &str) -> Option<Entry> {
        entry(
            SHELL,
            vec![42, index],
            "NotifyItemIcon",
            "SystemTray.NotifyIconView",
            name,
        )
    }

    #[test]
    fn only_unambiguous_complete_app_names_can_borrow_artwork() {
        let mut apps = crate::launch::sample();
        apps[0].name = "Example".into();
        let tile = app(1, "EXAMPLE").unwrap();
        assert_eq!(tile.catalog_icon(&apps), Some(0));
        for label in ["Example\nConnected", "Example 2", "Exam", "Example - 1"] {
            assert_eq!(app(1, label).unwrap().catalog_icon(&apps), None);
        }
        apps[1].name = apps[0].name.clone();
        assert_eq!(tile.catalog_icon(&apps), None);
        apps[0].name = "a".repeat(48);
        assert_eq!(app(1, &"a".repeat(49)).unwrap().catalog_icon(&apps), None);
        let mut system = tile;
        system.kind = Kind::Overflow;
        assert_eq!(system.catalog_icon(&apps), None);
    }

    #[test]
    fn only_known_and_consistent_buttons_qualify() {
        assert_eq!(role("NotifyItemIcon", "Button"), Some(Kind::App));
        assert_eq!(role("", "SystemTray.ChevronIconView"), Some(Kind::Overflow));
        assert_eq!(
            role("ControlCenterButton", "OmniButton"),
            Some(Kind::QuickSettings)
        );
        assert_eq!(
            role("NotificationCenterButton", "SystemTray.OmniButton"),
            Some(Kind::Notifications)
        );
        for (id, class) in [
            ("StartButton", "Button"),
            ("", "SystemTray.OmniButton"),
            ("NotifyItemIcon", "Taskbar.TaskListButton"),
            ("ControlCenterButton", "SystemTray.NotifyIconView"),
            ("", "Other.NotifyIconView"),
        ] {
            assert_eq!(role(id, class), None);
        }
    }

    #[test]
    fn blank_virtual_buttons_require_a_dedicated_notification_toolbar() {
        let classic = Explorer {
            classic: true,
            ..SHELL
        };
        let button = |owner, id, class| entry(owner, vec![42, 3], id, class, "Nube azul");
        let tile = button(classic, "", "").unwrap();
        assert_eq!(tile.kind, Kind::App);
        assert!(button(SHELL, "", "").is_none());
        assert!(
            button(
                Explorer {
                    root: SHELL.tray,
                    ..classic
                },
                "",
                ""
            )
            .is_none()
        );
        for (id, class) in [
            ("", "TrayShowDesktopButtonWClass"),
            ("1", "TrayClockWClass"),
            ("", "Button"),
            ("NotifyItemIcon", ""),
        ] {
            assert!(button(classic, id, class).is_none());
        }
        assert!(entry(classic, vec![42, 3], "", "", "Cometa").is_none());
        let other = button(
            Explorer {
                root: 102,
                ..classic
            },
            "",
            "",
        )
        .unwrap();
        assert!(!activate(&tile, &other, &|| true, || panic!()));
    }

    #[test]
    fn tooltips_are_bounded_and_keep_no_private_suffix() {
        let visible = app(1, " \u{200e}Nube azul\u{202e}  \r\nprivate status").unwrap();
        assert_eq!(visible.label, "Nube azul");
        assert!(!format!("{visible:?}").contains("private status"));
        let long = app(1, &"Á".repeat(90)).unwrap();
        assert_eq!(long.label.chars().count(), 48);
        let quick = entry(
            SHELL,
            vec![42, 3],
            "ControlCenterButton",
            "Button",
            "private network",
        )
        .unwrap();
        assert_eq!(quick.label, "Ajustes rápidos");
        assert!(!format!("{quick:?}").contains("private network"));
        for invalid in [
            "",
            "  ",
            "\nOther",
            "\u{2066} \u{200b}",
            "夜に 🔥",
            "Cometa RS",
            "Legion-Panel",
            "L E G I O N Panel",
            "Tool\nALLY-NEO",
        ] {
            assert!(app(1, invalid).is_none());
        }
        assert!(entry(SHELL, vec![42, 1], "ALLY-NEO", "NotifyIconView", "Tool").is_none());
    }

    #[test]
    fn invalid_runtime_ids_and_ambiguous_buttons_are_omitted() {
        for runtime in [vec![], vec![1], vec![0, 0], vec![42; 33]] {
            assert!(entry(SHELL, runtime, "", "NotifyIconView", "Tool").is_none());
        }
        let items = [
            (1, "First"),
            (1, "Second"),
            (2, "Árbol"),
            (3, "ÁRBOL"),
            (4, "Solo"),
        ];
        let filtered = unique(
            items
                .into_iter()
                .map(|(i, s)| (app(i, s).unwrap(), i))
                .collect(),
        );
        assert_eq!(filtered, [(app(4, "Solo").unwrap(), 4)]);
        let many = unique(
            (1..=30)
                .map(|i| (app(i, &format!("Tool {i}")).unwrap(), i))
                .collect(),
        );
        assert_eq!(many.len(), 24);
        assert_eq!(many.last().unwrap().1, 24);
    }

    #[test]
    fn a_recycled_or_changed_button_cannot_be_invoked() {
        let chosen = app(1, "Nube azul\nOne").unwrap();
        let make =
            |owner, id, class| entry(owner, vec![42, 1], id, class, "Nube azul\nOne").unwrap();
        for changed in [
            app(2, "Nube azul\nOne").unwrap(),
            app(1, "Nube azul\nTwo").unwrap(),
            make(SHELL, "NotifyItemIcon", "NotifyIconView"),
            make(SHELL, "", "SystemTray.NotifyIconView"),
            app(1, "Nube azul").unwrap(),
        ] {
            assert!(!activate(&chosen, &changed, &|| true, || panic!()));
        }
        for changed in [
            Explorer {
                started: 5,
                ..SHELL
            },
            Explorer { pid: 6, ..SHELL },
            Explorer { tray: 7, ..SHELL },
            Explorer { root: 8, ..SHELL },
        ] {
            let current = make(changed, "NotifyItemIcon", "SystemTray.NotifyIconView");
            assert!(!activate(&chosen, &current, &|| true, || panic!()));
        }
    }

    #[test]
    fn refreshing_follows_the_original_button_but_never_a_replacement_or_other_action() {
        let item = app(2, "Menu").unwrap();
        let other = app(1, "Other").unwrap();
        let old = Listing::Ready(vec![item.clone(), other.clone()]);
        let next = Listing::Ready(vec![other.clone(), item.clone()]);
        assert_eq!(next.position(old.selection(0)), 1);
        assert_eq!(next.position(old.selection(8)), 0);
        assert!(Listing::Loading.selection(0).is_none());
        assert!(demo().selection(1).is_none());
        assert_eq!(Listing::NoExplorer.position(old.selection(0)), 0);
        let mut menu = item.clone();
        menu.menu_only = true;
        assert!(!activate(&item, &menu, &|| true, || panic!()));
        for changed in [menu, app(3, "Menu").unwrap(), app(2, "Menu\nNew").unwrap()] {
            let fresh = Listing::Ready(vec![other.clone(), changed]);
            assert_eq!(fresh.position(old.selection(0)), 0);
        }
    }

    #[test]
    fn no_action_on_demo_or_cancellation_and_no_retry_on_failure() {
        let Listing::Ready(demo) = demo() else {
            panic!()
        };
        for item in &demo {
            assert!(!activate(item, item, &|| true, || panic!()));
        }
        let chosen = app(1, "Nube").unwrap();
        let current = app(1, "Nube").unwrap();
        assert!(!activate(&chosen, &current, &|| false, || panic!()));
        let mut calls = 0;
        assert!(!activate(&chosen, &current, &|| true, || {
            calls += 1;
            false
        }));
        assert_eq!(calls, 1);
        assert!(activate(&chosen, &current, &|| true, || true));
    }
}
