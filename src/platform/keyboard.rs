//! The touch keyboard of Windows. It writes to whatever has the focus.
use windows::{
    UI::ViewManagement::Core::{CoreInputView, CoreInputViewKind},
    Win32::{
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::Shell::{FrameworkInputPane, IFrameworkInputPane},
    },
};

/// Only a request. This is the one that also works from the pad and the mouse:
/// InputPane.TryShow shows nothing unless a finger was the last thing used.
pub fn ask(on: bool, pad: bool) -> bool {
    let kind = if pad {
        CoreInputViewKind::Gamepad
    } else {
        CoreInputViewKind::Keyboard
    };
    CoreInputView::GetForCurrentView()
        .and_then(|view| {
            if on {
                view.TryShowWithKind(kind)
            } else {
                view.TryHide()
            }
        })
        .unwrap_or(false)
}

/// Whether it is taking up a part of the screen.
pub fn shown() -> bool {
    // SAFETY: COM is ready in this thread and the result is a plain rectangle.
    let area = unsafe {
        CoCreateInstance::<_, IFrameworkInputPane>(&FrameworkInputPane, None, CLSCTX_INPROC_SERVER)
            .and_then(|pane| pane.Location())
    };
    area.is_ok_and(|r| r.right > r.left && r.bottom > r.top)
}
