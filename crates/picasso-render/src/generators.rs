//! The built-in generators: pictures drawn from a formula, pixel by pixel, at any size.

use picasso_core::{GeneratorKind, TextStyle, TitleText};

/// The 32-bit integer hash behind the noise.
fn hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut h =
        x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

fn unit(h: u32) -> f32 {
    (h & 0xffff) as f32 / 65535.0
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn grey(v: f32) -> [u8; 4] {
    let b = byte(v);
    [b, b, b, 255]
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    let c = |i: usize| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t + 0.5) as u8;
    [c(0), c(1), c(2), 255]
}

/// Straight RGBA of `a` over `b` laid on a transparent picture: `cover` of `b` at full alpha
/// over `a` at full alpha, i.e. both opaque colours blended.
fn rgb(c: [u8; 3]) -> [u8; 4] {
    [c[0], c[1], c[2], 255]
}

// ---- Colour bars ----

const FULL_BARS: [[u8; 3]; 8] = [
    [255, 255, 255],
    [255, 255, 0],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [0, 0, 255],
    [0, 0, 0],
];

const EBU_BARS: [[u8; 3]; 8] = [
    [255, 255, 255],
    [191, 191, 0],
    [0, 191, 191],
    [0, 191, 0],
    [191, 0, 191],
    [191, 0, 0],
    [0, 0, 191],
    [0, 0, 0],
];

/// The SMPTE bars of ECR 1-1978 at (`u`, `v`) from 0 to 1: seven 75 % bars over the top two
/// thirds, a strip of reversed bars (blue, black, magenta, black, cyan, black, white) down to
/// three quarters, then -I, white, +Q and black, and the PLUGE (black, 4 % and 8 % above it) at
/// the bottom. Adapted from the pattern in KinoKlip 1.14.2 by SeniorMatt (GPL-3.0-or-later).
fn studio_bars(u: f32, v: f32) -> [u8; 4] {
    const TOP: [[u8; 3]; 7] = [
        [191, 191, 191],
        [191, 191, 0],
        [0, 191, 191],
        [0, 191, 0],
        [191, 0, 191],
        [191, 0, 0],
        [0, 0, 191],
    ];
    const MIDDLE: [[u8; 3]; 7] = [
        [0, 0, 191],
        [0, 0, 0],
        [191, 0, 191],
        [0, 0, 0],
        [0, 191, 191],
        [0, 0, 0],
        [191, 191, 191],
    ];
    let (u, v) = (u.clamp(0.0, 0.999_999), v.clamp(0.0, 0.999_999));
    let bar = (u * 7.0) as usize;
    let c = if v < 2.0 / 3.0 {
        TOP[bar]
    } else if v < 0.75 {
        MIDDLE[bar]
    } else {
        // In bars: 1.25 each of -I, white, +Q and black, then the PLUGE in thirds of a bar.
        let x = u * 7.0;
        if x < 1.25 {
            [0, 33, 76]
        } else if x < 2.5 {
            [255, 255, 255]
        } else if x < 3.75 {
            [50, 0, 106]
        } else if x < 5.0 + 1.0 / 3.0 {
            [0, 0, 0]
        } else if x < 5.0 + 2.0 / 3.0 {
            [10, 10, 10]
        } else if x < 6.0 {
            [20, 20, 20]
        } else {
            [0, 0, 0]
        }
    };
    [c[0], c[1], c[2], 255]
}

fn bar_of(table: &[[u8; 3]; 8], u: f32) -> [u8; 4] {
    rgb(table[((u * 8.0) as usize).min(7)])
}

// ---- ITU-R BT.2111 ----

type Code = [i32; 3];
const fn gr(v: i32) -> Code {
    [v, v, v]
}

/// The 39 patches, 10-bit codes as printed in the Recommendation (Tables 2, 3 and 4):
/// 0 side grey, 1..7 top strip, 8..14 main bars, 15 unused, 16..28 the stair, 29..32 the black
/// row, 33..38 the BT.709 bars at the ends of the black row.
const HLG_NARROW: [Code; 39] = [
    gr(414),
    gr(940),
    [940, 940, 64],
    [64, 940, 940],
    [64, 940, 64],
    [940, 64, 940],
    [940, 64, 64],
    [64, 64, 940],
    gr(721),
    [721, 721, 64],
    [64, 721, 721],
    [64, 721, 64],
    [721, 64, 721],
    [721, 64, 64],
    [64, 64, 721],
    gr(0),
    gr(4),
    gr(64),
    gr(152),
    gr(239),
    gr(327),
    gr(414),
    gr(502),
    gr(590),
    gr(677),
    gr(765),
    gr(852),
    gr(940),
    gr(1019),
    gr(64),
    gr(48),
    gr(80),
    gr(99),
    [713, 719, 316],
    [538, 709, 718],
    [512, 706, 296],
    [651, 286, 705],
    [639, 269, 164],
    [227, 147, 702],
];

const PQ_NARROW: [Code; 39] = [
    gr(414),
    gr(940),
    [940, 940, 64],
    [64, 940, 940],
    [64, 940, 64],
    [940, 64, 940],
    [940, 64, 64],
    [64, 64, 940],
    gr(573),
    [573, 573, 64],
    [64, 573, 573],
    [64, 573, 64],
    [573, 64, 573],
    [573, 64, 64],
    [64, 64, 573],
    gr(0),
    gr(4),
    gr(64),
    gr(152),
    gr(239),
    gr(327),
    gr(414),
    gr(502),
    gr(590),
    gr(677),
    gr(765),
    gr(852),
    gr(940),
    gr(1019),
    gr(64),
    gr(48),
    gr(80),
    gr(99),
    [569, 572, 381],
    [485, 566, 571],
    [474, 565, 368],
    [537, 362, 564],
    [531, 351, 257],
    [318, 236, 563],
];

