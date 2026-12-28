//! Rendered file identity and notice hit testing. All entries are synthetic.
use crate::{
    files::{Listing, Operation, valid_name},
    panel::Page,
    tasks::Request,
    ui::{self, Pad, State},
};
fn draw(name: &str, scene: &str, w: i32, h: i32) -> ui::Frame {
    assert!(valid_name(name));
    let mut s = State {
        pad: Pad::Ready,
        ..Default::default()
    };
    s.nav.tab(Page::Files.tab());
    s.nav.push(Page::Files);
    assert!(s.files.enter(1));
    let mut l = Listing::sample_documents_with_photo("Viaje.jpg");
    l.entries.push(
        Listing::sample_documents_with_photo("Viaje📷.jpg")
            .entries
            .remove(2),
    );
    l.entries.push(
        Listing::sample_documents_with_photo("Viaje2.jpg")
            .entries
            .remove(2),
    );
    for label in ["Viaje海.jpg", "Viaje浜.jpg"] {
        l.entries.push(
            Listing::sample_documents_with_photo(label)
                .entries
                .remove(2),
        );
    }
    l.entries.retain(|entry| entry.label().starts_with("Viaje"));
    l.entries.sort_by_key(|entry| entry.label());
    s.files.finish(Some(l), None);
    assert_eq!(s.files.count(), 5);

    let pos = (0..s.files.count())
        .find(|&i| s.files.at(i).unwrap().label() == name)
        .unwrap();
    let item = s.files.item(pos).unwrap();
    s.nav.select(pos);
    assert_eq!(s.files.item(pos).unwrap().label(), name);
    match scene {
        "actions" => {
            s.work.menu = s.file_actions(Some(pos));
            s.nav.push(Page::Actions);
        }
        "list" => {}
        "selected" => {
            assert!(s.files.select());
            assert!(s.files.toggle_mark(pos));
        }
        _ => {
            s.work.request = Some(match scene {
                "open" => Request::Open(item, None),
                "copy" => Request::Change(Operation::Copy(item)),
                "bin" => Request::Change(Operation::Trash(item)),
                _ => unreachable!(),
            });
            s.nav.push(Page::Confirm);
        }
    }
    ui::frame(&s, w, h)
}

use crate::{stage::Stage, ui::Key};
fn visually_distinct(a: &str, b: &str) -> Vec<String> {
    let mut failures = Vec::new();
    for scene in ["actions", "open", "copy", "bin"] {
        for (w, h) in [(2560, 1600), (1920, 1200), (1280, 800), (1600, 2560)] {
            let p = draw(a, scene, w, h);
            let q = draw(b, scene, w, h);
            let same = p.islands.len() == q.islands.len()
                && p.islands
                    .iter()
                    .zip(&q.islands)
                    .all(|(m, n)| m.shape.bounds() == n.shape.bounds() && m.face.px == n.face.px);
            if same {
                failures.push(format!("{scene} {w}x{h}"))
            }
        }
    }
    failures
}
#[test]
fn control_two_distinct_ascii_file_names() {
    assert!(visually_distinct("Viaje.jpg", "Viaje2.jpg").is_empty());
}
#[test]
fn regression_distinct_names_must_draw_distinct_confirmations() {
    assert!(visually_distinct("Viaje海.jpg", "Viaje浜.jpg").is_empty());
    let collisions = visually_distinct("Viaje.jpg", "Viaje📷.jpg");
    assert!(
        collisions.is_empty(),
        "IDs resolve to different files, but identical pixels for {} actions: {collisions:?}",
        collisions.len()
    );
}
fn intersections(w: i32, h: i32) -> Vec<String> {
    let mut cases = Vec::new();
    for pad in [Pad::Ready, Pad::Missing] {
        let mut s = State {
            pad,
            ..Default::default()
        };
        s.nav.tab(Page::Files.tab());
        s.nav.push(Page::Files);
        assert!(s.files.enter(1));
        s.files.finish(Some(Listing::sample_documents()), None);
        let quiet = ui::frame(&s, w, h);
        s.notice = "Se copiaron 19.998 de 20.000. «Itinerario de dicie…sto.pdf»: Pasa de 4 GB, y en esa unidad no caben archivos tan grandes.".to_owned();
        let f = ui::frame(&s, w, h);
        assert_eq!(f.targets, quiet.targets, "A notice moved the controls");
        if let Some(toast) = f
            .islands
            .iter()
            .find(|i| i.key == Key::Toast)
            .map(|p| p.shape.bounds())
        {
            for calm in [false, true] {
                let mut st = Stage::new(0., calm);
                st.aim(&quiet, 0.);
                st.aim(&f, 0.5);
                for t in &f.targets {
                    assert_eq!(toast.intersect(t.area).w, 0, "{w}x{h} {}", t.name);
                    for i in 0..50 {
                        let time = 0.5 + f64::from(i) / 100.;
                        assert!(!st.covered(st.control_area(t.area, time), time));
                    }
                    let a = st.control_area(t.area, 1.);
                    if a.w == 0 || a.h == 0 {
                        continue;
                    }
                    let o = a.intersect(toast);
                    if o.w * o.h == 0 {
                        continue;
                    }
                    cases.push(format!(
                        "{w}x{h} {pad:?} reduced={calm} {} {:.1}%",
                        t.name,
                        (o.w * o.h) as f32 * 100. / (a.w * a.h) as f32
                    ));
                }
            }
        }
    }
    cases
}
#[test]
fn control_16_10_native_and_rotated() {
    for (w, h) in [
        (2560, 1600),
        (1920, 1200),
        (1280, 800),
        (1600, 2560),
        (1200, 1920),
        (800, 1280),
    ] {
        assert!(intersections(w, h).is_empty());
    }
}
#[test]
fn regression_notice_must_not_cover_a_live_target() {
    let all: Vec<String> = [(1920, 1080), (3440, 1440), (5120, 1440)]
        .into_iter()
        .flat_map(|(w, h)| intersections(w, h))
        .collect();
    assert!(all.is_empty(), "{}", all.join("\n"));
}

#[test]
fn a_long_name_needs_a_separate_review_before_it_can_be_confirmed() {
    let mut s = State::default();
    s.nav.push(Page::Files);
    s.nav.push(Page::Confirm);
    let name = format!("{}📷{}.pdf", "L".repeat(98), "A".repeat(123));
    s.work
        .prepare(Request::Change(Operation::CreateText(name)), "Documentos");
    let before = ui::frame(&s, 1280, 800);
    assert!(
        before
            .target(ui::CARD + 1)
            .unwrap()
            .name
            .starts_with("Revisar")
    );
    assert!(s.work.intercept_confirmation());
    for (w, h) in [(720, 1280), (2560, 1600), (3440, 1440)] {
        let f = ui::frame(&s, w, h);
        assert!(!f.same_commands(&before.targets));
        assert!(f.target(ui::CARD).unwrap().name.starts_with("Cancelar"));
        assert!(f.target(ui::CARD + 1).unwrap().name.contains("<U+1F4F7>"));
    }
    while s.work.reviewing() {
        assert!(s.work.intercept_confirmation());
    }
    assert!(!s.work.intercept_confirmation());
    assert!(
        ui::frame(&s, 1280, 800)
            .target(ui::CARD + 1)
            .unwrap()
            .name
            .starts_with("Crear")
    );
}
