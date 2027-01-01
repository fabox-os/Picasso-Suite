//! The built-in generators: pictures made from a formula (gradients, test patterns, noise,
//! a window, a grid, a countdown, a timecode). A generator is a kind and up to four colours.

use serde::{Deserialize, Serialize};

/// Editable controls with integer values for portable, deterministic project storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneratorSettings {
    /// Relative scale of grid cells, noise and windows.
    pub scale: u16,
    /// Window height relative to its width; percent of default.
    pub height: u16,
    /// Grid line width and window edge softness relative to default.
    pub line_width: u16,
    /// Degrees clockwise; 0 preserves the original gradient orientation.
    pub angle: i16,
    /// Number of seconds in the repeating countdown.
    pub countdown_start: u16,
}
impl Default for GeneratorSettings {
    fn default() -> Self {
        Self {
            scale: 100,
            height: 100,
            line_width: 100,
            angle: 0,
            countdown_start: 10,
        }
    }
}
impl GeneratorSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn sanitized(mut self) -> Self {
        self.scale = self.scale.clamp(10, 400);
        self.height = self.height.clamp(10, 400);
        self.line_width = self.line_width.clamp(10, 400);
        self.angle = self.angle.clamp(-180, 180);
        self.countdown_start = self.countdown_start.clamp(1, 120);
        self
    }
}

/// Clip-local generator keyframe channels. Their base values belong to the media item,
/// while keys belong to a clip, so two uses of one generator can animate independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum GeneratorParam {
    Scale,
    Height,
    LineWidth,
    Angle,
    CountdownStart,
    Color1R,
    Color1G,
    Color1B,
    Color2R,
    Color2G,
    Color2B,
    Color3R,
    Color3G,
    Color3B,
    Color4R,
    Color4G,
    Color4B,
}
impl GeneratorParam {
    pub const ALL: [Self; 17] = [
        Self::Scale,
        Self::Height,
        Self::LineWidth,
        Self::Angle,
        Self::CountdownStart,
        Self::Color1R,
        Self::Color1G,
        Self::Color1B,
        Self::Color2R,
        Self::Color2G,
        Self::Color2B,
        Self::Color3R,
        Self::Color3G,
        Self::Color3B,
        Self::Color4R,
        Self::Color4G,
        Self::Color4B,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Scale => "Generator scale",
            Self::Height => "Generator height",
            Self::LineWidth => "Generator line width",
            Self::Angle => "Gradient angle",
            Self::CountdownStart => "Countdown start",
            Self::Color1R => "Color 1 red",
            Self::Color1G => "Color 1 green",
            Self::Color1B => "Color 1 blue",
            Self::Color2R => "Color 2 red",
            Self::Color2G => "Color 2 green",
            Self::Color2B => "Color 2 blue",
            Self::Color3R => "Color 3 red",
            Self::Color3G => "Color 3 green",
            Self::Color3B => "Color 3 blue",
            Self::Color4R => "Color 4 red",
            Self::Color4G => "Color 4 green",
            Self::Color4B => "Color 4 blue",
        }
    }
    pub fn channel(self) -> Option<(usize, usize)> {
        let i = self as usize;
        if i >= 5 {
            Some(((i - 5) / 3, (i - 5) % 3))
        } else {
            None
        }
    }
    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Scale | Self::Height | Self::LineWidth => (10.0, 400.0),
            Self::Angle => (-180.0, 180.0),
            Self::CountdownStart => (1.0, 120.0),
            _ => (0.0, 255.0),
        }
    }
    pub fn get(self, colors: &[[u8; 3]; 4], settings: GeneratorSettings) -> f32 {
        match self {
            Self::Scale => settings.scale as f32,
            Self::Height => settings.height as f32,
            Self::LineWidth => settings.line_width as f32,
            Self::Angle => settings.angle as f32,
            Self::CountdownStart => settings.countdown_start as f32,
            _ => self.channel().map_or(0.0, |(i, j)| colors[i][j] as f32),
        }
    }
    pub fn put(self, colors: &mut [[u8; 3]; 4], settings: &mut GeneratorSettings, value: f32) {
        let (lo, hi) = self.range();
        let value = value.clamp(lo, hi).round();
        match self {
            Self::Scale => settings.scale = value as u16,
            Self::Height => settings.height = value as u16,
            Self::LineWidth => settings.line_width = value as u16,
            Self::Angle => settings.angle = value as i16,
            Self::CountdownStart => settings.countdown_start = value as u16,
            _ => {
                if let Some((i, j)) = self.channel() {
                    colors[i][j] = value as u8;
                }
            }
        }
    }
}
impl crate::Clip {
    pub fn generator_at(
        &self,
        frame: u64,
        mut colors: [[u8; 3]; 4],
        mut settings: GeneratorSettings,
    ) -> ([[u8; 3]; 4], GeneratorSettings) {
        for track in &self.keyframes {
            if let crate::KeyParam::Generator(param) = track.param {
                if let Some(value) =
                    crate::keyframe::value_at(&track.keys, frame.saturating_sub(self.start))
                {
                    param.put(&mut colors, &mut settings, value);
                }
            }
        }
        (colors, settings.sanitized())
    }
}

