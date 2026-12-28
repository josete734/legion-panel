//! Physical pixel layout on the internal 8.8-inch display. The app is per-monitor aware.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(self) -> i32 {
        self.y + self.h
    }
    /// The zero rectangle when they do not meet.
    pub fn intersect(self, b: Self) -> Self {
        let (x, y) = (self.x.max(b.x), self.y.max(b.y));
        let (w, h) = (
            self.right().min(b.right()) - x,
            self.bottom().min(b.bottom()) - y,
        );
        if w > 0 && h > 0 {
            Self::new(x, y, w, h)
        } else {
            Self::default()
        }
    }
    pub fn inset(self, d: i32) -> Self {
        Self::new(self.x + d, self.y + d, self.w - 2 * d, self.h - 2 * d)
    }
}

/// Measures shared by every page. One unit is about 10 mm on the console.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub w: i32,
    pub h: i32,
    pub unit: i32,
    /// Between the islands and the screen edge.
    pub margin: i32,
    pub gap: i32,
    /// Height of the dock.
    pub pill: i32,
    /// Width of the open card and its tallest possible height.
    pub card: i32,
    pub tall: i32,
    /// Upright, the card sits above the dock instead of inside it.
    upright: bool,
    /// Where the card and the thumb buttons go while the touch keyboard is out.
    pub top: Option<i32>,
}

impl Layout {
    /// `touch` reserves both edges for the thumb buttons.
    pub fn build(w: i32, h: i32, touch: bool) -> Self {
        // Keep a permanent status lane even on ultra-wide displays. At 16:10
        // the physical unit stays unchanged in both orientations.
        let unit = ((w.max(h) * 10 + 94) / 190)
            .min(h * 10 / 117)
            .min(w / 8)
            .max(1);
        let part = |percent: i32| (unit * percent / 100).max(1);
        let (margin, gap, pill) = (part(22), part(17), part(82));
        let upright = h > w;
        let edges = margin + if touch { unit + gap } else { 0 };
        Self {
            w,
            h,
            unit,
            margin,
            gap,
            pill,
            card: part(if upright { 960 } else { 860 }).min(w - 2 * edges),
            tall: h - margin - part(80) - if upright { pill + gap } else { 0 },
            upright,
            top: None,
        }
    }

    /// A fixed-height file window sits above the other four pills, independent
    /// of row count. The status lane and both thumb rails remain outside.
    pub fn file_window(&mut self, touch: bool) {
        let edge = self.margin + if touch { self.unit + self.gap } else { 0 };
        let preferred = if self.h > self.w {
            self.unit * 115 / 10
        } else {
            self.unit * 16
        };
        self.card = preferred.min(self.w - 2 * edge);
        self.upright = true;
        let lane = (self.unit * 7 + 9) / 10;
        let height = (self.unit * 978 + 50) / 100;
        self.gap = (2 * self.gap)
            .min(self.h - self.margin - self.pill - lane - height)
            .max(1);
        self.tall = height.min(self.h - self.margin - self.pill - self.gap - lane);
        if self.h > self.w {
            self.top = Some((self.h - self.pill - self.tall) / 2);
        }
    }

    /// Width left for the four closed pills.
    pub fn room(&self, touch: bool) -> i32 {
        let all = self.w - 2 * self.margin;
        if self.upright {
            return all - 3 * self.gap;
        }
        let sides = if touch { 2 * (self.unit + self.gap) } else { 0 };
        all - sides - self.card - 4 * self.gap
    }

    /// Places the pills in order. The active one takes the size of the card.
    pub fn dock(&self, pills: [i32; 5], active: usize, height: i32) -> [Rect; 5] {
        let floor = self.h - self.margin;
        let inline = !self.upright;
        let width = |i: usize| if i == active { self.card } else { pills[i] };
        // The application sheet stays between two shortcuts on either side.
        // Keep logical tab IDs stable for the controller and accessibility.
        let mut row: Vec<_> = [3, 0, 1, 2, 4]
            .into_iter()
            .filter(|&i| i != active)
            .collect();
        if inline {
            row.insert(2, active);
        }
        let total = row.iter().map(|&i| width(i)).sum::<i32>() + self.gap * (row.len() as i32 - 1);
        let mut x = (self.w - total) / 2;
        if inline {
            // Reserve both thumb lanes when possible, and let the sheet
            // shift only if the two neighboring readings cannot fit.
            let edge = (self.margin + self.unit + self.gap).min(x);
            let centered = (self.w - self.card) / 2 - width(row[0]) - width(row[1]) - 2 * self.gap;
            x = centered.clamp(edge, self.w - total - edge);
        }
        let mut out = [Rect::default(); 5];
        for i in row {
            let h = if i == active { height } else { self.pill };
            out[i] = Rect::new(x, floor - h, width(i), h);
            x += width(i) + self.gap;
        }
        if self.upright {
            let y = floor - self.pill - self.gap - height;
            out[active] = Rect::new((self.w - self.card) / 2, y, self.card, height);
        }
        if let Some(top) = self.top {
            out[active].y = top.min(out[active].y);
        }
        out
    }

    /// Thumb columns: each holds a move button over an answer button.
    pub fn sides(&self, raise_left: i32, raise_right: i32) -> [Rect; 2] {
        let h = self.unit * 24 / 10;
        let lowest = self.h - self.margin - self.pill - self.gap - h;
        let writing = self.top.is_some_and(|top| top <= 2 * self.unit);
        let middle = self.h * if writing { 25 } else { 55 } / 100;
        [
            (self.margin, raise_left),
            (self.w - self.margin - self.unit, raise_right),
        ]
        .map(|(x, raise)| {
            let y = middle - h / 2 + self.unit * raise.clamp(-2, 2) / 2;
            Rect::new(x, y.clamp(self.margin, lowest), self.unit, h)
        })
    }
}

#[cfg(test)]
pub(crate) const SCREENS: [(i32, i32); 17] = [
    (320, 240),
    (320, 480),
    (480, 320),
    (1366, 768),
    (3840, 2160),
    (2160, 3840),
    (5120, 1440),
    (2560, 1600),
    (1600, 2560),
    (1280, 800),
    (800, 1280),
    (1920, 1080),
    (800, 600),
    (640, 480),
    (720, 1280),
    (3840, 1080),
    (1024, 768),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn islands_stay_apart_and_on_screen() {
        for (w, h) in SCREENS {
            for (touch, up) in [(false, false), (true, false), (false, true), (true, true)] {
                let mut l = Layout::build(w, h, touch);
                l.top = up.then_some(l.margin);
                let share = l.room(touch) / 4;
                assert!(share >= l.pill, "{w}x{h} {l:?}");
                for active in 0..5 {
                    for height in [2 * l.unit, l.tall] {
                        let dock = l.dock([share; 5], active, height);
                        assert!(!up || dock[active].y == l.margin);
                        for raise in -2..=2 {
                            let mut all = dock.to_vec();
                            if touch {
                                all.extend(l.sides(raise, -raise));
                            }
                            for (i, a) in all.iter().enumerate() {
                                assert!(a.x >= l.margin && a.right() <= w - l.margin + 1);
                                assert!(a.y >= l.margin && a.bottom() <= h - l.margin);
                                assert!(all[..i].iter().all(|b| a.intersect(*b).w == 0));
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn thumb_size_preserved_when_halving_resolution() {
        assert_eq!(Layout::build(2560, 1600, false).unit, 135);
        assert_eq!(Layout::build(1280, 800, true).unit, 67);
    }
}