const PQ_FULL: [Code; 39] = [
    gr(409),
    gr(1023),
    [1023, 1023, 0],
    [0, 1023, 1023],
    [0, 1023, 0],
    [1023, 0, 1023],
    [1023, 0, 0],
    [0, 0, 1023],
    gr(594),
    [594, 594, 0],
    [0, 594, 594],
    [0, 594, 0],
    [594, 0, 594],
    [594, 0, 0],
    [0, 0, 594],
    gr(0),
    gr(0),
    gr(0),
    gr(102),
    gr(205),
    gr(307),
    gr(409),
    gr(512),
    gr(614),
    gr(716),
    gr(818),
    gr(921),
    gr(1023),
    gr(1023),
    gr(0),
    gr(0),
    gr(19),
    gr(41),
    [589, 593, 370],
    [491, 586, 592],
    [479, 585, 355],
    [552, 348, 584],
    [545, 335, 225],
    [296, 201, 582],
];

const BAR_EDGES: [i32; 6] = [446, 652, 858, 1062, 1268, 1474];
const STAIR_EDGES: [i32; 11] = [549, 652, 755, 858, 960, 1062, 1165, 1268, 1371, 1474, 1577];

/// The patch at pixel (`x`, `y`) of the 1920 x 1080 reference picture, or -1 inside the ramp.
fn bt2111_patch(x: i32, y: i32) -> i32 {
    let side = !(240..1680).contains(&x);
    if y < 630 {
        if side {
            return 0;
        }
        let bar = BAR_EDGES.iter().filter(|e| x >= **e).count() as i32;
        return (if y < 90 { 1 } else { 8 }) + bar;
    }
    if y < 720 {
        if side {
            return 8;
        }
        if x < BAR_EDGES[0] {
            return 16;
        }
        return 17 + STAIR_EDGES.iter().filter(|e| x >= **e).count() as i32;
    }
    if y < 810 {
        return if x < 240 { 29 } else { -1 };
    }
    // The black row: BT.709 bars, then black with -2 / +2 / +4 % steps, 75 % / 58 % white and
    // black, then the BT.709 bars again.
    const ROW: [(i32, i32); 17] = [
        (80, 33),
        (160, 34),
        (240, 35),
        (376, 29),
        (446, 30),
        (514, 29),
        (584, 31),
        (652, 29),
        (722, 32),
        (960, 29),
        (1398, 8),
        (1680, 29),
        (1760, 36),
        (1840, 37),
        (1920, 38),
        (1920, 38),
        (1920, 38),
    ];
    ROW.iter().find(|(end, _)| x < *end).map_or(38, |(_, p)| *p)
}

fn bt2111_ramp(variant: GeneratorKind, x: i32) -> i32 {
    let x = x - 240;
    if variant == GeneratorKind::Bt2111PqFull {
        return if x < 618 {
            0
        } else if x < 618 + 1022 {
            1 + (x - 618)
        } else {
            1023
        };
    }
    if x < 559 {
        4
    } else if x < 559 + 1014 {
        5 + (x - 559)
    } else {
        1019
    }
}

fn bt2111(variant: GeneratorKind, u: f32, v: f32) -> [u8; 4] {
    let x = ((u * 1920.0) as i32).clamp(0, 1919);
    let y = ((v * 1080.0) as i32).clamp(0, 1079);
    let table = match variant {
        GeneratorKind::Bt2111HlgNarrow => &HLG_NARROW,
        GeneratorKind::Bt2111PqNarrow => &PQ_NARROW,
        _ => &PQ_FULL,
    };
    let level = |code: i32| {
        if variant == GeneratorKind::Bt2111PqFull {
            code as f32 / 1023.0
        } else {
            (code - 64) as f32 / 876.0
        }
    };
    let patch = bt2111_patch(x, y);
    if patch < 0 {
        return grey(level(bt2111_ramp(variant, x)));
    }
    let c = table[patch as usize];
    [byte(level(c[0])), byte(level(c[1])), byte(level(c[2])), 255]
}

// ---- YCbCr ramp ----

fn ycbcr(y: f32, cb: f32, cr: f32) -> [u8; 4] {
    [
        byte(y + 1.5748 * cr),
        byte(y - 0.187_324 * cb - 0.468_124 * cr),
        byte(y + 1.8556 * cb),
        255,
    ]
}

fn ycbcr_ramp(band: usize, t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    match band {
        0 => ycbcr(t, 0.0, 0.0),
        1 => ycbcr(0.5, t - 0.5, 0.0),
        _ => ycbcr(0.5, 0.0, t - 0.5),
    }
}

// ---- Noise gradient ----

fn lattice(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    unit(hash(
        x as u32,
        y as u32,
        seed ^ (z as u32).wrapping_mul(0x9e37_79b9),
    ))
}

