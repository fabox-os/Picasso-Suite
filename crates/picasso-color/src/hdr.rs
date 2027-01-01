//! Showing HDR (HLG / PQ) and wide-gamut BT.2020 video on the SDR BT.709 timeline.
//!
//! Phones record "HDR video" as HLG or PQ with BT.2020 primaries; shown as if it were BT.709 the
//! picture looks flat and grey. [`map_to_sdr`] converts one value and [`map_rgba8_to_sdr`] a whole
//! frame (with lookup tables):
//!
//! 1. linearise: HLG inverse OETF and the BT.2100 OOTF (system gamma 1.2, 1000 cd/m²); PQ EOTF;
//!    wide gamut: gamma 2.4;
//! 2. scale so that HDR reference white (203 cd/m², BT.2408) is 1.0;
//! 3. BT.2020 to BT.709 primaries (linear light, negative values clipped);
//! 4. tone map (HLG / PQ): linear below 0.8, highlights rolled off smoothly towards 1.0;
//! 5. encode with the BT.1886 display gamma (1 / 2.4), as SDR video is shown.

use std::sync::OnceLock;

/// How a frame's colours are mapped to the SDR BT.709 working space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HdrMapping {
    /// SDR BT.709 / BT.601 (or untagged): shown as it is.
    None,
    /// BT.2100 HLG with BT.2020 primaries (phones' "HDR video").
    Hlg,
    /// BT.2100 PQ (HDR10) with BT.2020 primaries.
    Pq,
    /// SDR transfer with BT.2020 primaries: the gamut conversion only.
    WideGamut,
}

const HLG_A: f64 = 0.178_832_77;
const HLG_B: f64 = 0.284_668_92;
const HLG_C: f64 = 0.559_910_73;
const PQ_M1: f64 = 0.159_301_757_812_5;
const PQ_M2: f64 = 78.843_75;
const PQ_C1: f64 = 0.835_937_5;
const PQ_C2: f64 = 18.851_562_5;
const PQ_C3: f64 = 18.687_5;
/// HDR reference white (BT.2408), cd/m².
const REFERENCE_WHITE_NITS: f64 = 203.0;
const HLG_SYSTEM_GAMMA: f64 = 1.2;
/// Linear-light values up to this level are kept; above it highlights are compressed.
const KNEE: f64 = 0.8;
const DISPLAY_GAMMA: f64 = 2.4;
/// BT.2020 to BT.709 primaries in linear light (row-major).
const BT2020_TO_709: [[f64; 3]; 3] = [
    [1.660_491_0, -0.587_641_1, -0.072_849_9],
    [-0.124_550_5, 1.132_899_9, -0.008_349_4],
    [-0.018_150_8, -0.100_578_9, 1.118_729_7],
];
/// BT.2020 luminance weights (the HLG OOTF works on scene luminance).
const LUMA: [f64; 3] = [0.2627, 0.6780, 0.0593];

