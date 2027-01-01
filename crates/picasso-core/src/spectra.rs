//! A bounded native-effects split/merge topology. An ordered prefix feeds both branches;
//! the independent branch outputs merge before the remaining serial suffix. This representation
//! cannot express cycles or dangling edges and leaves existing effect/keyframe IDs untouched.
use crate::{Effect, EffectKind, MAX_EFFECTS};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpectraMergeMode {
    #[default]
    Crossfade,
    Over,
    Add,
    Multiply,
    Screen,
    Difference,
}
impl SpectraMergeMode {
    pub const ALL: [Self; 6] = [
        Self::Crossfade,
        Self::Over,
        Self::Add,
        Self::Multiply,
        Self::Screen,
        Self::Difference,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Crossfade => "Crossfade",
            Self::Over => "Foreground over",
            Self::Add => "Add",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
            Self::Difference => "Difference",
        }
    }
}

/// Half-open effect index ranges A=start..split and B=split..end. A or B may be empty (a
/// straight-through branch), but the combined range contains at least one effect.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpectraBranch {
    pub start: usize,
    pub split: usize,
    pub end: usize,
    pub mode: SpectraMergeMode,
    /// Foreground B weight/opacity, in percent. At 0, the merge is exactly branch A.
    pub mix: f32,
}
impl SpectraBranch {
    pub fn new(start: usize, split: usize, end: usize) -> Self {
        Self {
            start,
            split,
            end,
            mode: SpectraMergeMode::Crossfade,
            mix: 50.,
        }
    }
    pub fn contains(self, index: usize) -> bool {
        index >= self.start && index < self.end
    }
    pub fn supports(kind: EffectKind) -> bool {
        !kind.is_temporal() && kind != EffectKind::MotionSmoothing
    }
    pub fn is_valid(self, effects: &[Effect]) -> bool {
        self.start < self.end
            && self.start <= self.split
            && self.split <= self.end
            && self.end <= effects.len().min(MAX_EFFECTS)
            && self.mix.is_finite()
            && (0.0..=100.0).contains(&self.mix)
            && effects[self.start..self.end]
                .iter()
                .all(|effect| Self::supports(effect.kind))
    }
    /// Inserting before the first branch node extends the prefix; inserting after an A or B
    /// node extends that branch (including at the split/end boundary). Otherwise, suffix.
    pub(crate) fn inserted(mut self, index: usize) -> Self {
        if index <= self.start {
            self.start += 1;
            self.split += 1;
            self.end += 1;
        } else if index <= self.split {
            self.split += 1;
            self.end += 1;
        } else if index <= self.end {
            self.end += 1;
        }
        self
    }
    pub(crate) fn removed(mut self, index: usize) -> Option<Self> {
        if index < self.start {
            self.start -= 1;
            self.split -= 1;
            self.end -= 1;
        } else if index < self.split {
            self.split -= 1;
            self.end -= 1;
        } else if index < self.end {
            self.end -= 1;
        }
        (self.start < self.end).then_some(self)
    }
}
