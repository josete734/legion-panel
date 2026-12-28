use legion_panel::{
    input::{Action, Input, Sample},
    launch::FavoriteEditor,
    panel::{CONTROLS, Effect, Guard, Nav, Page, move_origin_last},
    practice::{Practice, Tab},
    ui,
};
const A: u16 = 0x1000;
const B: u16 = 0x2000;
const Y: u16 = 0x8000;
const RB: u16 = 0x200;
const RIGHT: u16 = 8;

#[cfg(windows)]
#[test]
#[ignore = "queries local drive metadata on a real Windows machine"]
fn system_drive_is_discovered_without_enumerating_its_files() {
    let mut browser = legion_panel::files::Browser::default();
    assert!(browser.drives());
    assert!(browser.location.read(&|| false).is_none());
    let listing = browser.location.read(&|| true).unwrap();
    let system = std::env::var("SystemDrive").unwrap().to_ascii_uppercase();
    let index = listing
        .entries
        .iter()
        .position(|entry| entry.directory && entry.label().ends_with(&format!("({system})")))
        .expect("expected the local Windows volume");
    browser.finish(Some(listing), None);
    assert!(browser.enter(index));
    assert!(browser.is_kept() && browser.read_only());
    // Deliberately skip the read job for this location.
    assert!(browser.up().is_some());
    assert!(browser.is_drive_list());
}

fn pack(t: u16) -> [Option<Sample>; 4] {
    [
        None,
        None,
        Some(Sample {
            buttons: t,
            ..Default::default()
        }),
        None,
    ]
}

#[test]
fn tray_volume_and_paged_icons_preserve_the_way_back_to_settings() {
    use legion_panel::panel::TRAY;
    let mut nav = Nav::default();
    nav.tab(Page::Controls.tab());
    nav.push(Page::Tray);
    for action in [Action::Right, Action::Down, Action::Down] {
        assert_eq!(nav.act(action, TRAY), Effect::Stay);
    }
    assert_eq!(nav.act(Action::Left, TRAY), Effect::Adjust(4, -1));
    nav.act(Action::Down, TRAY);
    assert_eq!(nav.act(Action::Right, TRAY), Effect::Adjust(5, 1));
    nav.act(Action::Down, TRAY);
    assert_eq!(nav.act(Action::Confirm, TRAY), Effect::Choose(6));
    nav.push(Page::Mixer);
    assert_eq!(nav.act(Action::Confirm, 0), Effect::Stay);
    nav.act(Action::NextPage, 9);
    assert_eq!(nav.act(Action::Down, 9), Effect::Stay);
    assert_eq!(nav.act(Action::Right, 9), Effect::Adjust(7, 1));
    assert_eq!(nav.act(Action::Confirm, 9), Effect::Choose(7));
    assert_eq!(nav.back(), Effect::Stay);
    assert_eq!((nav.page(), nav.selected()), (Page::Tray, 6));
    nav.act(Action::Down, TRAY);
    assert_eq!(nav.act(Action::Confirm, TRAY), Effect::Choose(7));
    nav.push(Page::TrayIcons);
    assert_eq!(nav.act(Action::Confirm, 0), Effect::Stay);
    nav.act(Action::NextPage, 7);
    assert_eq!(nav.act(Action::Confirm, 7), Effect::Choose(6));
    assert_eq!(nav.act(Action::Confirm, 1), Effect::Stay);
    assert_eq!(nav.back(), Effect::Stay);
    assert_eq!((nav.page(), nav.selected()), (Page::Tray, 7));
    assert_eq!(nav.back(), Effect::Stay);
    assert_eq!(nav.page(), Page::Controls);
}