fn hlg_inverse_oetf(e: f64) -> f64 {
    let e = e.clamp(0.0, 1.0);
    if e <= 0.5 {
        e * e / 3.0
    } else {
        (((e - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

fn pq_eotf_nits(e: f64) -> f64 {
    let p = e.clamp(0.0, 1.0).powf(1.0 / PQ_M2);
    10000.0 * ((p - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * p)).powf(1.0 / PQ_M1)
}

/// Linear display light of the HLG OOTF at reference white (75 % signal).
fn hlg_reference_white() -> f64 {
    hlg_inverse_oetf(0.75).powf(HLG_SYSTEM_GAMMA)
}

fn tone_map(x: f64) -> f64 {
    if x <= KNEE {
        return x;
    }
    let t = (x - KNEE) / (1.0 - KNEE);
    KNEE + (1.0 - KNEE) * t / (1.0 + t)
}

fn encode(linear: f64) -> f64 {
    linear.clamp(0.0, 1.0).powf(1.0 / DISPLAY_GAMMA)
}

/// Step 1 and 2 for one channel (HLG: scene light only; the OOTF needs all three channels).
fn linearise(e: f64, mapping: HdrMapping) -> f64 {
    match mapping {
        HdrMapping::Hlg => hlg_inverse_oetf(e),
        HdrMapping::Pq => pq_eotf_nits(e) / REFERENCE_WHITE_NITS,
        HdrMapping::WideGamut => e.clamp(0.0, 1.0).powf(DISPLAY_GAMMA),
        HdrMapping::None => e,
    }
}

/// HLG OOTF gain for scene luminance `ys`, normalised to reference white = 1.0.
fn hlg_gain(ys: f64) -> f64 {
    if ys > 0.0 {
        ys.powf(HLG_SYSTEM_GAMMA - 1.0) / hlg_reference_white()
    } else {
        0.0
    }
}

/// Maps one non-linear R'G'B' value (0..1, BT.2020 signal) to display-referred BT.709 R'G'B'
/// (0..1). The reference for [`map_rgba8_to_sdr`].
pub fn map_to_sdr(rgb: [f32; 3], mapping: HdrMapping) -> [f32; 3] {
    if mapping == HdrMapping::None {
        return rgb;
    }
    let mut lin = rgb.map(|v| linearise(f64::from(v), mapping));
    if mapping == HdrMapping::Hlg {
        let gain = hlg_gain(LUMA[0] * lin[0] + LUMA[1] * lin[1] + LUMA[2] * lin[2]);
        for v in &mut lin {
            *v *= gain;
        }
    }
    let mut out = [0.0f32; 3];
    for (row, o) in BT2020_TO_709.iter().zip(&mut out) {
        let v = (row[0] * lin[0] + row[1] * lin[1] + row[2] * lin[2]).max(0.0);
        *o = encode(if mapping == HdrMapping::WideGamut {
            v
        } else {
            tone_map(v)
        }) as f32;
    }
    out
}

/// Native HDR mastering transfer. These describe real encoded HDR source signals, not tags
/// to attach to an ordinary SDR render.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HdrSignal {
    Pq,
    Hlg,
}
impl HdrSignal {
    pub fn ffmpeg_transfer(self) -> &'static str {
        match self {
            Self::Pq => "smpte2084",
            Self::Hlg => "arib-std-b67",
        }
    }
}

/// Native HDR mastering controls stored separately from SDR ColorGrade. Integer units make
/// project/Handoff validation exact: exposure/channel balance are hundredths of a stop, and
/// saturation is percent of BT.2020 linear-light chroma. PQ is display light; HLG is scene light.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HdrGrade {
    pub exposure: i16,
    pub balance: [i16; 3],
    pub saturation: u16,
}
impl Default for HdrGrade {
    fn default() -> Self {
        Self {
            exposure: 0,
            balance: [0; 3],
            saturation: 100,
        }
    }
}
impl HdrGrade {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }
    pub fn is_valid(&self) -> bool {
        (-400..=400).contains(&self.exposure)
            && self.balance.iter().all(|v| (-200..=200).contains(v))
            && self.saturation <= 200
    }
}

/// A prepared true HDR grade. No SDR tone mapping or gamma-domain saturation: decode into
/// source BT.2020 linear light, grade in that space and re-encode to the same transfer.
pub struct PreparedHdrGrade {
    signal: HdrSignal,
    grade: HdrGrade,
    gains: [f64; 3],
    saturation: f64,
    master_gain: f64,
    decode: Vec<f64>,
}
impl PreparedHdrGrade {
    pub fn new(signal: HdrSignal, grade: HdrGrade, master_exposure: i16) -> Option<Self> {
        if !grade.is_valid() || !(-400..=400).contains(&master_exposure) {
            return None;
        }
        let gains = grade
            .balance
            .map(|b| 2f64.powf(f64::from(grade.exposure + b) / 100.));
        let master_gain = 2f64.powf(f64::from(master_exposure) / 100.);
        let decode = (0..=65535)
            .map(|i| {
                let code = f64::from(i) / 65535.;
                match signal {
                    HdrSignal::Pq => pq_eotf_nits(code) / 10000.,
                    HdrSignal::Hlg => hlg_inverse_oetf(code),
                }
            })
            .collect();
        Some(Self {
            signal,
            grade,
            gains,
            saturation: f64::from(grade.saturation) / 100.,
            master_gain,
            decode,
        })
    }
    pub fn grade(&self) -> HdrGrade {
        self.grade
    }
    pub fn apply_rgba64le(&self, bytes: &mut [u8]) {
        if self.grade.is_identity() && self.master_gain == 1. {
            return;
        }
        for p in bytes.chunks_exact_mut(8) {
            let mut rgb = [0, 1, 2].map(|c| {
                let code = u16::from_le_bytes([p[c * 2], p[c * 2 + 1]]);
                self.decode[usize::from(code)] * self.gains[c]
            });
            let y = LUMA[0] * rgb[0] + LUMA[1] * rgb[1] + LUMA[2] * rgb[2];
            for c in 0..3 {
                // Out-of-gamut negatives and highlights above physical signal ceiling clip;
                // there is no hidden SDR compression or gamut/transfer substitution.
                rgb[c] = ((y + (rgb[c] - y) * self.saturation) * self.master_gain).clamp(0., 1.);
                let encoded = match self.signal {
                    HdrSignal::Pq => {
                        let lin = rgb[c].powf(PQ_M1);
                        ((PQ_C1 + PQ_C2 * lin) / (1. + PQ_C3 * lin)).powf(PQ_M2)
                    }
                    HdrSignal::Hlg if rgb[c] <= 1. / 12. => (3. * rgb[c]).sqrt(),
                    HdrSignal::Hlg => HLG_A * (12. * rgb[c] - HLG_B).ln() + HLG_C,
                };
                p[c * 2..c * 2 + 2].copy_from_slice(
                    &((encoded.clamp(0., 1.) * 65535.).round() as u16).to_le_bytes(),
                );
            }
        }
    }
}

/// Global HDR exposure applied directly to a high-depth signal. PQ gain is in absolute display
/// light (nits); HLG gain is in scene-linear light before the HLG OOTF. Zero is exact passthrough.
/// No intermediate SDR tone map, and highlights clip only at the physical encoded signal limit.
pub struct HdrExposure {
    table: Option<Vec<u16>>,
}
impl HdrExposure {
    pub fn new(signal: HdrSignal, hundredths: i16) -> Self {
        let stops = f64::from(hundredths.clamp(-400, 400)) / 100.0;
        let gain = 2f64.powf(stops);
        let table = (hundredths != 0).then(|| {
            (0..=65535)
                .map(|i| {
                    let x = f64::from(i) / 65535.0;
                    let result = match signal {
                        HdrSignal::Pq => {
                            let lin = (pq_eotf_nits(x) * gain / 10000.0)
                                .clamp(0.0, 1.0)
                                .powf(PQ_M1);
                            ((PQ_C1 + PQ_C2 * lin) / (1.0 + PQ_C3 * lin)).powf(PQ_M2)
                        }
                        HdrSignal::Hlg => {
                            let lin = (hlg_inverse_oetf(x) * gain).clamp(0.0, 1.0);
                            if lin <= 1.0 / 12.0 {
                                (3.0 * lin).sqrt()
                            } else {
                                HLG_A * (12.0 * lin - HLG_B).ln() + HLG_C
                            }
                        }
                    };
                    (result.clamp(0.0, 1.0) * 65535.0).round() as u16
                })
                .collect()
        });
        Self { table }
    }
    pub fn is_identity(&self) -> bool {
        self.table.is_none()
    }
    pub fn apply_rgba64le(&self, bytes: &mut [u8]) {
        let Some(table) = &self.table else {
            return;
        };
        for p in bytes.chunks_exact_mut(8) {
            for c in p[..6].chunks_exact_mut(2) {
                c.copy_from_slice(
                    &table[usize::from(u16::from_le_bytes([c[0], c[1]]))].to_le_bytes(),
                );
            }
        }
    }
}

/// Lookup tables of [`map_rgba8_to_sdr`] for one mapping.
struct Tables {
    decode: [f32; 256],
    /// HLG only: gain over scene luminance 0..1.
    gain: Vec<f32>,
    /// Tone map and encode; index = linear light * `ENCODE_STEPS`.
    out: Vec<u8>,
}

const GAIN_SIZE: usize = 4096;
const ENCODE_STEPS: usize = 1024;
/// Linear light above this clips (tone mapped it is about 1).
const ENCODE_MAX: usize = 16;

impl Tables {
    fn new(mapping: HdrMapping) -> Self {
        let mut decode = [0.0f32; 256];
        for (i, d) in decode.iter_mut().enumerate() {
            *d = linearise(i as f64 / 255.0, mapping) as f32;
        }
        let gain = if mapping == HdrMapping::Hlg {
            (0..=GAIN_SIZE)
                .map(|i| hlg_gain(i as f64 / GAIN_SIZE as f64) as f32)
                .collect()
        } else {
            Vec::new()
        };
        let tone_mapped = mapping != HdrMapping::WideGamut;
        let out = (0..=ENCODE_MAX * ENCODE_STEPS)
            .map(|i| {
                let x = i as f64 / ENCODE_STEPS as f64;
                (255.0 * encode(if tone_mapped { tone_map(x) } else { x })).round() as u8
            })
            .collect();
        Self { decode, gain, out }
    }

    fn encode_byte(&self, linear: f32) -> u8 {
        let scaled = linear.clamp(0.0, ENCODE_MAX as f32) * ENCODE_STEPS as f32;
        self.out
            .get((scaled + 0.5) as usize)
            .copied()
            .unwrap_or(255)
    }
}

fn tables_for(mapping: HdrMapping) -> Option<&'static Tables> {
    static HLG: OnceLock<Tables> = OnceLock::new();
    static PQ: OnceLock<Tables> = OnceLock::new();
    static WIDE: OnceLock<Tables> = OnceLock::new();
    match mapping {
        HdrMapping::None => None,
        HdrMapping::Hlg => Some(HLG.get_or_init(|| Tables::new(HdrMapping::Hlg))),
        HdrMapping::Pq => Some(PQ.get_or_init(|| Tables::new(HdrMapping::Pq))),
        HdrMapping::WideGamut => Some(WIDE.get_or_init(|| Tables::new(HdrMapping::WideGamut))),
    }
}

