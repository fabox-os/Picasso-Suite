//! How a title comes in: it fades, slides, zooms, pops, types itself out and so on, over a
//! number of milliseconds from the start of its clip. The drawing is in `picasso-render`.

use serde::{Deserialize, Serialize};

/// How a title comes in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleAnimation {
    /// The title is there from the first frame.
    #[default]
    None,
    Fade,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    /// A short slide up while it fades in.
    Rise,
    /// A short slide down while it fades in.
    Drop,
    ZoomIn,
    ZoomOut,
    /// Grows past its size and settles back.
    Pop,
    /// Lands from twice the size, quickly.
    Stamp,
    SpinIn,
    BlurIn,
    /// Uncovered from the left to the right.
    Wipe,
    /// Letter by letter, from the left.
    Typewriter,
    StaggerLetters,
    StaggerWords,
    Flicker,
    GlitchIn,
}

impl TitleAnimation {
    pub const ALL: [Self; 20] = [
        Self::None,
        Self::Fade,
        Self::SlideLeft,
        Self::SlideRight,
        Self::SlideUp,
        Self::SlideDown,
        Self::Rise,
        Self::Drop,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::Pop,
        Self::Stamp,
        Self::SpinIn,
        Self::BlurIn,
        Self::Wipe,
        Self::Typewriter,
        Self::StaggerLetters,
        Self::StaggerWords,
        Self::Flicker,
        Self::GlitchIn,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Fade => "Fade",
            Self::SlideLeft => "Slide Left",
            Self::SlideRight => "Slide Right",
            Self::SlideUp => "Slide Up",
            Self::SlideDown => "Slide Down",
            Self::Rise => "Rise",
            Self::Drop => "Drop",
            Self::ZoomIn => "Zoom In",
            Self::ZoomOut => "Zoom Out",
            Self::Pop => "Pop",
            Self::Stamp => "Stamp",
            Self::SpinIn => "Spin In",
            Self::BlurIn => "Blur In",
            Self::Wipe => "Wipe",
            Self::Typewriter => "Typewriter",
            Self::StaggerLetters => "Stagger Letters",
            Self::StaggerWords => "Stagger Words",
            Self::Flicker => "Flicker",
            Self::GlitchIn => "Glitch In",
        }
    }
}

/// Optical and layout treatments for titles. All are rendered by Picasso itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleLook {
    #[default]
    Plain,
    LowerThird,
    Scroll,
    Karaoke,
    Neon,
    Chrome,
    Handwritten,
}
impl TitleLook {
    pub const ALL: [Self; 7] = [
        Self::Plain,
        Self::LowerThird,
        Self::Scroll,
        Self::Karaoke,
        Self::Neon,
        Self::Chrome,
        Self::Handwritten,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Plain",
            Self::LowerThird => "Lower Third",
            Self::Scroll => "Scrolling Credits",
            Self::Karaoke => "Karaoke (clip timing)",
            Self::Neon => "Neon",
            Self::Chrome => "Chrome",
            Self::Handwritten => "Handwritten",
        }
    }
}

/// The shortest and longest time a title takes to come in, in milliseconds.
pub const ANIMATION_MS: std::ops::RangeInclusive<u32> = 100..=5000;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_animation_has_its_own_name_and_stored_name() {
        let mut labels = std::collections::HashSet::new();
        for kind in TitleAnimation::ALL {
            assert!(labels.insert(kind.label()), "{kind:?}");
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(serde_json::from_str::<TitleAnimation>(&json).unwrap(), kind);
        }
        assert_eq!(
            serde_json::to_string(&TitleAnimation::SpinIn).unwrap(),
            "\"spin_in\""
        );
        assert_eq!(TitleAnimation::default(), TitleAnimation::None);
    }
}

/// Clip-local typography properties. Values use the same units as TitleText/TextStyle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum TitleParam { Size, X, Y, Opacity, Tracking, LineSpacing, Red, Green, Blue }
impl TitleParam {
    pub const ALL:[Self;9]=[Self::Size,Self::X,Self::Y,Self::Opacity,Self::Tracking,Self::LineSpacing,Self::Red,Self::Green,Self::Blue];
    pub fn label(self)->&'static str { match self {
        Self::Size=>"Title size",Self::X=>"Title X",Self::Y=>"Title Y",Self::Opacity=>"Text opacity",Self::Tracking=>"Letter spacing",Self::LineSpacing=>"Line spacing",Self::Red=>"Text red",Self::Green=>"Text green",Self::Blue=>"Text blue"
    }}
    pub fn range(self)->(f32,f32){match self {
        Self::Size=>(10.,500.),Self::X|Self::Y=>(0.,1000.),Self::Opacity=>(0.,100.),Self::Tracking=>(-300.,1000.),Self::LineSpacing=>(50.,400.),Self::Red|Self::Green|Self::Blue=>(0.,255.)
    }}
    pub fn get(self,t:&crate::TitleText)->f32{match self {
        Self::Size=>t.size as f32,Self::X=>t.x as f32,Self::Y=>t.y as f32,Self::Opacity=>t.style.opacity as f32,Self::Tracking=>t.style.tracking as f32,Self::LineSpacing=>t.style.line_spacing as f32,Self::Red=>f32::from(t.color[0]),Self::Green=>f32::from(t.color[1]),Self::Blue=>f32::from(t.color[2])
    }}
    pub fn put(self,t:&mut crate::TitleText,value:f32){
        let (lo,hi)=self.range();let v=if value.is_finite(){value.clamp(lo,hi).round()}else{return;};
        match self {Self::Size=>t.size=v as u32,Self::X=>t.x=v as u32,Self::Y=>t.y=v as u32,Self::Opacity=>t.style.opacity=v as u32,Self::Tracking=>t.style.tracking=v as i32,Self::LineSpacing=>t.style.line_spacing=v as u32,Self::Red=>t.color[0]=v as u8,Self::Green=>t.color[1]=v as u8,Self::Blue=>t.color[2]=v as u8}
    }
}
impl crate::Clip {
    /// Resolve typography before applying presets and clip motion; shared title media is unchanged.
    pub fn title_at(&self,frame:u64,base:&crate::TitleText)->crate::TitleText {
        let mut title=base.clone();
        for lane in &self.keyframes {
            if let crate::KeyParam::Title(param)=lane.param {
                if let Some(value)=crate::keyframe::value_at(&lane.keys,frame.saturating_sub(self.start)){param.put(&mut title,value);}
            }
        }
        title
    }
}
