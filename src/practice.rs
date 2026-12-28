//! In-memory rehearsal. This state has no launch, desktop or settings operations.
use crate::{
    canvas::{
        Face::{Display, Medium, Semi},
        Shape, tabular,
    },
    icons,
    input::{Action, Diagnostic, Input, Profile, Sample},
    layout::Layout,
    ui::{
        self, ACCEPT, BACK, Bit, CARD, EXTRA, Frame, NEXT, PREV, Palette, Pen, Sheet, TAB, Topic,
        topic,
    },
};

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Pad,
    Reach,
    Guide,
}
const TABS: [Tab; 3] = [Tab::Pad, Tab::Reach, Tab::Guide];
const STATUS: usize = TAB + 3;
const EXIT: usize = TAB + 4;
/// The places to reach: the six cards and the four side buttons.
fn place(id: usize) -> Option<usize> {
    match id {
        PREV => Some(6),
        NEXT => Some(7),
        BACK => Some(8),
        ACCEPT => Some(9),
        _ => id.checked_sub(CARD).filter(|&i| i < 6),
    }
}

const GUIDE: [Topic; 6] = [
    topic(
        icons::POWER,
        "Encender un mando",
        "Mantén Legion\u{a0}L (izquierdo) o Legion\u{a0}R (derecho) durante 3\u{a0}segundos.",
    ),
    topic(
        icons::PLUG,
        "Si no conecta",
        "Acopla los dos para cargarlos y recuperarlos. Deja en OFF el interruptor FPS.",
    ),
    topic(
        icons::HAND,
        "Si el panel táctil no responde",
        "Activa «Habilitar área táctil» en Legion\u{a0}Space y mira el interruptor FPS.",
    ),
    topic(
        icons::JOYSTICK,
        "Elegir",
        "Muévete con la cruceta o el stick izquierdo. A\u{a0}elige y B\u{a0}vuelve, al soltar.",
    ),
    topic(
        icons::LAYERS,
        "Cambiar de sección",
        "LB y\u{a0}RB pasan de una a otra. En el panel, LT y\u{a0}RT pasan de página.",
    ),
    topic(
        icons::PANEL_BOTTOM,
        "Abrir el panel",
        "Con el panel en marcha, pulsa Ctrl\u{a0}+\u{a0}Mayús\u{a0}+\u{a0}F10. Puedes asignarlo a\u{a0}Y1.",
    ),
];

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Readout {
    pub slot: Option<usize>,
    pub ready: bool,
    pub held: Option<&'static str>,
    pub buttons: u16,
    pub sticks: [i32; 4],
    pub triggers: [u16; 2],
}

impl Readout {
    fn new(slot: Option<usize>, ready: bool, pad: Sample) -> Self {
        Self {
            slot,
            ready,
            held: pad.held_control(),
            buttons: pad.buttons,
            sticks: [pad.x, pad.y, pad.rx, pad.ry]
                .map(|v| (i32::from(v) * 100 / 32767).clamp(-100, 100)),
            triggers: [pad.lt, pad.rt].map(|v| (u16::from(v) * 100 + 127) / 255),
        }
    }

    pub fn labels(&self) -> [String; 6] {
        let pressed = |keys: &[(u16, &str)]| {
            let names = keys
                .iter()
                .filter_map(|(bit, name)| (self.buttons & bit != 0).then_some(*name))
                .collect::<Vec<_>>();
            if names.is_empty() {
                "En reposo".to_owned()
            } else {
                names.join("  ")
            }
        };
        let percent = |x, y| format!("X {x} %   Y {y} %").replace('-', "−");
        let [x, y, rx, ry] = self.sticks;
        let [lt, rt] = self.triggers;
        [
            percent(x, y),
            pressed(&[(1, "↑"), (2, "↓"), (4, "←"), (8, "→")]),
            percent(rx, ry),
            pressed(&[
                (0x100, "LB"),
                (0x200, "RB"),
                (0x40, "L3"),
                (0x80, "R3"),
                (16, "Menú"),
                (32, "Vista"),
            ]),
            pressed(&[(0x1000, "A"), (0x2000, "B"), (0x4000, "X"), (0x8000, "Y")]),
            format!("LT {lt} %   RT {rt} %"),
        ]
    }
    pub fn active(&self) -> [bool; 6] {
        let axis = |v: &i32| v.abs() > 10;
        [
            self.sticks[..2].iter().any(axis),
            self.buttons & 15 != 0,
            self.sticks[2..].iter().any(axis),
            self.buttons & 0x3f0 != 0,
            self.buttons & 0xf000 != 0,
            self.triggers.iter().any(|&v| v > 11),
        ]
    }
}