/// Maps every pixel of an RGBA8 picture to SDR BT.709 in place (alpha untouched). Nothing for
/// [`HdrMapping::None`].
pub fn map_rgba8_to_sdr(rgba: &mut [u8], mapping: HdrMapping) {
    let Some(t) = tables_for(mapping) else { return };
    let hlg = mapping == HdrMapping::Hlg;
    let m = BT2020_TO_709.map(|r| r.map(|v| v as f32));
    for px in rgba.chunks_exact_mut(4) {
        let mut r = t.decode[usize::from(px[0])];
        let mut g = t.decode[usize::from(px[1])];
        let mut b = t.decode[usize::from(px[2])];
        if hlg {
            let ys = (LUMA[0] as f32 * r + LUMA[1] as f32 * g + LUMA[2] as f32 * b).min(1.0);
            let gain = t
                .gain
                .get((ys * GAIN_SIZE as f32 + 0.5) as usize)
                .copied()
                .unwrap_or(1.0);
            r *= gain;
            g *= gain;
            b *= gain;
        }
        px[0] = t.encode_byte(m[0][0] * r + m[0][1] * g + m[0][2] * b);
        px[1] = t.encode_byte(m[1][0] * r + m[1][1] * g + m[1][2] * b);
        px[2] = t.encode_byte(m[2][0] * r + m[2][1] * g + m[2][2] * b);
    }
}

