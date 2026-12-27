//! Stable, caption-free shortcuts to individual windows in the rehearsal.
use crate::desktop::{Window, running_image, same_target};
use std::collections::HashSet;

/// For snapshots with the foreground window first. Take its identity before
/// filtering so a pinned app or a game never promotes an unrelated window.
pub fn ordered(
    previous: &[Window],
    current: Vec<Window>,
    pinned: &[String],
    limit: usize,
) -> Vec<Window> {
    let foreground = current.first().map_or(0, |w| w.hwnd);
    ordered_for_foreground(previous, current, pinned, limit, foreground)
}

/// Keep surviving windows in their old order, then fill vacancies in Z order.
/// Supply the actual foreground HWND when the active window may be absent from
/// the snapshot (e.g. Home), or when focus can change while a worker is busy.
pub fn ordered_for_foreground(
    previous: &[Window],
    mut current: Vec<Window>,
    pinned: &[String],
    limit: usize,
    foreground: isize,
) -> Vec<Window> {
    let limit = limit.min(3);
    if limit == 0 {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    current.retain(|w| {
        w.hwnd != 0
            && w.pid != 0
            && running_image(&w.exe)
            && !pinned.iter().any(|exe| exe.eq_ignore_ascii_case(&w.exe))
            && seen.insert(w.hwnd)
    });
    current.sort_by_key(|w| {
        previous
            .iter()
            .position(|old| same_target(old, w.hwnd, w.pid, &w.exe))
            .unwrap_or(usize::MAX)
    });
    if let Some(active) = current.iter().position(|w| w.hwnd == foreground)
        && active >= limit
    {
        current.swap(limit - 1, active);
    }
    current.truncate(limit);
    for window in &mut current {
        window.title = String::new();
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(hwnd: isize, exe: &str) -> Window {
        Window {
            hwnd,
            pid: 7,
            exe: exe.into(),
            title: "Private document".into(),
        }
    }

    fn browser(ids: &[isize]) -> Vec<Window> {
        ids.iter().map(|&id| window(id, "browser.exe")).collect()
    }

    fn handles(windows: &[Window]) -> Vec<isize> {
        windows.iter().map(|w| w.hwnd).collect()
    }

    #[test]
    fn keep_sibling_windows_stable_without_duplicates_or_captions() {
        let old = browser(&[1, 2, 3]);
        let current = ordered(&old, browser(&[3, 3, 4, 1, 5]), &[], 8);
        assert_eq!(handles(&current), [1, 3, 4]);
        assert!(current.iter().all(|w| w.title.is_empty()));
        assert!(ordered(&old, browser(&[3]), &[], 0).is_empty());
        assert!(ordered(&old, vec![], &[], 3).is_empty());
    }

    #[test]
    fn the_active_fourth_window_replaces_only_the_last_slot() {
        let old = browser(&[1, 2, 3]);
        let all = browser(&[4, 3, 2, 1]);
        assert_eq!(handles(&ordered(&old, all.clone(), &[], 3)), [1, 2, 4]);
        assert_eq!(handles(&ordered(&old, all.clone(), &[], 1)), [4]);
        for foreground in [0, 999, 2] {
            let shown = ordered_for_foreground(&old, all.clone(), &[], 3, foreground);
            assert_eq!(handles(&shown), [1, 2, 3]);
        }
    }

    #[test]
    fn excluded_foreground_does_not_promote_the_next_window() {
        let old = browser(&[1, 2, 3]);
        let pins = ["Editor.exe".to_owned()];
        for exe in [
            "EDITOR.EXE",
            "Steam.exe",
            "Cometa.exe",
            "ShellExperienceHost.exe",
        ] {
            let mut all = browser(&[4, 1, 2, 3]);
            all.insert(0, window(8, exe));
            let shown = ordered(&old, all, &pins, 3);
            assert_eq!(handles(&shown), [1, 2, 3]);
        }
        assert!(ordered(&old, browser(&[1, 2, 3]), &["BROWSER.EXE".into()], 3).is_empty());
    }

    #[test]
    fn recycled_handles_do_not_inherit_the_previous_slot() {
        let old = browser(&[1, 2, 3]);
        let mut current = browser(&[4, 1, 2, 3]);
        current[1].pid += 1;
        current[2].exe = "editor.exe".into();
        current[3].exe = "BROWSER.EXE".into();
        let shown = ordered(&old, current, &[], 3);
        assert_eq!(handles(&shown), [3, 4, 1]);
        assert_eq!(shown[0].exe, "BROWSER.EXE");
        assert_eq!(shown[2].pid, 8);
    }

    #[test]
    fn invalid_targets_never_take_a_slot() {
        let mut windows = browser(&[0, 1, 2, 3]);
        windows[1].pid = 0;
        windows[2].exe.clear();
        assert_eq!(handles(&ordered(&[], windows, &[], 3)), [3]);
    }
}
