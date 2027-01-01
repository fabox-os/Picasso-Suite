//! Independent node-level grading tools. The working signal is SDR display-referred BT.709
//! after source colour conversion. Log wheels operate in a bounded logarithmic representation
//! of display-linear light, and tonal wheels use log-luminance exposure zones. Neither changes
//! the project output transfer function or claims native HDR mastering.
use crate::LUMA;
use serde::{Deserialize, Serialize};

fn finite(v: f32, default: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        default
    }
}
fn luma(rgb: [f32; 3]) -> f32 {
    rgb[0] * LUMA[0] + rgb[1] * LUMA[1] + rgb[2] * LUMA[2]
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(0.00001)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
const GAMMA: f32 = 2.4;
/// Approximate BT.1886 display-linear luminance, encoded in a bounded logarithmic coordinate.
/// Black is 0, SDR reference white is 1. This is not a camera log transfer function.
pub fn log_luminance(rgb: [f32; 3]) -> f32 {
    let linear = rgb.map(|x| x.clamp(0., 1.).powf(GAMMA));
    (1. + 15. * luma(linear)).log2() * 0.25
}
fn log_encode(x: f32) -> f32 {
    (1. + 15. * x.clamp(0., 1.).powf(GAMMA)).log2() * 0.25
}
fn log_decode(x: f32) -> f32 {
    ((2f32.powf(x.clamp(0., 1.) * 4.) - 1.) / 15.)
        .max(0.)
        .powf(1. / GAMMA)
}

/// Scale the chroma vector toward neutral grey only as much as necessary to stay in [0,1].
/// The target display luma is retained, instead of clipping each channel independently.
pub fn gamut_compress(rgb: [f32; 3], target_luma: f32) -> [f32; 3] {
    let original_luma = luma(rgb);
    let y = target_luma.clamp(0., 1.);
    let chroma = rgb.map(|v| v - original_luma);
    let mut scale = 1.0f32;
    for c in chroma {
        if c > 0.0 {
            scale = scale.min((1. - y) / c);
        } else if c < 0.0 {
            scale = scale.min(y / -c);
        }
    }
    chroma.map(|c| (y + c * scale).clamp(0., 1.))
}
fn saturate(rgb: [f32; 3], saturation: f32) -> [f32; 3] {
    if saturation == 1. {
        return rgb;
    }
    let y = luma(rgb);
    gamut_compress(rgb.map(|v| y + (v - y) * saturation), y)
}

/// Three local RGB log wheels; the values are stop-like offsets in a bounded log light domain.
/// Limits and softness are in normalized log luminance, not camera signal code values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogGrade {
    pub shadows: [f32; 3],
    pub midtones: [f32; 3],
    pub highlights: [f32; 3],
    pub low_range: f32,
    pub high_range: f32,
    pub softness: f32,
}
impl Default for LogGrade {
    fn default() -> Self {
        Self {
            shadows: [0.; 3],
            midtones: [0.; 3],
            highlights: [0.; 3],
            low_range: 0.33,
            high_range: 0.67,
            softness: 0.15,
        }
    }
}
impl LogGrade {
    pub fn is_identity(&self) -> bool {
        self.shadows == [0.; 3] && self.midtones == [0.; 3] && self.highlights == [0.; 3]
    }
    pub fn sanitized(mut self) -> Self {
        for v in self
            .shadows
            .iter_mut()
            .chain(&mut self.midtones)
            .chain(&mut self.highlights)
        {
            *v = finite(*v, 0., -2., 2.);
        }
        self.low_range = finite(self.low_range, 0.33, 0.01, 0.95);
        self.high_range = finite(self.high_range, 0.67, 0.05, 0.99);
        // Keep the ranges ordered; their soft edges may overlap but are normalized.
        if self.high_range - self.low_range < 0.04 {
            let mid = ((self.low_range + self.high_range) * 0.5).clamp(0.03, 0.97);
            self.low_range = mid - 0.02;
            self.high_range = mid + 0.02;
        }
        self.softness = finite(self.softness, 0.15, 0.001, 0.5);
        self
    }
    pub fn weights(&self, log_luma: f32) -> [f32; 3] {
        let shadow = 1.
            - smooth(
                self.low_range - self.softness,
                self.low_range + self.softness,
                log_luma,
            );
        let highlight = smooth(
            self.high_range - self.softness,
            self.high_range + self.softness,
            log_luma,
        );
        let middle = (1. - shadow - highlight).max(0.);
        let total = shadow + middle + highlight;
        [shadow / total, middle / total, highlight / total]
    }
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        if self.is_identity() {
            return rgb;
        }
        self.apply_active(rgb)
    }
    pub(crate) fn apply_active(&self, rgb: [f32; 3]) -> [f32; 3] {
        let [s, m, h] = self.weights(log_luminance(rgb));
        [0, 1, 2].map(|i| {
            let offset =
                (self.shadows[i] * s + self.midtones[i] * m + self.highlights[i] * h) * 0.25;
            if offset == 0. {
                rgb[i]
            } else {
                log_decode(log_encode(rgb[i]) + offset)
            }
        })
    }
}

