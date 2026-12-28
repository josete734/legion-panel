//! Small, self-contained artwork for the Windows resources. RGB here is
//! straight alpha, unlike the premultiplied content of layered windows.
type Color = [f32; 3];

const BLUE: [Color; 3] = [[53., 135., 255.], [22., 66., 202.], [8., 21., 95.]];
const MINT: [Color; 3] = [[47., 210., 172.], [7., 132., 109.], [1., 54., 62.]];
const SKY: [Color; 3] = [[24., 195., 252.], [4., 107., 191.], [3., 37., 96.]];
const AMBER: [Color; 3] = [[255., 178., 79.], [222., 94., 22.], [115., 27., 14.]];
const CORAL: [Color; 3] = [[255., 148., 112.], [208., 59., 37.], [113., 18., 36.]];
const SLATE: [Color; 3] = [[124., 143., 174.], [62., 74., 98.], [20., 25., 46.]];

fn mix(a: Color, b: Color, by: f32) -> Color {
    let v = by.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + v * (b[i] - a[i]))
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let a = x.abs() - w + r;
    let b = y.abs() - h + r;
    a.max(0.).hypot(b.max(0.)) + a.max(b).min(0.) - r
}

fn glyph(name: &str, x: f32, y: f32) -> (f32, Color) {
    let white = [255., 255., 255.];
    match name {
        "instalar" => {
            let shaft = rounded(x, y + 0.097, 0.052, 0.188, 0.025);
            let head = rounded(
                (x.abs() + y - 0.134) * 0.707,
                (x.abs() - y - 0.045) * 0.707,
                0.050,
                0.162,
                0.024,
            );
            let line = rounded(x, y - 0.264, 0.264, 0.042, 0.032);
            (shaft.min(head).min(line), white)
        }
        "rescate" => {
            let ring = (x.hypot(y) - 0.235).abs() - 0.083;
            let gap = (x.abs() - y.abs()).abs() - 0.055;
            (ring.max(-gap), white)
        }
        "escritorio" => {
            let frame = rounded(x, y + 0.045, 0.319, 0.222, 0.062);
            let screen = rounded(x, y + 0.045, 0.25, 0.155, 0.016);
            let foot = rounded(x, y - 0.256, 0.166, 0.032, 0.032);
            (frame.max(-screen).min(foot), white)
        }
        "bandeja" => {
            let (y, dx) = if y < 0. {
                (y + 0.125, -0.10)
            } else {
                (y - 0.125, 0.10)
            };
            let line = rounded(x, y, 0.3, 0.035, 0.035);
            let knob = (x - dx).hypot(y);
            (line.max(0.139 - knob).min(knob - 0.094), white)
        }
        "laboratorio" => {
            let heights = [0.105, 0.258, 0.157, 0.213, 0.072];
            let i = (x / 0.13).round().clamp(-2., 2.);
            (
                rounded(x - i * 0.13, y, 0.04, heights[(i + 2.) as usize], 0.04),
                white,
            )
        }
        _ => {
            let cross = |a, b| rounded(a, b, 0.167, 0.056, 0.026);
            let left = x + 0.165;
            let pad = cross(left, y).min(cross(y, left));
            let upper = (x - 0.24).hypot(y + 0.088) - 0.079;
            let lower = (x - 0.092).hypot(y - 0.088) - 0.079;
            if upper < pad.min(lower) {
                (upper, [151., 235., 255.])
            } else if lower < pad {
                (lower, [153., 255., 206.])
            } else {
                (pad, white)
            }
        }
    }
}

fn sample(name: &str, x: f32, y: f32, n: u32) -> Option<Color> {
    let edge = -rounded(x, y, 0.478, 0.478, 0.219);
    if edge < 0. {
        return None;
    }
    let [light, middle, base] = match name {
        "practicar" => MINT,
        "instalar" => [[134., 115., 248.], [75., 58., 195.], [40., 24., 105.]],
        "escritorio" => SKY,
        "rescate" => CORAL,
        "bandeja" => AMBER,
        "laboratorio" => SLATE,
        _ => BLUE,
    };
    let t = y + 0.5 + x * 0.14;
    let mut tile = mix(mix(light, middle, 1.9 * t), base, (t - 0.38) * 1.6);
    let sweep = (0.105 - y - 0.45 * (x + 0.36).powi(2)).clamp(0., 0.10);
    tile = mix(tile, [192., 225., 255.], sweep * 0.68);
    if n >= 32 {
        tile = mix(tile, [1., 9., 44.], (0.023 - edge) * 15. * (y + 0.5));
        tile = mix(tile, [236., 251., 255.], (0.014 - edge) * 39. * (0.6 - y));
    }
    let (d, ink) = glyph(name, x, y);
    if d < 0. {
        Some(mix(ink, [160., 207., 255.], (y + 0.16) * 0.48))
    } else {
        Some(mix(
            tile,
            [2., 13., 51.],
            (1. - d / 0.044).max(0.).powi(2) * 0.32,
        ))
    }
}

/// Supersample small UI sizes more heavily so letters and circles stay
/// legible at 100%, 125% and 150% scaling. Pixels in the ICO are BGRA.
pub fn pixel(name: &str, n: u32, col: u32, row: u32) -> [u8; 4] {
    let count = if n < 48 { 6 } else { 3 };
    let mut sum = [0.; 3];
    let mut hits = 0;
    let position = |at, sub| (at as f32 + (sub as f32 + 0.5) / count as f32) / n as f32 - 0.5;
    for j in 0..count {
        for i in 0..count {
            if let Some(rgb) = sample(name, position(col, i), position(row, j), n) {
                hits += 1;
                for k in 0..3 {
                    sum[k] += rgb[k];
                }
            }
        }
    }
    let channel = |k: usize| (sum[k] / hits.max(1) as f32).round() as u8;
    [
        channel(2),
        channel(1),
        channel(0),
        (hits * 255 / (count * count)) as u8,
    ]
}
