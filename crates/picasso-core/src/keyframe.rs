//! Keyframes: a clip property that changes over the clip. Each animated property has its own
//! list of keyframes (frames counted from the clip's first frame); between two keyframes the
//! value moves in a straight line (or eases in and out), before the first and after the last it
//! holds.

use crate::easing::KeyCurve;
use serde::{Deserialize, Serialize};

use crate::project::{Clip, Transform};

/// The most keyframes one property keeps.
pub const MAX_KEYFRAMES: usize = 1000;

/// A native effect's numeric controls. The clip owns their tracks; effects themselves remain Copy.
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash,PartialOrd,Ord,Serialize,Deserialize)]
pub enum EffectProperty { Amount, Param(u8) }
impl EffectProperty {
    pub const ALL:[Self;10]=[Self::Amount,Self::Param(0),Self::Param(1),Self::Param(2),Self::Param(3),Self::Param(4),Self::Param(5),Self::Param(6),Self::Param(7),Self::Param(8)];
    pub fn label(self)->&'static str {
        match self {Self::Amount=>"Effect amount",Self::Param(0)=>"Effect parameter 1",Self::Param(1)=>"Effect parameter 2",Self::Param(2)=>"Effect parameter 3",Self::Param(3)=>"Effect parameter 4",Self::Param(4)=>"Effect parameter 5",Self::Param(5)=>"Effect parameter 6",Self::Param(6)=>"Effect parameter 7",Self::Param(7)=>"Effect parameter 8",_=>"Effect parameter 9"}
    }
    /// The actual controls for this kind, matching the renderer and inspector. No unused slots.
    pub fn descriptor(self,kind:crate::EffectKind)->Option<(&'static str,f32,f32)> {
        use crate::EffectKind as K;
        if self==Self::Amount {
            return (!matches!(kind,K::Collage2x2|K::Collage3x3|K::Collage4x4)).then_some(("Amount",0.0,100.0));
        }
        let Self::Param(i)=self else{return None;};
        if let Some(&(name,lo,hi,_))=kind.parameter_specs().get(usize::from(i)){
            return Some((name,lo,hi));
        }
        let controls:&[(&str,f32,f32)]=match kind {
            K::RgbMixer=>&[("Red→Red",0.0,2.0),("Red→Green",0.0,2.0),("Red→Blue",0.0,2.0),("Green→Red",0.0,2.0),("Green→Green",0.0,2.0),("Green→Blue",0.0,2.0),("Blue→Red",0.0,2.0),("Blue→Green",0.0,2.0),("Blue→Blue",0.0,2.0)],
            K::ColorTemperature=>&[("Temperature", -100.0,100.0)],
            K::DirectionalBlur=>&[("Angle",0.0,359.0)],
            K::DropShadow=>&[("Offset X",-100.0,100.0),("Offset Y",-100.0,100.0),("Softness",0.0,100.0),("Shadow red",0.0,1.0),("Shadow green",0.0,1.0),("Shadow blue",0.0,1.0)],
            K::Collage2x2|K::Collage3x3|K::Collage4x4=>&[("Columns",1.0,8.0),("Rows",1.0,8.0),("Spacing",0.0,160.0),("Corner radius",0.0,160.0),("Fit mode",0.0,2.0)],
            K::ColorPalette=>&[("Swatches",2.0,8.0),("Strip height",0.03,0.4),("Position",0.0,1.0)],
            K::DustBuster=>&[("Center X",0.0,1.0),("Center Y",0.0,1.0),("Radius X",0.005,0.45),("Radius Y",0.005,0.45),("Feather",0.0,1.0)],
            K::PatchReplacer=>&[("Center X",0.0,1.0),("Center Y",0.0,1.0),("Radius X",0.005,0.45),("Radius Y",0.005,0.45),("Feather",0.0,1.0),("Source X",0.0,1.0),("Source Y",0.0,1.0)],
            K::CustomKeyColor|K::Custom3dKey=>&[("Key red",0.0,1.0),("Key green",0.0,1.0),("Key blue",0.0,1.0),("Softness",0.0,1.0),("Spill removal",0.0,1.0),("Output mode",0.0,2.0)],
            K::CustomHslKey=>&[("Key red",0.0,1.0),("Key green",0.0,1.0),("Key blue",0.0,1.0),("Softness",0.0,1.0),("Spill removal",0.0,1.0),("Output mode",0.0,2.0),("Minimum saturation",0.0,1.0)],
            _=>&[],
        };
        controls.get(usize::from(i)).copied()
    }
    pub fn get(self,e:crate::Effect)->f32{
        match self {
            Self::Amount=>e.amount,
            Self::Param(i)=>e.expanded_params().or_else(||e.collage_params()).unwrap_or(e.params).get(usize::from(i)).copied().unwrap_or(0.0),
        }
    }
    pub fn set(self,e:&mut crate::Effect,value:f32){
        let Some((_,lo,hi))=self.descriptor(e.kind)else{return;};
        let value=value.clamp(lo,hi);
        match self {
            Self::Amount=>e.amount=value,
            Self::Param(i)=>{
                if let Some(params)=e.expanded_params().or_else(||e.collage_params()){
                    e.params=params;e.params[8]=1.0;
                    if e.collage_params().is_some(){e.amount=100.0;}
                }
                if let Some(p)=e.params.get_mut(usize::from(i)){*p=value;}
            }
        }
        *e=e.sanitized();
    }
}

