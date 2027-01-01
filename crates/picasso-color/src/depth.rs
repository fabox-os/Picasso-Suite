//! Finishing effects driven by a saved relative inverse-depth map. Depth Anything V2 Small
//! predicts disparity-like relative depth, not metres or a calibrated 3D scene. White is near.
//! 16-bit normalized depth is persisted independently of the 8-bit picture render boundary.

use serde::{Deserialize, Serialize};
pub const DEPTH_SIDE: usize = 320;
pub const DEPTH_SAMPLES: usize = DEPTH_SIDE * DEPTH_SIDE;
pub const MAX_DEPTH_FRAMES: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct DepthMap(#[serde(with = "hex_depth")] std::sync::Arc<Vec<u16>>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct DepthSequence {
    start: u64,
    frames: Vec<DepthMap>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DepthMode {
    #[default]
    Fog,
    View,
    Defocus,
    Relight,
}
impl DepthMode {
    pub const ALL: [Self; 4] = [Self::Fog, Self::View, Self::Defocus, Self::Relight];
    pub fn label(self) -> &'static str {
        match self {
            Self::Fog => "Relative depth fog",
            Self::View => "Depth map view",
            Self::Defocus => "Depth-guided defocus",
            Self::Relight => "Depth relight",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DepthEffect {
    pub enabled: bool,
    pub mode: DepthMode,
    pub amount: f32,
    pub falloff: f32,
    /// Relative inverse depth at the focus plane (0 far, 1 near).
    pub focus: f32,
    pub fog_color: [u8; 3],
    /// For video the exact analysed clip-local frame; for a still the map remains valid.
    pub reference_frame: Option<u64>,
    #[serde(with = "hex_depth")]
    pub map: std::sync::Arc<Vec<u16>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sequence: Option<DepthSequence>,
    /// Screen-space directional illumination in degrees, not a calibrated scene light.
    pub light_angle: f32,
}
impl Default for DepthEffect {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: DepthMode::Fog,
            amount: 60.,
            falloff: 1.5,
            focus: 0.75,
            fog_color: [190, 205, 220],
            reference_frame: None,
            map: Default::default(),
            sequence: None,
            light_angle: 315.,
        }
    }
}
impl DepthEffect {
    pub fn new(map: Vec<u16>, reference_frame: Option<u64>) -> Option<Self> {
        if map.len() != DEPTH_SAMPLES {
            return None;
        }
        Some(Self {
            map: std::sync::Arc::new(map),
            reference_frame,
            ..Default::default()
        })
    }
    pub fn new_sequence(start: u64, frames: Vec<Vec<u16>>) -> Option<Self> {
        if !(2..=MAX_DEPTH_FRAMES).contains(&frames.len())
            || frames.iter().any(|m| m.len() != DEPTH_SAMPLES)
            || start.checked_add(frames.len() as u64).is_none()
        {
            return None;
        }
        let frames: Vec<_> = frames
            .into_iter()
            .map(|m| DepthMap(std::sync::Arc::new(m)))
            .collect();
        Some(Self {
            map: frames[0].0.clone(),
            sequence: Some(DepthSequence { start, frames }),
            ..Default::default()
        })
    }
    pub fn range(&self) -> Option<(u64, usize)> {
        self.sequence.as_ref().map(|s| (s.start, s.frames.len()))
    }
    pub fn temporal(&self) -> bool {
        self.reference_frame.is_some() || self.sequence.is_some()
    }
    pub fn select_frame(&mut self, frame: u64) -> bool {
        if !self.active_at(frame) {
            return false;
        }
        if let Some(s) = &self.sequence {
            let Some(map) = frame
                .checked_sub(s.start)
                .and_then(|i| s.frames.get(i as usize))
            else {
                return false;
            };
            self.map = map.0.clone();
            self.sequence = None;
            self.reference_frame = Some(frame);
        }
        true
    }
    pub fn active(&self) -> bool {
        self.enabled && self.map.len() == DEPTH_SAMPLES
    }
    pub fn active_at(&self, frame: u64) -> bool {
        self.active()
            && self.reference_frame.is_none_or(|a| a == frame)
            && self.sequence.as_ref().is_none_or(|s| {
                frame
                    .checked_sub(s.start)
                    .is_some_and(|i| i < s.frames.len() as u64)
            })
    }
    pub fn sanitized(mut self) -> Option<Self> {
        if self.map.len() != DEPTH_SAMPLES {
            return None;
        }
        let finite =
            |v: f32, d: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        if let Some(s) = &self.sequence {
            if s.frames.is_empty()
                || s.frames.len() > MAX_DEPTH_FRAMES
                || s.frames.iter().any(|m| m.0.len() != DEPTH_SAMPLES)
                || s.start.checked_add(s.frames.len() as u64).is_none()
            {
                return None;
            }
        }
        self.light_angle = finite(self.light_angle, 315., 0., 360.);
        self.amount = finite(self.amount, 60., 0., 100.);
        self.falloff = finite(self.falloff, 1.5, 0.25, 4.);
        self.focus = finite(self.focus, 0.75, 0., 1.);
        Some(self)
    }
    /// Keep a still map or the surviving exact video frame after a head trim/split.
    pub fn shift(&mut self, delta: i64) {
        if let Some(s) = self.sequence.as_mut() {
            if let Some(start) = s.start.checked_add_signed(delta) {
                if start.checked_add(s.frames.len() as u64).is_some() {
                    s.start = start;
                } else {
                    self.enabled = false;
                    self.sequence = None;
                    self.reference_frame = Some(u64::MAX);
                }
            } else {
                let dropped = delta.unsigned_abs().saturating_sub(s.start);
                if dropped >= s.frames.len() as u64 {
                    self.enabled = false;
                    self.sequence = None;
                    self.reference_frame = Some(u64::MAX);
                } else {
                    s.frames = s.frames[dropped as usize..].to_vec();
                    s.start = 0;
                    self.map = s.frames[0].0.clone();
                }
            }
            return;
        }
        if let Some(frame) = self.reference_frame {
            if let Some(new) = frame.checked_add_signed(delta) {
                self.reference_frame = Some(new);
            } else {
                self.enabled = false;
                self.reference_frame = Some(u64::MAX);
            }
        }
    }

    pub fn sample(&self, u: f32, v: f32) -> f32 {
        if self.map.len() != DEPTH_SAMPLES || !u.is_finite() || !v.is_finite() {
            return 0.;
        }
        let last = (DEPTH_SIDE - 1) as f32;
        let x = (u * DEPTH_SIDE as f32 - 0.5).clamp(0., last);
        let y = (v * DEPTH_SIDE as f32 - 0.5).clamp(0., last);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(DEPTH_SIDE - 1), (y0 + 1).min(DEPTH_SIDE - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| f32::from(self.map[y * DEPTH_SIDE + x]) / 65535.;
        let a = at(x0, y0) * (1. - fx) + at(x1, y0) * fx;
        let b = at(x0, y1) * (1. - fx) + at(x1, y1) * fx;
        a * (1. - fy) + b * fy
    }

    /// Apply only to a fully valid frame, leaving source alpha unchanged. Fog is a relative
    /// far-depth atmospheric tint, not calibrated volumetric scattering. Defocus is an
    /// approximate depth-guided two-scale blur, not a physical lens/bokeh simulation.
    pub fn apply_frame(&self, rgba: &mut [u8], w: usize, h: usize) {
        let Some(n) = w.checked_mul(h) else {
            return;
        };
        if !self.active() || n == 0 || rgba.len() != n.saturating_mul(4) {
            return;
        }
        let amount = self.amount.clamp(0., 100.) / 100.;
        let falloff = self.falloff.clamp(0.25, 4.);
        let focus = self.focus.clamp(0., 1.);
        if self.mode == DepthMode::Defocus {
            if amount == 0. {
                return;
            }
            // Work on at most about two million premultiplied samples, using a box
            // reduction at larger resolutions. This avoids an 8K-sized scratch allocation
            // while still applying actual depth-guided blur at every output pixel.
            let step = ((n as f64 / 2_000_000.).sqrt().ceil() as usize).max(1);
            let rw = w.div_ceil(step);
            let rh = h.div_ceil(step);
            let mut reduced = Vec::with_capacity(rw * rh);
            for y in 0..rh {
                for x in 0..rw {
                    let mut sum = [0.0f32; 4];
                    let mut count = 0.;
                    for yy in y * step..((y + 1) * step).min(h) {
                        for xx in x * step..((x + 1) * step).min(w) {
                            let p = &rgba[(yy * w + xx) * 4..][..4];
                            let a = f32::from(p[3]) / 255.;
                            for c in 0..3 {
                                sum[c] += f32::from(p[c]) / 255. * a;
                            }
                            sum[3] += a;
                            count += 1.;
                        }
                    }
                    reduced.push(sum.map(|x| x / count));
                }
            }
            let radius = (amount * rh as f32 * 0.035).round().clamp(1., 48.) as usize;
            let small = (radius / 3).max(1);
            let blur = |channel: usize, r: usize| {
                let input: Vec<f32> = reduced.iter().map(|p| p[channel]).collect();
                let rows = crate::grade::blur_rows(&input, rw, r);
                crate::grade::blur_columns(&rows, rw, rh, r)
            };
            let sample = |buf: &[f32], u: f32, v: f32| {
                let x = (u * rw as f32 - 0.5).clamp(0., (rw - 1) as f32);
                let y = (v * rh as f32 - 0.5).clamp(0., (rh - 1) as f32);
                let (x0, y0) = (x as usize, y as usize);
                let (x1, y1) = ((x0 + 1).min(rw - 1), (y0 + 1).min(rh - 1));
                let (fx, fy) = (x - x0 as f32, y - y0 as f32);
                (buf[y0 * rw + x0] * (1. - fx) + buf[y0 * rw + x1] * fx) * (1. - fy)
                    + (buf[y1 * rw + x0] * (1. - fx) + buf[y1 * rw + x1] * fx) * fy
            };
            let small_a = blur(3, small);
            let large_a = blur(3, radius);
            for c in 0..3 {
                let s = blur(c, small);
                let b = blur(c, radius);
                for i in 0..n {
                    let u = ((i % w) as f32 + 0.5) / w as f32;
                    let v = ((i / w) as f32 + 0.5) / h as f32;
                    let t = ((self.sample(u, v) - focus).abs() * falloff).clamp(0., 1.);
                    if t <= 0. {
                        continue;
                    }
                    let original = f32::from(rgba[i * 4 + c]) / 255.;
                    let sa = sample(&small_a, u, v);
                    let ba = sample(&large_a, u, v);
                    let near = if sa > 1e-5 {
                        sample(&s, u, v) / sa
                    } else {
                        original
                    };
                    let far = if ba > 1e-5 {
                        sample(&b, u, v) / ba
                    } else {
                        original
                    };
                    let p = if t < 0.5 {
                        original + (near - original) * (t * 2.)
                    } else {
                        near + (far - near) * (2. * t - 1.)
                    };
                    rgba[i * 4 + c] = (p.clamp(0., 1.) * 255.).round() as u8;
                }
            }
            return;
        }
        let color = self.fog_color;
        for (i, p) in rgba.chunks_exact_mut(4).enumerate() {
            let near = self.sample(
                (i % w) as f32 / w as f32 + 0.5 / w as f32,
                (i / w) as f32 / h as f32 + 0.5 / h as f32,
            );
            match self.mode {
                DepthMode::View => {
                    let v = (near * 255.).round() as u8;
                    p[..3].fill(v);
                }
                DepthMode::Fog => {
                    let t = amount * (1. - near).powf(falloff);
                    for c in 0..3 {
                        p[c] = (f32::from(p[c]) * (1. - t) + f32::from(color[c]) * t).round() as u8;
                    }
                }
                DepthMode::Relight => {
                    let u = ((i % w) as f32 + 0.5) / w as f32;
                    let v = ((i / w) as f32 + 0.5) / h as f32;
                    let d = 2. / DEPTH_SIDE as f32;
                    let dx = (self.sample(u + d, v) - self.sample(u - d, v)) * 12. * falloff;
                    let dy = (self.sample(u, v + d) - self.sample(u, v - d)) * 12. * falloff;
                    let angle = self.light_angle.to_radians();
                    let dot = (-dx * angle.cos() - dy * angle.sin() + 0.6)
                        / (dx * dx + dy * dy + 1.).sqrt();
                    let diffuse = (dot - 0.6).clamp(-1., 1.);
                    let gain = 2f32.powf(diffuse * amount * 2.);
                    for channel in &mut p[..3] {
                        *channel = (f32::from(*channel) * gain).clamp(0., 255.).round() as u8;
                    }
                }
                DepthMode::Defocus => {}
            }
        }
    }
}

mod hex_depth {
    use super::*;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    pub fn serialize<S: serde::Serializer>(
        data: &std::sync::Arc<Vec<u16>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let mut text = String::with_capacity(data.len() * 4);
        for v in data.iter() {
            for shift in [12, 8, 4, 0] {
                text.push(char::from(HEX[usize::from((v >> shift) & 15)]));
            }
        }
        s.serialize_str(&text)
    }
    fn digit(b: u8) -> Option<u16> {
        match b {
            b'0'..=b'9' => Some(u16::from(b - b'0')),
            b'a'..=b'f' => Some(u16::from(b - b'a' + 10)),
            b'A'..=b'F' => Some(u16::from(b - b'A' + 10)),
            _ => None,
        }
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<std::sync::Arc<Vec<u16>>, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() != DEPTH_SAMPLES * 4 {
            return Err(serde::de::Error::custom("invalid depth map length"));
        }
        s.as_bytes()
            .chunks_exact(4)
            .map(|p| {
                Some(digit(p[0])? * 4096 + digit(p[1])? * 256 + digit(p[2])? * 16 + digit(p[3])?)
            })
            .collect::<Option<Vec<_>>>()
            .map(std::sync::Arc::new)
            .ok_or_else(|| serde::de::Error::custom("invalid depth map encoding"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_temporal_maps_survive_trim_and_relight_direction_changes_pixels() {
        let mut a = vec![0; DEPTH_SAMPLES];
        for row in a.chunks_exact_mut(DEPTH_SIDE) {
            for (i, p) in row.iter_mut().enumerate() {
                *p = (i * 65535 / (DEPTH_SIDE - 1)) as u16;
            }
        }
        let mut b = a.clone();
        for row in b.chunks_exact_mut(DEPTH_SIDE) {
            row.reverse();
        }
        let effect = DepthEffect::new_sequence(3, vec![a, b]).unwrap();
        assert!(!effect.active_at(2));
        assert!(effect.active_at(3));
        assert!(effect.active_at(4));
        assert!(!effect.active_at(5));
        let copy: DepthEffect =
            serde_json::from_str(&serde_json::to_string(&effect).unwrap()).unwrap();
        assert_eq!(copy, effect);
        let mut shifted = effect.clone();
        shifted.shift(-4);
        assert_eq!(shifted.range(), Some((0, 1)));
        assert!(shifted.select_frame(0));
        assert!(shifted.sample(0.1, 0.5) > 0.8);
        let mut light = effect.clone();
        assert!(light.select_frame(3));
        light.mode = DepthMode::Relight;
        light.amount = 100.;
        light.falloff = 4.;
        let mut one = [100, 100, 100, 90].repeat(32 * 32);
        let mut two = one.clone();
        light.light_angle = 0.;
        light.apply_frame(&mut one, 32, 32);
        light.light_angle = 180.;
        light.apply_frame(&mut two, 32, 32);
        assert_ne!(one, two);
        assert!(one.chunks_exact(4).all(|p| p[3] == 90));
    }

    #[test]
    fn fog_depth_view_and_defocus_use_real_depth_values_and_preserve_alpha() {
        let mut map = vec![0; DEPTH_SAMPLES];
        for row in map.chunks_exact_mut(DEPTH_SIDE) {
            row[DEPTH_SIDE / 2..].fill(u16::MAX);
        }
        let mut effect = DepthEffect::new(map, Some(3)).unwrap();
        effect.amount = 100.;
        effect.falloff = 1.;
        effect.fog_color = [200; 3];
        let mut px = [20, 40, 80, 123].repeat(4);
        effect.apply_frame(&mut px, 4, 1);
        assert_eq!(&px[..4], &[200, 200, 200, 123]);
        assert_eq!(&px[12..], &[20, 40, 80, 123]);
        effect.mode = DepthMode::View;
        effect.apply_frame(&mut px, 4, 1);
        assert_eq!(&px[..4], &[0, 0, 0, 123]);
        assert_eq!(&px[12..], &[255, 255, 255, 123]);
        effect.mode = DepthMode::Defocus;
        effect.focus = 1.;
        effect.falloff = 4.;
        let raw: Vec<u8> = (0..128 * 128)
            .flat_map(|i| {
                let v = if (i % 128 + i / 128) % 2 == 0 { 255 } else { 0 };
                [v, v, v, 123]
            })
            .collect();
        let mut blurred = raw.clone();
        effect.apply_frame(&mut blurred, 128, 128);
        let at = (64 * 128 + 10) * 4;
        let focused = (64 * 128 + 100) * 4;
        assert_ne!(blurred[at], raw[at]);
        assert_eq!(blurred[focused], raw[focused]);
        assert!(blurred.chunks_exact(4).all(|p| p[3] == 123));
        assert!(effect.active_at(3) && !effect.active_at(2));
        let json = serde_json::to_string(&effect).unwrap();
        assert_eq!(serde_json::from_str::<DepthEffect>(&json).unwrap(), effect);
        assert!(json.len() < DEPTH_SAMPLES * 4 + 1000);
        effect.shift(-2);
        assert!(effect.active_at(1));
        effect.shift(-2);
        assert!(!effect.active());
    }
}