#[derive(Default)]
pub struct Practice {
    input: Input,
    pub diagnostic: Diagnostic,
    pub readout: Readout,
    pub tab: Tab,
    pub touched: u16,
    /// Only clicks preceded by a complete touch contact on this control.
    pub contacts: u16,
    pub selected: usize,
    pub last: Option<Action>,
    hold: Option<u64>,
}

impl Practice {
    pub const TARGETS: usize = 10;
    pub fn rearm(&mut self) {
        self.input.rearm();
        self.hold = None;
        self.readout.ready = false;
    }
    pub fn reset_device(&mut self) {
        self.diagnostic = Diagnostic::default();
        self.rearm();
        self.input.reset();
        self.last = None;
        self.readout = Readout::default();
    }
    fn show(&mut self, tab: Tab) {
        self.tab = tab;
        self.selected = 0;
    }
    /// A touch or click on one of the targets of `frame`. True closes the window.
    pub fn press(&mut self, id: usize) -> bool {
        self.press_from(id, false)
    }

    pub fn press_from(&mut self, id: usize, touch: bool) -> bool {
        use Action::*;
        self.rearm();
        match id {
            EXIT => return true,
            STATUS => self.show(Tab::Pad),
            TAB..STATUS => self.show(TABS[id - TAB]),
            EXTRA => self.act(Context),
            _ => {
                let Some(i) = place(id) else { return false };
                if i < 6 {
                    self.selected = i;
                }
                if self.tab == Tab::Reach {
                    self.touched |= 1 << i;
                    if touch {
                        self.contacts |= 1 << i;
                    }
                } else if i > 5 {
                    self.act([Left, Right, Back, Confirm][i - 6]);
                }
            }
        }
        false
    }
    pub fn act(&mut self, action: Action) {
        use Action::*;
        self.last = Some(action);
        match action {
            PrevTab => self.show(TABS[(self.tab as usize + 2) % 3]),
            NextTab => self.show(TABS[(self.tab as usize + 1) % 3]),
            Help => self.show(Tab::Guide),
            Back => self.show(Tab::Pad),
            Context if self.tab == Tab::Reach => (self.touched, self.contacts) = (0, 0),
            Context => {}
            Left => self.selected = (self.selected + 5) % 6,
            Right => self.selected = (self.selected + 1) % 6,
            Up | Down if self.tab != Tab::Guide => self.selected = (self.selected + 3) % 6,
            Up => self.selected = (self.selected + 5) % 6,
            Down => self.selected = (self.selected + 1) % 6,
            // Navigation can never earn credit for a pointer target.
            Confirm | NextPage | PrevPage => {}
        }
    }

    /// The only request this state can issue to the host is to close the practice window.
    pub fn poll(&mut self, now: u64, pads: [Option<Sample>; 4]) -> bool {
        let previous = self.input.slot();
        let action = self.input.poll(now, pads);
        let slot = self.input.slot();
        let pad = slot.and_then(|i| pads[i]).unwrap_or_default();
        self.diagnostic.sample(now, slot, pad, Profile::default());
        if previous != slot {
            self.last = None;
        }
        self.readout = Readout::new(slot, self.input.ready(), pad);
        if let Some(action) = action {
            self.act(action);
        }
        if !self.input.holding_back() {
            self.hold = None;
            return false;
        }
        now.saturating_sub(*self.hold.get_or_insert(now)) >= 1200
    }