/// One of six overlapping exposure zones. Saturation is relative (1 is neutral), exposure
/// and RGB balance are measured in stops of display-linear light.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToneZone {
    pub exposure: f32,
    pub saturation: f32,
    pub color: [f32; 3],
}
impl Default for ToneZone {
    fn default() -> Self {
        Self {
            exposure: 0.,
            saturation: 1.,
            color: [0.; 3],
        }
    }
}
impl ToneZone {
    pub fn sanitized(mut self) -> Self {
        self.exposure = finite(self.exposure, 0., -4., 4.);
        self.saturation = finite(self.saturation, 1., 0., 2.);
        self.color = self.color.map(|x| finite(x, 0., -2., 2.));
        self
    }
}
/// HDR-style local tonal wheels within the SDR working space. The six overlapping log-luma
/// zones are Black, Dark, Shadow, Light, Highlight and Specular, from 0 to 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TonalGrade {
    pub exposure: f32,
    pub saturation: f32,
    pub zones: [ToneZone; 6],
}
impl Default for TonalGrade {
    fn default() -> Self {
        Self {
            exposure: 0.,
            saturation: 1.,
            zones: [ToneZone::default(); 6],
        }
    }
}
impl TonalGrade {
    pub const ZONE_NAMES: [&'static str; 6] =
        ["Black", "Dark", "Shadow", "Light", "Highlight", "Specular"];
    pub const ZONE_CENTERS: [f32; 6] = [0., 0.2, 0.4, 0.6, 0.8, 1.];
    pub fn is_identity(&self) -> bool {
        self.exposure == 0.
            && self.saturation == 1.
            && self.zones.iter().all(|z| *z == ToneZone::default())
    }
    pub fn sanitized(mut self) -> Self {
        self.exposure = finite(self.exposure, 0., -4., 4.);
        self.saturation = finite(self.saturation, 1., 0., 2.);
        self.zones = self.zones.map(ToneZone::sanitized);
        self
    }
    /// Adjacent zones crossfade with a zero-slope cubic smoothstep. Weights always
    /// sum to one, and at a zone center exactly that zone controls the signal.
    pub fn weights(log_luma: f32) -> [f32; 6] {
        let t = log_luma.clamp(0., 1.) * 5.;
        let left = (t.floor() as usize).min(4);
        let f = t - left as f32;
        let f = f * f * (3. - 2. * f);
        let mut result = [0.; 6];
        result[left] = 1. - f;
        result[left + 1] = f;
        result
    }
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        if self.is_identity() {
            return rgb;
        }
        self.apply_active(rgb)
    }
    pub(crate) fn apply_active(&self, rgb: [f32; 3]) -> [f32; 3] {
        let weights = Self::weights(log_luminance(rgb));
        let exposure = self.exposure
            + self
                .zones
                .iter()
                .zip(weights)
                .map(|(z, w)| z.exposure * w)
                .sum::<f32>();
        let saturation = self.saturation
            * self
                .zones
                .iter()
                .zip(weights)
                .map(|(z, w)| z.saturation * w)
                .sum::<f32>();
        let mut out = [0, 1, 2].map(|i| {
            let color = self
                .zones
                .iter()
                .zip(weights)
                .map(|(z, w)| z.color[i] * w)
                .sum::<f32>();
            let stops = exposure + color;
            rgb[i] * 2f32.powf(stops / GAMMA)
        });
        // Preserve hue across headroom excursions. RGB is a display signal; normalize to the
        // SDR peak as a hue-preserving ceiling rather than claiming recoverable HDR headroom.
        let peak = out.iter().copied().fold(1., f32::max);
        if peak > 1. {
            out = out.map(|x| x / peak);
        }
        saturate(out, saturation)
    }
}