#[test]
fn a_dictated_folder_name_needs_a_review_before_the_file_confirmation() {
    use legion_panel::keyboard::{self as kb, Effect as Key};
    let mut s = ui::State::default();
    s.nav.push(Page::Files);
    s.nav.push(Page::Name);
    s.work.begin_name(None);
    s.show_keyboard();
    let mic = kb::FIRST + kb::MICROPHONE;
    assert!(ui::frame(&s, 1280, 800).target(mic).is_some());
    let press = |s: &mut ui::State, id| s.board.as_mut().unwrap().press(id);
    assert_eq!(press(&mut s, mic), Key::StartVoice);
    let listening = ui::frame(&s, 1280, 800);
    assert!(listening.target(kb::ACCEPT).is_none());
    assert!(listening.target(kb::DISCARD).is_some());
    s.board
        .as_mut()
        .unwrap()
        .recognized(Ok("Viaje a Cádiz".to_owned()));
    let review = ui::frame(&s, 1280, 800);
    assert!(review.target(kb::ACCEPT).is_some());
    assert!(review.target(kb::FIRST + kb::COUNT - 1).is_none());
    assert!(s.work.named_operation().is_none());
    assert_eq!(press(&mut s, kb::ACCEPT), Key::Edit);
    s.edit_text();
    assert_eq!(s.work.name, "Viaje a Cádiz");
    assert_eq!(s.nav.page(), Page::Name);
    assert!(s.work.request.is_none());
    assert_eq!(press(&mut s, kb::FIRST + kb::COUNT - 1), Key::Done);
    s.write(false);
    assert!(s.board.is_none());
    assert!(s.work.named_operation().is_some());
    assert!(s.work.request.is_none());
    assert!(!s.work.busy);
}

#[test]
fn losing_the_keyboard_drops_unreviewed_words_and_selection() {
    use legion_panel::keyboard::{Cap, EditKey, Voice};
    let mut s = ui::State::default();
    s.search("música");
    s.show_keyboard();
    let board = s.board.as_mut().unwrap();
    board.edit(EditKey::SelectAll);
    board.apply(Cap::Voice);
    board.recognized(Ok("desconocido".to_owned()));
    s.write(false);
    s.show_keyboard();
    let board = s.board.as_ref().unwrap();
    assert_eq!(board.voice, Voice::Idle);
    assert!(!board.all_selected());
    assert_eq!(board.text, "música");
    assert_eq!(s.query, "música");
}

#[test]
fn y1_release_and_a_return_to_the_previous_window() {
    let mut list = vec![("Edge", 11), ("T3", 20), ("Edge", 12)];
    let mut nav = Nav::default();
    let mut input = Input::default();
    move_origin_last(&mut list, |w| w.1 == 11);
    nav.reopen();
    for (t, mask) in [(0, A), (40, 0), (110, A), (180, 0), (300, 0), (330, A)] {
        assert_eq!(input.poll(t, pack(mask)), None);
    }
    let intent = input.poll(365, pack(0)).unwrap();
    let Effect::Choose(i) = nav.act(intent, list.len()) else {
        panic!("no activation")
    };
    assert_eq!(list[i], ("T3", 20));
    assert_eq!(input.poll(369, pack(0)), None);
}

#[test]
fn changing_input_during_confirm_cannot_leak_to_a_different_page() {
    let mut input = Input::default();
    let mut nav = Nav::default();
    input.poll(0, pack(0));
    input.poll(130, pack(0));
    input.poll(145, pack(A));
    input.reset();
    nav.tab(3);
    for t in [150, 200, 301, 345] {
        assert_eq!(input.poll(t, pack(0)), None)
    }
    assert_eq!(nav.page(), Page::Controls);
}

#[test]
fn physical_help_and_shoulder_keep_the_same_favorite() {
    let mut input = Input::default();
    let mut nav = Nav::default();
    for (t, k) in [
        (0, 0),
        (135, 0),
        (152, RB),
        (185, 0),
        (205, RIGHT),
        (225, 0),
        (247, Y),
        (308, 0),
        (366, B),
        (398, 0),
    ] {
        if let Some(action) = input.poll(t, pack(k)) {
            let result = nav.act(action, 7);
            assert_eq!(result, Effect::Stay);
        }
    }
    assert_eq!(nav.page(), Page::Apps);
    assert_eq!(nav.selected(), 1);
}

fn pressure(left: u8, right: u8, buttons: u16) -> [Option<Sample>; 4] {
    let mut pads = pack(buttons);
    let sample = pads[2].as_mut().unwrap();
    sample.lt = left;
    sample.rt = right;
    pads
}