    fn feedback(&self) -> String {
        use Action::*;
        let r = &self.readout;
        if r.slot.is_none() {
            return "Sin mando".into();
        }
        if !r.ready {
            return r
                .held
                .map_or("Un momento…".into(), |s| format!("Suelta {s}"));
        }
        match self.last {
            Some(PrevTab) => "LB · Sección anterior",
            Some(NextTab) => "RB · Sección siguiente",
            Some(PrevPage) => "LT · Página anterior",
            Some(NextPage) => "RT · Página siguiente",
            Some(Left) => "Izquierda",
            Some(Right) => "Derecha",
            Some(Up) => "Arriba",
            Some(Down) => "Abajo",
            Some(Confirm) => "A · Elegir",
            Some(Back) => "B · Volver",
            Some(Help) => "Y · Ayuda",
            Some(Context) if self.tab == Tab::Reach => "X · Borrar las marcas",
            Some(Context) => "X",
            None => "Mueve un stick o pulsa un botón",
        }
        .into()
    }

    /// The same islands as the panel. Nothing on them leaves this window.
    pub fn frame(&self, palette: Option<Palette>, w: i32, h: i32) -> Frame {
        let l = Layout::build(w, h, true);
        let p = palette.unwrap_or(ui::DARK);
        let mut out = Frame::new(w, h, l.unit, p);
        let card = ui::sheet(&p, &l, p.island, ui::ring(&p), |pen| {
            pen.at = self.selected;
            match self.tab {
                Tab::Pad => self.pad(pen),
                Tab::Reach => self.reach(pen),
                Tab::Guide => {
                    let y = pen.title(pen.px(0.44), pen.px(8.), "Ayuda", "");
                    pen.topics(y, 1.3, &GUIDE) + pen.px(0.24)
                }
            }
        });
        let open = self.tab as usize;
        out.dock(&l, open, card, (open, 0, true), self.pills(&p, &l));
        out.sides(&l, (0, 0), |i, area| {
            let back = (icons::ARROW_LEFT, "Volver");
            ui::thumbs(
                &p,
                &l,
                i,
                area,
                back,
                [self.marked(6 + i), self.marked(8 + i)],
            )
        });
        out
    }

    fn marked(&self, i: usize) -> bool {
        self.tab == Tab::Reach && self.touched & (1 << i) != 0
    }

    fn pills(&self, p: &Palette, l: &Layout) -> [Sheet; 5] {
        let pad = match self.readout.slot {
            Some(slot) => format!("Mando {}", slot + 1),
            None => "Sin mando".into(),
        };
        let words = |s: &str| Bit::Words(Semi, s.into(), p.text);
        let all = [
            ("Mando", vec![Bit::Glyph(icons::GAMEPAD_2, p.text)]),
            ("Tacto", vec![Bit::Glyph(icons::HAND, p.text)]),
            ("Ayuda", vec![Bit::Glyph(icons::CIRCLE_HELP, p.text)]),
            (
                &pad,
                vec![Bit::Badge(self.readout.slot.is_some()), words(&pad)],
            ),
            (
                "Salir",
                vec![Bit::Glyph(icons::LOG_OUT, p.text), words("Salir")],
            ),
        ];
        std::array::from_fn(|i| {
            let (name, bits) = &all[i];
            let w = ui::width(bits, l.unit as f32).max(l.pill);
            ui::pill(p, l, TAB + i, name, None, bits, w)
        })
    }