/// Which picture a generator makes. The names are stored in project files: do not rename them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeneratorKind {
    /// Four colours, one in each corner.
    FourColorGradient,
    /// From the first colour at the top to the second at the bottom.
    VerticalGradient,
    /// From the first colour at the top left to the second at the bottom right.
    DiagonalGradient,
    /// The first colour in the middle fading to the second at the edge.
    RadialGradient,
    /// Eight full-field colour bars (100 % white, 100 % colours, black).
    FullColorBars,
    /// The eight EBU bars (100 % white, 75 % colours, black).
    EbuBars,
    /// The SMPTE bars of ECR 1-1978: seven 75 % bars, a strip of reversed bars under them, and
    /// the -I, white, +Q and PLUGE row at the bottom.
    StudioBars,
    /// A smooth black-to-white ramp.
    GreyRamp,
    /// Eleven grey steps from black to white.
    GreyScale,
    /// Ten grey steps from black to white.
    TenfoldGrey,
    /// Eight steps of exactly 100 mV of a 700 mV signal.
    #[serde(rename = "steps_100mv")]
    Steps100mV,
    /// Luma, blue difference and red difference ramps, one above the other.
    YcbcrRamp,
    /// The HDR colour bars of ITU-R BT.2111 for HLG, narrow range.
    #[serde(rename = "bt2111_hlg_narrow")]
    Bt2111HlgNarrow,
    /// The HDR colour bars of ITU-R BT.2111 for PQ, narrow range.
    #[serde(rename = "bt2111_pq_narrow")]
    Bt2111PqNarrow,
    /// The HDR colour bars of ITU-R BT.2111 for PQ, full range.
    #[serde(rename = "bt2111_pq_full")]
    Bt2111PqFull,
    /// Grey television noise; a new pattern every frame.
    Noise,
    /// Coloured noise; a new pattern every frame.
    ColorNoise,
    /// Soft clouds that move slowly over time, between the first and second colour.
    NoiseGradient,
    /// Lines on a background, with every fourth line heavier.
    Grid,
    /// A see-through picture with a soft rectangle of colour in the middle.
    WindowRectangle,
    /// A see-through picture with a soft ellipse of colour in the middle.
    WindowEllipse,
    /// A countdown with a sweeping wedge, rings and the number of seconds left.
    Countdown,
    /// The time, burnt in over a transparent picture.
    TimecodeBurnIn,
    /// Stylized overlays for recorded/composited footage, not live cameras or sensor telemetry.
    NightVisionOverlay,
    BinocularsOverlay,
    CctvOverlay,
    DslrOverlay,
    VideoCameraOverlay,
    VideoCallOverlay,
    DroneOverlay,
    /// Deterministic moving particles over transparent background.
    Particles,
}

