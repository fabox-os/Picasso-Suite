//! Explicit color-space conversion for bounded, full-range SDR RGB. This is not a
//! project-wide color-management system: the caller chooses what its input samples
//! represent and how the output is encoded. The desktop render boundary remains RGBA8.
//!
//! Primaries and white points: CIE 1931 xy, all D65 (0.3127, 0.3290).
//! The normalized primary matrices are derived from chromaticities rather than from
//! rounded luma coefficients. Reference values are independently checked against W3C
//! CSS Color 4, "Sample code for color conversions" (sRGB, Display P3 and D65 Rec.2020).
//! <https://www.w3.org/TR/css-color-4/#color-conversion-code>
//!
//! Transfer definitions: sRGB IEC 61966-2-1; BT.709-6 source OETF;
//! BT.2020's smooth theoretical OETF (alpha/beta given in ITU-T F.780.6 table 2);
//! and BT.1886's ideal zero-black, unit-white 2.4-power display EOTF. These last two
//! types are not interchangeable. An OETF is a mathematical encoding, not an OOTF
//! or a camera look. No legal-range conversion, HDR tone mapping or metadata tagging
//! is performed here. Input/output samples are normalized 0..1.

use serde::{Deserialize, Serialize};

type Matrix = [[f64; 3]; 3];
const IDENTITY: Matrix = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

/// RGB primaries only; transfer is chosen separately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RgbPrimaries {
    #[default]
    Rec709,
    DisplayP3,
    Rec2020,
}
impl RgbPrimaries {
    pub const ALL: [Self; 3] = [Self::Rec709, Self::DisplayP3, Self::Rec2020];
    pub fn label(self) -> &'static str {
        match self {
            Self::Rec709 => "Rec.709 / sRGB (D65)",
            Self::DisplayP3 => "Display P3 primaries (D65)",
            Self::Rec2020 => "Rec.2020 primaries (D65)",
        }
    }

    fn chromaticities(self) -> [[f64; 2]; 3] {
        match self {
            Self::Rec709 => [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]],
            Self::DisplayP3 => [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]],
            Self::Rec2020 => [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]],
        }
    }

    /// RGB linear-light to CIE XYZ, D65 with Y white exactly 1. Scale each unit-Y
    /// primary so that linear white maps to the normalized D65 reference white.
    fn to_xyz(self) -> Matrix {
        let p = self.chromaticities();
        let m = [
            p.map(|[x, y]| x / y),
            [1.0; 3],
            p.map(|[x, y]| (1.0 - x - y) / y),
        ];
        let white = [0.3127 / 0.3290, 1., (1. - 0.3127 - 0.3290) / 0.3290];
        let scale = mul_vec(inv(m), white);
        std::array::from_fn(|r| std::array::from_fn(|c| m[r][c] * scale[c]))
    }
}

/// Normalized transfer function. Encode is linear-light to signal; decode is the inverse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferCurve {
    Linear,
    #[default]
    Srgb,
    Rec709Oetf,
    Rec2020Oetf,
    Gamma24,
}

impl TransferCurve {
    pub const ALL: [Self; 5] = [
        Self::Linear,
        Self::Srgb,
        Self::Rec709Oetf,
        Self::Rec2020Oetf,
        Self::Gamma24,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear light",
            Self::Srgb => "sRGB",
            Self::Rec709Oetf => "Rec.709 OETF (source)",
            Self::Rec2020Oetf => "Rec.2020 OETF (source)",
            Self::Gamma24 => "Gamma 2.4 (ideal display)",
        }
    }

    /// Convert a bounded encoded sample into linear light.
    pub fn decode(self, value: f64) -> f64 {
        let v = bounded(value);
        match self {
            Self::Linear => v,
            Self::Srgb => {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            }
            Self::Rec709Oetf => oetf_decode(v, 1.099, 0.018),
            Self::Rec2020Oetf => oetf_decode(v, BT2020_ALPHA, BT2020_BETA),
            Self::Gamma24 => v.powf(2.4),
        }
    }

    /// Convert a bounded linear-light sample into the selected code value.
    pub fn encode(self, value: f64) -> f64 {
        let v = bounded(value);
        match self {
            Self::Linear => v,
            Self::Srgb => {
                if v <= 0.0031308 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1.0 / 2.4) - 0.055
                }
            }
            Self::Rec709Oetf => oetf_encode(v, 1.099, 0.018),
            Self::Rec2020Oetf => oetf_encode(v, BT2020_ALPHA, BT2020_BETA),
            Self::Gamma24 => v.powf(1.0 / 2.4),
        }
    }
}