    fn pad(&self, pen: &mut Pen) -> f32 {
        let (r, p) = (&self.readout, *pen.p);
        let progress = format!("Mando · {}/24", self.diagnostic.count());
        let y = pen.title(pen.px(0.44), pen.px(8.), &progress, &self.feedback());
        let (readings, active) = (r.labels(), r.active());
        let on = |bit: u16| r.buttons & bit != 0;
        let h = pen.px(2.66);
        for (i, title) in [
            "Stick izquierdo",
            "Cruceta",
            "Stick derecho",
            "Botones y clics",
            "A, B, X, Y",
            "Gatillos",
        ]
        .into_iter()
        .enumerate()
        {
            let tile = pen.tile(i, 3, y, h);
            pen.plate(tile, p.inner);
            let (cx, cy, u) = (tile.x + tile.w / 2., tile.y + pen.px(0.98), pen.px(1.));
            match i {
                0 | 2 => {
                    pen.disc(cx, cy, 1.44, p.button);
                    let [x, y] = [r.sticks[i], -r.sticks[i + 1]].map(|v| v as f32 / 100. * 0.4 * u);
                    pen.disc(
                        cx + x,
                        cy + y,
                        0.56,
                        if active[i] { p.blue } else { p.text },
                    );
                }
                1 => {
                    for (bit, icon, x, y) in [
                        (1, icons::CHEVRON_UP, 0., -0.5),
                        (2, icons::CHEVRON_DOWN, 0., 0.5),
                        (4, icons::CHEVRON_LEFT, -0.5, 0.),
                        (8, icons::CHEVRON_RIGHT, 0.5, 0.),
                    ] {
                        let (fill, ink) = lit(&p, on(bit));
                        pen.disc(cx + x * u, cy + y * u, 0.5, fill);
                        pen.icon(icon, 0.34, cx + x * u, cy + y * u, ink);
                    }
                }
                3 => {
                    for (n, (bit, name)) in [
                        (0x100, "LB"),
                        (0x40, "L3"),
                        (0x20, "Vista"),
                        (0x200, "RB"),
                        (0x80, "R3"),
                        (0x10, "Menú"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let x = cx + (n % 3) as f32 * 0.76 * u - 0.76 * u;
                        let y = cy + (n / 3) as f32 * 0.62 * u - 0.31 * u;
                        let (fill, ink) = lit(&p, on(bit));
                        let (w, h) = (pen.px(0.68), pen.px(0.46));
                        pen.plate(Shape::new(x - w / 2., y - h / 2., w, h, h / 2.), fill);
                        pen.middle(Semi, 0.2, x, y, w, ink, name);
                    }
                }
                4 => {
                    for (bit, name, x, y) in [
                        (0x8000, "Y", 0., -0.5),
                        (0x1000, "A", 0., 0.5),
                        (0x4000, "X", -0.5, 0.),
                        (0x2000, "B", 0.5, 0.),
                    ] {
                        let (fill, ink) = lit(&p, on(bit));
                        pen.disc(cx + x * u, cy + y * u, 0.5, fill);
                        pen.middle(Semi, 0.25, cx + x * u, cy + y * u, u, ink, name);
                    }
                }
                _ => {
                    for (n, name) in ["LT", "RT"].into_iter().enumerate() {
                        let y = cy + (n as f32 - 0.5) * 0.62 * u;
                        pen.middle(Semi, 0.22, cx - 0.88 * u, y, u, p.dim, name);
                        let (w, h) = (pen.px(1.64), pen.px(0.24));
                        let bar = Shape::new(cx - 0.6 * u, y - h / 2., w, h, h / 2.);
                        pen.plate(bar, p.button);
                        let clip = pen.c.clip;
                        let full = (w * f32::from(r.triggers[n]) / 100.).round();
                        pen.c.within(Shape { w: full, ..bar }.bounds());
                        pen.c.fill(bar, p.blue);
                        pen.c.clip = clip;
                    }
                }
            }
            let max = tile.w - pen.px(0.2);
            pen.middle(Semi, 0.25, cx, tile.y + h - 0.66 * u, max, p.text, title);
            let reading = if r.slot.is_some() {
                &readings[i]
            } else {
                "Sin señal"
            };
            pen.middle(Medium, 0.2, cx, tile.y + h - 0.3 * u, max, p.dim, reading);
            pen.item(i, tile, title);
        }
        let end = y + 2. * h + pen.px(0.14);
        if r.slot.is_some() {
            pen.keys(
                end,
                &[
                    ("LB RB", "Sección"),
                    ("Y", "Ayuda"),
                    ("B", "Mantener para salir"),
                ],
            )
        } else {
            note(
                pen,
                end,
                "Acopla los dos mandos, con FPS en OFF. El tacto va sin mando.",
            )
        }
    }

    fn reach(&self, pen: &mut Pen) -> f32 {
        let p = *pen.p;
        let count = self.touched.count_ones() as usize;
        let physical = self.contacts.count_ones();
        let done = tabular(&format!("{physical}/{} con el dedo", Self::TARGETS));
        let y = pen.title(pen.px(0.44), pen.px(7.), "Tacto", &done);
        let right = pen.tile(2, 3, 0., 0.);
        let cx = right.x + right.w - pen.px(0.38);
        pen.round_button(
            EXTRA,
            icons::ROTATE_CCW,
            cx,
            pen.px(0.64),
            "Borrar las marcas",
        );
        pen.reading(
            EXTRA,
            format!(
                ". Zonas marcadas, {count} de {}. Tacto detectado en {physical}.",
                Self::TARGETS
            ),
        );
        let h = pen.px(2.66);
        for i in 0..6 {
            let tile = pen.tile(i, 3, y, h);
            pen.plate(tile, p.inner);
            let (cx, cy) = (tile.x + tile.w / 2., tile.y + pen.px(1.06));
            let (fill, ink) = lit(&p, self.marked(i));
            pen.disc(cx, cy, 1.2, fill);
            let text = if self.marked(i) {
                pen.icon(icons::CHECK, 0.6, cx, cy, ink);
                if self.contacts & (1 << i) != 0 {
                    "Tacto"
                } else {
                    "Marcada"
                }
            } else {
                pen.middle(Display, 0.5, cx, cy, h, p.text, &(i + 1).to_string());
                "Toca aquí"
            };
            pen.middle(Semi, 0.25, cx, tile.y + h - pen.px(0.42), h, p.text, text);
            pen.item(i, tile, format!("Zona {}", i + 1));
            pen.reading(CARD + i, format!(", {}", text.to_lowercase()));
        }
        let summary = format!("Marcas {count}/10 · El ratón y el lápiz solo dejan marcas.");
        let text = if physical == 10 {
            "Tacto detectado en las diez zonas."
        } else if count > 0 {
            &summary
        } else {
            "Toca las seis tarjetas y los cuatro botones de los lados."
        };
        note(pen, y + 2. * h + pen.px(0.14), text)
    }
}

#[test]
fn keyboard_or_mouse_marks_do_not_certify_the_touchscreen() {
    let mut p = Practice::default();
    p.show(Tab::Reach);
    for id in (CARD..CARD + 6).chain([PREV, NEXT, BACK, ACCEPT]) {
        p.press(id);
        assert_eq!(p.contacts, 0);
    }
    for id in (CARD..CARD + 6).chain([PREV, NEXT, BACK, ACCEPT]) {
        p.press_from(id, true);
        p.press_from(id, true);
    }
    assert_eq!(p.contacts.count_ones(), 10);
    p.show(Tab::Pad);
    p.act(Action::Context);
    assert_eq!(p.contacts.count_ones(), 10);
    p.show(Tab::Guide);
    p.act(Action::Context);
    assert_eq!(p.contacts.count_ones(), 10);
    p.show(Tab::Reach);
    p.press(EXTRA);
    assert_eq!((p.contacts, p.touched), (0, 0));
}

/// Fill and ink of a control that may be in use.
fn lit(p: &Palette, on: bool) -> (u32, u32) {
    if on {
        (p.blue, p.on_blue)
    } else {
        (p.button, p.dim)
    }
}

fn note(pen: &mut Pen, y: f32, text: &str) -> f32 {
    let end = pen.px(8.2);
    pen.middle(
        Medium,
        0.23,
        pen.px(0.24) + end / 2.,
        y + pen.px(0.37),
        end,
        pen.p.dim,
        text,
    );
    y + pen.px(0.7)
}
