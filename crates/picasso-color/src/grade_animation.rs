//! Clip-local animation attached to the individual color node, not a mutable graph index.
//! Keys are bounded, stored in the project, evaluated by the same renderer as static grades.
//! Linear, held and smooth outgoing interpolation are supported. Trimming a smooth segment
//! preserves the remainder of its original cubic easing, rather than restarting the curve.

use crate::ColorGrade;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

pub const MAX_GRADE_KEYS: usize = 512;
const MAX_KEY_FRAME: u64 = 1 << 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradeParam {
    Exposure,
    Contrast,
    Saturation,
    Hue,
    Pivot,
    Temperature,
    Tint,
    MidtoneDetail,
    ColorBoost,
    Shadows,
    Highlights,
    LumaMix,
    LiftR,
    LiftG,
    LiftB,
    GammaR,
    GammaG,
    GammaB,
    GainR,
    GainG,
    GainB,
    OffsetR,
    OffsetG,
    OffsetB,
}
impl GradeParam {
    pub const ALL: [Self; 24] = [
        Self::Exposure,
        Self::Contrast,
        Self::Saturation,
        Self::Hue,
        Self::Pivot,
        Self::Temperature,
        Self::Tint,
        Self::MidtoneDetail,
        Self::ColorBoost,
        Self::Shadows,
        Self::Highlights,
        Self::LumaMix,
        Self::LiftR,
        Self::LiftG,
        Self::LiftB,
        Self::GammaR,
        Self::GammaG,
        Self::GammaB,
        Self::GainR,
        Self::GainG,
        Self::GainB,
        Self::OffsetR,
        Self::OffsetG,
        Self::OffsetB,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Exposure => "Exposure (stops)",
            Self::Contrast => "Contrast",
            Self::Saturation => "Saturation",
            Self::Hue => "Hue",
            Self::Pivot => "Pivot",
            Self::Temperature => "Temperature",
            Self::Tint => "Tint",
            Self::MidtoneDetail => "Midtone detail",
            Self::ColorBoost => "Color boost",
            Self::Shadows => "Shadows",
            Self::Highlights => "Highlights",
            Self::LumaMix => "Luma mix",
            Self::LiftR => "Lift R",
            Self::LiftG => "Lift G",
            Self::LiftB => "Lift B",
            Self::GammaR => "Gamma R",
            Self::GammaG => "Gamma G",
            Self::GammaB => "Gamma B",
            Self::GainR => "Gain R",
            Self::GainG => "Gain G",
            Self::GainB => "Gain B",
            Self::OffsetR => "Offset R",
            Self::OffsetG => "Offset G",
            Self::OffsetB => "Offset B",
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Exposure => (-4., 4.),
            Self::Contrast | Self::Saturation | Self::GainR | Self::GainG | Self::GainB => {
                (0., 10.)
            }
            Self::Hue | Self::LumaMix => (0., 100.),
            Self::Pivot => (0.01, 0.99),
            Self::Temperature => (-4000., 4000.),
            Self::Tint
            | Self::MidtoneDetail
            | Self::ColorBoost
            | Self::Shadows
            | Self::Highlights => (-100., 100.),
            Self::LiftR
            | Self::LiftG
            | Self::LiftB
            | Self::OffsetR
            | Self::OffsetG
            | Self::OffsetB => (-2., 2.),
            Self::GammaR | Self::GammaG | Self::GammaB => (0.05, 10.),
        }
    }

    pub fn get(self, g: &ColorGrade) -> f32 {
        match self {
            Self::Exposure => g.tonal.exposure,
            Self::Contrast => g.contrast,
            Self::Saturation => g.saturation,
            Self::Hue => g.hue,
            Self::Pivot => g.pivot,
            Self::Temperature => g.temperature,
            Self::Tint => g.tint,
            Self::MidtoneDetail => g.midtone_detail,
            Self::ColorBoost => g.color_boost,
            Self::Shadows => g.shadows,
            Self::Highlights => g.highlights,
            Self::LumaMix => g.luma_mix,
            Self::LiftR => g.lift[0],
            Self::LiftG => g.lift[1],
            Self::LiftB => g.lift[2],
            Self::GammaR => g.gamma[0],
            Self::GammaG => g.gamma[1],
            Self::GammaB => g.gamma[2],
            Self::GainR => g.gain[0],
            Self::GainG => g.gain[1],
            Self::GainB => g.gain[2],
            Self::OffsetR => g.offset[0],
            Self::OffsetG => g.offset[1],
            Self::OffsetB => g.offset[2],
        }
    }

    pub fn put(self, g: &mut ColorGrade, value: f32) {
        if !value.is_finite() {
            return;
        }
        let (lo, hi) = self.range();
        let value = value.clamp(lo, hi);
        match self {
            Self::Exposure => g.tonal.exposure = value,
            Self::Contrast => g.contrast = value,
            Self::Saturation => g.saturation = value,
            Self::Hue => g.hue = value,
            Self::Pivot => g.pivot = value,
            Self::Temperature => g.temperature = value,
            Self::Tint => g.tint = value,
            Self::MidtoneDetail => g.midtone_detail = value,
            Self::ColorBoost => g.color_boost = value,
            Self::Shadows => g.shadows = value,
            Self::Highlights => g.highlights = value,
            Self::LumaMix => g.luma_mix = value,
            Self::LiftR => g.lift[0] = value,
            Self::LiftG => g.lift[1] = value,
            Self::LiftB => g.lift[2] = value,
            Self::GammaR => g.gamma[0] = value,
            Self::GammaG => g.gamma[1] = value,
            Self::GammaB => g.gamma[2] = value,
            Self::GainR => g.gain[0] = value,
            Self::GainG => g.gain[1] = value,
            Self::GainB => g.gain[2] = value,
            Self::OffsetR => g.offset[0] = value,
            Self::OffsetG => g.offset[1] = value,
            Self::OffsetB => g.offset[2] = value,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradeCurve {
    #[default]
    Linear,
    Hold,
    Smooth,
}
impl GradeCurve {
    pub const ALL: [Self; 3] = [Self::Linear, Self::Hold, Self::Smooth];
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Hold => "Hold",
            Self::Smooth => "Smooth",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradeKey {
    pub at: u64,
    pub value: f32,
    #[serde(default)]
    pub curve: GradeCurve,
    /// Position on the original smooth segment after a head trim. A normal new key is 0.
    /// The visible interval is normalized over [section_start, 1].
    #[serde(default, skip_serializing_if = "is_zero")]
    section_start: f64,
}
fn is_zero(v: &f64) -> bool {
    *v == 0.
}
impl GradeKey {
    pub fn new(at: u64, value: f32, curve: GradeCurve) -> Self {
        Self {
            at,
            value,
            curve,
            section_start: 0.,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradeTrack {
    pub param: GradeParam,
    pub keys: Vec<GradeKey>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GradeAnimation {
    pub tracks: Vec<GradeTrack>,
}

fn smooth(t: f64) -> f64 {
    t * t * (3. - 2. * t)
}
fn fraction(a: GradeKey, b: GradeKey, at: u64) -> f64 {
    let len = b.at.saturating_sub(a.at).max(1);
    let u = (at.saturating_sub(a.at) as f64 / len as f64).clamp(0., 1.);
    match a.curve {
        GradeCurve::Linear => u,
        GradeCurve::Hold => 0.,
        GradeCurve::Smooth => {
            let start = a.section_start.clamp(0., 1.);
            let low = smooth(start);
            let denominator = 1. - low;
            if denominator < 1e-14 {
                u
            } else {
                (smooth(start + (1. - start) * u) - low) / denominator
            }
        }
    }
}
fn value_at(keys: &[GradeKey], at: u64) -> Option<f32> {
    if keys.is_empty() {
        return None;
    }
    let i = keys.partition_point(|k| k.at <= at);
    match i {
        0 => Some(keys[0].value),
        i if i == keys.len() => Some(keys[i - 1].value),
        i => {
            let (a, b) = (keys[i - 1], keys[i]);
            let t = fraction(a, b, at);
            Some((f64::from(a.value) + (f64::from(b.value) - f64::from(a.value)) * t) as f32)
        }
    }
}

impl GradeAnimation {
    pub fn is_empty(&self) -> bool {
        self.tracks.iter().all(|t| t.keys.is_empty())
    }
    pub fn keys(&self, param: GradeParam) -> &[GradeKey] {
        self.tracks
            .iter()
            .find(|t| t.param == param)
            .map_or(&[], |t| t.keys.as_slice())
    }
    pub fn value_at(&self, param: GradeParam, at: u64) -> Option<f32> {
        value_at(self.keys(param), at)
    }
    pub fn set_key(
        &mut self,
        param: GradeParam,
        at: u64,
        value: Option<f32>,
        curve: GradeCurve,
    ) -> Result<(), &'static str> {
        if at > MAX_KEY_FRAME {
            return Err("grade keyframe is too far from the clip start");
        }
        let Some(value) = value else {
            if let Some(track) = self.tracks.iter_mut().find(|t| t.param == param) {
                track.keys.retain(|k| k.at != at);
            }
            self.tracks.retain(|t| !t.keys.is_empty());
            return Ok(());
        };
        if !value.is_finite() {
            return Err("grade keyframe value is not finite");
        }
        let (lo, hi) = param.range();
        let key = GradeKey::new(at, value.clamp(lo, hi), curve);
        if let Some(track) = self.tracks.iter_mut().find(|t| t.param == param) {
            match track.keys.binary_search_by_key(&at, |k| k.at) {
                Ok(i) => track.keys[i] = key,
                Err(i) => {
                    if track.keys.len() >= MAX_GRADE_KEYS {
                        return Err("too many keyframes on this grade parameter");
                    }
                    track.keys.insert(i, key);
                }
            }
        } else {
            self.tracks.push(GradeTrack {
                param,
                keys: vec![key],
            });
            self.tracks.sort_by_key(|t| t.param);
        }
        Ok(())
    }

    pub fn sanitized(mut self) -> Self {
        self.tracks.sort_by_key(|t| t.param);
        self.tracks.dedup_by_key(|t| t.param);
        self.tracks.truncate(GradeParam::ALL.len());
        for track in &mut self.tracks {
            let (lo, hi) = track.param.range();
            track
                .keys
                .retain(|k| k.at <= MAX_KEY_FRAME && k.value.is_finite());
            track.keys.sort_by_key(|k| k.at);
            track.keys.dedup_by_key(|k| k.at);
            track.keys.truncate(MAX_GRADE_KEYS);
            for k in &mut track.keys {
                k.value = k.value.clamp(lo, hi);
                k.section_start = if k.curve == GradeCurve::Smooth && k.section_start.is_finite() {
                    k.section_start.clamp(0., 1.)
                } else {
                    0.
                };
            }
        }
        self.tracks.retain(|t| !t.keys.is_empty());
        self
    }

    /// Keep timeline-local parameter curves on head trim/split. Extending an unkeyed
    /// prefix holds the earliest key; shortening a clip's right edge does not destroy
    /// hidden keys, so a later extension can recover its existing automation.
    pub fn shift(&mut self, delta: i64) {
        if delta == 0 {
            return;
        }
        for track in &mut self.tracks {
            if delta > 0 {
                for key in &mut track.keys {
                    key.at = key.at.saturating_add(delta as u64).min(MAX_KEY_FRAME);
                }
                track.keys.dedup_by_key(|k| k.at);
                continue;
            }
            let cut = delta.unsigned_abs();
            let i = track.keys.partition_point(|k| k.at < cut);
            if i == 0 {
                // All keys remain.
            } else if i == track.keys.len() {
                let mut last = track.keys[i - 1];
                last.at = cut;
                last.section_start = 0.;
                track.keys.clear();
                track.keys.push(last);
            } else if track.keys[i].at == cut {
                track.keys.drain(..i);
            } else {
                let (a, b) = (track.keys[i - 1], track.keys[i]);
                let value = value_at(&track.keys, cut).unwrap_or(a.value);
                let mut boundary = GradeKey::new(cut, value, a.curve);
                if a.curve == GradeCurve::Smooth {
                    let u = (cut - a.at) as f64 / (b.at - a.at) as f64;
                    boundary.section_start = a.section_start + (1. - a.section_start) * u;
                }
                track.keys.drain(..i);
                track.keys.insert(0, boundary);
            }
            for key in &mut track.keys {
                key.at = key.at.saturating_sub(cut);
            }
        }
    }
}

impl ColorGrade {
    pub fn value_at(&self, param: GradeParam, frame: u64) -> f32 {
        self.animation
            .value_at(param, frame)
            .unwrap_or_else(|| param.get(self))
    }

    /// Prepared grade for a clip-local timeline frame. The common static case borrows
    /// the original grade. Animated copies have their values evaluated and animation
    /// removed, so the existing render can test the actual sampled grade for identity.
    pub fn at_frame(&self, frame: u64) -> Cow<'_, Self> {
        if !self.enabled
            || (self.animation.is_empty()
                && !self
                    .depth
                    .as_ref()
                    .is_some_and(|d| d.temporal())
                && !self
                    .windows
                    .iter()
                    .any(|w| w.raster_motion.is_some() || w.raster_sequence.is_some()))
        {
            return Cow::Borrowed(self);
        }
        let mut evaluated = self.clone();
        evaluated.animation = Default::default();
        if evaluated
            .depth
            .as_mut()
            .is_some_and(|d| !d.select_frame(frame))
        {
            evaluated.depth = None;
        }

        for t in &self.animation.tracks {
            if let Some(v) = value_at(&t.keys, frame) {
                t.param.put(&mut evaluated, v);
            }
        }
        for window in &mut evaluated.windows {
            window.sample_raster_at(frame);
        }
        Cow::Owned(evaluated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_params_are_real_and_keys_interpolate_hold_and_persist() {
        let mut g = ColorGrade::default();
        for p in GradeParam::ALL {
            let (lo, hi) = p.range();
            p.put(&mut g, lo);
            assert_eq!(p.get(&g), lo);
            g.animation
                .set_key(p, 10, Some(lo), GradeCurve::Linear)
                .unwrap();
            g.animation
                .set_key(p, 20, Some(hi), GradeCurve::Hold)
                .unwrap();
            let sample = g.at_frame(15);
            assert!((p.get(&sample) - (lo + hi) * 0.5).abs() < 0.001);
            assert_eq!(g.value_at(p, 0), lo);
            assert_eq!(g.value_at(p, 30), hi);
        }
        let json = serde_json::to_string(&g).unwrap();
        assert_eq!(serde_json::from_str::<ColorGrade>(&json).unwrap(), g);
        assert!(g.at_frame(15).animation.is_empty());
        assert!(!serde_json::to_string(&ColorGrade::default())
            .unwrap()
            .contains("animation"));
    }
    #[test]
    fn repeated_cuts_preserve_linear_hold_and_smooth_shape() {
        for curve in GradeCurve::ALL {
            let p = GradeParam::Contrast;
            let mut original = GradeAnimation::default();
            original.set_key(p, 0, Some(0.1), curve).unwrap();
            original
                .set_key(p, 100, Some(2.2), GradeCurve::Linear)
                .unwrap();
            let mut right = original.clone();
            right.shift(-30);
            right.shift(-17);
            for i in 0..=70 {
                let before = original.value_at(p, i + 47).unwrap();
                let after = right.value_at(p, i).unwrap();
                assert!(
                    (before - after).abs() < 1e-6,
                    "{curve:?} at {i}: {before} {after}"
                );
            }
        }
    }
    #[test]
    fn edited_keys_are_bounded_and_invalid_values_rejected() {
        let mut a = GradeAnimation::default();
        let p = GradeParam::Saturation;
        assert!(a.set_key(p, 0, Some(f32::NAN), GradeCurve::Linear).is_err());
        for i in 0..MAX_GRADE_KEYS {
            a.set_key(p, i as u64, Some(99.), GradeCurve::Linear)
                .unwrap();
        }
        assert!(a
            .set_key(p, MAX_GRADE_KEYS as u64, Some(1.), GradeCurve::Linear)
            .is_err());
        assert_eq!(a.keys(p)[0].value, 10.);
        a.set_key(p, 2, None, GradeCurve::Linear).unwrap();
        assert_eq!(a.keys(p).len(), MAX_GRADE_KEYS - 1);
        assert_eq!(a.sanitized().keys(p).len(), MAX_GRADE_KEYS - 1);
    }
}