impl GeneratorKind {
    /// Every generator, in menu order.
    pub const ALL: [GeneratorKind; 31] = [
        GeneratorKind::FourColorGradient,
        GeneratorKind::VerticalGradient,
        GeneratorKind::DiagonalGradient,
        GeneratorKind::RadialGradient,
        GeneratorKind::FullColorBars,
        GeneratorKind::EbuBars,
        GeneratorKind::StudioBars,
        GeneratorKind::GreyRamp,
        GeneratorKind::GreyScale,
        GeneratorKind::TenfoldGrey,
        GeneratorKind::Steps100mV,
        GeneratorKind::YcbcrRamp,
        GeneratorKind::Bt2111HlgNarrow,
        GeneratorKind::Bt2111PqNarrow,
        GeneratorKind::Bt2111PqFull,
        GeneratorKind::Noise,
        GeneratorKind::ColorNoise,
        GeneratorKind::NoiseGradient,
        GeneratorKind::Grid,
        GeneratorKind::WindowRectangle,
        GeneratorKind::WindowEllipse,
        GeneratorKind::Countdown,
        GeneratorKind::TimecodeBurnIn,
        GeneratorKind::NightVisionOverlay,
        GeneratorKind::BinocularsOverlay,
        GeneratorKind::CctvOverlay,
        GeneratorKind::DslrOverlay,
        GeneratorKind::VideoCameraOverlay,
        GeneratorKind::VideoCallOverlay,
        GeneratorKind::DroneOverlay,
        GeneratorKind::Particles,
    ];