#[test]
fn two_squeezes_reach_page_three_without_activating_a_control() {
    let mut nav = Nav::default();
    let mut pad = Input::default();
    let mut jumps = 0;
    for (i, p) in [
        0, 0, 31, 116, 159, 160, 220, 255, 190, 99, 31, 30, 200, 255, 0,
    ]
    .into_iter()
    .enumerate()
    {
        if let Some(action) = pad.poll(i as u64 * 120, pressure(0, p, 0)) {
            assert_eq!(action, Action::NextPage);
            assert_eq!(nav.act(action, 18), Effect::Stay);
            jumps += 1;
        }
    }
    assert_eq!(jumps, 2);
    assert_eq!(nav.selected(), 12);
    assert_eq!(pad.poll(1810, pressure(255, 0, 0)), Some(Action::PrevPage));
    nav.act(Action::PrevPage, 18);
    assert_eq!(nav.selected(), 6);
}

#[test]
fn trigger_chords_stalls_and_hotplug_cannot_turn_into_jumps_or_launches() {
    for mixed in [
        pressure(31, 255, 0),
        pressure(255, 0, A),
        pressure(0, 255, 8),
        pressure(31, 31, B),
    ] {
        let mut pad = Input::default();
        for (t, s) in [
            (0, pack(0)),
            (120, pack(0)),
            (150, pressure(0, 35, 0)),
            (160, mixed),
            (180, pressure(0, 255, 0)),
            (210, pack(A)),
            (230, pack(0)),
            (250, pressure(0, 40, 0)),
            (650, pressure(0, 255, 0)),
            (680, pack(0)),
            (810, pack(0)),
            (820, [None; 4]),
            (840, pressure(255, 0, 0)),
            (900, pack(0)),
            (1019, pack(0)),
        ] {
            assert_eq!(pad.poll(t, s), None, "t={t}");
        }
        assert!(!pad.ready());
        pad.poll(1020, pack(0));
        assert_eq!(pad.poll(1050, pressure(0, 255, 0)), Some(Action::NextPage));
    }
}

#[test]
fn both_page_directions_are_safe_on_every_partial_page() {
    for page in [Page::Windows, Page::Library, Page::Matches, Page::Edit] {
        let per_page = page.per_page();
        for count in 0usize..=40 {
            for i in 0..count.max(1) {
                for action in [Action::PrevPage, Action::NextPage] {
                    let mut n = Nav::default();
                    n.push(page);
                    n.select(i);
                    assert_eq!(n.act(action, count), Effect::Stay);
                    let last = count.max(1) - 1;
                    assert!(n.selected() <= last);
                    let pages = count.div_ceil(per_page).max(1);
                    let step = if action == Action::NextPage {
                        1
                    } else {
                        pages - 1
                    };
                    assert_eq!(n.selected() / per_page, (i / per_page + step) % pages);
                    let same_place = n.start() + i % per_page;
                    assert_eq!(n.selected(), same_place.min(last));
                }
            }
        }
    }
}

#[test]
fn every_item_can_be_reached_and_left_with_the_cross_alone() {
    use Action::*;
    for page in [
        Page::Windows,
        Page::Apps,
        Page::Music,
        Page::Controls,
        Page::Help,
        Page::Library,
        Page::Edit,
        Page::Replace,
        Page::Matches,
        Page::Game,
        Page::Options,
        Page::Files,
        Page::Actions,
        Page::Name,
        Page::Confirm,
    ] {
        for count in 1..=15 {
            let (mut seen, mut next) = (vec![0], 0);
            while let Some(&at) = seen.get(next) {
                next += 1;
                for action in [Left, Right, Up, Down] {
                    let mut n = Nav::default();
                    n.push(page);
                    n.select(at);
                    if let Effect::Stay = n.act(action, count) {
                        assert!(n.selected() < count);
                        if !seen.contains(&n.selected()) {
                            seen.push(n.selected());
                        }
                    }
                }
            }
            assert_eq!(seen.len(), count, "{page:?} {count}: {seen:?}");
        }
    }
}