/// Node-level RGB mixing; each matrix row is one output channel and its three input weights.
/// Monochrome converts the mixed signal to luminance; preserve_luma applies only in color mode.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RgbMixerGrade {
    pub matrix: [[f32; 3]; 3],
    pub preserve_luma: bool,
    pub monochrome: bool,
}
impl Default for RgbMixerGrade {
    fn default() -> Self {
        Self {
            matrix: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            preserve_luma: false,
            monochrome: false,
        }
    }
}
impl RgbMixerGrade {
    pub fn is_identity(&self) -> bool {
        !self.monochrome && self.matrix == Self::default().matrix
    }
    pub fn sanitized(mut self) -> Self {
        let default = Self::default();
        for row in 0..3 {
            for col in 0..3 {
                self.matrix[row][col] =
                    finite(self.matrix[row][col], default.matrix[row][col], -2., 2.);
            }
        }
        self
    }
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        if self.is_identity() {
            return rgb;
        }
        self.apply_active(rgb)
    }
    pub(crate) fn apply_active(&self, rgb: [f32; 3]) -> [f32; 3] {
        let mixed = self
            .matrix
            .map(|r| r[0] * rgb[0] + r[1] * rgb[1] + r[2] * rgb[2]);
        if self.monochrome {
            [luma(mixed).clamp(0., 1.); 3]
        } else if self.preserve_luma {
            gamut_compress(mixed, luma(rgb))
        } else {
            mixed.map(|x| x.clamp(0., 1.))
        }
    }
}