/// The properties of a clip that can be animated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum KeyParam {
    Opacity,
    PositionX,
    PositionY,
    /// Width and height together.
    Zoom,
    Rotation,
    Generator(crate::GeneratorParam),
    Title(crate::TitleParam),
    Effect { index:u8, property:EffectProperty },
}

impl KeyParam {
    pub const ALL: [Self; 5] = [
        Self::Opacity,
        Self::PositionX,
        Self::PositionY,
        Self::Zoom,
        Self::Rotation,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Opacity => "Opacity",
            Self::PositionX => "Position X",
            Self::PositionY => "Position Y",
            Self::Zoom => "Zoom",
            Self::Rotation => "Rotation",
            Self::Generator(param)=>param.label(),
            Self::Title(param)=>param.label(),
            Self::Effect{property,..}=>property.label(),
        }
    }

    /// The values the property can take.
    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Opacity => (0.0, 1.0),
            Self::PositionX | Self::PositionY => (-4.0, 4.0),
            Self::Zoom => (0.01, 16.0),
            Self::Rotation => (-3600.0, 3600.0),
            Self::Generator(param)=>param.range(),
            Self::Title(param)=>param.range(),
            Self::Effect{property:EffectProperty::Amount,..}=>(0.0,100.0),
            Self::Effect{..}=>(-1500.0,1500.0),
        }
    }

    /// The property's value on a clip that is not animated.
    pub fn base(self, clip: &Clip) -> f32 {
        let t = &clip.transform;
        match self {
            Self::Opacity => clip.opacity,
            Self::PositionX => t.x,
            Self::PositionY => t.y,
            Self::Zoom => (t.scale_x + t.scale_y) * 0.5,
            Self::Rotation => t.rotation,
            Self::Generator(param)=>param.get(&[[0;3];4],Default::default()),
            Self::Title(param)=>param.get(&crate::TitleText::default()),
            Self::Effect{index,property}=>clip.effects.get(usize::from(index)).map_or(0.0,|e|property.get(*e)),
        }
    }

    fn apply(self, value: f32, opacity: &mut f32, t: &mut Transform) {
        match self {
            Self::Opacity => *opacity = value,
            Self::PositionX => t.x = value,
            Self::PositionY => t.y = value,
            Self::Zoom => (t.scale_x, t.scale_y) = (value, value),
            Self::Rotation => t.rotation = value,
            Self::Generator(_)|Self::Title(_)|Self::Effect{..}=>{},
        }
    }
}

/// A value at a frame of the clip.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    pub at: u64,
    pub value: f32,
    /// Eases in and out of this keyframe (slow near it) instead of moving at an even rate.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ease: bool,
    /// How the value moves from this keyframe to the next one (a straight line unless set).
    #[serde(default, skip_serializing_if = "KeyCurve::is_linear")]
    pub curve: KeyCurve,
}

/// The keyframes of one property, in time order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyTrack {
    pub param: KeyParam,
    pub keys: Vec<Keyframe>,
}