/// Converts little-endian RGBA64 (16 bits per component) to display-referred SDR RGBA8.
/// Unlike converting to RGBA8 first, this retains the original HDR signal until after
/// transfer, gamut and tone mapping. An alpha component is always simply normalized.
/// The square-root-indexed output table retains fine shadow resolution while avoiding
/// expensive transfer powers for every pixel of UHD video.
pub fn map_rgba64le_to_sdr(bytes: &[u8], mapping: HdrMapping, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(bytes.len() / 2);
    let read = |px: &[u8], i: usize| u16::from_le_bytes([px[i], px[i + 1]]);
    let byte = |v: u16| ((u32::from(v) * 255 + 32767) / 65535) as u8;
    let Some(t) = precise_tables_for(mapping) else {
        for px in bytes.chunks_exact(8) {
            out.extend([
                byte(read(px, 0)),
                byte(read(px, 2)),
                byte(read(px, 4)),
                byte(read(px, 6)),
            ]);
        }
        return;
    };
    let hlg = mapping == HdrMapping::Hlg;
    let matrix = BT2020_TO_709.map(|row| row.map(|v| v as f32));
    for px in bytes.chunks_exact(8) {
        let mut rgb = [0, 2, 4].map(|i| t.decode[usize::from(read(px, i))]);
        if hlg {
            let y = LUMA[0] as f32 * rgb[0] + LUMA[1] as f32 * rgb[1] + LUMA[2] as f32 * rgb[2];
            // OOTF gain = y^0.2. Use the same high-resolution table as the transfer.
            let scaled = y.clamp(0.0, 1.0).sqrt() * 65535.0;
            let i = scaled as usize;
            let gain = t.gain[i] + (t.gain[(i + 1).min(65535)] - t.gain[i]) * (scaled - i as f32);
            rgb = rgb.map(|v| v * gain);
        }
        let rgb = matrix.map(|row| {
            let linear = (row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]).max(0.0);
            // PQ reaches ~49x SDR reference white. The 64x table retains all legal code values.
            let scaled = (linear.min(64.0) / 64.0).sqrt() * 65535.0;
            let i = scaled as usize;
            let value =
                t.encode[i] + (t.encode[(i + 1).min(65535)] - t.encode[i]) * (scaled - i as f32);
            (value * 255.0).round() as u8
        });
        out.extend([rgb[0], rgb[1], rgb[2], byte(read(px, 6))]);
    }
}