    /// The name in menus and in the media pool.
    pub fn label(self) -> &'static str {
        match self {
            GeneratorKind::FourColorGradient => "Four-Color Gradient",
            GeneratorKind::VerticalGradient => "Vertical Gradient",
            GeneratorKind::DiagonalGradient => "Diagonal Gradient",
            GeneratorKind::RadialGradient => "Radial Gradient",
            GeneratorKind::FullColorBars => "Full-Field Color Bars",
            GeneratorKind::EbuBars => "EBU Color Bars",
            GeneratorKind::StudioBars => "Studio Bars",
            GeneratorKind::GreyRamp => "Grey Ramp",
            GeneratorKind::GreyScale => "Grey Scale",
            GeneratorKind::TenfoldGrey => "Tenfold Grey",
            GeneratorKind::Steps100mV => "100 mV Steps",
            GeneratorKind::YcbcrRamp => "YCbCr Ramp",
            GeneratorKind::Bt2111HlgNarrow => "HDR Bars (HLG, Narrow)",
            GeneratorKind::Bt2111PqNarrow => "HDR Bars (PQ, Narrow)",
            GeneratorKind::Bt2111PqFull => "HDR Bars (PQ, Full)",
            GeneratorKind::Noise => "Noise",
            GeneratorKind::ColorNoise => "Color Noise",
            GeneratorKind::NoiseGradient => "Noise Gradient",
            GeneratorKind::Grid => "Grid",
            GeneratorKind::WindowRectangle => "Window (Rectangle)",
            GeneratorKind::WindowEllipse => "Window (Ellipse)",
            GeneratorKind::Countdown => "Countdown",
            GeneratorKind::TimecodeBurnIn => "Timecode Burn-In",
            GeneratorKind::NightVisionOverlay => "Night Vision Overlay",
            GeneratorKind::BinocularsOverlay => "Binoculars Overlay",
            GeneratorKind::CctvOverlay => "CCTV Overlay",
            GeneratorKind::DslrOverlay => "DSLR Viewfinder",
            GeneratorKind::VideoCameraOverlay => "Video Camera Overlay",
            GeneratorKind::VideoCallOverlay => "Video Call Overlay",
            GeneratorKind::DroneOverlay => "Drone Overlay",
            GeneratorKind::Particles => "Particles",
        }
    }

    /// The colours a new generator of this kind starts with. Gradients use all four or the
    /// first two; the window, grid, noise gradient and countdown use the first two (the
    /// second is the colour drawn over the first); the rest ignore them.
    pub fn default_colors(self) -> [[u8; 3]; 4] {
        match self {
            GeneratorKind::FourColorGradient => {
                [[235, 64, 52], [255, 200, 40], [40, 90, 220], [40, 190, 120]]
            }
            GeneratorKind::VerticalGradient | GeneratorKind::DiagonalGradient => {
                [[250, 120, 40], [60, 20, 110], [0; 3], [0; 3]]
            }
            GeneratorKind::RadialGradient => [[255, 255, 255], [0, 0, 0], [0; 3], [0; 3]],
            GeneratorKind::NoiseGradient => [[20, 30, 70], [180, 210, 255], [0; 3], [0; 3]],
            GeneratorKind::Grid => [[0, 0, 0], [255, 255, 255], [0; 3], [0; 3]],
            GeneratorKind::WindowRectangle | GeneratorKind::WindowEllipse => {
                [[0, 0, 0], [255, 255, 255], [0; 3], [0; 3]]
            }
            GeneratorKind::Countdown => [[20, 20, 24], [70, 130, 220], [235, 235, 235], [0; 3]],
            GeneratorKind::TimecodeBurnIn => [[0, 0, 0], [255, 255, 255], [0; 3], [0; 3]],
            GeneratorKind::NightVisionOverlay => [[80, 255, 110], [0, 20, 7], [0; 3], [0; 3]],
            GeneratorKind::DroneOverlay => [[170, 239, 179], [7, 15, 12], [0; 3], [0; 3]],
            GeneratorKind::Particles => [[230, 240, 255], [0; 3], [0; 3], [0; 3]],
            GeneratorKind::VideoCameraOverlay => {
                [[240, 244, 246], [12, 16, 19], [235, 45, 56], [0; 3]]
            }
            GeneratorKind::BinocularsOverlay
            | GeneratorKind::CctvOverlay
            | GeneratorKind::DslrOverlay
            | GeneratorKind::VideoCallOverlay => [[225, 230, 235], [12, 14, 18], [0; 3], [0; 3]],
            _ => [[0; 3]; 4],
        }
    }

    pub fn camera_overlay(self) -> bool {
        matches!(
            self,
            Self::NightVisionOverlay
                | Self::BinocularsOverlay
                | Self::CctvOverlay
                | Self::DslrOverlay
                | Self::VideoCameraOverlay
                | Self::VideoCallOverlay
                | Self::DroneOverlay
        )
    }

    pub fn color_count(self) -> usize {
        match self {
            Self::FourColorGradient => 4,
            Self::Countdown | Self::VideoCameraOverlay => 3,
            Self::VerticalGradient
            | Self::DiagonalGradient
            | Self::RadialGradient
            | Self::NoiseGradient
            | Self::Grid
            | Self::WindowRectangle
            | Self::WindowEllipse
            | Self::TimecodeBurnIn => 2,
            Self::Particles => 1,
            other if other.camera_overlay() => 2,
            _ => 0,
        }
    }
    pub fn supports_param(self, param: GeneratorParam) -> bool {
        use GeneratorParam as P;
        if self == Self::Particles {
            return matches!(
                param,
                P::Scale
                    | P::Height
                    | P::LineWidth
                    | P::Angle
                    | P::Color1R
                    | P::Color1G
                    | P::Color1B
            );
        }
        match param {
            P::Scale => {
                self.camera_overlay()
                    || matches!(
                        self,
                        Self::RadialGradient
                            | Self::Noise
                            | Self::ColorNoise
                            | Self::NoiseGradient
                            | Self::Grid
                            | Self::WindowRectangle
                            | Self::WindowEllipse
                    )
            }
            P::Height => matches!(self, Self::WindowRectangle | Self::WindowEllipse),
            P::LineWidth => {
                self.camera_overlay()
                    || matches!(
                        self,
                        Self::Grid | Self::WindowRectangle | Self::WindowEllipse
                    )
            }
            P::Angle => matches!(self, Self::VerticalGradient | Self::DiagonalGradient),
            P::CountdownStart => self == Self::Countdown,
            _ => param.channel().is_some_and(|(i, _)| i < self.color_count()),
        }
    }

    pub fn param_label(self, param: GeneratorParam) -> &'static str {
        if self == Self::Particles {
            return match param {
                GeneratorParam::Scale => "Particle size (%)",
                GeneratorParam::Height => "Particle count",
                GeneratorParam::LineWidth => "Speed (%)",
                GeneratorParam::Angle => "Direction (°)",
                _ => param.label(),
            };
        }
        param.label()
    }

    /// Whether the picture changes from frame to frame.
    pub fn is_animated(self) -> bool {
        matches!(
            self,
            GeneratorKind::Noise
                | GeneratorKind::ColorNoise
                | GeneratorKind::NoiseGradient
                | GeneratorKind::Countdown
                | GeneratorKind::TimecodeBurnIn
                | GeneratorKind::NightVisionOverlay
                | GeneratorKind::CctvOverlay
                | GeneratorKind::VideoCameraOverlay
                | GeneratorKind::Particles
        )
    }

    /// Finds a kind by its label, ignoring case; `None` when there is no such generator.
    pub fn from_name(name: &str) -> Option<GeneratorKind> {
        let name = name.trim();
        GeneratorKind::ALL
            .into_iter()
            .find(|k| k.label().eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_generator_has_its_own_name_that_reads_back() {
        for k in GeneratorKind::ALL {
            assert_eq!(GeneratorKind::from_name(k.label()), Some(k));
            assert_eq!(
                GeneratorKind::ALL
                    .iter()
                    .filter(|o| o.label() == k.label())
                    .count(),
                1
            );
        }
    }

    #[test]
    fn settings_are_backward_compatible_and_undoable() {
        use crate::{Command, MediaSource, Outcome, Project, Session};
        let source: MediaSource = serde_json::from_str(r#"{"kind":"generator","pattern":"grid","colors":[[0,0,0],[255,255,255],[0,0,0],[0,0,0]]}"#).unwrap();
        let MediaSource::Generator {
            settings, colors, ..
        } = source.clone()
        else {
            panic!()
        };
        assert_eq!(settings, GeneratorSettings::default());
        let mut session = Session::new(Project::new("generator"));
        let Outcome::Media(media) = session
            .dispatch(Command::AddMedia {
                name: "Grid".into(),
                source,
                length: None,
                default_duration: 24,
            })
            .unwrap()
        else {
            panic!()
        };
        let settings = GeneratorSettings {
            scale: 230,
            angle: 45,
            ..Default::default()
        };
        session
            .dispatch(Command::SetGenerator {
                media,
                colors,
                settings,
            })
            .unwrap();
        let edited = session.project().media(media).unwrap().source.clone();
        assert!(matches!(edited, MediaSource::Generator {settings:s,..} if s==settings));
        assert_eq!(
            serde_json::from_str::<MediaSource>(&serde_json::to_string(&edited).unwrap()).unwrap(),
            edited
        );
        assert!(session.undo());
        assert!(
            matches!(session.project().media(media).unwrap().source, MediaSource::Generator {settings:s,..} if s==GeneratorSettings::default())
        );
        assert!(session.redo());
        assert_eq!(session.project().media(media).unwrap().source, edited);
    }

    #[test]
    fn stored_names_are_stable() {
        let json = serde_json::to_string(&GeneratorKind::Steps100mV).unwrap();
        assert_eq!(json, "\"steps_100mv\"");
        let back: GeneratorKind = serde_json::from_str("\"four_color_gradient\"").unwrap();
        assert_eq!(back, GeneratorKind::FourColorGradient);
    }
}