/// The value of `keys` (in time order, not empty) at clip frame `at`.
pub fn value_at(keys: &[Keyframe], at: u64) -> Option<f32> {
    let first = keys.first()?;
    if at <= first.at {
        return Some(first.value);
    }
    for pair in keys.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if at <= b.at {
            let span = (b.at - a.at).max(1) as f32;
            let t = (at - a.at) as f32 / span;
            return Some(segment_curve(a, b).interpolate(a.value, b.value, t));
        }
    }
    keys.last().map(|k| k.value)
}

fn segment_curve(a: Keyframe, b: Keyframe) -> KeyCurve {
    if a.curve.is_linear() && (a.ease || b.ease) {
        KeyCurve::Smooth
    } else {
        a.curve
    }
}

impl KeyTrack {
    /// The same track with its keyframes in order, one per frame, in range.
    pub fn sanitized(mut self) -> Self {
        let (lo, hi) = self.param.range();
        self.keys.retain(|k| k.value.is_finite());
        for k in &mut self.keys {
            k.value = k.value.clamp(lo, hi);
            if !k.curve.valid() {
                k.curve = KeyCurve::Linear;
            }
        }
        self.keys.sort_by_key(|k| k.at);
        self.keys.dedup_by_key(|k| k.at);
        self.keys.truncate(MAX_KEYFRAMES);
        self
    }
}

impl Clip {
    pub fn effect_at(&self,index:usize,frame:u64)->Option<crate::Effect>{
        let mut effect=*self.effects.get(index)?;
        for property in EffectProperty::ALL {
            if let Some(value)=self.keys(KeyParam::Effect{index:index as u8,property}).and_then(|keys|value_at(keys,frame.saturating_sub(self.start))){
                property.set(&mut effect,value);
            }
        }
        Some(effect)
    }
    /// Keep a key track paired with the same effect when its index moves.
    pub fn remap_effect_keys(&mut self,mut remap:impl FnMut(usize)->Option<usize>){
        self.keyframes.retain_mut(|track|{
            if let KeyParam::Effect{index,property}=track.param {
                let Some(new)=remap(usize::from(index)) else{return false;};
                if new>=crate::MAX_EFFECTS{return false;}
                track.param=KeyParam::Effect{index:new as u8,property};
            }
            true
        });
        self.keyframes.sort_by_key(|t|t.param);
    }

    /// The keyframes of `param`, if it is animated.
    pub fn keys(&self, param: KeyParam) -> Option<&[Keyframe]> {
        self.keyframes
            .iter()
            .find(|t| t.param == param && !t.keys.is_empty())
            .map(|t| t.keys.as_slice())
    }

    /// The value of `param` at timeline frame `frame`.
    pub fn value_at(&self, param: KeyParam, frame: u64) -> f32 {
        let (lo, hi) = param.range();
        self.keys(param)
            .and_then(|k| value_at(k, frame.saturating_sub(self.start)))
            // A curve that overshoots (back, elastic) stays inside what the property can be.
            .map(|v| v.clamp(lo, hi))
            .unwrap_or_else(|| param.base(self))
    }

    /// The clip's opacity and transform at timeline frame `frame`, with its keyframes.
    pub fn animated(&self, frame: u64) -> (f32, Transform) {
        let (mut opacity, mut t) = (self.opacity, self.transform);
        for track in &self.keyframes {
            if let Some(v) = value_at(&track.keys, frame.saturating_sub(self.start)) {
                let (lo, hi) = track.param.range();
                track.param.apply(v.clamp(lo, hi), &mut opacity, &mut t);
            }
        }
        (opacity, t)
    }

    pub fn opacity_at(&self, frame: u64) -> f32 {
        self.animated(frame).0
    }

    pub fn transform_at(&self, frame: u64) -> Transform {
        self.animated(frame).1
    }