#[test]
fn help_remembers_the_page_it_was_opened_from() {
    let mut n = Nav::default();
    n.tab(1);
    n.select(4);
    n.push(Page::Library);
    n.push(Page::Matches);
    assert_eq!(n.open_tab(), 1);
    n.act(Action::Help, 3);
    assert_eq!((n.page(), n.open_tab()), (Page::Help, 4));
    // The button that opened it closes it too, and so does going back.
    for leave in [Action::Help, Action::Back] {
        n.act(leave, 12);
        assert_eq!(n.page(), Page::Matches);
        n.act(Action::Help, 3);
    }
    // The shoulders go on from the tab of the help, and the rest is dropped.
    n.act(Action::PrevTab, 12);
    assert_eq!(n.page(), Page::Controls);
    assert!(!n.nested());
    n.act(Action::PrevTab, CONTROLS);
    n.act(Action::PrevTab, 7);
    assert_eq!((n.page(), n.selected()), (Page::Apps, 4));
}

#[test]
fn a_full_list_is_replaced_only_after_explicit_save() {
    let mut saved = vec![5, 4, 0, 2, 1, 3];
    let mut edit = FavoriteEditor::begin(&saved);
    edit.toggle(8);
    assert_eq!(edit.candidate(), Some(8));
    assert!(!edit.replace(6));
    assert!(!edit.commit(&mut saved, |_| panic!("missing replacement")));
    edit.cancel_replace();
    assert!(!edit.replace(1));
    assert_eq!(edit.items(), saved);
    edit.toggle(8);
    assert!(edit.replace(2));
    assert!(!edit.replace(3));
    assert_eq!(edit.items(), [5, 4, 8, 2, 1, 3]);
    assert!(!edit.commit(&mut saved, |_| false));
    assert_eq!(saved, [5, 4, 0, 2, 1, 3]);
    assert!(edit.commit(&mut saved, |list| list == [5, 4, 8, 2, 1, 3]));
    assert_eq!(saved, edit.items());
}

#[test]
fn edits_are_reversible_and_cannot_switch_tabs_by_accident() {
    let mut saved = vec![1, 2];
    let mut edit = FavoriteEditor::begin(&saved);
    edit.toggle(2);
    edit.toggle(2);
    assert!(edit.commit(&mut saved, |_| panic!("unchanged list must not be written")));
    edit.toggle(3);
    drop(edit);
    assert_eq!(saved, [1, 2]);
    let mut n = Nav::default();
    n.tab(1);
    n.push(Page::Library);
    n.select(3);
    for page in [Page::Edit, Page::Replace] {
        n.push(page);
        for action in [Action::PrevTab, Action::NextTab, Action::Help] {
            assert_eq!(n.act(action, 6), Effect::Stay);
            assert_eq!(n.page(), page);
        }
    }
    let mut g = Guard::default();
    assert!(!g.can_replace(600));
    g.show_replacement(600);
    assert!(!g.can_replace(949));
    assert!(g.can_replace(950));
    n.back();
    n.back();
    assert_eq!(n.selected(), 3);
}

#[test]
fn practice_reports_raw_pressure_even_when_the_pad_cannot_arm() {
    let mut s = Practice::default();
    let mut p = pressure(255, 128, 0);
    p[2].as_mut().unwrap().rx = i16::MIN;
    p[2].as_mut().unwrap().y = i16::MAX;
    assert!(!s.poll(0, p));
    assert_eq!(s.readout.slot, Some(2));
    assert!(!s.readout.ready);
    assert_eq!(s.readout.held, Some("LT"));
    assert_eq!(s.readout.sticks, [0, 100, -100, 0]);
    assert_eq!(s.readout.triggers, [100, 50]);
    assert_eq!(s.readout.active(), [true, false, true, false, false, true]);
    assert!(s.readout.labels()[5].contains("100 %"));
    s.poll(50, pack(0));
    s.poll(170, pack(0));
    assert!(s.readout.ready);
    s.poll(190, pack(A));
    assert_eq!(s.readout.held, Some("A"));
    s.poll(210, pack(0));
    assert_eq!(s.last, Some(Action::Confirm));
    s.poll(220, [None; 4]);
    assert_eq!(s.readout, Default::default());
    assert_eq!(s.last, None);
}

