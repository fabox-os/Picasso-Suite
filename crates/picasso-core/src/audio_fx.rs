//! The sound effects of a track, as settings: a three-band equaliser and a compressor (the
//! mixer's EQ and Dynamics). The signal processing is in `picasso-audio`.

use serde::{Deserialize, Serialize};

use crate::audio_effect::{AudioEffect, AudioEffectKind, MAX_PARAMS};

/// A three-band equaliser: a low shelf, a bell in the middle and a high shelf.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Equalizer {
    pub enabled: bool,
    /// Each band: its frequency in hertz and its gain in decibels.
    pub low_freq: f32,
    pub low_gain: f32,
    pub mid_freq: f32,
    pub mid_gain: f32,
    /// How narrow the middle band is (0.3 wide to 8 narrow).
    pub mid_q: f32,
    pub high_freq: f32,
    pub high_gain: f32,
}

impl Default for Equalizer {
    fn default() -> Self {
        Self {
            enabled: false,
            low_freq: 100.0,
            low_gain: 0.0,
            mid_freq: 1000.0,
            mid_gain: 0.0,
            mid_q: 1.0,
            high_freq: 8000.0,
            high_gain: 0.0,
        }
    }
}

/// The most a band boosts or cuts, in decibels.
pub const EQ_RANGE_DB: f32 = 20.0;

fn finite(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

impl Equalizer {
    /// Whether it changes the sound.
    pub fn is_active(&self) -> bool {
        self.enabled && (self.low_gain != 0.0 || self.mid_gain != 0.0 || self.high_gain != 0.0)
    }

    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        self.low_freq = finite(self.low_freq, d.low_freq).clamp(20.0, 1000.0);
        self.mid_freq = finite(self.mid_freq, d.mid_freq).clamp(100.0, 10_000.0);
        self.high_freq = finite(self.high_freq, d.high_freq).clamp(1000.0, 20_000.0);
        self.mid_q = finite(self.mid_q, d.mid_q).clamp(0.3, 8.0);
        for g in [&mut self.low_gain, &mut self.mid_gain, &mut self.high_gain] {
            *g = finite(*g, 0.0).clamp(-EQ_RANGE_DB, EQ_RANGE_DB);
        }
        self
    }
}

/// A compressor: above the threshold the level rises only 1/ratio as fast.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Compressor {
    pub enabled: bool,
    /// In dBFS.
    pub threshold: f32,
    pub ratio: f32,
    /// How fast it reacts and lets go, in milliseconds.
    pub attack_ms: f32,
    pub release_ms: f32,
    /// Gain added after it, in decibels.
    pub makeup: f32,
}

impl Default for Compressor {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold: -20.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            makeup: 0.0,
        }
    }
}

impl Compressor {
    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        self.threshold = finite(self.threshold, d.threshold).clamp(-60.0, 0.0);
        self.ratio = finite(self.ratio, d.ratio).clamp(1.0, 20.0);
        self.attack_ms = finite(self.attack_ms, d.attack_ms).clamp(0.1, 200.0);
        self.release_ms = finite(self.release_ms, d.release_ms).clamp(5.0, 2000.0);
        self.makeup = finite(self.makeup, 0.0).clamp(0.0, 24.0);
        self
    }

    /// How much the level is lowered (in dB, 0 or less) for an input level of `db`.
    pub fn reduction_db(&self, db: f32) -> f32 {
        if db <= self.threshold {
            0.0
        } else {
            (self.threshold + (db - self.threshold) / self.ratio) - db
        }
    }
}

/// The most sound effects one track can carry.
pub const MAX_CHAIN: usize = 8;
/// The longest deliberate extension after a track's final clip.
pub const MAX_TAIL_SECONDS: f64 = 10.0;

/// Absolute timeline position in mixer samples (48 kHz), not source-media time. This keeps
/// automation at the same real time if the timeline frame rate changes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioFxKey {
    pub sample: u64,
    pub value: f32,
}

/// One automatable knob on a track effect, with bounded ordered points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioFxLane {
    pub effect: usize,
    pub knob: usize,
    pub kind: AudioEffectKind,
    pub keys: Vec<AudioFxKey>,
}

pub const MAX_AUDIO_FX_KEYS: usize = 256;
const MAX_AUDIO_FX_LANES: usize = MAX_CHAIN * MAX_PARAMS;
const MAX_AUDIO_FX_SAMPLE: u64 = 1 << 60;

impl AudioFxLane {
    /// Linear interpolation, holding the first/last value outside the keyed interval.
    pub fn value_at(&self, sample: u64) -> Option<f32> {
        let first = self.keys.first()?;
        let upper = self.keys.partition_point(|key| key.sample <= sample);
        if upper == 0 {
            return Some(first.value);
        }
        let a = self.keys[upper - 1];
        let Some(b) = self.keys.get(upper) else {
            return Some(a.value);
        };
        let f = (sample - a.sample) as f64 / (b.sample - a.sample).max(1) as f64;
        Some((f64::from(a.value) + (f64::from(b.value) - f64::from(a.value)) * f) as f32)
    }