    /// Moves the keyframes `delta` frames later (earlier when negative), as when the clip's
    /// first frame moves within its media. What falls before the clip's start is replaced by a
    /// keyframe at its start holding the value there, so the animation shown does not change.
    pub fn shift_keys(&mut self, delta: i64) {
        self.grade.animation.shift(delta);
        for node in &mut self.nodes { node.animation.shift(delta); }
        for grade in std::iter::once(&mut self.grade).chain(&mut self.nodes) {
            if let Some(depth)=grade.depth.as_mut(){depth.shift(delta);}
            for window in &mut grade.windows {window.shift_raster_motion(delta);}
        }
        // Tracking was measured on the clip's original frame grid. A split or head trim
        // advances that grid; extending into unmeasured footage invalidates the path.
        for track in &mut self.tracking_data {
            if delta < 0 {
                let drop = (delta.unsigned_abs() as usize).min(track.analyzed_frames.len());
                track.analyzed_frames.drain(..drop);
                for (i, frame) in track.analyzed_frames.iter_mut().enumerate() {
                    frame.frame_number = i as i64;
                }
            } else if delta > 0 {
                track.analyzed_frames.clear();
            }
        }
        for effect in &mut self.ofx_effects {
            effect.shift_keys(delta);
        }
        for track in &mut self.keyframes {
            let mut boundary = None;
            if delta < 0 {
                let cut = delta.unsigned_abs();
                // An existing key at the cut keeps its own curve and ease flag.
                if track.keys.first().is_some_and(|k| k.at < cut)
                    && !track.keys.iter().any(|k| k.at == cut)
                {
                    if let Some(raw) = value_at(&track.keys, cut) {
                        let (lo, hi) = track.param.range();
                        let stored = raw.clamp(lo, hi);
                        let curve = track
                            .keys
                            .windows(2)
                            .find(|pair| pair[0].at < cut && cut < pair[1].at)
                            .map_or(KeyCurve::Linear, |pair| {
                                let (a, b) = (pair[0], pair[1]);
                                let fraction = (cut - a.at) as f32 / (b.at - a.at) as f32;
                                segment_curve(a, b)
                                    .right_piece(fraction, a.value, b.value, raw, stored)
                            });
                        boundary = Some(Keyframe {
                            at: 0,
                            value: stored,
                            ease: false,
                            curve,
                        });
                    }
                }
            }
            let mut keys: Vec<Keyframe> = track
                .keys
                .iter()
                .filter_map(|k| {
                    let at = k.at as i64 + delta;
                    (at >= 0).then_some(Keyframe {
                        at: at.max(0) as u64,
                        ..*k
                    })
                })
                .collect();
            if let Some(key) = boundary {
                keys.insert(0, key);
            }
            track.keys = keys;
        }
        self.keyframes.retain(|t| !t.keys.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(at: u64, value: f32) -> Keyframe {
        Keyframe {
            at,
            value,
            ease: false,
            curve: KeyCurve::Linear,
        }
    }

    #[test]
    fn values_move_between_keyframes_and_hold_outside() {
        let keys = [k(10, 0.0), k(20, 1.0)];
        assert_eq!(value_at(&keys, 0), Some(0.0));
        assert_eq!(value_at(&keys, 15), Some(0.5));
        assert_eq!(value_at(&keys, 99), Some(1.0));
        let eased = [
            Keyframe {
                ease: true,
                ..k(0, 0.0)
            },
            k(10, 1.0),
        ];
        let v = value_at(&eased, 2).unwrap();
        assert!(v < 0.2, "slow near the eased keyframe: {v}");
        assert_eq!(value_at(&eased, 5), Some(0.5));
        assert_eq!(value_at(&[], 5), None);
    }

    #[test]
    fn a_keyframe_can_ease_along_any_curve_to_the_next() {
        let with = |curve| [Keyframe { curve, ..k(0, 0.0) }, k(10, 1.0)];
        // A jump stays until the next keyframe.
        assert_eq!(value_at(&with(KeyCurve::Hold), 9), Some(0.0));
        assert_eq!(value_at(&with(KeyCurve::Hold), 10), Some(1.0));
        // Ease out is ahead of a straight line at the start, ease in behind it.
        let out = value_at(&with(KeyCurve::Bezier([0.33, 1.0, 0.68, 1.0])), 3).unwrap();
        let slow = value_at(&with(KeyCurve::Bezier([0.32, 0.0, 0.67, 0.0])), 3).unwrap();
        assert!(out > 0.3 && slow < 0.3, "{out} {slow}");
        // Bounce lands on the next value; elastic passes it on the way (so it is not capped).
        assert_eq!(value_at(&with(KeyCurve::BounceOut), 10), Some(1.0));
        assert!((1..10).any(|at| value_at(&with(KeyCurve::ElasticOut), at).unwrap() > 1.0));
        // The curve belongs to the keyframe it starts at: the next keyframe's does not matter.
        let two = [
            k(0, 0.0),
            Keyframe {
                curve: KeyCurve::Hold,
                ..k(10, 1.0)
            },
        ];
        assert_eq!(value_at(&two, 5), Some(0.5));
    }

    #[test]
    fn a_property_stays_inside_its_range_when_a_curve_overshoots() {
        let mut c = crate::Project::demo().tracks[0].clips[0].clone();
        c.start = 0;
        c.keyframes = vec![KeyTrack {
            param: KeyParam::Opacity,
            keys: vec![
                Keyframe {
                    curve: KeyCurve::ElasticOut,
                    ..k(0, 0.0)
                },
                k(10, 1.0),
            ],
        }];
        for frame in 0..=10 {
            let o = c.opacity_at(frame);
            assert!((0.0..=1.0).contains(&o), "frame {frame}: {o}");
        }
    }

    #[test]
    fn shifting_keeps_what_is_shown() {
        let mut c = crate::Project::demo().tracks[0].clips[0].clone();
        c.keyframes = vec![KeyTrack {
            param: KeyParam::Opacity,
            keys: vec![k(0, 0.0), k(10, 1.0)],
        }];
        let before = c.value_at(KeyParam::Opacity, c.start + 6);
        c.shift_keys(-4);
        c.start += 4;
        assert_eq!(c.keys(KeyParam::Opacity).unwrap()[0], k(0, 0.4));
        assert!((c.value_at(KeyParam::Opacity, c.start + 2) - before).abs() < 1e-6);
        let t = KeyTrack {
            param: KeyParam::Zoom,
            keys: vec![k(5, f32::NAN), k(3, 99.0), k(3, 1.0)],
        }
        .sanitized();
        assert_eq!(t.keys, vec![k(3, 16.0)]);
    }

    #[test]
    fn each_curve_keeps_actual_values_after_cut_and_second_cut() {
        let mut original = crate::Project::demo().tracks[0].clips[0].clone();
        original.start = 0;
        original.duration = 90;
        for preset in crate::easing::PRESETS {
            original.keyframes = vec![KeyTrack {
                param: KeyParam::Opacity,
                keys: vec![
                    Keyframe {
                        curve: preset.curve,
                        ..k(0, 0.0)
                    },
                    k(80, 1.0),
                ],
            }];
            // Test multiple cut points, including overshoot and exactly on a key.
            for cut in [1, 17, 29, 53, 79, 80] {
                let mut right = original.clone();
                right.shift_keys(-(cut as i64));
                right.start = cut;
                for at in cut..=80 {
                    assert!(
                        (right.opacity_at(at) - original.opacity_at(at)).abs() < 0.00005,
                        "{} cut {cut} at {at}: {} vs {}",
                        preset.label,
                        right.opacity_at(at),
                        original.opacity_at(at)
                    );
                }
                if cut + 3 < 80 {
                    right.shift_keys(-3);
                    right.start += 3;
                    // A save/load sanitizes the curve descriptors and the clipped boundary values.
                    let json = serde_json::to_string(&right.keyframes).unwrap();
                    right.keyframes = serde_json::from_str::<Vec<KeyTrack>>(&json)
                        .unwrap()
                        .into_iter()
                        .map(KeyTrack::sanitized)
                        .collect();
                    for at in cut + 3..=80 {
                        assert!(
                            (right.opacity_at(at) - original.opacity_at(at)).abs() < 0.00005,
                            "{} twice at {at}: {} vs {}",
                            preset.label,
                            right.opacity_at(at),
                            original.opacity_at(at)
                        );
                    }
                }
            }
        }
        // Cutting exactly on a real intermediate key retains that key's outgoing curve.
        original.keyframes = vec![KeyTrack {
            param: KeyParam::Opacity,
            keys: vec![
                k(0, 0.0),
                Keyframe {
                    curve: KeyCurve::BounceOut,
                    ..k(40, 0.5)
                },
                k(80, 1.0),
            ],
        }];
        let mut right = original.clone();
        right.shift_keys(-40);
        right.start = 40;
        assert_eq!(right.keyframes[0].keys[0].curve, KeyCurve::BounceOut);
        for at in 40..=80 {
            assert!((right.opacity_at(at) - original.opacity_at(at)).abs() < 0.00005);
        }
    }
}