#[test]
fn practice_only_counts_distinct_touches_and_reset_is_local() {
    let targets = (ui::CARD..ui::CARD + 6).chain([ui::PREV, ui::NEXT, ui::BACK, ui::ACCEPT]);
    let mut s = Practice::default();
    s.press(ui::CARD + 1);
    assert_eq!((s.touched, s.selected), (0, 1));
    s.act(Action::NextTab);
    assert_eq!(s.tab, Tab::Reach);
    for _ in 0..12 {
        s.act(Action::Right);
        s.act(Action::Confirm);
    }
    assert_eq!(s.touched, 0);
    for (i, id) in targets.enumerate() {
        assert!(!s.press(id));
        assert!(!s.press(id));
        assert_eq!(s.touched.count_ones() as usize, i + 1);
    }
    assert!(!s.press(usize::MAX));
    assert_eq!(s.touched.count_ones() as usize, Practice::TARGETS);
    s.press(ui::EXTRA);
    assert_eq!((s.touched, s.tab), (0, Tab::Reach));
}

#[test]
fn practice_announces_all_ten_marks_without_changing_the_buttons() {
    let mut s = Practice::default();
    s.act(Action::NextTab);
    let initial = s.frame(None, 1280, 800);
    let targets = (ui::CARD..ui::CARD + 6).chain([ui::PREV, ui::NEXT, ui::BACK, ui::ACCEPT]);
    for (i, id) in targets.enumerate() {
        s.press(id);
        s.press(id);
        let frame = s.frame(None, 1280, 800);
        let reset = frame.target(ui::EXTRA).unwrap();
        assert_eq!(
            reset.label(),
            format!(
                "Borrar las marcas. Zonas marcadas, {} de 10. Tacto detectado en 0.",
                i + 1
            )
        );
        let status = if i < 6 { ", marcada" } else { ", marcado" };
        assert!(frame.target(id).unwrap().label().ends_with(status));
        assert!(frame.same_commands(&initial.targets));
    }
    for (i, id) in (ui::CARD..ui::CARD + 6)
        .chain([ui::PREV, ui::NEXT, ui::BACK, ui::ACCEPT])
        .enumerate()
    {
        s.press_from(id, true);
        let frame = s.frame(None, 1280, 800);
        assert!(frame.same_commands(&initial.targets));
        assert_eq!(
            frame.target(ui::EXTRA).unwrap().label(),
            format!(
                "Borrar las marcas. Zonas marcadas, 10 de 10. Tacto detectado en {}.",
                i + 1
            )
        );
    }
    s.press(ui::EXTRA);
    let reset = s.frame(None, 1280, 800);
    assert_eq!(reset.targets, initial.targets);
    assert!(
        reset
            .target(ui::EXTRA)
            .unwrap()
            .label()
            .ends_with("0 de 10. Tacto detectado en 0.")
    );
    s.act(Action::Back);
    assert!(
        s.frame(None, 1280, 800)
            .target(ui::BACK)
            .unwrap()
            .reading
            .is_empty()
    );
}

#[test]
fn practice_requires_an_uninterrupted_armed_hold_to_exit() {
    let mut s = Practice::default();
    for t in (0..=2000).step_by(100) {
        assert!(!s.poll(t, pack(B)));
    }
    for (t, k) in [
        (2050, 0),
        (2170, 0),
        (2200, B),
        (2400, B),
        (2500, B | A),
        (2600, B),
        (2800, B),
        (3000, B),
        (3200, B),
        (3400, B),
        (3600, B),
        (3800, B),
        (3950, 0),
        (4100, B),
        (4700, B),
        (4800, 0),
        (4920, 0),
        (5000, B),
        (5300, B),
        (5600, B),
        (5900, B),
        (6199, B),
    ] {
        assert!(!s.poll(t, pack(k)), "t={t}");
    }
    assert!(s.poll(6200, pack(B)));
}

#[test]
fn every_raw_mask_is_safe_to_inspect_on_entry() {
    for mask in 0..=u16::MAX {
        let mut s = Practice::default();
        assert!(!s.poll(0, pack(mask)));
        assert_eq!(s.readout.buttons, mask);
        assert_eq!(s.readout.held.is_some(), mask != 0);
        assert_eq!(s.tab, Tab::Pad);
        assert!(!s.poll(200, pack(0)));
        assert_eq!(s.last, None);
    }
}