struct PreciseTables {
    decode: Vec<f32>,
    gain: Vec<f32>,
    encode: Vec<f32>,
}

impl PreciseTables {
    fn new(mapping: HdrMapping) -> Self {
        let values = || (0..=65535).map(|i| f64::from(i) / 65535.0);
        Self {
            decode: values().map(|x| linearise(x, mapping) as f32).collect(),
            gain: if mapping == HdrMapping::Hlg {
                values().map(|x| hlg_gain(x * x) as f32).collect()
            } else {
                Vec::new()
            },
            encode: values()
                .map(|x| {
                    let lin = x * x * 64.0;
                    encode(if mapping == HdrMapping::WideGamut {
                        lin
                    } else {
                        tone_map(lin)
                    }) as f32
                })
                .collect(),
        }
    }
}

fn precise_tables_for(mapping: HdrMapping) -> Option<&'static PreciseTables> {
    static HLG: OnceLock<PreciseTables> = OnceLock::new();
    static PQ: OnceLock<PreciseTables> = OnceLock::new();
    static WIDE: OnceLock<PreciseTables> = OnceLock::new();
    match mapping {
        HdrMapping::None => None,
        HdrMapping::Hlg => Some(HLG.get_or_init(|| PreciseTables::new(mapping))),
        HdrMapping::Pq => Some(PQ.get_or_init(|| PreciseTables::new(mapping))),
        HdrMapping::WideGamut => Some(WIDE.get_or_init(|| PreciseTables::new(mapping))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_grade_combines_master_exposure_in_linear_light_and_preserves_alpha() {
        let input = [32000_u16, 32000, 32000, 12345];
        for signal in [HdrSignal::Pq, HdrSignal::Hlg] {
            let bytes = || {
                input
                    .into_iter()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>()
            };
            let mut identity = bytes();
            PreparedHdrGrade::new(signal, HdrGrade::default(), 0)
                .unwrap()
                .apply_rgba64le(&mut identity);
            assert_eq!(identity, bytes());
            let mut combined = bytes();
            let grade = HdrGrade {
                exposure: 25,
                saturation: 0,
                ..Default::default()
            };
            PreparedHdrGrade::new(signal, grade, 75)
                .unwrap()
                .apply_rgba64le(&mut combined);
            let mut expected = bytes();
            HdrExposure::new(signal, 100).apply_rgba64le(&mut expected);
            assert_eq!(combined, expected);
            assert_eq!(&combined[6..8], &12345_u16.to_le_bytes());
            assert!(PreparedHdrGrade::new(
                signal,
                HdrGrade {
                    balance: [201, 0, 0],
                    ..grade
                },
                0
            )
            .is_none());
        }
    }

    #[test]
    fn precise_hdr_maps_full_signal_and_preserves_alpha() {
        let mut bytes = Vec::new();
        for i in 0..=1023u16 {
            let value = ((u32::from(i) * 65535 + 511) / 1023) as u16;
            for v in [value, value, value, 0x8040] {
                bytes.extend(v.to_le_bytes());
            }
        }
        for mapping in [
            HdrMapping::Hlg,
            HdrMapping::Pq,
            HdrMapping::WideGamut,
            HdrMapping::None,
        ] {
            let mut out = Vec::new();
            map_rgba64le_to_sdr(&bytes, mapping, &mut out);
            let mut previous = 0;
            for (i, px) in out.chunks_exact(4).enumerate() {
                let expected = map_to_sdr([i as f32 / 1023.0; 3], mapping);
                assert!(px[0] >= previous, "{mapping:?} {i}");
                assert!(
                    (f32::from(px[0]) - expected[0] * 255.0).abs() <= 0.6,
                    "{mapping:?} {i}: {px:?} {expected:?}"
                );
                assert_eq!(px[3], 128);
                previous = px[0];
            }
        }
        let mut old = Vec::new();
        map_rgba64le_to_sdr(&bytes, HdrMapping::None, &mut old);
        map_rgba8_to_sdr(&mut old, HdrMapping::Hlg);
        let mut precise = Vec::new();
        map_rgba64le_to_sdr(&bytes, HdrMapping::Hlg, &mut precise);
        assert_ne!(old, precise);
    }

    #[test]
    fn none_leaves_the_picture_alone() {
        let mut px = [10u8, 20, 30, 40];
        map_rgba8_to_sdr(&mut px, HdrMapping::None);
        assert_eq!(px, [10, 20, 30, 40]);
        assert_eq!(
            map_to_sdr([0.2, 0.4, 0.6], HdrMapping::None),
            [0.2, 0.4, 0.6]
        );
    }

    #[test]
    fn black_stays_black_and_white_stays_white() {
        for mapping in [HdrMapping::Hlg, HdrMapping::Pq, HdrMapping::WideGamut] {
            let black = map_to_sdr([0.0; 3], mapping);
            assert!(black.iter().all(|&v| v < 0.01), "{mapping:?} {black:?}");
            let white = map_to_sdr([1.0; 3], mapping);
            assert!(
                white.iter().all(|&v| v > 0.95 && v <= 1.0),
                "{mapping:?} {white:?}"
            );
        }
    }

    #[test]
    fn grey_stays_grey_and_is_monotonic() {
        for mapping in [HdrMapping::Hlg, HdrMapping::Pq, HdrMapping::WideGamut] {
            let mut last = -1.0;
            for i in 0..=20 {
                let v = i as f32 / 20.0;
                let out = map_to_sdr([v; 3], mapping);
                assert!((out[0] - out[1]).abs() < 0.002 && (out[1] - out[2]).abs() < 0.002);
                assert!(out[0] >= last - 1e-6, "{mapping:?} not monotonic at {v}");
                last = out[0];
            }
        }
    }

    #[test]
    fn hlg_reference_white_lands_near_sdr_white() {
        // 75 % HLG signal is reference white (203 cd/m²).
        let out = map_to_sdr([0.75; 3], HdrMapping::Hlg);
        assert!(out[0] > 0.9, "{out:?}");
    }

    #[test]
    fn tables_match_the_reference() {
        for mapping in [HdrMapping::Hlg, HdrMapping::Pq, HdrMapping::WideGamut] {
            for &(r, g, b) in &[
                (200u8, 120u8, 60u8),
                (30, 30, 30),
                (255, 255, 255),
                (90, 200, 140),
            ] {
                let mut px = [r, g, b, 77];
                map_rgba8_to_sdr(&mut px, mapping);
                let want = map_to_sdr(
                    [
                        f32::from(r) / 255.0,
                        f32::from(g) / 255.0,
                        f32::from(b) / 255.0,
                    ],
                    mapping,
                );
                for c in 0..3 {
                    let diff = (f32::from(px[c]) - want[c] * 255.0).abs();
                    assert!(
                        diff <= 2.0,
                        "{mapping:?} ({r},{g},{b}) channel {c}: {} vs {}",
                        px[c],
                        want[c] * 255.0
                    );
                }
                assert_eq!(px[3], 77);
            }
        }
    }

    #[test]
    fn a_pixel_buffer_with_a_stray_byte_is_safe() {
        let mut px = [1u8, 2, 3, 4, 5];
        map_rgba8_to_sdr(&mut px, HdrMapping::Hlg);
    }
}