    fn sanitized(mut self, chain: &[AudioEffect]) -> Option<Self> {
        let effect = chain.get(self.effect)?;
        if effect.kind != self.kind {
            return None;
        }
        let spec = effect.kind.params().get(self.knob)?;
        self.keys
            .retain(|key| key.value.is_finite() && key.sample <= MAX_AUDIO_FX_SAMPLE);
        for key in &mut self.keys {
            key.value = key.value.clamp(spec.min, spec.max);
        }
        self.keys.sort_by_key(|key| key.sample);
        self.keys.dedup_by_key(|key| key.sample);
        self.keys.truncate(MAX_AUDIO_FX_KEYS);
        (!self.keys.is_empty()).then_some(self)
    }
}

/// The effects of one track.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackFx {
    pub eq: Equalizer,
    pub dynamics: Compressor,
    /// The sound effects (reverb, echo, voice changers...), run in this order after the EQ and
    /// the compressor.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chain: Vec<AudioEffect>,
    /// Explicitly extend the timeline for the decay of wet delay/reverb effects. Off by default
    /// to keep the duration of existing edits unchanged.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ring_out: bool,
    /// Track effect knob keyframes; older projects and static presets omit the collection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<AudioFxLane>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl TrackFx {
    pub fn is_plain(&self) -> bool {
        !self.eq.is_active() && !self.dynamics.enabled && self.chain.is_empty()
    }

    pub fn lane(&self, effect: usize, knob: usize) -> Option<&AudioFxLane> {
        let kind = self.chain.get(effect)?.kind;
        self.automation
            .iter()
            .find(|lane| lane.effect == effect && lane.knob == knob && lane.kind == kind)
    }

    pub fn effect_value_at(&self, effect: usize, knob: usize, sample: u64) -> Option<f32> {
        let item = self.chain.get(effect)?;
        item.kind.params().get(knob)?;
        self.lane(effect, knob)
            .and_then(|l| l.value_at(sample))
            .or(Some(item.params[knob]))
    }

    /// Adds/replaces a key at an exact timeline sample, enforcing the per-knob point limit.
    pub fn set_effect_key(&mut self, effect: usize, knob: usize, sample: u64, value: f32) -> bool {
        let Some(item) = self.chain.get(effect) else {
            return false;
        };
        let Some(spec) = item.kind.params().get(knob) else {
            return false;
        };
        if !value.is_finite() || sample > MAX_AUDIO_FX_SAMPLE {
            return false;
        }
        let index = self
            .automation
            .iter()
            .position(|lane| lane.effect == effect && lane.knob == knob && lane.kind == item.kind);
        let index = match index {
            Some(n) => n,
            None => {
                if self.automation.len() >= MAX_AUDIO_FX_LANES {
                    return false;
                }
                self.automation.push(AudioFxLane {
                    effect,
                    knob,
                    kind: item.kind,
                    keys: Vec::new(),
                });
                self.automation.len() - 1
            }
        };
        let keys = &mut self.automation[index].keys;
        let key = AudioFxKey {
            sample,
            value: value.clamp(spec.min, spec.max),
        };
        match keys.binary_search_by_key(&sample, |k| k.sample) {
            Ok(n) => keys[n] = key,
            Err(n) => {
                if keys.len() >= MAX_AUDIO_FX_KEYS {
                    return false;
                }
                keys.insert(n, key);
            }
        }
        true
    }

    pub fn remove_effect_key(&mut self, effect: usize, knob: usize, sample: u64) {
        for lane in &mut self.automation {
            if lane.effect == effect && lane.knob == knob {
                lane.keys.retain(|key| key.sample != sample);
            }
        }
        self.automation.retain(|lane| !lane.keys.is_empty());
    }

    pub fn clear_effect_lane(&mut self, effect: usize, knob: usize) {
        self.automation
            .retain(|lane| !(lane.effect == effect && lane.knob == knob));
    }

    pub fn clear_effect_keys(&mut self, effect: usize) {
        self.automation.retain(|lane| lane.effect != effect);
    }

    /// Move automation with the effect rather than accidentally animating a reordered neighbour.
    pub fn swap_effects(&mut self, a: usize, b: usize) {
        if a >= self.chain.len() || b >= self.chain.len() {
            return;
        }
        self.chain.swap(a, b);
        for lane in &mut self.automation {
            if lane.effect == a {
                lane.effect = b;
            } else if lane.effect == b {
                lane.effect = a;
            }
        }
    }
    pub fn remove_effect(&mut self, index: usize) {
        if index >= self.chain.len() {
            return;
        }
        self.chain.remove(index);
        self.clear_effect_keys(index);
        for lane in &mut self.automation {
            if lane.effect > index {
                lane.effect -= 1;
            }
        }
    }

    /// The sampled knob state, from the static values and all valid keyed lanes. Reuses the
    /// caller's small buffer for every audio segment, avoiding allocation after the first.
    pub fn effects_at(&self, sample: u64, out: &mut Vec<AudioEffect>) {
        out.clear();
        out.extend_from_slice(&self.chain);
        for lane in &self.automation {
            if let Some(effect) = out.get_mut(lane.effect) {
                if effect.kind == lane.kind && lane.knob < effect.kind.params().len() {
                    if let Some(value) = lane.value_at(sample) {
                        effect.params[lane.knob] = value;
                    }
                }
            }
        }
    }

    /// Bounded natural decay time for the serial chain. Each effect is estimated from its real
    /// delay/feedback values. Serial wet stages can each contribute their own delay.
    pub fn natural_tail_seconds(&self) -> f64 {
        self.chain
            .iter()
            .take(MAX_CHAIN)
            .enumerate()
            .map(|(index, fx)| {
                // Bound for the greatest wet delay/feedback values anywhere in this lane.
                let mut largest = *fx;
                for lane in &self.automation {
                    if lane.effect == index
                        && lane.kind == fx.kind
                        && lane.knob < fx.kind.params().len()
                    {
                        if let Some(key) = lane
                            .keys
                            .iter()
                            .max_by(|a, b| a.value.abs().total_cmp(&b.value.abs()))
                        {
                            largest.params[lane.knob] = key.value;
                        }
                    }
                }
                largest.tail_seconds()
            })
            .sum::<f64>()
            .clamp(0.0, MAX_TAIL_SECONDS)
    }

    pub fn ring_out_seconds(&self) -> f64 {
        if self.ring_out {
            self.natural_tail_seconds()
        } else {
            0.0
        }
    }

    pub fn sanitized(self) -> Self {
        let ring_out = self.ring_out && !self.chain.is_empty();
        let chain: Vec<_> = self
            .chain
            .into_iter()
            .take(MAX_CHAIN)
            .map(AudioEffect::sanitized)
            .collect();
        let mut automation: Vec<_> = self
            .automation
            .into_iter()
            .take(MAX_AUDIO_FX_LANES)
            .filter_map(|lane| lane.sanitized(&chain))
            .collect();
        automation.sort_by_key(|lane| (lane.effect, lane.knob));
        automation.dedup_by_key(|lane| (lane.effect, lane.knob));
        Self {
            ring_out,
            eq: self.eq.sanitized(),
            dynamics: self.dynamics.sanitized(),
            chain,
            automation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_keyframes_interpolate_roundtrip_reorder_and_are_bounded() {
        let mut fx = TrackFx::default();
        fx.chain.push(AudioEffect::new(AudioEffectKind::Echo));
        fx.chain.push(AudioEffect::new(AudioEffectKind::Limiter));
        assert!(fx.set_effect_key(1, 0, 0, 0.0));
        assert!(fx.set_effect_key(1, 0, 48_000, 12.0));
        assert_eq!(fx.effect_value_at(1, 0, 24_000), Some(6.0));
        assert_eq!(fx.effect_value_at(1, 0, 100_000), Some(12.0));
        assert!(!fx.set_effect_key(1, 0, 100, f32::NAN));
        assert!(!fx.set_effect_key(1, 9, 100, 2.0));
        let saved = serde_json::to_string(&fx).unwrap();
        let mut reopened: TrackFx = serde_json::from_str(&saved).unwrap();
        reopened = reopened.sanitized();
        assert_eq!(reopened, fx);
        reopened.swap_effects(0, 1);
        assert_eq!(reopened.chain[0].kind, AudioEffectKind::Limiter);
        assert_eq!(reopened.effect_value_at(0, 0, 24_000), Some(6.0));
        assert!(reopened.lane(1, 0).is_none());
        reopened.remove_effect(1);
        assert_eq!(reopened.effect_value_at(0, 0, 24_000), Some(6.0));
        reopened.remove_effect_key(0, 0, 0);
        assert_eq!(reopened.effect_value_at(0, 0, 0), Some(12.0));
        reopened.remove_effect_key(0, 0, 48_000);
        assert_eq!(reopened.effect_value_at(0, 0, 24_000), Some(0.0));
        assert!(reopened.automation.is_empty());
        assert!(serde_json::from_str::<TrackFx>("{}")
            .unwrap()
            .automation
            .is_empty());
    }

    #[test]
    fn settings_are_kept_in_range() {
        let eq = Equalizer {
            low_gain: 99.0,
            mid_q: f32::NAN,
            high_freq: 1.0,
            ..Default::default()
        }
        .sanitized();
        assert_eq!((eq.low_gain, eq.mid_q, eq.high_freq), (20.0, 1.0, 1000.0));
        let c = Compressor {
            ratio: 0.0,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(c.ratio, 1.0);
        let c = Compressor::default();
        assert_eq!(c.reduction_db(-30.0), 0.0);
        // 8 dB over a 4:1 threshold comes out 2 dB over: 6 dB less.
        assert_eq!(c.reduction_db(-12.0), -6.0);
        assert!(TrackFx::default().is_plain());
    }
}
