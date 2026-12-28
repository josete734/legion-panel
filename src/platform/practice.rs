//! Separate foreground-only event loop. There is deliberately no Shell here.
use super::{
    AGAIN, CLICK, DEVICE, DISMISS, INPUT_TIMER, RESIZE, SESSION, down, key,
    view::{View, generation},
    win::*,
};
use legion_panel::{desktop, input::Action, practice::Practice};

/// Tablet-generated mouse events also include pens. Only bit 7 distinguishes
/// a touch contact. See Microsoft "System Events and Mouse Messages".
pub(super) fn touch_contact(extra: usize) -> bool {
    extra as u32 & 0xffff_ff80 == 0xff51_5780
}

pub(super) fn run(hwnd: HWND) {
    // The foreground may change during setup. Never restore this window on blur.
    let epoch = SESSION.id();
    let source = unsafe { GetForegroundWindow() };
    let mut palette = system_palette();
    let mut view = View::new(hwnd);
    let Some((mut w, mut h)) = view.place(source, palette.is_none()) else {
        return;
    };
    let mut state = Practice::default();
    view.show(state.frame(palette, w, h), false);
    if !desktop::allowed() || !SESSION.valid(epoch) || unsafe { GetForegroundWindow() } != source {
        return;
    }
    view.reveal(source, || SESSION.valid(epoch));
    if unsafe { SetTimer(hwnd, INPUT_TIMER, 16, None) } == 0 {
        return;
    }
    let mut next_check = now() + 450;
    let (mut next_scan, mut next_paint) = (0, 0);
    let mut dirty = false;
    let (mut finger, mut released) = (None, None);
    let mut msg = MSG::default();
    while let Some(found) = next(&mut msg, view.moving()) {
        if !SESSION.valid(epoch) || unsafe { GetForegroundWindow() != hwnd || IsIconic(hwnd) != 0 }
        {
            break;
        }
        if !found {
            view.step();
            continue;
        }
        let (wp, l) = (msg.wParam, msg.lParam);
        let ours = msg.hwnd == hwnd || unsafe { IsChild(hwnd, msg.hwnd) != 0 };
        if ours {
            view.follow(&msg);
            match msg.message {
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                    finger = touch_contact(unsafe { GetMessageExtraInfo() } as usize)
                        .then_some(msg.hwnd as isize);
                    released = None;
                }
                WM_LBUTTONUP => {
                    released = finger.take().filter(|h| {
                        *h == msg.hwnd as isize
                            && touch_contact(unsafe { GetMessageExtraInfo() } as usize)
                    });
                }
                WM_CANCELMODE | WM_KEYDOWN | RESIZE | DEVICE => (finger, released) = (None, None),
                _ => {}
            }
        }
        match msg.message {
            DISMISS if msg.hwnd == hwnd => break,
            RESIZE if msg.hwnd == hwnd => {
                let Some(size) = view.place(hwnd, false) else {
                    break;
                };
                (w, h) = size;
                palette = system_palette();
                state.rearm();
                view.show(state.frame(palette, w, h), false);
            }
            DEVICE if msg.hwnd == hwnd => {
                state.reset_device();
                next_scan = 0;
                dirty = true;
            }
            CLICK if msg.hwnd == hwnd => {
                let id = wp & (AGAIN - 1);
                let touch = released.take() == Some(l);
                if wp >> 16 == generation() && view.owns(id, l) {
                    if state.press_from(id, touch) {
                        break;
                    }
                    view.show(state.frame(palette, w, h), false);
                }
            }
            WM_TIMER if msg.hwnd == hwnd && wp == INPUT_TIMER => {
                let time = now();
                if time >= next_check {
                    if !desktop::allowed() {
                        break;
                    }
                    next_check = time + 450;
                }
                if time >= next_scan {
                    let s = &mut state;
                    let pads = read_pad(s.readout.slot);
                    if !SESSION.valid(epoch) || unsafe { GetForegroundWindow() != hwnd } {
                        break;
                    }
                    let before = (s.readout.clone(), s.tab, s.selected, s.last, s.touched);
                    let sampled = now();
                    if s.poll(sampled, pads) {
                        break;
                    }
                    next_scan = sampled + if s.readout.slot.is_some() { 1 } else { 600 };
                    dirty |= before != (s.readout.clone(), s.tab, s.selected, s.last, s.touched);
                }
                if dirty && time >= next_paint {
                    view.show(state.frame(palette, w, h), false);
                    dirty = false;
                    next_paint = time + 40;
                }
                view.tick();
            }
            WM_KEYDOWN if ours => {
                let v = wp as u16;
                if v == VK_ESCAPE {
                    break;
                }
                if l & (1 << 30) != 0 {
                    continue;
                }
                if v == VK_TAB {
                    view.tab(down(VK_SHIFT));
                    continue;
                }
                if let Some(action) = key(v) {
                    if action == Action::Confirm
                        && let Some(id) = view.focused()
                    {
                        if state.press(id) {
                            break;
                        }
                    } else {
                        state.act(action);
                    }
                    view.show(state.frame(palette, w, h), false);
                }
            }
            _ => dispatch(&msg),
        }
    }
    unsafe {
        KillTimer(hwnd, INPUT_TIMER);
    }
    view.clear();
}

#[test]
fn a_pen_is_not_a_touch_contact() {
    assert!(!touch_contact(0));
    for id in 0..128 {
        assert!(!touch_contact(0xff51_5700 | id));
        assert!(touch_contact(0xff51_5780 | id));
        assert!(!touch_contact(0x0151_5780 | id));
    }
}