/// A six-spoke, three-ring hue/saturation mesh. The center is neutral and fixed; each grid
/// point stores an angular and radial adjustment from its original hue and saturation.
/// The periodic seam between magenta and red is treated exactly like every other cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HueWarpGrade {
    pub offsets: [[[f32; 2]; 6]; 3],
    pub preserve_luma: bool,
}
impl Default for HueWarpGrade {
    fn default() -> Self {
        Self {
            offsets: [[[0.; 2]; 6]; 3],
            preserve_luma: true,
        }
    }
}
impl HueWarpGrade {
    pub const SPOKES: usize = 6;
    pub const RINGS: usize = 3;
    pub const HUES: [f32; 6] = [0., 60., 120., 180., 240., 300.];
    pub const SATURATIONS: [f32; 3] = [1. / 3., 2. / 3., 1.];
    pub fn is_identity(&self) -> bool {
        self.offsets == [[[0.; 2]; 6]; 3]
    }
    pub fn sanitized(mut self) -> Self {
        for (ring, points) in self.offsets.iter_mut().enumerate() {
            for p in points {
                p[0] = finite(p[0], 0., -90., 90.);
                let sat = Self::SATURATIONS[ring];
                p[1] = finite(p[1], 0., -sat, 1. - sat);
            }
        }
        self
    }
    /// The edited control point in (hue degrees, saturation).
    pub fn point(&self, ring: usize, spoke: usize) -> Option<[f32; 2]> {
        let d = self.offsets.get(ring)?.get(spoke)?;
        Some([
            (Self::HUES[spoke] + d[0]).rem_euclid(360.),
            (Self::SATURATIONS[ring] + d[1]).clamp(0., 1.),
        ])
    }
    /// Change one point; hue offsets travel by the shortest circular path, are bounded, and
    /// output saturation remains finite. Each handle is independent.
    pub fn set_point(&mut self, ring: usize, spoke: usize, target: [f32; 2]) -> bool {
        if ring >= 3 || spoke >= 6 || !target.iter().all(|v| v.is_finite()) {
            return false;
        }
        let delta_h = (target[0] - Self::HUES[spoke] + 180.).rem_euclid(360.) - 180.;
        self.offsets[ring][spoke] = [
            delta_h.clamp(-90., 90.),
            target[1].clamp(0., 1.) - Self::SATURATIONS[ring],
        ];
        true
    }
    /// The interpolated adjustment at any source hue/saturation. The neutral center has no
    /// angular or radial adjustment; both fade smoothly up to the innermost ring.
    pub fn adjustment(&self, hue: f32, sat: f32) -> [f32; 2] {
        let u = hue.rem_euclid(360.) / 60.;
        let left = (u.floor() as usize).min(5);
        let right = (left + 1) % 6;
        let f = u - left as f32;
        // Smooth interpolation within each circular cell avoids a visible corner in ramps.
        let f = f * f * (3. - 2. * f);
        let sample = |ring: usize| {
            let a = self.offsets[ring][left];
            let b = self.offsets[ring][right];
            [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
        };
        let radial = sat.clamp(0., 1.) * 3.;
        let low = (radial.floor() as usize).min(2);
        let t = radial - low as f32;
        let t = t * t * (3. - 2. * t);
        let a = if low == 0 { [0.; 2] } else { sample(low - 1) };
        let b = sample(low);
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        if self.is_identity() {
            return rgb;
        }
        self.apply_active(rgb)
    }
    pub(crate) fn apply_active(&self, rgb: [f32; 3]) -> [f32; 3] {
        let (hue, sat, _) = crate::mask::hsl(rgb);
        if sat <= 1e-6 {
            return rgb;
        }
        let [dh, ds] = self.adjustment(hue, sat);
        if dh == 0. && ds == 0. {
            return rgb;
        }
        // HSL lightness is different from the qualifier's Rec.709 luminance.
        let light =
            (rgb.iter().copied().fold(0., f32::max) + rgb.iter().copied().fold(1., f32::min)) * 0.5;
        let h = (hue + dh).rem_euclid(360.) / 60.;
        let saturation = (sat + ds).clamp(0., 1.);
        let chroma = (1. - (2. * light - 1.).abs()) * saturation;
        let x = chroma * (1. - (h.rem_euclid(2.) - 1.).abs());
        let a = match h.floor() as u32 {
            0 => [chroma, x, 0.],
            1 => [x, chroma, 0.],
            2 => [0., chroma, x],
            3 => [0., x, chroma],
            4 => [x, 0., chroma],
            _ => [chroma, 0., x],
        };
        let rgb_out = a.map(|v| v + light - chroma * 0.5);
        if self.preserve_luma {
            gamut_compress(rgb_out, luma(rgb))
        } else {
            rgb_out.map(|x| x.clamp(0., 1.))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_weights_are_local_and_overlap_smoothly() {
        let g = LogGrade {
            shadows: [0.5, 0., 0.],
            ..Default::default()
        };
        let dark = [0.1; 3];
        let bright = [0.95; 3];
        let adjusted = g.apply(dark);
        assert!(adjusted[0] > dark[0] + 0.1);
        assert_eq!(adjusted[1], dark[1]);
        assert_eq!(g.apply(bright), bright);
        for i in 0..100 {
            let weights = g.weights(i as f32 / 99.);
            assert!((weights.iter().sum::<f32>() - 1.).abs() < 1e-6);
            assert!(weights.iter().all(|v| *v >= 0.));
        }
    }
    #[test]
    fn tonal_zones_are_exact_at_their_centers_and_exposure_is_linear_light() {
        for (i, c) in TonalGrade::ZONE_CENTERS.into_iter().enumerate() {
            let w = TonalGrade::weights(c);
            assert!((w[i] - 1.).abs() < 1e-5);
        }
        let g = TonalGrade {
            exposure: 1.,
            ..Default::default()
        };
        let out = g.apply([0.25; 3]);
        assert!((out[0] - 0.25 * 2f32.powf(1. / GAMMA)).abs() < 1e-6);
        assert_eq!(out, [out[0]; 3]);
        let mut local = TonalGrade::default();
        local.zones[1].exposure = 1.;
        let dark = log_decode(0.2);
        let light = log_decode(0.8);
        assert!(local.apply([dark; 3])[0] > dark);
        assert!((local.apply([light; 3])[0] - light).abs() < 1e-5);
        let grey = TonalGrade {
            saturation: 0.,
            ..Default::default()
        }
        .apply([0.8, 0.2, 0.4]);
        assert!((grey[0] - grey[1]).abs() < 1e-6 && (grey[1] - grey[2]).abs() < 1e-6);
    }
    #[test]
    fn rgb_mixer_swaps_channels_and_preserves_luma_when_requested() {
        let mut mixer = RgbMixerGrade {
            matrix: [[0., 0., 1.], [0., 1., 0.], [1., 0., 0.]],
            ..Default::default()
        };
        let input = [0.8, 0.4, 0.1];
        assert_eq!(mixer.apply(input), [0.1, 0.4, 0.8]);
        mixer.preserve_luma = true;
        let preserved = mixer.apply(input);
        assert!((luma(preserved) - luma(input)).abs() < 1e-6);
        assert!(preserved[2] > preserved[0]);
        mixer.monochrome = true;
        let grey = mixer.apply(input);
        assert_eq!(grey, [grey[0]; 3]);
    }
    #[test]
    fn default_settings_are_identity_and_hostile_values_are_bounded() {
        let input = [0.1, 0.95, 0.5];
        assert_eq!(LogGrade::default().apply(input), input);
        assert_eq!(TonalGrade::default().apply(input), input);
        assert_eq!(RgbMixerGrade::default().apply(input), input);
        let log = LogGrade {
            shadows: [f32::NAN, f32::INFINITY, 99.],
            low_range: 0.9,
            high_range: 0.1,
            softness: -5.,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(log.shadows, [0., 0., 2.]);
        assert!(log.high_range > log.low_range);
        let mut tonal = TonalGrade {
            exposure: f32::NAN,
            ..Default::default()
        };
        tonal.zones[2].saturation = 99.;
        assert_eq!(tonal.sanitized().zones[2].saturation, 2.);
        let mixer = RgbMixerGrade {
            matrix: [[f32::NAN, 99., -99.], [0., 1., 0.], [0., 0., 1.]],
            ..Default::default()
        }
        .sanitized();
        assert_eq!(mixer.matrix[0], [1., 2., -2.]);
        assert!(mixer.apply(input).iter().all(|v| (0.0..=1.0).contains(v)));
    }
    #[test]
    fn hue_warp_uses_real_periodic_cells_and_protects_neutral_luma() {
        let mut warp = HueWarpGrade::default();
        assert_eq!(warp.apply([0.6, 0.2, 0.1]), [0.6, 0.2, 0.1]);
        assert!(warp.set_point(2, 0, [45., 0.8]));
        assert_eq!(warp.point(2, 0).unwrap(), [45., 0.8]);
        assert_eq!(warp.point(2, 1).unwrap(), [60., 1.]);
        let before = [0.8, 0.1, 0.1];
        let changed = warp.apply(before);
        assert!(changed[1] > before[1] && (luma(changed) - luma(before)).abs() < 1e-6);
        assert_eq!(warp.apply([0.45; 3]), [0.45; 3]);
        assert_eq!(warp.adjustment(0., 0.), [0.; 2]);
        let seam_a = warp.adjustment(359.99, 1.);
        let seam_b = warp.adjustment(0.01, 1.);
        assert!((seam_a[0] - seam_b[0]).abs() < 0.001);
        assert!(!warp.set_point(3, 0, [0., 1.]));
        let loaded: HueWarpGrade =
            serde_json::from_str(&serde_json::to_string(&warp).unwrap()).unwrap();
        assert_eq!(loaded, warp);
        assert_eq!(loaded.apply(before), changed);
    }
    #[test]
    fn actual_node_frame_path_matches_pixels_and_preserves_old_projects_and_masks() {
        use crate::{ColorGrade, Qualifier};
        let original = ColorGrade::default();
        let legacy = serde_json::to_string(&original).unwrap();
        for field in ["log", "tonal", "mixer", "hue_warp"] {
            assert!(!legacy.contains(&format!("\"{field}\"")));
        }
        assert_eq!(
            serde_json::from_str::<ColorGrade>(&legacy).unwrap(),
            original
        );
        let mut grades = Vec::new();
        let mut log = ColorGrade::default();
        log.log.shadows = [0.6, 0.2, 0.];
        grades.push(log);
        let mut tonal = ColorGrade::default();
        tonal.tonal.exposure = 0.8;
        grades.push(tonal);
        let mixer = ColorGrade {
            mixer: RgbMixerGrade {
                matrix: [[0., 0., 1.], [0., 1., 0.], [1., 0., 0.]],
                ..Default::default()
            },
            ..Default::default()
        };
        grades.push(mixer);
        let mut warp = ColorGrade::default();
        warp.hue_warp.set_point(2, 0, [45., 0.9]);
        warp.hue_warp.set_point(1, 0, [45., 0.7]);
        grades.push(warp);
        let input = [180u8, 36, 22, 141, 33, 40, 47, 197, 245, 245, 245, 20];
        for grade in grades {
            assert!(grade.has_effect());
            let saved = serde_json::to_string(&grade).unwrap();
            let grade: ColorGrade = serde_json::from_str(&saved).unwrap();
            let mut out = input;
            grade.apply_frame(&mut out, 3, 1);
            assert_ne!(out, input);
            for (p, q) in input.chunks_exact(4).zip(out.chunks_exact(4)) {
                let expected = grade.apply([0, 1, 2].map(|c| f32::from(p[c]) / 255.));
                for c in 0..3 {
                    assert!((f32::from(q[c]) - (expected[c] * 255.).round()).abs() <= 1.);
                }
                assert_eq!(p[3], q[3]);
            }
        }
        let masked = ColorGrade {
            mixer: RgbMixerGrade {
                matrix: [[0., 0., 1.], [0., 1., 0.], [1., 0., 0.]],
                ..Default::default()
            },
            qualifier: Some(Qualifier {
                hue_center: 0.,
                hue_width: 25.,
                hue_soft: 0.,
                sat_low: 0.2,
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut pixels = [225, 20, 20, 200, 20, 20, 225, 199];
        masked.apply_frame(&mut pixels, 2, 1);
        assert_eq!(pixels, [20, 20, 225, 200, 20, 20, 225, 199]);
    }

    #[test]
    fn color_mesh_bounds_and_optional_luma_preservation_are_real() {
        let mut warp = HueWarpGrade::default();
        assert!(warp.set_point(2, 0, [-170., 5.]));
        assert_eq!(warp.point(2, 0).unwrap(), [270., 1.]);
        assert!(!warp.set_point(2, 0, [f32::NAN, 0.5]));
        warp.set_point(1, 0, [45., 0.7]);
        warp.set_point(2, 0, [45., 0.9]);
        let input = [0.7, 0.1, 0.1];
        let protected = warp.apply(input);
        warp.preserve_luma = false;
        let unrestricted = warp.apply(input);
        assert_ne!(protected, unrestricted);
        assert!((luma(protected) - luma(input)).abs() < 1e-6);
    }
}