const BT2020_ALPHA: f64 = 1.099_296_826_809_44;
const BT2020_BETA: f64 = 0.018_053_968_510_807;

fn oetf_encode(v: f64, alpha: f64, beta: f64) -> f64 {
    if v < beta {
        4.5 * v
    } else {
        alpha * v.powf(0.45) - (alpha - 1.)
    }
}

fn oetf_decode(v: f64, alpha: f64, beta: f64) -> f64 {
    if v < 4.5 * beta {
        v / 4.5
    } else {
        // BT.709 rounds alpha/beta, creating a tiny upward discontinuity at beta.
        // Signals in that mathematical gap have no exact inverse; map to beta rather
        // than introducing a backwards jump. For smooth BT.2020 this max is inert.
        (((v + alpha - 1.) / alpha).powf(1. / 0.45)).max(beta)
    }
}

fn bounded(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0., 1.)
    } else {
        0.
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamutMapping {
    /// Clip individual linear RGB channels at the destination gamut boundary.
    #[default]
    Clip,
    /// Desaturate only out-of-gamut pixels toward the D65 RGB neutral
    /// with the same destination luminance. Not a perceptual/ACES gamut renderer.
    Compress,
}
impl GamutMapping {
    pub const ALL: [Self; 2] = [Self::Clip, Self::Compress];
    pub fn label(self) -> &'static str {
        match self {
            Self::Clip => "Clip channels",
            Self::Compress => "Preserve luminance / compress chroma",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorSpaceTransform {
    pub enabled: bool,
    pub input_primaries: RgbPrimaries,
    pub input_transfer: TransferCurve,
    pub output_primaries: RgbPrimaries,
    pub output_transfer: TransferCurve,
    pub gamut_mapping: GamutMapping,
}
impl ColorSpaceTransform {
    pub fn is_identity(self) -> bool {
        !self.enabled
            || (self.input_primaries == self.output_primaries
                && self.input_transfer == self.output_transfer)
    }

    /// Whether this is the untouched, serializable legacy default. A disabled configured
    /// transform is still persisted so toggling it back on recovers the settings.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Precompute a single RGB-to-RGB matrix for an entire frame or pixel sequence.
    pub fn prepare(self) -> PreparedColorTransform {
        let destination = self.output_primaries.to_xyz();
        let matrix = if self.input_primaries == self.output_primaries {
            IDENTITY
        } else {
            mul_mat(inv(destination), self.input_primaries.to_xyz())
        };
        PreparedColorTransform {
            active: !self.is_identity(),
            matrix,
            input: self.input_transfer,
            output: self.output_transfer,
            mapping: self.gamut_mapping,
            luminance: destination[1],
        }
    }

    pub fn transform(self, rgb: [f32; 3]) -> [f32; 3] {
        self.prepare().transform(rgb)
    }
}

/// Immutable transform prepared once, with f64 matrices and transfer arithmetic.
#[derive(Clone, Copy, Debug)]
pub struct PreparedColorTransform {
    active: bool,
    matrix: Matrix,
    input: TransferCurve,
    output: TransferCurve,
    mapping: GamutMapping,
    luminance: [f64; 3],
}
impl PreparedColorTransform {
    pub fn transform(&self, rgb: [f32; 3]) -> [f32; 3] {
        let rgb = rgb.map(|v| bounded(f64::from(v)));
        if !self.active {
            return rgb.map(|v| v as f32);
        }
        let linear = rgb.map(|v| self.input.decode(v));
        // Preserve negative/above-white destination intermediates through matrix conversion;
        // clipping or intentional gamut compression happens only now, before encoding.
        let converted = mul_vec(self.matrix, linear);
        let mapped = match self.mapping {
            GamutMapping::Clip => converted.map(bounded),
            GamutMapping::Compress => compress(converted, self.luminance),
        };
        mapped.map(|v| bounded(self.output.encode(v)) as f32)
    }
}

fn compress(rgb: [f64; 3], luminance: [f64; 3]) -> [f64; 3] {
    if rgb.iter().all(|v| (0. ..=1.).contains(v)) {
        return rgb;
    }
    let y = bounded(dot(rgb, luminance));
    let delta = rgb.map(|v| v - y);
    let mut scale = 1.0f64;
    for d in delta {
        if d > 0. {
            scale = scale.min((1. - y) / d);
        }
        if d < 0. {
            scale = scale.min(-y / d);
        }
    }
    delta.map(|d| bounded(y + scale.clamp(0., 1.) * d))
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
fn mul_vec(a: Matrix, b: [f64; 3]) -> [f64; 3] {
    a.map(|row| dot(row, b))
}
fn mul_mat(a: Matrix, b: Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| dot(a[r], [b[0][c], b[1][c], b[2][c]])))
}

/// Inversion is only used for the three fixed, nondegenerate sets of primaries above.
fn inv(m: Matrix) -> Matrix {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let adj = [
        [e * i - f * h, c * h - b * i, b * f - c * e],
        [f * g - d * i, a * i - c * g, c * d - a * f],
        [d * h - e * g, b * g - a * h, a * e - b * d],
    ];
    let det = a * adj[0][0] + b * adj[1][0] + c * adj[2][0];
    adj.map(|r| r.map(|v| v / det))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn near(a: f64, b: f64, e: f64) {
        assert!((a - b).abs() <= e, "actual {a:.12}, expected {b:.12}");
    }
    fn near_rgb(a: [f32; 3], b: [f32; 3], e: f32) {
        for (a, b) in a.into_iter().zip(b) {
            near(f64::from(a), f64::from(b), f64::from(e));
        }
    }

    fn conversion(
        from: RgbPrimaries,
        to: RgbPrimaries,
        transfer: TransferCurve,
    ) -> ColorSpaceTransform {
        ColorSpaceTransform {
            enabled: true,
            input_primaries: from,
            output_primaries: to,
            input_transfer: transfer,
            output_transfer: transfer,
            ..Default::default()
        }
    }

    #[test]
    fn published_transfer_vectors_and_distinct_source_display_curves() {
        near(TransferCurve::Srgb.decode(0.5), 0.21404114048223255, 1e-12);
        near(
            TransferCurve::Srgb.decode(0.04045),
            0.0031308049535603713,
            1e-12,
        );
        near(TransferCurve::Srgb.encode(0.0031308), 0.040449936, 1e-12);
        near(
            TransferCurve::Rec709Oetf.decode(0.5),
            0.25958940050628576,
            1e-12,
        );
        near(TransferCurve::Rec709Oetf.encode(0.01), 0.045, 1e-12);
        near(
            TransferCurve::Gamma24.decode(0.5),
            0.18946457081379978,
            1e-12,
        );
        near(
            TransferCurve::Rec2020Oetf.encode(BT2020_BETA),
            4.5 * BT2020_BETA,
            1e-12,
        );
        for curve in TransferCurve::ALL {
            for i in 0..=1000 {
                let v = f64::from(i) / 1000.;
                near(curve.decode(curve.encode(v)), v, 3e-7);
                if i > 0 {
                    assert!(curve.encode(v) >= curve.encode(v - 0.001) - 1e-10);
                    assert!(curve.decode(v) >= curve.decode(v - 0.001) - 1e-10);
                }
            }
            near(curve.decode(0.), 0., 1e-12);
            near(curve.encode(1.), 1., 1e-12);
        }
        near(TransferCurve::Rec709Oetf.decode(0.0811), 0.018, 1e-9);
    }

    #[test]
    fn primary_conversion_matches_independent_w3c_reference_vectors() {
        let srgb_to_p3 = conversion(
            RgbPrimaries::Rec709,
            RgbPrimaries::DisplayP3,
            TransferCurve::Linear,
        );
        near_rgb(
            srgb_to_p3.transform([1., 0., 0.]),
            [0.82246196, 0.0331942, 0.01708263],
            2e-7,
        );
        near_rgb(
            srgb_to_p3.transform([0., 1., 0.]),
            [0.17753803, 0.9668058, 0.07239744],
            2e-7,
        );
        near_rgb(
            srgb_to_p3.transform([0., 0., 1.]),
            [0., 0., 0.91051993],
            2e-7,
        );
        let srgb_to_2020 = conversion(
            RgbPrimaries::Rec709,
            RgbPrimaries::Rec2020,
            TransferCurve::Linear,
        );
        near_rgb(
            srgb_to_2020.transform([1., 0., 0.]),
            [0.6274039, 0.06909729, 0.01639144],
            2e-7,
        );
        near_rgb(
            srgb_to_2020.transform([0., 1., 0.]),
            [0.32928303, 0.9195404, 0.08801331],
            2e-7,
        );
        near_rgb(
            srgb_to_2020.transform([0., 0., 1.]),
            [0.043313064, 0.011362315, 0.89559525],
            2e-7,
        );
        for gamut in RgbPrimaries::ALL {
            let xyz = mul_vec(gamut.to_xyz(), [1.; 3]);
            near(xyz[0], 0.9504559270516716, 1e-12);
            near(xyz[1], 1., 1e-12);
            near(xyz[2], 1.0890577507598784, 1e-12);
        }
    }

    #[test]
    fn round_trip_in_gamut_and_cross_transfer_is_precise() {
        for wide in [RgbPrimaries::DisplayP3, RgbPrimaries::Rec2020] {
            for transfer in TransferCurve::ALL {
                let a = ColorSpaceTransform {
                    input_transfer: TransferCurve::Srgb,
                    output_transfer: transfer,
                    ..conversion(RgbPrimaries::Rec709, wide, transfer)
                };
                let b = ColorSpaceTransform {
                    input_transfer: transfer,
                    output_transfer: TransferCurve::Srgb,
                    ..conversion(wide, RgbPrimaries::Rec709, transfer)
                };
                let (a, b) = (a.prepare(), b.prepare());
                for rgb in [
                    [0.01, 0.4, 0.7],
                    [0.61, 0.33, 0.13],
                    [0., 0., 0.],
                    [1., 1., 1.],
                    [0.4; 3],
                ] {
                    near_rgb(b.transform(a.transform(rgb)), rgb, 2e-6);
                }
            }
        }
        let linear = ColorSpaceTransform {
            enabled: true,
            input_transfer: TransferCurve::Srgb,
            output_transfer: TransferCurve::Linear,
            ..Default::default()
        };
        near_rgb(linear.transform([0.5; 3]), [0.21404114; 3], 1e-7);
    }

    #[test]
    fn compression_has_bounded_channels_and_preserves_luminance() {
        let src = RgbPrimaries::Rec2020;
        let dst = RgbPrimaries::Rec709;
        let clip = conversion(src, dst, TransferCurve::Linear);
        let compress = ColorSpaceTransform {
            gamut_mapping: GamutMapping::Compress,
            ..clip
        };
        let m = mul_mat(inv(dst.to_xyz()), src.to_xyz());
        for v in [[0., 1., 0.], [1., 0., 0.], [0., 0., 1.], [1., 0., 1.]] {
            let expected = dot(mul_vec(m, v.map(f64::from)), dst.to_xyz()[1]);
            let result = compress.transform(v);
            assert!(result.iter().all(|v| (0. ..=1.).contains(v)));
            near(dot(result.map(f64::from), dst.to_xyz()[1]), expected, 2e-7);
            assert_ne!(result, clip.transform(v));
        }
        near_rgb(compress.transform([0.4; 3]), [0.4; 3], 2e-7);
    }

    #[test]
    fn defaults_bypass_and_configured_disabled_settings_survive() {
        let default = ColorSpaceTransform::default();
        assert!(default.is_default() && default.is_identity());
        assert_eq!(default.transform([0.1, 0.5, 0.9]), [0.1, 0.5, 0.9]);
        let configured = ColorSpaceTransform {
            input_transfer: TransferCurve::Gamma24,
            output_primaries: RgbPrimaries::Rec2020,
            ..default
        };
        assert!(!configured.is_default() && configured.is_identity());
        assert_eq!(configured.transform([0.1, 0.5, 0.9]), [0.1, 0.5, 0.9]);
        let json = serde_json::to_string(&configured).unwrap();
        assert_eq!(
            serde_json::from_str::<ColorSpaceTransform>(&json).unwrap(),
            configured
        );
        assert_eq!(
            serde_json::from_str::<ColorSpaceTransform>("{}").unwrap(),
            default
        );
        let active = ColorSpaceTransform {
            enabled: true,
            ..configured
        };
        assert!(active
            .transform([f32::NAN, f32::INFINITY, -1.])
            .iter()
            .all(|v| v.is_finite() && (0. ..=1.).contains(v)));
    }
}