fn value_noise(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let (fx, fy, fz) = (x.floor(), y.floor(), z.floor());
    let (ix, iy, iz) = (fx as i32, fy as i32, fz as i32);
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty, tz) = (smooth(x - fx), smooth(y - fy), smooth(z - fz));
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let plane = |dz: i32| {
        let a = lattice(ix, iy, iz + dz, seed);
        let b = lattice(ix + 1, iy, iz + dz, seed);
        let c = lattice(ix, iy + 1, iz + dz, seed);
        let d = lattice(ix + 1, iy + 1, iz + dz, seed);
        lerp(lerp(a, b, tx), lerp(c, d, tx), ty)
    };
    lerp(plane(0), plane(1), tz)
}

fn fractal(x: f32, y: f32, scale: f32, octaves: u32, evolution: f32, seed: u32) -> f32 {
    let (mut sum, mut norm, mut amp, mut freq) = (0.0, 0.0, 1.0, 1.0);
    for o in 0..octaves {
        let off = 37.0 * o as f32;
        sum += amp
            * value_noise(
                x / scale * freq + off,
                y / scale * freq + off,
                evolution * freq + off,
                seed,
            );
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

// ---- Drawing ----

/// What a generator needs to know about the moment it draws.
#[derive(Clone, Copy)]
pub(crate) struct Moment {
    /// Time into the clip, in microseconds.
    pub time_us: i64,
    /// Frames in a second, as a whole number.
    pub fps: u64,
}

/// The frame at `time_us` microseconds for a whole number of frames a second. Rounded, not cut:
/// the time of frame 13 at 24 frames a second is 541 666 microseconds, a hair under 13 frames.
fn frame_of(time_us: i64, fps: u64) -> u64 {
    ((time_us.max(0) as u128 * u128::from(fps) + 500_000) / 1_000_000) as u64
}

/// "HH:MM:SS:FF" of `frames` at `fps` frames a second.
fn timecode(frames: u64, fps: u64) -> String {
    let fps = fps.max(1);
    let seconds = frames / fps;
    format!(
        "{:02}:{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        frames % fps
    )
}

/// Original camera-display graphics. Alpha leaves source footage visible when composited.
fn overlay_pixel(
    kind: GeneratorKind,
    colors: &[[u8; 3]; 4],
    (u, v): (f32, f32),
    (wf, hf): (f32, f32),
    (thickness, scale): (f32, f32),
    frame: u64,
    seconds: f32,
) -> [u8; 4] {
    use GeneratorKind as G;
    let (u, v) = ((u - 0.5) / scale + 0.5, (v - 0.5) / scale + 0.5);
    let line = (2.0 / hf * thickness / scale).max(0.001);
    let ax = wf / hf;
    let (x, y) = ((u - 0.5) * ax, v - 0.5);
    let ink = |opacity: u8| [colors[0][0], colors[0][1], colors[0][2], opacity];
    let matte = |opacity: u8| [colors[1][0], colors[1][1], colors[1][2], opacity];
    let near = |value: f32, edge: f32| (value - edge).abs() < line;
    let segment = |edge_x: f32, edge_y: f32, length: f32| {
        (near(x, edge_x) && (y - edge_y).abs() < length)
            || (near(y, edge_y) && (x - edge_x).abs() < length)
    };
    let corner = |margin: f32, len: f32| {
        let bx = ax * 0.5 - margin;
        let by = 0.5 - margin;
        (near(x.abs(), bx) && (y.abs() - by).abs() < len)
            || (near(y.abs(), by) && (x.abs() - bx).abs() < len)
    };
    let focus = || {
        segment(-0.15, -0.09, 0.025)
            || segment(0.15, -0.09, 0.025)
            || segment(-0.15, 0.09, 0.025)
            || segment(0.15, 0.09, 0.025)
    };
    match kind {
        G::BinocularsOverlay => {
            // Two overlapping circular fields of view; the black mask is outside both lenses.
            let r = 0.43;
            let d = (x - 0.24).hypot(y).min((x + 0.24).hypot(y));
            if d > r {
                matte(255)
            } else if d > r - line * 2.0 {
                ink(140)
            } else {
                [0; 4]
            }
        }
        G::NightVisionOverlay => {
            let r = (x / (ax * 0.5).max(0.001)).hypot(y / 0.5);
            if r > 0.96 {
                return matte(220);
            }
            if focus() || (near(y, 0.0) && x.abs() < 0.055) || (near(x, 0.0) && y.abs() < 0.055) {
                return ink(210);
            }
            let n = hash((u * wf) as u32, (v * hf) as u32, frame as u32);
            let grit = unit(n);
            if ((v * hf / 3.0).floor() as i32).rem_euclid(2) == 0 {
                matte((35.0 + grit * 30.0) as u8)
            } else {
                ink((24.0 + grit * 30.0) as u8)
            }
        }
        G::CctvOverlay => {
            if corner(0.04, 0.055)
                || (near(y, 0.0) && x.abs() < 0.02)
                || (near(x, 0.0) && y.abs() < 0.02)
            {
                ink(190)
            } else if ((v * hf / 3.0).floor() as i32).rem_euclid(2) == 0 {
                matte(40)
            } else {
                [0; 4]
            }
        }
        G::DslrOverlay => {
            if focus() || corner(0.06, 0.07) {
                ink(215)
            } else if ((near(u, 1.0 / 3.0) || near(u, 2.0 / 3.0)) && v > 0.08 && v < 0.92)
                || ((near(v, 1.0 / 3.0) || near(v, 2.0 / 3.0)) && u > 0.08 && u < 0.92)
            {
                ink(70)
            } else {
                [0; 4]
            }
        }
        G::VideoCameraOverlay => {
            if (x + ax * 0.5 - 0.08).hypot(y + 0.42) < 0.012 && seconds.fract() < 0.65 {
                return [colors[2][0], colors[2][1], colors[2][2], 255];
            }
            if corner(0.045, 0.065) || focus() {
                ink(190)
            } else {
                [0; 4]
            }
        }
        G::VideoCallOverlay => {
            if (x.abs() < 0.065 && near(y, 0.41)) || (x.abs() < 0.03 && near(y, 0.38)) {
                return ink(220);
            }
            if v > 0.84 {
                return matte(180);
            }
            if (u > 0.78 && u < 0.96 && v > 0.06 && v < 0.24)
                && (near(u, 0.78) || near(u, 0.96) || near(v, 0.06) || near(v, 0.24))
            {
                return ink(205);
            }
            [0; 4]
        }
        G::DroneOverlay => {
            let tick = ((y * 20.0).round() / 20.0 - y).abs() < line;
            if corner(0.06, 0.05)
                || focus()
                || (near(y, 0.0) && x.abs() < 0.2)
                || (near(x, 0.0) && y.abs() < 0.07)
                || ((x.abs() - ax * 0.38).abs() < 0.028 && tick && y.abs() < 0.25)
            {
                ink(190)
            } else {
                [0; 4]
            }
        }
        _ => [0; 4],
    }
}

/// Stateless, seeded particles. Preview, seeking and export all evaluate the same continuous
/// path for a clip-local time; no simulation history or per-frame randomness is required.
fn particles(
    colors: &[[u8; 3]; 4],
    settings: picasso_core::GeneratorSettings,
    w: usize,
    h: usize,
    time_us: i64,
    out: &mut [u8],
) {
    out[..w * h * 4].fill(0);
    let hash = |mut v: u32| {
        v ^= v >> 16;
        v = v.wrapping_mul(0x7feb352d);
        v ^= v >> 15;
        v = v.wrapping_mul(0x846ca68b);
        v ^= v >> 16;
        v as f64 / u32::MAX as f64
    };
    let (sin, cos) = (f64::from(settings.angle) - 90.0).to_radians().sin_cos();
    let seconds = time_us.max(0) as f64 / 1_000_000.0;
    let (wf, hf) = (w as f64, h as f64);
    let short = wf.min(hf);
    let speed = f64::from(settings.line_width) / 100.0 * short * 0.09;
    for i in 0..u32::from(settings.height) {
        let seed = i.wrapping_mul(17).wrapping_add(1);
        let radius = (short * 0.004 * f64::from(settings.scale) / 100.0
            * (0.6 + hash(seed + 2) * 1.3))
            .max(0.7);
        let speed = speed * (0.5 + hash(seed + 3));
        let dx = cos * speed * seconds;
        let dy = sin * speed * seconds;
        // Wrap beyond the particle radius, so no frame snaps half a dot across the edge.
        let x = (hash(seed) * (wf + 2.0 * radius) + dx).rem_euclid(wf + 2.0 * radius) - radius;
        let y = (hash(seed + 1) * (hf + 2.0 * radius) + dy).rem_euclid(hf + 2.0 * radius) - radius;
        let opacity = 0.35 + hash(seed + 4) * 0.65;
        let x0 = (x - radius - 1.0).floor().clamp(0.0, wf) as usize;
        let x1 = (x + radius + 1.0).ceil().clamp(0.0, wf) as usize;
        let y0 = (y - radius - 1.0).floor().clamp(0.0, hf) as usize;
        let y1 = (y + radius + 1.0).ceil().clamp(0.0, hf) as usize;
        for yy in y0..y1 {
            for xx in x0..x1 {
                let d = (xx as f64 + 0.5 - x).hypot(yy as f64 + 0.5 - y);
                let coverage = (1.0 - d / (radius + 0.5)).clamp(0.0, 1.0);
                let a = opacity * coverage.powf(0.45);
                if a > 0.0 {
                    let px = &mut out[(yy * w + xx) * 4..][..4];
                    let previous = f64::from(px[3]) / 255.0;
                    let alpha = a + previous * (1.0 - a);
                    px[..3].copy_from_slice(&colors[0]);
                    px[3] = (alpha * 255.0).round() as u8;
                }
            }
        }
    }
}

/// Fills `out` (`w * h * 4` bytes, straight alpha) with the picture of a generator.
pub(crate) fn draw(
    pattern: GeneratorKind,
    colors: &[[u8; 3]; 4],
    settings: picasso_core::GeneratorSettings,
    (w, h): (usize, usize),
    at: Moment,
    out: &mut [u8],
) {
    if w == 0 || h == 0 || out.len() < w * h * 4 {
        return;
    }
    let settings = settings.sanitized();
    if pattern == GeneratorKind::Particles {
        particles(colors, settings, w, h, at.time_us, out);
        return;
    }
    let scale = f32::from(settings.scale) / 100.0;
    let height = f32::from(settings.height) / 100.0;
    let thickness = f32::from(settings.line_width) / 100.0;
    let frame = frame_of(at.time_us, at.fps);
    let seconds = at.time_us.max(0) as f32 / 1_000_000.0;
    let (wf, hf) = (w as f32, h as f32);
    let unit_px = hf / 1080.0;
    let pixel = |x: usize, y: usize| -> [u8; 4] {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let (u, v) = (px / wf, py / hf);
        let (cx, cy) = (px - wf / 2.0, py - hf / 2.0);
        match pattern {
            GeneratorKind::FourColorGradient => {
                let top = mix(colors[0], colors[1], u);
                let bottom = mix(colors[2], colors[3], u);
                mix(
                    [top[0], top[1], top[2]],
                    [bottom[0], bottom[1], bottom[2]],
                    v,
                )
            }
            GeneratorKind::VerticalGradient | GeneratorKind::DiagonalGradient => {
                let base = if pattern == GeneratorKind::VerticalGradient {
                    90.0
                } else {
                    45.0
                };
                let (sin, cos) = (base + f32::from(settings.angle)).to_radians().sin_cos();
                let extent = wf * cos.abs() + hf * sin.abs();
                mix(colors[0], colors[1], (cx * cos + cy * sin) / extent + 0.5)
            }
            GeneratorKind::RadialGradient => {
                let radius = (wf * wf + hf * hf).sqrt() / 2.0;
                mix(colors[0], colors[1], cx.hypot(cy) / (radius * scale))
            }
            GeneratorKind::FullColorBars => bar_of(&FULL_BARS, u),
            GeneratorKind::EbuBars => bar_of(&EBU_BARS, u),
            GeneratorKind::StudioBars => studio_bars(u, v),
            GeneratorKind::GreyRamp => grey(u),
            GeneratorKind::GreyScale => grey(((u * 11.0).floor().min(10.0)) / 10.0),
            GeneratorKind::TenfoldGrey => grey(((u * 10.0).floor().min(9.0)) / 9.0),
            GeneratorKind::Steps100mV => grey(((u * 8.0).floor().min(7.0)) / 7.0),
            GeneratorKind::YcbcrRamp => ycbcr_ramp(((v * 3.0) as usize).min(2), u),
            GeneratorKind::Bt2111HlgNarrow
            | GeneratorKind::Bt2111PqNarrow
            | GeneratorKind::Bt2111PqFull => bt2111(pattern, u, v),
            GeneratorKind::Noise | GeneratorKind::ColorNoise => {
                let cell = (x as f32 / (unit_px * scale).max(1.0)).floor() as u32;
                let row = (y as f32 / (unit_px * scale).max(1.0)).floor() as u32;
                let channel = |salt: u32| {
                    0.5 + (unit(hash(
                        cell,
                        row,
                        (frame as u32).wrapping_mul(7919).wrapping_add(salt),
                    )) - 0.5)
                };
                if pattern == GeneratorKind::Noise {
                    grey(channel(0))
                } else {
                    [byte(channel(0)), byte(channel(1)), byte(channel(2)), 255]
                }
            }
            GeneratorKind::NoiseGradient => {
                let n = fractal(
                    px / unit_px,
                    py / unit_px,
                    400.0 * scale,
                    4,
                    seconds * 0.5,
                    1,
                );
                mix(colors[0], colors[1], (n - 0.5) * 2.0 + 0.5)
            }
            GeneratorKind::Grid => {
                let (cell_w, cell_h) = (wf / 16.0 * scale, hf / 9.0 * scale);
                let axis = |p: f32, cell: f32| {
                    let line = (p / cell + 0.5).floor();
                    let d = (p - line * cell).abs();
                    let major = (line as i64).rem_euclid(4) == 0;
                    let width = (if major { 4.0 } else { 2.0 }) * unit_px * thickness;
                    (width * 0.5 - d + 0.5).clamp(0.0, 1.0)
                };
                mix(colors[0], colors[1], axis(px, cell_w).max(axis(py, cell_h)))
            }
            GeneratorKind::WindowRectangle | GeneratorKind::WindowEllipse => {
                let (hw, hh) = (wf * 0.25 * scale, hf * 0.25 * height);
                let d = if pattern == GeneratorKind::WindowEllipse {
                    ((cx / hw).hypot(cy / hh) - 1.0) * hw.min(hh)
                } else {
                    (cx.abs() - hw).max(cy.abs() - hh)
                };
                let soft = 8.0 * unit_px * thickness;
                let cover = (0.5 - d / soft).clamp(0.0, 1.0);
                let c = mix(colors[0], colors[1], cover);
                [c[0], c[1], c[2], 255]
            }
            GeneratorKind::Countdown => {
                let ring = 0.012 * hf;
                let outer = 0.36 * hf;
                let r = cx.hypot(cy);
                if (r - outer).abs() < ring
                    || (r - outer * 0.86).abs() < ring * 0.5
                    || cx.abs() < ring * 0.4
                    || cy.abs() < ring * 0.4
                {
                    return rgb(colors[2]);
                }
                if r < outer {
                    let mut turn = cx.atan2(-cy) / std::f32::consts::TAU;
                    if turn < 0.0 {
                        turn += 1.0;
                    }
                    if turn < seconds.fract() {
                        return rgb(colors[1]);
                    }
                }
                rgb(colors[0])
            }
            GeneratorKind::TimecodeBurnIn => [0, 0, 0, 0],
            other if other.camera_overlay() => overlay_pixel(
                other,
                colors,
                (u, v),
                (wf, hf),
                (thickness, scale),
                frame,
                seconds,
            ),
            _ => [0; 4],
        }
    };
    let row_len = w * 4;
    picasso_color::par::par_rows(&mut out[..w * h * 4], row_len, h, &|first, band| {
        for (r, line) in band.chunks_exact_mut(row_len).enumerate() {
            for (x, px) in line.chunks_exact_mut(4).enumerate() {
                px.copy_from_slice(&pixel(x, first + r));
            }
        }
    });
    match pattern {
        GeneratorKind::CctvOverlay
        | GeneratorKind::VideoCameraOverlay
        | GeneratorKind::VideoCallOverlay
        | GeneratorKind::DroneOverlay
        | GeneratorKind::NightVisionOverlay => {
            let text = match pattern {
                GeneratorKind::CctvOverlay => format!("CCTV  {}", timecode(frame, at.fps)),
                GeneratorKind::VideoCameraOverlay => format!("REC  {}", timecode(frame, at.fps)),
                GeneratorKind::VideoCallOverlay => "VIDEO CALL".into(),
                GeneratorKind::DroneOverlay => "AERIAL VIEW".into(),
                _ => "NIGHT VISION".into(),
            };
            let title = TitleText {
                text,
                size: 32,
                color: colors[0],
                x: if pattern == GeneratorKind::VideoCameraOverlay {
                    220
                } else {
                    180
                },
                y: if pattern == GeneratorKind::VideoCallOverlay {
                    910
                } else {
                    80
                },
                bold: true,
                ..TitleText::default()
            };
            crate::text::draw_title(out, w, h, &title);
        }
        GeneratorKind::Countdown => {
            let start = i64::from(settings.countdown_start);
            let left = start - (at.time_us.max(0) / 1_000_000) % start;
            let title = TitleText {
                text: left.to_string(),
                size: 420,
                color: colors[2],
                bold: true,
                ..TitleText::default()
            };
            crate::text::draw_title(out, w, h, &title);
        }
        GeneratorKind::TimecodeBurnIn => {
            let title = TitleText {
                text: timecode(frame, at.fps),
                size: 90,
                color: colors[1],
                y: 860,
                bold: true,
                style: TextStyle {
                    background: true,
                    background_color: colors[0],
                    background_opacity: 70,
                    ..TextStyle::default()
                },
                ..TitleText::default()
            };
            crate::text::draw_title(out, w, h, &title);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particles_are_transparent_seeded_and_move_with_real_controls() {
        use picasso_core::GeneratorSettings as S;
        let render = |time, settings, colors| {
            let mut out = vec![0; 640 * 360 * 4];
            draw(
                GeneratorKind::Particles,
                &colors,
                settings,
                (640, 360),
                Moment {
                    time_us: time,
                    fps: 25,
                },
                &mut out,
            );
            out
        };
        let colors = GeneratorKind::Particles.default_colors();
        let base = render(0, S::default(), colors);
        assert_eq!(base, render(0, S::default(), colors));
        assert_ne!(base, render(1_000_000, S::default(), colors));
        let coverage = |p: &[u8]| p.chunks_exact(4).filter(|px| px[3] > 0).count();
        assert!(coverage(&base) > 50 && coverage(&base) < 640 * 360 / 2);
        let more = render(
            0,
            S {
                height: 400,
                ..Default::default()
            },
            colors,
        );
        assert!(coverage(&more) > coverage(&base));
        let big = render(
            0,
            S {
                scale: 400,
                ..Default::default()
            },
            colors,
        );
        assert!(coverage(&big) > coverage(&base));
        let fast = render(
            1_000_000,
            S {
                line_width: 400,
                ..Default::default()
            },
            colors,
        );
        assert_ne!(fast, render(1_000_000, S::default(), colors));
        let mut changed = colors;
        changed[0] = [255, 0, 0];
        let red = render(0, S::default(), changed);
        assert!(red
            .chunks_exact(4)
            .all(|p| p[3] == 0 || p[..3] == [255, 0, 0]));
    }

    #[test]
    fn edited_generator_controls_change_actual_pixels() {
        let render = |kind: GeneratorKind, settings| {
            let mut out = vec![0; 128 * 72 * 4];
            draw(
                kind,
                &kind.default_colors(),
                settings,
                (128, 72),
                Moment {
                    time_us: 0,
                    fps: 25,
                },
                &mut out,
            );
            out
        };
        use picasso_core::GeneratorSettings as S;
        for (kind, settings) in [
            (
                GeneratorKind::VerticalGradient,
                S {
                    angle: 90,
                    ..S::default()
                },
            ),
            (
                GeneratorKind::Grid,
                S {
                    scale: 200,
                    line_width: 200,
                    ..S::default()
                },
            ),
            (
                GeneratorKind::NoiseGradient,
                S {
                    scale: 50,
                    ..S::default()
                },
            ),
            (
                GeneratorKind::WindowEllipse,
                S {
                    height: 200,
                    ..S::default()
                },
            ),
            (
                GeneratorKind::Countdown,
                S {
                    countdown_start: 3,
                    ..S::default()
                },
            ),
        ] {
            assert_ne!(
                render(kind, S::default()),
                render(kind, settings),
                "{kind:?}"
            );
        }
    }

    fn render(pattern: GeneratorKind, size: (usize, usize), time_us: i64) -> Vec<u8> {
        let mut out = vec![9u8; size.0 * size.1 * 4];
        let colors = pattern.default_colors();
        draw(
            pattern,
            &colors,
            Default::default(),
            size,
            Moment { time_us, fps: 25 },
            &mut out,
        );
        out
    }

    fn px(out: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * w + x) * 4;
        [out[i], out[i + 1], out[i + 2], out[i + 3]]
    }

    #[test]
    fn camera_overlays_have_real_alpha_and_different_geometry() {
        let mut frames = Vec::new();
        for kind in GeneratorKind::ALL
            .into_iter()
            .filter(|k| k.camera_overlay())
        {
            let frame = render(kind, (320, 180), 500_000);
            assert!(
                frame.chunks_exact(4).any(|p| p[3] < 100),
                "{kind:?}: overlay obscures all footage"
            );
            assert!(
                frame.chunks_exact(4).any(|p| p[3] > 140),
                "{kind:?}: draws no graphic"
            );
            assert!(
                !frames.contains(&frame),
                "{kind:?}: duplicates another overlay"
            );
            frames.push(frame);
        }
        assert_eq!(frames.len(), 7);
        let a = render(GeneratorKind::CctvOverlay, (320, 180), 0);
        let b = render(GeneratorKind::CctvOverlay, (320, 180), 1_000_000);
        assert_ne!(a, b, "elapsed timecode must advance");
    }

    #[test]
    fn every_generator_draws_at_a_tiny_and_a_normal_size() {
        for k in GeneratorKind::ALL {
            for size in [(1, 1), (3, 2), (320, 180)] {
                let out = render(k, size, 1_500_000);
                assert_eq!(out.len(), size.0 * size.1 * 4, "{k:?}");
                assert!(out.iter().any(|b| *b != 9), "{k:?} drew nothing");
            }
        }
    }

    #[test]
    fn the_four_color_gradient_has_its_colours_in_the_corners() {
        let (w, h) = (200, 100);
        let out = render(GeneratorKind::FourColorGradient, (w, h), 0);
        let c = GeneratorKind::FourColorGradient.default_colors();
        let near =
            |p: [u8; 4], c: [u8; 3]| (0..3).all(|i| (i32::from(p[i]) - i32::from(c[i])).abs() <= 6);
        assert!(near(px(&out, w, 0, 0), c[0]));
        assert!(near(px(&out, w, w - 1, 0), c[1]));
        assert!(near(px(&out, w, 0, h - 1), c[2]));
        assert!(near(px(&out, w, w - 1, h - 1), c[3]));
    }

    #[test]
    fn full_bars_run_white_to_black() {
        let w = 160;
        let out = render(GeneratorKind::FullColorBars, (w, 10), 0);
        assert_eq!(px(&out, w, 2, 5), [255, 255, 255, 255]);
        assert_eq!(px(&out, w, 25, 5), [255, 255, 0, 255]);
        assert_eq!(px(&out, w, w - 2, 5), [0, 0, 0, 255]);
        let ebu = render(GeneratorKind::EbuBars, (w, 10), 0);
        assert_eq!(px(&ebu, w, 25, 5), [191, 191, 0, 255]);
    }

    #[test]
    fn studio_bars_have_three_bands_and_the_pluge() {
        let (w, h) = (700, 120);
        let out = render(GeneratorKind::StudioBars, (w, h), 0);
        // Top: seven bars of 75 %, white first; the middle strip is reversed; the bottom has
        // -I, white, +Q and black.
        assert_eq!(px(&out, w, 50, 20), [191, 191, 191, 255]);
        assert_eq!(px(&out, w, 150, 20), [191, 191, 0, 255]);
        assert_eq!(px(&out, w, 50, 85), [0, 0, 191, 255]);
        assert_eq!(px(&out, w, 650, 85), [191, 191, 191, 255]);
        assert_eq!(px(&out, w, 50, 110), [0, 33, 76, 255]);
        assert_eq!(px(&out, w, 200, 110), [255, 255, 255, 255]);
        assert_eq!(px(&out, w, 350, 110), [50, 0, 106, 255]);
        // The PLUGE: black, then 4 % and 8 % above it, then black again.
        assert_eq!(px(&out, w, 520, 110), [0, 0, 0, 255]);
        assert_eq!(px(&out, w, 550, 110), [10, 10, 10, 255]);
        assert_eq!(px(&out, w, 590, 110), [20, 20, 20, 255]);
        assert_eq!(px(&out, w, 690, 110), [0, 0, 0, 255]);
    }

    #[test]
    fn the_tenfold_grey_has_ten_equal_steps_from_black_to_white() {
        let w = 1000;
        let out = render(GeneratorKind::TenfoldGrey, (w, 4), 0);
        assert_eq!(px(&out, w, 10, 1)[0], 0);
        assert_eq!(px(&out, w, w - 10, 1)[0], 255);
        let levels: std::collections::BTreeSet<u8> = (0..w).map(|x| px(&out, w, x, 1)[0]).collect();
        assert_eq!(levels.len(), 10);
        assert_eq!(px(&out, w, 450, 1)[0], byte(4.0 / 9.0));
    }

    #[test]
    fn the_100mv_steps_are_eight_equal_steps() {
        let w = 800;
        let out = render(GeneratorKind::Steps100mV, (w, 4), 0);
        assert_eq!(px(&out, w, 10, 1)[0], 0);
        assert_eq!(px(&out, w, w - 10, 1)[0], 255);
        let third = px(&out, w, 3 * 100 + 50, 1)[0];
        assert_eq!(third, byte(3.0 / 7.0));
    }

    #[test]
    fn the_hdr_bars_match_the_recommendation() {
        let (w, h) = (1920, 1080);
        let hlg = render(GeneratorKind::Bt2111HlgNarrow, (w, h), 0);
        // The top strip's first bar is 100 % white, the side column is 40 % grey (code 414).
        assert_eq!(px(&hlg, w, 300, 20), [255, 255, 255, 255]);
        let side = px(&hlg, w, 100, 300);
        assert_eq!(side[0], byte((414.0 - 64.0) / 876.0));
        let pq = render(GeneratorKind::Bt2111PqFull, (w, h), 0);
        assert_eq!(px(&pq, w, 100, 300)[0], byte(409.0 / 1023.0));
        // The ramp rises from left to right.
        let a = px(&pq, w, 900, 760)[0];
        let b = px(&pq, w, 1500, 760)[0];
        assert!(b > a);
    }

    #[test]
    fn the_ycbcr_ramp_has_three_bands() {
        let w = 90;
        let out = render(GeneratorKind::YcbcrRamp, (w, 30), 0);
        // Luma is grey; the colour difference bands are not.
        let y = px(&out, w, 60, 2);
        assert!(y[0] == y[1] && y[1] == y[2]);
        let cb = px(&out, w, 60, 15);
        assert!(cb[2] > cb[0]);
        let cr = px(&out, w, 60, 27);
        assert!(cr[0] > cr[2]);
    }

    #[test]
    fn noise_changes_every_frame_and_stays_the_same_within_one() {
        let a = render(GeneratorKind::Noise, (64, 36), 0);
        let again = render(GeneratorKind::Noise, (64, 36), 10_000);
        let next = render(GeneratorKind::Noise, (64, 36), 80_000);
        assert_eq!(a, again);
        assert_ne!(a, next);
        let color = render(GeneratorKind::ColorNoise, (64, 36), 0);
        assert!(color.chunks_exact(4).any(|p| p[0] != p[1]));
    }

    #[test]
    fn noise_gradient_moves_and_stays_between_its_colours() {
        let a = render(GeneratorKind::NoiseGradient, (80, 45), 0);
        let b = render(GeneratorKind::NoiseGradient, (80, 45), 2_000_000);
        assert_ne!(a, b);
        let c = GeneratorKind::NoiseGradient.default_colors();
        let (lo, hi) = (c[0][0].min(c[1][0]), c[0][0].max(c[1][0]));
        assert!(a.chunks_exact(4).all(|p| p[0] >= lo && p[0] <= hi));
    }

    #[test]
    fn the_grid_has_lines_and_background() {
        let (w, h) = (1920, 1080);
        let out = render(GeneratorKind::Grid, (w, h), 0);
        assert_eq!(px(&out, w, 1, 540)[0], 255); // the heavy line at the edge
        assert_eq!(px(&out, w, 60, 60), [0, 0, 0, 255]); // inside a cell
        assert_eq!(px(&out, w, 120, 60)[0], 255); // the next line
    }

    #[test]
    fn the_window_is_colour_inside_and_background_outside() {
        for k in [GeneratorKind::WindowRectangle, GeneratorKind::WindowEllipse] {
            let (w, h) = (200, 100);
            let out = render(k, (w, h), 0);
            assert_eq!(px(&out, w, 100, 50), [255, 255, 255, 255], "{k:?}");
            assert_eq!(px(&out, w, 2, 2), [0, 0, 0, 255], "{k:?}");
        }
    }

    #[test]
    fn the_countdown_sweeps_and_shows_a_number() {
        let (w, h) = (320, 180);
        let start = render(GeneratorKind::Countdown, (w, h), 0);
        let half = render(GeneratorKind::Countdown, (w, h), 500_000);
        let sweep = |o: &[u8]| {
            o.chunks_exact(4)
                .filter(|p| p[..3] == GeneratorKind::Countdown.default_colors()[1])
                .count()
        };
        assert!(sweep(&half) > sweep(&start));
        // Next second, a different number: the pictures differ in the middle.
        let next = render(GeneratorKind::Countdown, (w, h), 1_000_000);
        assert_ne!(start, next);
    }

    #[test]
    fn a_time_that_is_a_hair_under_a_frame_is_that_frame() {
        for fps in [24u64, 25, 30, 60] {
            for frame in 0..500u64 {
                // The time the compositor gives frame `frame`, cut to whole microseconds.
                let us = (frame as u128 * 1_000_000 / u128::from(fps)) as i64;
                assert_eq!(frame_of(us, fps), frame, "frame {frame} at {fps}");
            }
        }
        // 29.97 frames a second counts in 30s and still lands on the frame.
        for frame in 0..500u64 {
            let us = (frame as u128 * 1_000_000 * 1001 / 30_000) as i64;
            assert_eq!(frame_of(us, 30), frame);
        }
    }

    #[test]
    fn the_timecode_is_burnt_in_over_nothing() {
        let (w, h) = (320, 180);
        let out = render(GeneratorKind::TimecodeBurnIn, (w, h), 3_000_000);
        assert_eq!(px(&out, w, 2, 2), [0, 0, 0, 0]);
        assert!(out.chunks_exact(4).any(|p| p[3] > 0));
        assert_eq!(timecode(25 * 3661 + 7, 25), "01:01:01:07");
    }
}
