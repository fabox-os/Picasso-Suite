//! Video effects on a clip's picture, after its grade: blurs (including directional),
//! sharpening, glow and diffusion, mosaic, colour looks, a channel mixer, a white balance shift,
//! a vignette and film grain. Each effect has one strength, 0 to 100; a few also have their own
//! params; sizes are in thousandths of the picture's height, so an effect looks the same at any
//! resolution.

use serde::{Deserialize, Serialize};

use crate::LUMA;

/// The most effects one clip has.
pub const MAX_EFFECTS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectKind {
    GaussianBlur,
    Sharpen,
    Mosaic,
    Invert,
    BlackAndWhite,
    Sepia,
    Glow,
    Vignette,
    FilmGrain,
    /// Adjust the contribution of each source channel to each output channel (3x3 matrix).
    /// The nine params are [R→R, R→G, R→B, G→R, G→G, G→B, B→R, B→G, B→B];
    /// each is 0..2 where 1.0 = full channel passthrough.
    RgbMixer,
    /// Shift the white balance: amount is blend strength (0–100, default 100),
    /// params[0] is temperature shift (-100 = cool/10000K, 0 = neutral/6600K, +100 = warm/3200K).
    ColorTemperature,
    /// Blur along a direction: amount is strength (0–100), params[0] is angle in degrees (0–360).
    DirectionalBlur,
    /// A soft glow: duplicates the picture, blurs it, and blends it back with the original
    /// (screen blend mode), creating a diffusion/halation look.
    Diffusion,
    /// Takes a green screen out of the picture (the strength is how far from the screen's green
    /// a colour is still taken out).
    GreenScreen,
    /// The same for a blue screen.
    BlueScreen,
    Exposure,
    Posterize,
    Vibrance,
    Duotone,
    LumaKey,
    Flicker,
    Twirl,
    Bulge,
    Pinch,
    Kaleidoscope,
    MirrorSplit,
    Tile,
    CameraShake,
    Scanlines,
    Halftone,
    HexagonPixelate,
    DotPixelate,
    PencilSketch,
    Abstraction,
    Prism,
    BoxBlur,
    RadialBlur,
    ZoomBlur,
    TiltShift,
    LensBlur,
    NoiseReduction,
    UnsharpMask,
    FastNoise,
    TexturePop,
    DetailRecovery,
    AnalogDamage,
    FilmDamage,
    JpegDamage,
    LightRays,
    Bloom,
    Halation,
    LensFlare,
    ApertureDiffraction,
    LensReflections,
    LensBarrel,
    LensPincushion,
    Ripple,
    Wave,
    VerticalWave,
    HorizontalBow,
    VerticalBow,
    SquareBulge,
    SquarePinch,
    CornerPinLeft,
    CornerPinRight,
    CornerPinTop,
    CornerPinBottom,
    FreeCornerPin,
    MeshWarper,
    FeatheredCrop,
    FeatheredCropLeft,
    FeatheredCropRight,
    FeatheredCropTop,
    FeatheredCropBottom,
    Collage2x2,
    Collage3x3,
    Collage4x4,
    SharpenEdges,
    SoftenAndSharpen,
    RedScreen,
    MagentaScreen,
    CyanScreen,
    YellowScreen,
    HslKeyRed,
    HslKeyYellow,
    HslKeyGreen,
    HslKeyCyan,
    HslKeyBlue,
    HslKeyMagenta,
    Keyer3dGreen,
    Keyer3dBlue,
    Keyer3dGreenAndBlue,
    Keyer3dRed,
    MatteShrink,
    MatteGrow,
    MatteSoften,
    DespillGreen,
    DespillBlue,
    DespillRed,
    GamutLimiterRec709,
    GamutLimiterP3,
    ContrastPop,
    FringeFixRed,
    FringeFixBlue,
    Defringe,
    FalseColorExposure,
    FalseColorThermal,
    FalseColorRainbow,
    Dehaze,
    Deband,
    DeadPixelFixer,
    Beauty,
    BeautySkin,
    ColoredBorder,
    ColoredBorderRounded,
    ChromaticAberration,
    EdgeDetect,
    EdgeDetectInverted,
    Emboss,
    Stroke,
    StrokeInside,
    Watercolor,
    StylizeRelief,
    StylizeInk,
    StylizeCutout,
    Echo,
    Strobe,
    MotionTrails,
    Smear,
    MotionBlur,
    /// Motion-compensated resampling of fractional source frames; handled before grade.
    MotionSmoothing,
    AudioSpectrumBars,
    AudioWaveformLine,
    FrameReplacerPrevious,
    FrameReplacerNext,
    FrameReplacerMix,
    Deflicker,
    ColorStabilizer,
    DirtRemoval,
    BlockGlitch,
    DigitalGlitch,
    ScanlineGlitch,
    RgbSplit,
    InfiniteZoom,
    Shockwave,
    ZoomPunch,
    FilmBurn,
    LightLeak,
    Super8,
    VhsCrt,
    StarFilter,
    BokehDream,
    Sparkle,
    NeonEdges,
    OilPaint,
    CinematicGrade,
    HueShift,
    Brightness,
    Contrast,
    Gamma,
    Saturation,
    /// A storm in the top of the picture: a pale glow and now and then a bolt of light.
    StormFlash,
    /// The picture shakes on the beat and settles between beats.
    DownbeatJolt,
    /// A frame's dominant colours, displayed as a strip of swatches.
    ColorPalette,
    /// Rebuild a small selected blemish from the edge of its repair region.
    DustBuster,
    /// Replace a selected area with a feathered copy of another part of the picture.
    PatchReplacer,
    /// A user-selected screen colour, with editable softness, spill and matte output.
    CustomKeyColor,
    /// A hue-range key around a picked colour, with adjustable saturation floor.
    CustomHslKey,
    /// A user-selected colour in chroma and luminance space.
    Custom3dKey,
    /// Offset and blur a clip's real alpha silhouette behind the original.
    DropShadow,
    /// Simulate stop-motion capture by holding groups of actual source frames.
    StopMotion,
    /// Green phosphor-style low-light look on the underlying footage (not a sensor simulation).
    NightVision,
}

impl EffectKind {
    pub const ALL: [Self; 172] = [
        Self::GaussianBlur,
        Self::Sharpen,
        Self::Mosaic,
        Self::Invert,
        Self::BlackAndWhite,
        Self::Sepia,
        Self::Glow,
        Self::Vignette,
        Self::FilmGrain,
        Self::RgbMixer,
        Self::ColorTemperature,
        Self::DirectionalBlur,
        Self::Diffusion,
        Self::GreenScreen,
        Self::BlueScreen,
        Self::Exposure,
        Self::Posterize,
        Self::Vibrance,
        Self::Duotone,
        Self::LumaKey,
        Self::Flicker,
        Self::Twirl,
        Self::Bulge,
        Self::Pinch,
        Self::Kaleidoscope,
        Self::MirrorSplit,
        Self::Tile,
        Self::CameraShake,
        Self::Scanlines,
        Self::Halftone,
        Self::HexagonPixelate,
        Self::DotPixelate,
        Self::PencilSketch,
        Self::Abstraction,
        Self::Prism,
        Self::BoxBlur,
        Self::RadialBlur,
        Self::ZoomBlur,
        Self::TiltShift,
        Self::LensBlur,
        Self::NoiseReduction,
        Self::UnsharpMask,
        Self::FastNoise,
        Self::TexturePop,
        Self::DetailRecovery,
        Self::AnalogDamage,
        Self::FilmDamage,
        Self::JpegDamage,
        Self::LightRays,
        Self::Bloom,
        Self::Halation,
        Self::LensFlare,
        Self::ApertureDiffraction,
        Self::LensReflections,
        Self::LensBarrel,
        Self::LensPincushion,
        Self::Ripple,
        Self::Wave,
        Self::VerticalWave,
        Self::HorizontalBow,
        Self::VerticalBow,
        Self::SquareBulge,
        Self::SquarePinch,
        Self::CornerPinLeft,
        Self::CornerPinRight,
        Self::CornerPinTop,
        Self::CornerPinBottom,
        Self::FreeCornerPin,
        Self::MeshWarper,
        Self::FeatheredCrop,
        Self::FeatheredCropLeft,
        Self::FeatheredCropRight,
        Self::FeatheredCropTop,
        Self::FeatheredCropBottom,
        Self::Collage2x2,
        Self::Collage3x3,
        Self::Collage4x4,
        Self::SharpenEdges,
        Self::SoftenAndSharpen,
        Self::RedScreen,
        Self::MagentaScreen,
        Self::CyanScreen,
        Self::YellowScreen,
        Self::HslKeyRed,
        Self::HslKeyYellow,
        Self::HslKeyGreen,
        Self::HslKeyCyan,
        Self::HslKeyBlue,
        Self::HslKeyMagenta,
        Self::Keyer3dGreen,
        Self::Keyer3dBlue,
        Self::Keyer3dGreenAndBlue,
        Self::Keyer3dRed,
        Self::MatteShrink,
        Self::MatteGrow,
        Self::MatteSoften,
        Self::DespillGreen,
        Self::DespillBlue,
        Self::DespillRed,
        Self::GamutLimiterRec709,
        Self::GamutLimiterP3,
        Self::ContrastPop,
        Self::FringeFixRed,
        Self::FringeFixBlue,
        Self::Defringe,
        Self::FalseColorExposure,
        Self::FalseColorThermal,
        Self::FalseColorRainbow,
        Self::Dehaze,
        Self::Deband,
        Self::DeadPixelFixer,
        Self::Beauty,
        Self::BeautySkin,
        Self::ColoredBorder,
        Self::ColoredBorderRounded,
        Self::ChromaticAberration,
        Self::EdgeDetect,
        Self::EdgeDetectInverted,
        Self::Emboss,
        Self::Stroke,
        Self::StrokeInside,
        Self::Watercolor,
        Self::StylizeRelief,
        Self::StylizeInk,
        Self::StylizeCutout,
        Self::Echo,
        Self::Strobe,
        Self::MotionTrails,
        Self::Smear,
        Self::MotionBlur,
        Self::MotionSmoothing,
        Self::AudioSpectrumBars,
        Self::AudioWaveformLine,
        Self::FrameReplacerPrevious,
        Self::FrameReplacerNext,
        Self::FrameReplacerMix,
        Self::Deflicker,
        Self::ColorStabilizer,
        Self::DirtRemoval,
        Self::BlockGlitch,
        Self::DigitalGlitch,
        Self::ScanlineGlitch,
        Self::RgbSplit,
        Self::InfiniteZoom,
        Self::Shockwave,
        Self::ZoomPunch,
        Self::FilmBurn,
        Self::LightLeak,
        Self::Super8,
        Self::VhsCrt,
        Self::StarFilter,
        Self::BokehDream,
        Self::Sparkle,
        Self::NeonEdges,
        Self::OilPaint,
        Self::CinematicGrade,
        Self::HueShift,
        Self::Brightness,
        Self::Contrast,
        Self::Gamma,
        Self::Saturation,
        Self::StormFlash,
        Self::DownbeatJolt,
        Self::ColorPalette,
        Self::DustBuster,
        Self::PatchReplacer,
        Self::CustomKeyColor,
        Self::CustomHslKey,
        Self::Custom3dKey,
        Self::DropShadow,
        Self::StopMotion,
        Self::NightVision,
    ];

    /// Whether the effect reads other frames of the clip, so the compositor has to draw it (it
    /// does nothing in [`Effect::apply`], which has only one picture).
    pub fn is_temporal(self) -> bool {
        matches!(
            self,
            Self::Echo
                | Self::Strobe
                | Self::StopMotion
                | Self::MotionTrails
                | Self::Smear
                | Self::MotionBlur
                | Self::FrameReplacerPrevious
                | Self::FrameReplacerNext
                | Self::FrameReplacerMix
                | Self::Deflicker
                | Self::ColorStabilizer
                | Self::DirtRemoval
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::GaussianBlur => "Gaussian Blur",
            Self::Sharpen => "Sharpen",
            Self::Mosaic => "Mosaic",
            Self::Invert => "Invert Colors",
            Self::BlackAndWhite => "Black and White",
            Self::Sepia => "Sepia",
            Self::Glow => "Glow",
            Self::Vignette => "Vignette",
            Self::FilmGrain => "Film Grain",
            Self::RgbMixer => "RGB Mixer",
            Self::ColorTemperature => "Color Temperature",
            Self::DirectionalBlur => "Directional Blur",
            Self::Diffusion => "Diffusion",
            Self::GreenScreen => "Green Screen",
            Self::BlueScreen => "Blue Screen",
            Self::Exposure => "Exposure",
            Self::Posterize => "Posterize",
            Self::Vibrance => "Vibrance",
            Self::Duotone => "Duotone",
            Self::LumaKey => "Luma Key",
            Self::Flicker => "Flicker",
            Self::Twirl => "Twirl",
            Self::Bulge => "Bulge",
            Self::Pinch => "Pinch",
            Self::Kaleidoscope => "Kaleidoscope",
            Self::MirrorSplit => "Mirror Split",
            Self::Tile => "Tile",
            Self::CameraShake => "Camera Shake",
            Self::Scanlines => "Scanlines",
            Self::Halftone => "Halftone",
            Self::HexagonPixelate => "Hexagon Pixelate",
            Self::DotPixelate => "Dot Pixelate",
            Self::PencilSketch => "Pencil Sketch",
            Self::Abstraction => "Abstraction",
            Self::Prism => "Prism",
            Self::BoxBlur => "Box Blur",
            Self::RadialBlur => "Radial Blur",
            Self::ZoomBlur => "Zoom Blur",
            Self::TiltShift => "Tilt-Shift",
            Self::LensBlur => "Lens Blur",
            Self::NoiseReduction => "Noise Reduction",
            Self::UnsharpMask => "Unsharp Mask",
            Self::FastNoise => "Fast Noise",
            Self::TexturePop => "Texture Pop",
            Self::DetailRecovery => "Detail Recovery",
            Self::AnalogDamage => "Analog Damage",
            Self::FilmDamage => "Film Damage",
            Self::JpegDamage => "JPEG Damage",
            Self::LightRays => "Light Rays",
            Self::Bloom => "Bloom",
            Self::Halation => "Halation",
            Self::LensFlare => "Lens Flare",
            Self::ApertureDiffraction => "Aperture Diffraction",
            Self::LensReflections => "Lens Reflections",
            Self::LensBarrel => "Lens Barrel",
            Self::LensPincushion => "Lens Pincushion",
            Self::Ripple => "Ripple",
            Self::Wave => "Wave",
            Self::VerticalWave => "Vertical Wave",
            Self::HorizontalBow => "Horizontal Bow",
            Self::VerticalBow => "Vertical Bow",
            Self::SquareBulge => "Square Bulge",
            Self::SquarePinch => "Square Pinch",
            Self::CornerPinLeft => "Corner Pin Left",
            Self::CornerPinRight => "Corner Pin Right",
            Self::CornerPinTop => "Corner Pin Top",
            Self::CornerPinBottom => "Corner Pin Bottom",
            Self::FreeCornerPin => "Corner Pin (Free)",
            Self::MeshWarper => "Warper (3×3)",
            Self::FeatheredCrop => "Feathered Crop",
            Self::FeatheredCropLeft => "Feathered Crop Left",
            Self::FeatheredCropRight => "Feathered Crop Right",
            Self::FeatheredCropTop => "Feathered Crop Top",
            Self::FeatheredCropBottom => "Feathered Crop Bottom",
            Self::Collage2x2 => "Collage 2x2",
            Self::Collage3x3 => "Collage 3x3",
            Self::Collage4x4 => "Collage 4x4",
            Self::SharpenEdges => "Sharpen Edges",
            Self::SoftenAndSharpen => "Soften and Sharpen",
            Self::RedScreen => "Red Screen",
            Self::MagentaScreen => "Magenta Screen",
            Self::CyanScreen => "Cyan Screen",
            Self::YellowScreen => "Yellow Screen",
            Self::HslKeyRed => "HSL Key Red",
            Self::HslKeyYellow => "HSL Key Yellow",
            Self::HslKeyGreen => "HSL Key Green",
            Self::HslKeyCyan => "HSL Key Cyan",
            Self::HslKeyBlue => "HSL Key Blue",
            Self::HslKeyMagenta => "HSL Key Magenta",
            Self::Keyer3dGreen => "3D Keyer Green",
            Self::Keyer3dBlue => "3D Keyer Blue",
            Self::Keyer3dGreenAndBlue => "3D Keyer Green and Blue",
            Self::Keyer3dRed => "3D Keyer Red",
            Self::MatteShrink => "Matte Shrink",
            Self::MatteGrow => "Matte Grow",
            Self::MatteSoften => "Matte Soften",
            Self::DespillGreen => "Despill Green",
            Self::DespillBlue => "Despill Blue",
            Self::DespillRed => "Despill Red",
            Self::GamutLimiterRec709 => "Gamut Limiter to Rec. 709",
            Self::GamutLimiterP3 => "Gamut Limiter to DCI-P3",
            Self::ContrastPop => "Contrast Pop",
            Self::FringeFixRed => "Fringe Fix Red",
            Self::FringeFixBlue => "Fringe Fix Blue",
            Self::Defringe => "Defringe",
            Self::FalseColorExposure => "False Color Exposure",
            Self::FalseColorThermal => "False Color Thermal",
            Self::FalseColorRainbow => "False Color Rainbow",
            Self::Dehaze => "Dehaze",
            Self::Deband => "Deband",
            Self::DeadPixelFixer => "Dead Pixel Fixer",
            Self::Beauty => "Beauty",
            Self::BeautySkin => "Beauty Skin Only",
            Self::ColoredBorder => "Colored Border",
            Self::ColoredBorderRounded => "Colored Border Rounded",
            Self::ChromaticAberration => "Chromatic Aberration",
            Self::EdgeDetect => "Edge Detect",
            Self::EdgeDetectInverted => "Edge Detect Inverted",
            Self::Emboss => "Emboss",
            Self::Stroke => "Stroke",
            Self::StrokeInside => "Stroke Inside",
            Self::Watercolor => "Watercolor",
            Self::StylizeRelief => "Stylize Relief",
            Self::StylizeInk => "Stylize Ink Outline",
            Self::StylizeCutout => "Stylize Cutout",
            Self::Echo => "Echo",
            Self::Strobe => "Strobe",
            Self::MotionTrails => "Motion Trails",
            Self::Smear => "Smear",
            Self::MotionBlur => "Motion Blur",
            Self::MotionSmoothing => "Motion Smoothing",
            Self::AudioSpectrumBars => "Audio Spectrum Bars",
            Self::AudioWaveformLine => "Audio Waveform Line",
            Self::FrameReplacerPrevious => "Frame Replacer Previous",
            Self::FrameReplacerNext => "Frame Replacer Next",
            Self::FrameReplacerMix => "Frame Replacer Mix",
            Self::Deflicker => "Deflicker",
            Self::ColorStabilizer => "Color Stabilizer",
            Self::DirtRemoval => "Automatic Dirt Removal",
            Self::BlockGlitch => "Block Glitch",
            Self::DigitalGlitch => "Digital Glitch",
            Self::ScanlineGlitch => "Scanline Glitch",
            Self::RgbSplit => "RGB Split",
            Self::InfiniteZoom => "Infinite Zoom",
            Self::Shockwave => "Shockwave",
            Self::ZoomPunch => "Zoom Punch",
            Self::FilmBurn => "Film Burn",
            Self::LightLeak => "Light Leak",
            Self::Super8 => "Super 8",
            Self::VhsCrt => "VHS and CRT",
            Self::StarFilter => "Star Filter",
            Self::BokehDream => "Bokeh Dream",
            Self::Sparkle => "Sparkle",
            Self::NeonEdges => "Neon Edges",
            Self::OilPaint => "Oil Paint",
            Self::CinematicGrade => "Cinematic Grade",
            Self::HueShift => "Hue Shift",
            Self::Brightness => "Brightness",
            Self::Contrast => "Contrast",
            Self::Gamma => "Gamma",
            Self::Saturation => "Saturation",
            Self::StormFlash => "Storm Flash",
            Self::DownbeatJolt => "Downbeat Jolt",
            Self::ColorPalette => "Color Palette",
            Self::DustBuster => "Dust Buster",
            Self::PatchReplacer => "Patch Replacer",
            Self::CustomKeyColor => "Custom Key Color",
            Self::CustomHslKey => "Custom HSL Key",
            Self::Custom3dKey => "Custom 3D Key",
            Self::DropShadow => "Drop Shadow",
            Self::StopMotion => "Stop Motion",
            Self::NightVision => "Night Vision",
        }
    }

    /// The strength a new effect starts with.
    pub fn default_amount(self) -> f32 {
        match self {
            Self::GaussianBlur => 20.0,
            Self::Sharpen => 50.0,
            Self::Mosaic => 20.0,
            Self::Invert | Self::BlackAndWhite | Self::Sepia => 100.0,
            Self::Glow => 50.0,
            Self::Vignette => 50.0,
            Self::FilmGrain => 30.0,
            Self::RgbMixer => 100.0,
            Self::ColorTemperature => 100.0,
            Self::DirectionalBlur => 50.0,
            Self::Diffusion => 50.0,
            Self::GreenScreen | Self::BlueScreen => 30.0,
            Self::Exposure => 33.0,
            Self::Posterize => 70.0,
            Self::Vibrance => 30.0,
            Self::Duotone => 100.0,
            Self::LumaKey => 20.0,
            Self::Flicker => 30.0,
            Self::Twirl => 50.0,
            Self::Bulge => 50.0,
            Self::Pinch => 50.0,
            Self::Kaleidoscope => 40.0,
            Self::MirrorSplit => 50.0,
            Self::Tile => 50.0,
            Self::CameraShake => 50.0,
            Self::Scanlines => 50.0,
            Self::Halftone => 100.0,
            Self::HexagonPixelate => 40.0,
            Self::DotPixelate => 40.0,
            Self::PencilSketch => 100.0,
            Self::Abstraction => 50.0,
            Self::Prism => 50.0,
            Self::BoxBlur => 15.0,
            Self::RadialBlur => 50.0,
            Self::ZoomBlur => 50.0,
            Self::TiltShift => 50.0,
            Self::LensBlur => 50.0,
            Self::NoiseReduction => 40.0,
            Self::UnsharpMask => 50.0,
            Self::FastNoise => 50.0,
            Self::TexturePop => 40.0,
            Self::DetailRecovery => 40.0,
            Self::AnalogDamage => 50.0,
            Self::FilmDamage => 50.0,
            Self::JpegDamage => 50.0,
            Self::LightRays => 50.0,
            Self::Bloom => 50.0,
            Self::Halation => 50.0,
            Self::LensFlare => 50.0,
            Self::ApertureDiffraction => 50.0,
            Self::LensReflections => 50.0,
            Self::LensBarrel => 50.0,
            Self::LensPincushion => 50.0,
            Self::Ripple => 50.0,
            Self::Wave => 50.0,
            Self::VerticalWave => 50.0,
            Self::HorizontalBow => 50.0,
            Self::VerticalBow => 50.0,
            Self::SquareBulge => 50.0,
            Self::SquarePinch => 50.0,
            Self::CornerPinLeft => 50.0,
            Self::CornerPinRight => 50.0,
            Self::CornerPinTop => 50.0,
            Self::CornerPinBottom => 50.0,
            Self::FreeCornerPin | Self::MeshWarper => 100.0,
            Self::FeatheredCrop => 50.0,
            Self::FeatheredCropLeft => 50.0,
            Self::FeatheredCropRight => 50.0,
            Self::FeatheredCropTop => 50.0,
            Self::FeatheredCropBottom => 50.0,
            Self::Collage2x2 => 50.0,
            Self::Collage3x3 => 50.0,
            Self::Collage4x4 => 50.0,
            Self::SharpenEdges => 50.0,
            Self::SoftenAndSharpen => 50.0,
            Self::RedScreen => 30.0,
            Self::MagentaScreen => 30.0,
            Self::CyanScreen => 30.0,
            Self::YellowScreen => 30.0,
            Self::HslKeyRed => 50.0,
            Self::HslKeyYellow => 50.0,
            Self::HslKeyGreen => 50.0,
            Self::HslKeyCyan => 50.0,
            Self::HslKeyBlue => 50.0,
            Self::HslKeyMagenta => 50.0,
            Self::Keyer3dGreen => 50.0,
            Self::Keyer3dBlue => 50.0,
            Self::Keyer3dGreenAndBlue => 50.0,
            Self::Keyer3dRed => 50.0,
            Self::MatteShrink => 50.0,
            Self::MatteGrow => 50.0,
            Self::MatteSoften => 50.0,
            Self::DespillGreen => 100.0,
            Self::DespillBlue => 100.0,
            Self::DespillRed => 100.0,
            Self::GamutLimiterRec709 => 100.0,
            Self::GamutLimiterP3 => 100.0,
            Self::ContrastPop => 50.0,
            Self::FringeFixRed => 50.0,
            Self::FringeFixBlue => 50.0,
            Self::Defringe => 50.0,
            Self::FalseColorExposure => 100.0,
            Self::FalseColorThermal => 100.0,
            Self::FalseColorRainbow => 100.0,
            Self::Dehaze => 50.0,
            Self::Deband => 50.0,
            Self::DeadPixelFixer => 50.0,
            Self::Beauty => 50.0,
            Self::BeautySkin => 50.0,
            Self::ColoredBorder => 50.0,
            Self::ColoredBorderRounded => 50.0,
            Self::ChromaticAberration => 50.0,
            Self::EdgeDetect => 100.0,
            Self::EdgeDetectInverted => 100.0,
            Self::Emboss => 100.0,
            Self::Stroke => 50.0,
            Self::StrokeInside => 50.0,
            Self::Watercolor => 50.0,
            Self::StylizeRelief => 100.0,
            Self::StylizeInk => 100.0,
            Self::StylizeCutout => 100.0,
            Self::Echo => 50.0,
            Self::Strobe => 50.0,
            Self::MotionTrails => 50.0,
            Self::Smear => 50.0,
            Self::MotionBlur => 50.0,
            Self::MotionSmoothing | Self::AudioSpectrumBars | Self::AudioWaveformLine => 100.0,
            Self::FrameReplacerPrevious => 50.0,
            Self::FrameReplacerNext => 50.0,
            Self::FrameReplacerMix => 50.0,
            Self::Deflicker => 50.0,
            Self::ColorStabilizer => 50.0,
            Self::DirtRemoval => 50.0,
            Self::BlockGlitch => 5e+01,
            Self::DigitalGlitch => 5e+01,
            Self::ScanlineGlitch => 4e+01,
            Self::RgbSplit => 4e+01,
            Self::InfiniteZoom => 6e+01,
            Self::Shockwave => 6e+01,
            Self::ZoomPunch => 6e+01,
            Self::FilmBurn => 5e+01,
            Self::LightLeak => 6e+01,
            Self::Super8 => 7e+01,
            Self::VhsCrt => 5e+01,
            Self::StarFilter => 6e+01,
            Self::BokehDream => 6e+01,
            Self::Sparkle => 6e+01,
            Self::NeonEdges => 7e+01,
            Self::OilPaint => 6e+01,
            Self::CinematicGrade => 6e+01,
            Self::HueShift => 3e+01,
            Self::Brightness => 3e+01,
            Self::Contrast => 3e+01,
            Self::Gamma => 3e+01,
            Self::Saturation => 4e+01,
            Self::StormFlash => 6e+01,
            Self::DownbeatJolt => 5e+01,
            Self::ColorPalette | Self::DustBuster | Self::PatchReplacer => 100.0,
            Self::CustomKeyColor | Self::CustomHslKey | Self::Custom3dKey => 30.0,
            Self::DropShadow=>65.0,
            Self::StopMotion=>25.0,
            Self::NightVision=>100.0,
        }
    }
}

/// One effect of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: EffectKind,
    /// The strength, 0 to 100.
    pub amount: f32,
    #[serde(default = "on")]
    pub enabled: bool,
    /// Extra parameters for effects that need more than `amount`. Stored as a fixed array so
    /// the struct stays `Copy`; defaults to zeros for backward compatibility (projects saved
    /// before this field existed load with all params at 0).
    #[serde(default)]
    pub params: [f32; 9],
    /// Normalized offsets of four corner pins or nine mesh vertices from the regular grid.
    /// All zero means identity; older project files do not need this field.
    #[serde(default, skip_serializing_if = "warp_identity")]
    pub warp_points: [f32; 18],
}

fn warp_identity(points: &[f32;18]) -> bool { points.iter().all(|x| *x == 0.0) }

fn on() -> bool {
    true
}

impl Effect {
    pub fn new(kind: EffectKind) -> Self {
        Self {
            kind,
            amount: kind.default_amount(),
            enabled: true,
            params: Effect::default_params(kind),
            warp_points: [0.0;18],
        }
    }

    /// Default `params` value for each effect kind. RGB Mixer defaults to the identity matrix
    /// (1.0 on the diagonal, 0 elsewhere) so it starts as a no-op; configurable keys, palette
    /// and region repairs have useful starting values.
    pub fn default_params(kind: EffectKind) -> [f32; 9] {
        match kind {
            EffectKind::RgbMixer => {
                // [R→R, R→G, R→B, G→R, G→G, G→B, B→R, B→G, B→B]
                [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
            }
            EffectKind::ColorTemperature => {
                // params[0] = temperature shift: 0 = neutral (6600K)
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
            }
            // Palette: number of swatches, strip height (fraction of the picture), position
            // (0 = bottom, 1 = top).
            EffectKind::ColorPalette => [5.0, 0.12, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            // Repairs: destination X/Y, radius X/Y, feather, source X/Y (patch only).
            EffectKind::DustBuster | EffectKind::PatchReplacer => {
                [0.5, 0.5, 0.04, 0.07, 0.35, 0.35, 0.5, 0.0, 0.0]
            }
            // Keys: RGB, softness, spill, output (0 = picture, 1 = matte, 2 = status),
            // saturation floor (HSL only). New effects start with a typical green screen.
            EffectKind::CustomKeyColor | EffectKind::CustomHslKey | EffectKind::Custom3dKey => {
                [0.0, 177.0 / 255.0, 64.0 / 255.0, 0.2, 0.0, 0.0, 0.15, 0.0, 0.0]
            }
            EffectKind::DropShadow => [12.0,12.0,12.0,0.0,0.0,0.0,0.0,0.0,0.0],
            _ => [0.0; 9],
        }
    }

    /// Optional advanced controls for established effects. The last slot opts in; older
    /// projects have zeros in previously unused slots, so their original appearance is retained.
    /// The caller can edit a copy and set slot 8 to 1 only when a control changes.
    pub fn expanded_params(&self) -> Option<[f32;9]> {
        let specs=self.kind.parameter_specs();
        if specs.is_empty(){return None;}
        let mut p=[0.;9];
        let edited=self.params[8].is_finite() && self.params[8]>=0.5;
        for (i,&(_,lo,hi,default)) in specs.iter().enumerate(){
            p[i]=if edited && self.params[i].is_finite(){self.params[i].clamp(lo,hi)}else{default};
        }
        if edited {
            if self.kind==EffectKind::LumaKey {p[1]=p[1].round();}
            p[8]=1.0;
        }
        Some(p)
    }

    /// Columns, rows, gap and corner radius (pixels at 1080p), and fit (0 stretch,
    /// 1 contain, 2 cover). Existing projects retain the original layout and spacing.
    pub fn collage_params(&self) -> Option<[f32; 9]> {
        let grid = match self.kind {
            EffectKind::Collage2x2 => 2.0,
            EffectKind::Collage3x3 => 3.0,
            EffectKind::Collage4x4 => 4.0,
            _ => return None,
        };
        let defaults = [grid, grid, self.amount.clamp(0.0,100.0)*0.16, 0.0, 0.0, 0.0,0.0,0.0,0.0];
        if !self.params[8].is_finite() || self.params[8]<0.5 {return Some(defaults);}
        let mut p=self.params;
        for (i,v) in p.iter_mut().enumerate() {if !v.is_finite(){*v=defaults[i];}}
        p[0]=p[0].round().clamp(1.0,8.0);
        p[1]=p[1].round().clamp(1.0,8.0);
        p[2]=p[2].clamp(0.0,160.0);
        p[3]=p[3].clamp(0.0,160.0);
        p[4]=p[4].round().clamp(0.0,2.0);
        p[8]=1.0;
        Some(p)
    }

    pub fn sanitized(mut self) -> Self {
        self.amount = if self.amount.is_finite() {
            self.amount.clamp(0.0, 100.0)
        } else {
            self.kind.default_amount()
        };
        if self.params[8]>=0.5 {
            if let Some(params)=self.expanded_params(){self.params=params;}
        }
        // Sanitize params: replace NaN/Inf with 0, clamp to safe ranges per effect kind.
        for p in &mut self.params {
            if !p.is_finite() {
                *p = 0.0;
            }
        }
        self.warp_points = crate::mesh_warp::sanitize(self.kind, self.warp_points);
        match self.kind {
            EffectKind::DropShadow=>{
                self.params[0]=self.params[0].clamp(-100.0,100.0);
                self.params[1]=self.params[1].clamp(-100.0,100.0);
                self.params[2]=self.params[2].clamp(0.0,100.0);
                for p in &mut self.params[3..6]{*p=p.clamp(0.0,1.0);}
            }
            EffectKind::RgbMixer => {
                // RGB Mixer matrix values: 0..2 where 1.0 = passthrough.
                for p in &mut self.params {
                    *p = p.clamp(0.0, 2.0);
                }
            }
            EffectKind::ColorTemperature => {
                // params[0] is the temperature shift: -100..100.
                self.params[0] = self.params[0].clamp(-100.0, 100.0);
            }
            EffectKind::DirectionalBlur => {
                // params[0] is the angle: wrap to 0..360.
                self.params[0] = self.params[0].rem_euclid(360.0);
            }
            EffectKind::ColorPalette => {
                self.params[0] = self.params[0].round().clamp(2.0, 8.0);
                self.params[1] = self.params[1].clamp(0.03, 0.4);
                self.params[2] = self.params[2].round().clamp(0.0, 1.0);
            }
            EffectKind::DustBuster | EffectKind::PatchReplacer => {
                for p in &mut self.params[..7] {
                    *p = p.clamp(0.0, 1.0);
                }
                self.params[2] = self.params[2].clamp(0.005, 0.45);
                self.params[3] = self.params[3].clamp(0.005, 0.45);
            }
            EffectKind::CustomKeyColor | EffectKind::CustomHslKey | EffectKind::Custom3dKey => {
                for (i, p) in self.params[..7].iter_mut().enumerate() {
                    *p = p.clamp(0.0, if i == 5 { 2.0 } else { 1.0 });
                }
                self.params[5] = self.params[5].round().clamp(0.0, 2.0);
            }
            _ => {}
        }
        if self.params[8] >= 0.5 {
            if let Some(params)=self.collage_params() { self.params=params; }
            if let Some(params)=self.expanded_params() { self.params=params; }
        }
        self
    }

    /// Applies the effect to `rgba` (`w` x `h`, alpha kept). `frame` seeds the film grain, so
    /// it moves from frame to frame.
    pub fn apply(&self, rgba: &mut [u8], w: usize, h: usize, frame: u64) {
        self.apply_at(rgba, w, h, frame, DEFAULT_RATE);
    }

    /// The same, for a clip that plays at `rate` frames a second: Flicker, Camera Shake, Ripple
    /// and Wave follow time, not the frame number.
    pub fn apply_at(&self, rgba: &mut [u8], w: usize, h: usize, frame: u64, rate: f32) {
        let rate = if rate.is_finite() && rate > 0.0 {
            rate
        } else {
            DEFAULT_RATE
        };
        let Some(len) = w.checked_mul(h).and_then(|n| n.checked_mul(4)) else {
            return;
        };
        if !self.enabled || self.amount <= 0.0 || len == 0 || rgba.len() < len {
            return;
        }
        let rgba = &mut rgba[..len];
        let a = self.amount / 100.0;
        let unit = h as f32 / 1000.0;
        match self.kind {
            EffectKind::DropShadow=>{
                let params=self.sanitized().params;
                let dx=(params[0]*unit).round() as isize;
                let dy=(params[1]*unit).round() as isize;
                let radius=(params[2]*unit).round() as usize;
                let mut shadow=vec![0u8;len];
                for y in 0..h{
                    for x in 0..w{
                        let sx=x as isize-dx;
                        let sy=y as isize-dy;
                        if sx>=0&&sy>=0&&sx<w as isize&&sy<h as isize{
                            shadow[(y*w+x)*4+3]=rgba[(sy as usize*w+sx as usize)*4+3];
                        }
                    }
                }
                if radius>0{gaussian(&mut shadow,w,h,radius);}
                for (p,s) in rgba.chunks_exact_mut(4).zip(shadow.chunks_exact(4)){
                    let top=f32::from(p[3])/255.0;
                    let underneath=f32::from(s[3])/255.0*a*(1.0-top);
                    let alpha=top+underneath;
                    if alpha>0.0{
                        for c in 0..3{p[c]=((f32::from(p[c])*top+params[c+3]*255.0*underneath)/alpha).round() as u8;}
                        p[3]=(alpha*255.0).round() as u8;
                    }
                }
            }
            EffectKind::NightVision=>{
                for (i,p) in rgba.chunks_exact_mut(4).enumerate(){
                    let x=(i%w) as f32/w as f32-0.5;
                    let y=(i/w) as f32/h as f32-0.5;
                    let l=(0.2126*f32::from(p[0])+0.7152*f32::from(p[1])+0.0722*f32::from(p[2]))/255.0;
                    let grain=noise(i as u64,frame)*0.035;
                    let value=(l.sqrt()+grain).clamp(0.0,1.0)*(1.0-(x*x+y*y)*0.6).max(0.0);
                    for (c,m) in [0.22,1.0,0.32].into_iter().enumerate(){
                        p[c]=(f32::from(p[c])*(1.0-a)+value*m*255.0*a).round().clamp(0.0,255.0) as u8;
                    }
                }
            }
            EffectKind::GaussianBlur => {
                let radius = (a * self.expanded_params().map_or(40.,|p|p[0]) * unit).round() as usize;
                if radius > 0 {
                    gaussian(rgba, w, h, radius);
                }
            }
            EffectKind::Sharpen => {
                let p=self.expanded_params().unwrap_or([2.0;9]);
                let mut soft = rgba.to_vec();
                gaussian(&mut soft, w, h, (p[0] * unit).round().max(1.0) as usize);
                let k = a * 2.0;
                for (px, s) in rgba.chunks_exact_mut(4).zip(soft.chunks_exact(4)) {
                    for c in 0..3 {
                        let v = f32::from(px[c]) + (f32::from(px[c]) - f32::from(s[c])) * k;
                        px[c] = v.round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
            EffectKind::Mosaic => {
                let size = ((a * self.expanded_params().map_or(80.,|p|p[0]) * unit).round() as usize).max(1);
                if size > 1 {
                    mosaic(rgba, w, h, size);
                }
            }
            EffectKind::Invert => per_pixel(rgba, a, |rgb| rgb.map(|v| 1.0 - v)),
            EffectKind::BlackAndWhite => per_pixel(rgba, a, |rgb| [luma(rgb); 3]),
            EffectKind::Sepia => per_pixel(rgba, a, |[r, g, b]| {
                [
                    (0.393 * r + 0.769 * g + 0.189 * b).min(1.0),
                    (0.349 * r + 0.686 * g + 0.168 * b).min(1.0),
                    (0.272 * r + 0.534 * g + 0.131 * b).min(1.0),
                ]
            }),
            EffectKind::Glow => {
                // The bright parts, blurred, added back over the picture (screen).
                let p=self.expanded_params().unwrap_or([0.6,20.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0]);
                let mut bright: Vec<u8> = rgba
                    .chunks_exact(4)
                    .flat_map(|px| {
                        let y = luma([0, 1, 2].map(|c| f32::from(px[c]) / 255.0));
                        let slope=if p[8]==0.0 {0.4} else {(1.0-p[0]).max(0.001)};
                        let keep = ((y - p[0]) / slope).clamp(0.0, 1.0);
                        [
                            (f32::from(px[0]) * keep) as u8,
                            (f32::from(px[1]) * keep) as u8,
                            (f32::from(px[2]) * keep) as u8,
                            px[3],
                        ]
                    })
                    .collect();
                gaussian(&mut bright, w, h, (p[1] * unit).round().max(1.0) as usize);
                for (px, g) in rgba.chunks_exact_mut(4).zip(bright.chunks_exact(4)) {
                    for c in 0..3 {
                        let (x, y) = (f32::from(px[c]) / 255.0, f32::from(g[c]) / 255.0 * a);
                        px[c] = ((1.0 - (1.0 - x) * (1.0 - y)) * 255.0).round() as u8;
                    }
                }
            }
            EffectKind::Vignette => {
                let p=self.expanded_params().unwrap_or([0.45,0.55,0.5,0.5,0.,0.,0.,0.,0.]);
                let (cx,cy)=(w as f32*p[2],h as f32*p[3]);
                let reach=((w as f32/2.).powi(2)+(h as f32/2.).powi(2)).sqrt().max(1.);
                for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
                    let (x, y) = ((i % w) as f32 + 0.5 - cx, (i / w) as f32 + 0.5 - cy);
                    let d = (x * x + y * y).sqrt() / reach;
                    let t = ((d - p[0]) / p[1]).clamp(0.0, 1.0);
                    let dark = 1.0 - a * t * t * (3.0 - 2.0 * t);
                    for v in &mut px[..3] {
                        *v = (f32::from(*v) * dark).round() as u8;
                    }
                }
            }
            EffectKind::Exposure
            | EffectKind::Posterize
            | EffectKind::Vibrance
            | EffectKind::Duotone
            | EffectKind::Flicker
            | EffectKind::Twirl
            | EffectKind::Bulge
            | EffectKind::Pinch
            | EffectKind::Kaleidoscope
            | EffectKind::MirrorSplit
            | EffectKind::Tile
            | EffectKind::CameraShake
            | EffectKind::Scanlines
            | EffectKind::Halftone
            | EffectKind::HexagonPixelate
            | EffectKind::DotPixelate
            | EffectKind::PencilSketch
            | EffectKind::Abstraction
            | EffectKind::Prism => {
                crate::look::apply(self.kind, a, rgba, w, h, (frame,rate), self.expanded_params().unwrap_or([0.;9]));
            }
            EffectKind::LumaKey => {
                let p=self.expanded_params().unwrap_or([0.1,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0]);
                crate::look::luma_key_with(rgba,a,p[0],p[1]>=0.5);
            }
            EffectKind::BoxBlur | EffectKind::RadialBlur | EffectKind::ZoomBlur | EffectKind::TiltShift | EffectKind::LensBlur | EffectKind::NoiseReduction | EffectKind::UnsharpMask => {
                crate::blur::apply(self.kind, a, rgba, w, h, self.expanded_params().unwrap_or([0.;9]));
            }
            EffectKind::FastNoise
            | EffectKind::TexturePop
            | EffectKind::DetailRecovery
            | EffectKind::AnalogDamage
            | EffectKind::FilmDamage
            | EffectKind::JpegDamage => {
                crate::texture::apply(self.kind, a, rgba, w, h, frame, self.expanded_params().unwrap_or([0.;9]));
            }
            EffectKind::LightRays
            | EffectKind::Bloom
            | EffectKind::Halation
            | EffectKind::LensFlare
            | EffectKind::ApertureDiffraction
            | EffectKind::LensReflections => {
                crate::light::apply(self.kind, a, rgba, w, h, self.expanded_params().unwrap_or([0.;9]));
            }
            EffectKind::FreeCornerPin | EffectKind::MeshWarper => {
                crate::mesh_warp::apply(&self.sanitized(), rgba, w, h);
            }
            EffectKind::LensBarrel
            | EffectKind::LensPincushion
            | EffectKind::Ripple
            | EffectKind::Wave
            | EffectKind::VerticalWave
            | EffectKind::HorizontalBow
            | EffectKind::VerticalBow
            | EffectKind::SquareBulge
            | EffectKind::SquarePinch
            | EffectKind::CornerPinLeft
            | EffectKind::CornerPinRight
            | EffectKind::CornerPinTop
            | EffectKind::CornerPinBottom => {
                crate::warp::apply(self.kind, a, rgba, w, h, (frame,rate), self.expanded_params().unwrap_or([0.;9]));
            }
            EffectKind::FeatheredCrop
            | EffectKind::FeatheredCropLeft
            | EffectKind::FeatheredCropRight
            | EffectKind::FeatheredCropTop
            | EffectKind::FeatheredCropBottom => {
                crate::transform::apply(self.kind,a,rgba,w,h,self.expanded_params().unwrap_or([0.;9]));
            }
            EffectKind::Collage2x2 | EffectKind::Collage3x3 | EffectKind::Collage4x4 => {
                if let Some(params) = self.collage_params() {
                    crate::transform::collage_params(rgba, w, h, params);
                }
            }
            EffectKind::SharpenEdges | EffectKind::SoftenAndSharpen => {
                crate::sharpen::apply(self.kind,a,rgba,w,h,self.expanded_params().unwrap_or([0.;9]));
            }
            EffectKind::RedScreen
            | EffectKind::MagentaScreen
            | EffectKind::CyanScreen
            | EffectKind::YellowScreen
            | EffectKind::HslKeyRed
            | EffectKind::HslKeyYellow
            | EffectKind::HslKeyGreen
            | EffectKind::HslKeyCyan
            | EffectKind::HslKeyBlue
            | EffectKind::HslKeyMagenta
            | EffectKind::Keyer3dGreen
            | EffectKind::Keyer3dBlue
            | EffectKind::Keyer3dGreenAndBlue
            | EffectKind::Keyer3dRed
            | EffectKind::MatteShrink
            | EffectKind::MatteGrow
            | EffectKind::MatteSoften => {
                crate::keys::apply(self.kind, a, rgba, w, h, self.expanded_params());
            }
            EffectKind::DespillGreen
            | EffectKind::DespillBlue
            | EffectKind::DespillRed
            | EffectKind::GamutLimiterRec709
            | EffectKind::GamutLimiterP3
            | EffectKind::ContrastPop
            | EffectKind::FringeFixRed
            | EffectKind::FringeFixBlue
            | EffectKind::Defringe
            | EffectKind::FalseColorExposure
            | EffectKind::FalseColorThermal
            | EffectKind::FalseColorRainbow
            | EffectKind::Dehaze
            | EffectKind::Deband
            | EffectKind::DeadPixelFixer
            | EffectKind::Beauty
            | EffectKind::BeautySkin => {
                crate::restore::apply(self.kind, a, rgba, w, h, frame, self.expanded_params().unwrap_or([0.;9]));
            }
            EffectKind::ColoredBorder
            | EffectKind::ColoredBorderRounded
            | EffectKind::ChromaticAberration
            | EffectKind::EdgeDetect
            | EffectKind::EdgeDetectInverted
            | EffectKind::Emboss
            | EffectKind::Stroke
            | EffectKind::StrokeInside
            | EffectKind::Watercolor
            | EffectKind::StylizeRelief
            | EffectKind::StylizeInk
            | EffectKind::StylizeCutout => {
                crate::paint::apply(self.kind,a,rgba,w,h,self.expanded_params().unwrap_or([0.;9]));
            }
            EffectKind::BlockGlitch
            | EffectKind::DigitalGlitch
            | EffectKind::ScanlineGlitch
            | EffectKind::RgbSplit
            | EffectKind::InfiniteZoom
            | EffectKind::Shockwave
            | EffectKind::ZoomPunch
            | EffectKind::FilmBurn
            | EffectKind::LightLeak
            | EffectKind::Super8
            | EffectKind::VhsCrt
            | EffectKind::StarFilter
            | EffectKind::BokehDream
            | EffectKind::Sparkle
            | EffectKind::NeonEdges
            | EffectKind::OilPaint
            | EffectKind::CinematicGrade
            | EffectKind::HueShift
            | EffectKind::Brightness
            | EffectKind::Contrast
            | EffectKind::Gamma
            | EffectKind::Saturation
            | EffectKind::StormFlash
            | EffectKind::DownbeatJolt => {
                crate::cinema::apply(self.kind, a, rgba, w, h, frame, rate);
            }
            // These read other frames of the clip; the compositor draws them (`picasso-render`).
            EffectKind::Echo
            | EffectKind::Strobe
            | EffectKind::StopMotion
            | EffectKind::MotionTrails
            | EffectKind::Smear
            | EffectKind::MotionBlur
            | EffectKind::MotionSmoothing
            | EffectKind::AudioSpectrumBars
            | EffectKind::AudioWaveformLine
            | EffectKind::FrameReplacerPrevious
            | EffectKind::FrameReplacerNext
            | EffectKind::FrameReplacerMix
            | EffectKind::Deflicker
            | EffectKind::ColorStabilizer
            | EffectKind::DirtRemoval => {}
            EffectKind::ColorPalette
            | EffectKind::DustBuster
            | EffectKind::PatchReplacer
            | EffectKind::CustomKeyColor
            | EffectKind::CustomHslKey
            | EffectKind::Custom3dKey => {
                crate::advanced_fx::apply(self.sanitized(), rgba, w, h);
            }
            EffectKind::GreenScreen => {
                let mut key=crate::key::ChromaKey::green(a);
                if let Some(p)=self.expanded_params(){key.softness=p[0];key.spill_amount=p[1];}
                crate::key::apply_chroma_key(rgba, &key);
            }
            EffectKind::BlueScreen => {
                let mut key=crate::key::ChromaKey::blue(a);
                if let Some(p)=self.expanded_params(){key.softness=p[0];key.spill_amount=p[1];}
                crate::key::apply_chroma_key(rgba, &key);
            }
            EffectKind::FilmGrain => {
                let p=self.expanded_params().unwrap_or([1.,0.,0.,0.,0.,0.,0.,0.,0.]);
                let strength = a * 40.0;
                let size=if p[0]<=1.0 {1}else{(p[0]*h as f32/1080.).round().max(1.) as usize};
                for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
                    let seed=if size==1{i as u64}else{((i/w/size)*w+(i%w/size)) as u64};
                    let n = noise(seed, frame) * strength;
                    for (c,v) in px[..3].iter_mut().enumerate() {
                        let grain=if p[1]==0.0{n}else{n*(1.-p[1])+noise(seed.wrapping_add((c as u64+1)*1_000_003),frame)*strength*p[1]};
                        *v = (f32::from(*v) + grain).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
            EffectKind::RgbMixer => {
                // Each output channel is a linear blend of the input channels:
                //   out_R = R*rr + G*gr + B*br
                //   out_G = R*rg + G*gg + B*bg
                //   out_B = R*rb + G*gb + B*bb
                // params[0..9] hold the 3x3 matrix as row-major: [R→R, R→G, R→B, G→R, G→G, G→B, B→R, B→G, B→B].
                let m = self.params;
                for px in rgba.chunks_exact_mut(4) {
                    let r = f32::from(px[0]) / 255.0;
                    let g = f32::from(px[1]) / 255.0;
                    let b = f32::from(px[2]) / 255.0;
                    let nr = (r * m[0] + g * m[3] + b * m[6]).clamp(0.0, 1.0);
                    let ng = (r * m[1] + g * m[4] + b * m[7]).clamp(0.0, 1.0);
                    let nb = (r * m[2] + g * m[5] + b * m[8]).clamp(0.0, 1.0);
                    // Interpolate between the original and the mixed result by `a`.
                    px[0] = ((nr * a + r * (1.0 - a)) * 255.0).round().clamp(0.0, 255.0) as u8;
                    px[1] = ((ng * a + g * (1.0 - a)) * 255.0).round().clamp(0.0, 255.0) as u8;
                    px[2] = ((nb * a + b * (1.0 - a)) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
            EffectKind::ColorTemperature => {
                // Shift the white point by multiplying with a blackbody color.
                // params[0] is the temperature shift: -100 (cool/10000K), 0 (neutral/6600K),
                // +100 (warm/3200K). The amount blends between the original and the tinted
                // result. We interpolate the temperature along the Planckian locus.
                let shift = self.params[0].clamp(-100.0, 100.0);
                let k = 6600.0 - shift * 34.0; // 6600K at shift=0, ±3400K at ±100
                let rgb = blackbody(k);
                for px in rgba.chunks_exact_mut(4) {
                    let r = f32::from(px[0]) / 255.0;
                    let g = f32::from(px[1]) / 255.0;
                    let b = f32::from(px[2]) / 255.0;
                    // Multiply the pixel by the blackbody color, then blend with original by `a`.
                    px[0] = ((r * rgb[0] * a + r * (1.0 - a)) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    px[1] = ((g * rgb[1] * a + g * (1.0 - a)) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    px[2] = ((b * rgb[2] * a + b * (1.0 - a)) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
            EffectKind::DirectionalBlur => {
                // Blur along an angle (params[0], degrees), `a` sets the length. Samples are
                // taken both ways along the direction (one-axis motion blur). The offsets are
                // worked out once, and at most MAX_TAPS of them are used however long the blur
                // is, so the cost per pixel is bounded (a 4K picture at full strength would
                // otherwise take well over a hundred taps per pixel).
                const MAX_TAPS: usize = 33;
                let angle = if self.params[0].is_finite() {
                    self.params[0].rem_euclid(360.0)
                } else {
                    0.0
                };
                let rad = angle.to_radians();
                let (dx, dy) = (rad.cos(), rad.sin());
                let distance = (a * 40.0 * unit).round();
                if distance < 1.0 {
                    return;
                }
                let half = (MAX_TAPS / 2) as f32;
                let stride = (distance / half).max(1.0);
                let taps = ((distance / stride).floor() as i32).min(half as i32);
                let offsets: Vec<(isize, isize)> = (-taps..=taps)
                    .map(|t| {
                        let d = t as f32 * stride;
                        ((dx * d).round() as isize, (dy * d).round() as isize)
                    })
                    .collect();
                let src = rgba.to_vec();
                let (wi, hi) = (w as isize, h as isize);
                for (y, row) in rgba.chunks_exact_mut(w * 4).enumerate() {
                    for (x, px) in row.chunks_exact_mut(4).enumerate() {
                        let mut sum = [0u32; 3];
                        let mut n = 0u32;
                        for &(ox, oy) in &offsets {
                            let (sx, sy) = (x as isize + ox, y as isize + oy);
                            if sx >= 0 && sy >= 0 && sx < wi && sy < hi {
                                let si = (sy as usize * w + sx as usize) * 4;
                                sum[0] += u32::from(src[si]);
                                sum[1] += u32::from(src[si + 1]);
                                sum[2] += u32::from(src[si + 2]);
                                n += 1;
                            }
                        }
                        // The pixel itself is always one of the taps (offset 0), so n >= 1.
                        px[0] = (sum[0] / n) as u8;
                        px[1] = (sum[1] / n) as u8;
                        px[2] = (sum[2] / n) as u8;
                    }
                }
            }
            EffectKind::Diffusion => {
                // Soft glow: blur a copy, scale it by the strength, then screen-blend it back
                // onto the original: the classic soft-focus look where bright areas glow.
                let mut blurred = rgba.to_vec();
                let radius = (a * 15.0 * unit).round().max(1.0) as usize;
                gaussian(&mut blurred, w, h, radius);
                for (px, bg) in rgba.chunks_exact_mut(4).zip(blurred.chunks_exact(4)) {
                    for c in 0..3 {
                        let x = f32::from(px[c]) / 255.0;
                        let y = f32::from(bg[c]) / 255.0 * a;
                        // Screen blend: 1 - (1-x)(1-y), with y already scaled by `a`.
                        px[c] = ((1.0 - (1.0 - x) * (1.0 - y)) * 255.0).round() as u8;
                    }
                }
            }
        }
    }
}

fn luma(rgb: [f32; 3]) -> f32 {
    rgb[0] * LUMA[0] + rgb[1] * LUMA[1] + rgb[2] * LUMA[2]
}

/// Mixes each pixel towards `look` of it by `a` (0 to 1).
fn per_pixel(rgba: &mut [u8], a: f32, look: impl Fn([f32; 3]) -> [f32; 3]) {
    for px in rgba.chunks_exact_mut(4) {
        let rgb = [0, 1, 2].map(|c| f32::from(px[c]) / 255.0);
        let out = look(rgb);
        for c in 0..3 {
            let v = rgb[c] + (out[c] - rgb[c]) * a;
            px[c] = (v * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Noise from -1 to 1 for pixel `i` of frame `frame` (a hash, the same every time).
fn noise(i: u64, frame: u64) -> f32 {
    let mut x = i ^ frame.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^= x >> 33;
    (x & 0xffff) as f32 / 32767.5 - 1.0
}

/// Approximates the RGB color of a blackbody radiator at temperature `k` in Kelvin.
/// Uses piecewise-linear interpolation between known anchor points on the Planckian locus.
/// Returns RGB values normalized to 0..1.
///
/// At 6600K the result is near-white (neutral). Below 6600K shifts toward orange/red (warm).
/// Above 6600K shifts toward blue (cool). This matches how Resolve's Color Temperature
/// effect shifts all three channels multiplicatively.
fn blackbody(k: f32) -> [f32; 3] {
    // Anchor points on the Planckian locus: (K, [R, G, B]) in 0..1.
    // 3200K = candlelight/warm (red-heavy). 6600K = daylight neutral. 10000K = cool/blue.
    const ANCHORS: [(f32, [f32; 3]); 4] = [
        (3200.0, [1.0, 0.55, 0.22]),
        (4500.0, [1.0, 0.82, 0.48]),
        (6600.0, [1.0, 1.0, 1.0]),
        (10000.0, [0.61, 0.72, 1.0]),
    ];
    let k = k.clamp(3200.0, 10000.0);
    // Find the two surrounding anchors and lerp.
    for w in 0..ANCHORS.len() - 1 {
        if k <= ANCHORS[w + 1].0 || w == ANCHORS.len() - 2 {
            let (t0, c0) = ANCHORS[w];
            let (t1, c1) = ANCHORS[w + 1];
            let s = (k - t0) / (t1 - t0);
            return [
                c0[0] + (c1[0] - c0[0]) * s,
                c0[1] + (c1[1] - c0[1]) * s,
                c0[2] + (c1[2] - c0[2]) * s,
            ];
        }
    }
    ANCHORS[0].1
}

/// Blocks of `size` pixels, each the average of its pixels.
fn mosaic(rgba: &mut [u8], w: usize, h: usize, size: usize) {
    for by in (0..h).step_by(size) {
        for bx in (0..w).step_by(size) {
            let (x1, y1) = ((bx + size).min(w), (by + size).min(h));
            let mut sum = [0u64; 4];
            let mut n = 0u64;
            for y in by..y1 {
                for x in bx..x1 {
                    let i = (y * w + x) * 4;
                    for c in 0..4 {
                        sum[c] += u64::from(rgba[i + c]);
                    }
                    n += 1;
                }
            }
            let mean = sum.map(|s| (s / n.max(1)) as u8);
            for y in by..y1 {
                for x in bx..x1 {
                    let i = (y * w + x) * 4;
                    rgba[i..i + 4].copy_from_slice(&mean);
                }
            }
        }
    }
}

/// A blur close to a Gaussian: three box blurs of `radius / 2` (rows, then columns).
pub(crate) fn gaussian(rgba: &mut [u8], w: usize, h: usize, radius: usize) {
    let r = (radius / 2).max(1).min(w.max(h));
    let mut buf: Vec<f32> = rgba.iter().map(|v| f32::from(*v)).collect();
    for _ in 0..3 {
        box_pass(&mut buf, w, h, r, true);
        box_pass(&mut buf, w, h, r, false);
    }
    for (v, b) in rgba.iter_mut().zip(buf) {
        *v = b.round().clamp(0.0, 255.0) as u8;
    }
}

/// One box blur of RGBA floats along a line of `len` pixels, edges held.
fn blur_line(line: &mut [f32], len: usize, r: usize) {
    let src = line.to_vec();
    let window = (2 * r + 1) as f32;
    let get = |i: i64, c: usize| src[(i.clamp(0, len as i64 - 1) as usize) * 4 + c];
    for c in 0..4 {
        let mut sum: f32 = (-(r as i64)..=r as i64).map(|i| get(i, c)).sum();
        for i in 0..len {
            line[i * 4 + c] = sum / window;
            sum += get(i as i64 + r as i64 + 1, c) - get(i as i64 - r as i64, c);
        }
    }
}

/// Threads to use for a picture of `pixels` pixels (1 where there are none, or it is small).
fn threads_for(pixels: usize) -> usize {
    if pixels < 65_536 {
        return 1;
    }
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(16)
}

/// One box blur of RGBA floats along rows (`along_rows`) or columns, edges held, on every core.
pub(crate) fn box_pass(buf: &mut [f32], w: usize, h: usize, r: usize, along_rows: bool) {
    if w == 0 || h == 0 || buf.len() < w * h * 4 {
        return;
    }
    let threads = threads_for(w * h);
    if along_rows {
        let per = h.div_ceil(threads).max(1);
        let run = |band: &mut [f32]| {
            for line in band.chunks_exact_mut(w * 4) {
                blur_line(line, w, r);
            }
        };
        if threads == 1 {
            run(&mut buf[..w * h * 4]);
            return;
        }
        std::thread::scope(|scope| {
            for band in buf[..w * h * 4].chunks_mut(per * w * 4) {
                let run = &run;
                scope.spawn(move || run(band));
            }
        });
        return;
    }
    // Columns: each thread blurs a range of them into a buffer of its own; they are put back
    // afterwards.
    let per = w.div_ceil(threads).max(1);
    let shared: &[f32] = &*buf;
    let blur_columns = |first: usize, last: usize| -> Vec<f32> {
        let mut out = vec![0f32; (last - first) * h * 4];
        let mut line = vec![0f32; h * 4];
        for (k, x) in (first..last).enumerate() {
            for y in 0..h {
                line[y * 4..y * 4 + 4].copy_from_slice(&shared[(y * w + x) * 4..(y * w + x) * 4 + 4]);
            }
            blur_line(&mut line, h, r);
            out[k * h * 4..(k + 1) * h * 4].copy_from_slice(&line);
        }
        out
    };
    let ranges: Vec<(usize, usize)> = (0..w).step_by(per).map(|f| (f, (f + per).min(w))).collect();
    let results: Vec<Vec<f32>> = if threads == 1 {
        ranges.iter().map(|&(f, l)| blur_columns(f, l)).collect()
    } else {
        std::thread::scope(|scope| {
            let handles: Vec<_> = ranges
                .iter()
                .map(|&(f, l)| {
                    let blur_columns = &blur_columns;
                    scope.spawn(move || blur_columns(f, l))
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
        })
    };
    for ((first, last), out) in ranges.iter().zip(results) {
        if out.len() != (last - first) * h * 4 {
            continue;
        }
        for (k, x) in (*first..*last).enumerate() {
            for y in 0..h {
                buf[(y * w + x) * 4..(y * w + x) * 4 + 4]
                    .copy_from_slice(&out[(k * h + y) * 4..(k * h + y) * 4 + 4]);
            }
        }
    }
}

/// Frames a second the time-based effects count in when they are not told the clip's rate.
pub const DEFAULT_RATE: f32 = 24.0;

/// Applies `effects` in order.
pub fn apply_effects(effects: &[Effect], rgba: &mut [u8], w: usize, h: usize, frame: u64) {
    apply_effects_at(effects, rgba, w, h, frame, DEFAULT_RATE);
}

/// Applies `effects` in order to a clip that plays at `rate` frames a second.
pub fn apply_effects_at(
    effects: &[Effect],
    rgba: &mut [u8],
    w: usize,
    h: usize,
    frame: u64,
    rate: f32,
) {
    for e in effects {
        e.apply_at(rgba, w, h, frame, rate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 32 x 32 picture: left half black, right half white.
    fn halves() -> Vec<u8> {
        (0..32 * 32)
            .flat_map(|i| {
                let v = if i % 32 < 16 { 0 } else { 255 };
                [v, v, v, 255]
            })
            .collect()
    }

    fn at(p: &[u8], x: usize, y: usize) -> u8 {
        p[(y * 32 + x) * 4]
    }

    #[test]
    fn blur_softens_the_edge_and_sharpen_hardens_it() {
        let mut p = halves();
        Effect::new(EffectKind::GaussianBlur).apply(&mut p, 32, 32, 0);
        // A 32-pixel-high picture: strength 100 for a visible blur.
        let mut q = halves();
        Effect {
            amount: 100.0,
            ..Effect::new(EffectKind::GaussianBlur)
        }
        .apply(&mut q, 32, 32, 0);
        assert!(
            at(&q, 15, 16) > 0 && at(&q, 16, 16) < 255,
            "the edge is soft"
        );
        assert_eq!(at(&q, 0, 0), 0, "far from the edge it stays");
        let mut grey: Vec<u8> = halves().iter().map(|v| v / 2 + 64).collect();
        let before = grey.clone();
        Effect::new(EffectKind::Sharpen).apply(&mut grey, 32, 32, 0);
        assert!(
            at(&grey, 15, 16) < at(&before, 15, 16),
            "darker on the dark side"
        );
        assert!(
            at(&grey, 16, 16) > at(&before, 16, 16),
            "brighter on the bright side"
        );
    }

    #[test]
    fn drop_shadow_casts_real_alpha_and_night_vision_grades_footage() {
        let (w,h)=(64,64);
        let mut p=vec![0;w*h*4];
        for y in 10..20{for x in 10..20{p[(y*w+x)*4..][..4].copy_from_slice(&[200,30,20,255]);}}
        let mut effect=Effect::new(EffectKind::DropShadow);
        effect.params=[100.0,100.0,0.0,0.0,0.0,1.0,0.0,0.0,0.0];
        let before=p.clone();
        effect.apply(&mut p,w,h,0);
        assert_eq!(&p[(12*w+12)*4..][..4],&[200,30,20,255]);
        assert!(p[(24*w+24)*4+2]>220&&p[(24*w+24)*4+3]>100);
        assert_eq!(p[3],0);
        effect.enabled=false;
        let mut bypass=before.clone();
        effect.apply(&mut bypass,w,h,0);
        assert_eq!(bypass,before);
        let mut footage=[180,50,100,128].repeat(16);
        let original=footage.clone();
        let vision=Effect::new(EffectKind::NightVision);
        vision.apply(&mut footage,4,4,1);
        assert_ne!(footage,original);
        assert!(footage.chunks_exact(4).all(|p|p[1]>p[0]&&p[1]>p[2]&&p[3]==128));
    }

    #[test]
    fn colour_looks() {
        let red = || vec![200u8, 40, 40, 255];
        let mut p = red();
        Effect::new(EffectKind::Invert).apply(&mut p, 1, 1, 0);
        assert_eq!(p, vec![55, 215, 215, 255]);
        let mut p = red();
        Effect::new(EffectKind::BlackAndWhite).apply(&mut p, 1, 1, 0);
        assert!(p[0] == p[1] && p[1] == p[2]);
        let mut p = red();
        Effect::new(EffectKind::Sepia).apply(&mut p, 1, 1, 0);
        assert!(p[0] > p[1] && p[1] > p[2], "warm brown");
        let mut p = red();
        Effect {
            enabled: false,
            ..Effect::new(EffectKind::Invert)
        }
        .apply(&mut p, 1, 1, 0);
        assert_eq!(p, red(), "switched off");
    }

    #[test]
    fn vignette_mosaic_glow_and_grain() {
        let mut p = vec![200u8; 32 * 32 * 4];
        Effect {
            amount: 100.0,
            ..Effect::new(EffectKind::Vignette)
        }
        .apply(&mut p, 32, 32, 0);
        assert!(at(&p, 0, 0) < 100 && at(&p, 16, 16) == 200);
        let mut p = halves();
        Effect {
            amount: 100.0,
            ..Effect::new(EffectKind::Mosaic)
        }
        .apply(&mut p, 32, 32, 0);
        assert_eq!(at(&p, 0, 0), at(&p, 1, 1));
        let mut p = halves();
        Effect::new(EffectKind::Glow).apply(&mut p, 32, 32, 0);
        assert!(at(&p, 15, 16) > 0, "light spills into the dark");
        let (mut a, mut b) = (vec![128u8; 64 * 4], vec![128u8; 64 * 4]);
        Effect::new(EffectKind::FilmGrain).apply(&mut a, 8, 8, 1);
        Effect::new(EffectKind::FilmGrain).apply(&mut b, 8, 8, 2);
        assert_ne!(a, b, "the grain moves");
        assert!(a.chunks_exact(4).any(|p| p[0] != 128));
        // Sizes that do not fit are left alone.
        let mut tiny = vec![1u8; 3];
        Effect::new(EffectKind::GaussianBlur).apply(&mut tiny, 4, 4, 0);
        assert_eq!(tiny, vec![1, 1, 1]);
    }

    #[test]
    fn rgb_mixer_identity_leaves_pixels_unchanged() {
        // With the identity matrix and amount=100, RGB Mixer should leave pixels unchanged.
        let mut p = vec![200u8, 100, 50, 255, 30, 200, 80, 255];
        let before = p.clone();
        Effect::new(EffectKind::RgbMixer).apply(&mut p, 2, 1, 0);
        assert_eq!(p, before, "identity matrix is a no-op");
    }

    #[test]
    fn rgb_mixer_swaps_channels() {
        // Swap R and B channels: set the matrix to swap red and blue.
        let mut p = vec![200u8, 100, 50, 255];
        let mut e = Effect::new(EffectKind::RgbMixer);
        // params: [R→R=0, R→G=0, R→B=1, G→R=0, G→G=1, G→B=0, B→R=1, B→G=0, B→B=0]
        e.params = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0];
        e.apply(&mut p, 1, 1, 0);
        assert_eq!(p[0], 50, "red channel now holds original blue");
        assert_eq!(p[2], 200, "blue channel now holds original red");
        assert_eq!(p[1], 100, "green is unchanged");
    }

    #[test]
    fn rgb_mixer_amount_zero_is_noop() {
        let mut p = vec![200u8, 100, 50, 255, 30, 200, 80, 255];
        let before = p.clone();
        let e = Effect {
            amount: 0.0,
            kind: EffectKind::RgbMixer,
            ..Effect::new(EffectKind::RgbMixer)
        };
        e.apply(&mut p, 2, 1, 0);
        assert_eq!(p, before, "amount=0 leaves pixels unchanged");
    }

    #[test]
    fn rgb_mixer_keeps_alpha() {
        let mut p = vec![200u8, 100, 50, 128];
        let e = Effect::new(EffectKind::RgbMixer);
        e.apply(&mut p, 1, 1, 0);
        assert_eq!(p[3], 128, "alpha is preserved");
    }

    #[test]
    fn color_temperature_warm_is_more_red_than_cool() {
        // A neutral grey pixel: warming should boost red, cooling should boost blue.
        let grey = || vec![128u8; 4 * 32 * 32];
        let mut warm = grey();
        let mut cool = grey();
        let mut e = Effect::new(EffectKind::ColorTemperature);
        e.params[0] = 100.0; // warm (3200K)
        e.apply(&mut warm, 32, 32, 0);
        let mut e = Effect::new(EffectKind::ColorTemperature);
        e.params[0] = -100.0; // cool (10000K)
        e.apply(&mut cool, 32, 32, 0);
        assert!(
            warm[0] > cool[0],
            "warm has more red: {} vs {}",
            warm[0],
            cool[0]
        );
        assert!(
            warm[2] < cool[2],
            "warm has less blue: {} vs {}",
            warm[2],
            cool[2]
        );
    }

    #[test]
    fn color_temperature_neutral_leaves_pixels_unchanged() {
        // At shift=0 (6600K) the white point is exactly white: the effect is a no-op.
        let mut p: Vec<u8> = (0..4 * 8 * 8).map(|i| (i * 7 % 256) as u8).collect();
        let before = p.clone();
        Effect::new(EffectKind::ColorTemperature).apply(&mut p, 8, 8, 0);
        assert_eq!(p, before, "neutral is a no-op");
    }

    #[test]
    fn directional_blur_blurs_along_the_axis() {
        // A sharp edge: left half black, right half white. A horizontal blur (angle=0)
        // should soften the edge; a vertical blur (angle=90) should not.
        let mut horizontal = halves();
        let mut vertical = halves();
        let mut e = Effect::new(EffectKind::DirectionalBlur);
        e.amount = 100.0;
        e.params[0] = 0.0; // horizontal
        e.apply(&mut horizontal, 32, 32, 0);
        e.params[0] = 90.0; // vertical
        e.apply(&mut vertical, 32, 32, 0);
        // Horizontal blur softens the vertical edge.
        assert!(
            at(&horizontal, 15, 16) > 0 && at(&horizontal, 16, 16) < 255,
            "horizontal blur softens the edge"
        );
        // Vertical blur does not soften the vertical edge (all pixels in a row are the same).
        let mut unchanged = true;
        for x in 0..16 {
            if at(&vertical, x, 16) != 0 {
                unchanged = false;
            }
        }
        assert!(unchanged, "vertical blur does not soften horizontal edge");
    }

    #[test]
    fn directional_blur_angle_wraps_and_survives_bad_values() {
        let blur = |angle: f32| {
            let mut p = halves();
            let mut e = Effect::new(EffectKind::DirectionalBlur);
            e.amount = 100.0;
            e.params[0] = angle;
            e.apply(&mut p, 32, 32, 0);
            p
        };
        assert_eq!(blur(370.0), blur(10.0), "370 degrees is 10 degrees");
        assert_eq!(blur(-90.0), blur(270.0));
        assert_eq!(blur(f32::NAN), blur(0.0), "a bad angle is treated as 0");
    }

    #[test]
    fn directional_blur_of_a_big_picture_is_bounded_and_soft() {
        // A long blur on a tall picture still takes a bounded number of taps per pixel; this
        // would take minutes at one tap per distance pixel.
        let (w, h) = (640usize, 2160usize);
        let mut p: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let v = if i % w < w / 2 { 0 } else { 255 };
                [v, v, v, 255]
            })
            .collect();
        let mut e = Effect::new(EffectKind::DirectionalBlur);
        e.amount = 100.0;
        e.params[0] = 30.0;
        let t = std::time::Instant::now();
        e.apply(&mut p, w, h, 0);
        assert!(t.elapsed().as_secs() < 20, "took {:?}", t.elapsed());
        let mid = (1000 * w + w / 2) * 4;
        assert!(p[mid] > 0 && p[mid] < 255, "the edge is softened");
    }

    #[test]
    fn directional_blur_keeps_alpha() {
        let mut p = vec![200u8, 100, 50, 128];
        let mut e = Effect::new(EffectKind::DirectionalBlur);
        e.amount = 100.0;
        e.params[0] = 0.0;
        e.apply(&mut p, 1, 1, 0);
        assert_eq!(p[3], 128, "alpha is preserved");
    }

    #[test]
    fn directional_blur_amount_zero_is_noop() {
        let mut p = halves();
        let before = p.clone();
        let e = Effect {
            amount: 0.0,
            kind: EffectKind::DirectionalBlur,
            ..Effect::new(EffectKind::DirectionalBlur)
        };
        e.apply(&mut p, 32, 32, 0);
        assert_eq!(p, before, "amount=0 leaves pixels unchanged");
    }

    #[test]
    fn diffusion_glow_is_brightened() {
        // A dark pixel should get brighter from diffusion (blurred duplicate + screen blend).
        let mut p = vec![50u8; 4 * 32 * 32];
        Effect {
            amount: 100.0,
            kind: EffectKind::Diffusion,
            ..Effect::new(EffectKind::Diffusion)
        }
        .apply(&mut p, 32, 32, 0);
        assert!(p[0] > 50, "diffusion brightens dark pixels");
    }

    #[test]
    fn diffusion_keeps_alpha() {
        let mut p = vec![200u8, 100, 50, 128];
        let mut e = Effect::new(EffectKind::Diffusion);
        e.amount = 100.0;
        e.apply(&mut p, 1, 1, 0);
        assert_eq!(p[3], 128, "alpha is preserved");
    }

    #[test]
    fn diffusion_amount_zero_is_noop() {
        let mut p = halves();
        let before = p.clone();
        let e = Effect {
            amount: 0.0,
            kind: EffectKind::Diffusion,
            ..Effect::new(EffectKind::Diffusion)
        };
        e.apply(&mut p, 32, 32, 0);
        assert_eq!(p, before, "amount=0 leaves pixels unchanged");
    }

    #[test]
    fn all_nine_effect_kinds_have_labels() {
        for kind in EffectKind::ALL {
            assert!(!kind.label().is_empty(), "{:?} has a label", kind);
        }
    }

    #[test]
    fn rgb_mixer_sanitizes_params_to_0_2() {
        let e = Effect {
            kind: EffectKind::RgbMixer,
            amount: 50.0,
            params: [3.0, -1.0, f32::NAN, 0.5, 1.0, 2.0, 0.0, f32::INFINITY, 0.5],
            ..Effect::new(EffectKind::RgbMixer)
        };
        let s = e.sanitized();
        assert!(s.params[0] == 2.0, "clamped to max");
        assert!(s.params[1] == 0.0, "clamped to min");
        assert!(s.params[2] == 0.0, "NaN becomes 0");
        assert!(s.params[7] == 0.0, "Inf becomes 0");
    }

    #[test]
    fn color_temperature_sanitizes_angle_range() {
        let e = Effect {
            kind: EffectKind::ColorTemperature,
            amount: 50.0,
            params: [150.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ..Effect::new(EffectKind::ColorTemperature)
        };
        let s = e.sanitized();
        assert!(s.params[0] == 100.0, "clamped to +100");
    }

    #[test]
    fn directional_blur_sanitizes_angle() {
        let e = Effect {
            kind: EffectKind::DirectionalBlur,
            amount: 50.0,
            params: [720.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ..Effect::new(EffectKind::DirectionalBlur)
        };
        let s = e.sanitized();
        assert_eq!(s.params[0] % 360.0, 0.0, "720 wraps to 0");

        let e = Effect {
            kind: EffectKind::DirectionalBlur,
            amount: 50.0,
            params: [-90.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ..Effect::new(EffectKind::DirectionalBlur)
        };
        let s = e.sanitized();
        assert_eq!(s.params[0], 270.0, "-90 wraps to 270");
    }
}

#[cfg(test)]
mod expanded_controls_tests {
    use super::*;
    #[test]
    fn expanded_controls_change_pixels_and_keep_older_defaults() {
        use EffectKind::*;
        let pixel = |kind, amount, params: Option<[f32;9]>, rgb: [u8;3]| {
            let mut e=Effect::new(kind); e.amount=amount;
            if let Some(p)=params {e.params=p;}
            let mut result=[rgb[0],rgb[1],rgb[2],255];
            e.apply(&mut result,1,1,0); result
        };
        let mut p=Effect::new(GreenScreen).expanded_params().unwrap();
        let base=pixel(GreenScreen,30.0,None,[80,200,76]);
        p[8]=1.0;
        assert_eq!(base,pixel(GreenScreen,30.0,Some(p),[80,200,76]));
        p[1]=0.0;
        assert_ne!(base,pixel(GreenScreen,30.0,Some(p),[80,200,76]));
        let mut lum=Effect::new(LumaKey).expanded_params().unwrap();
        lum[8]=1.0; lum[1]=1.0;
        assert_eq!(pixel(LumaKey,50.0,None,[240,240,240])[3],255);
        assert_eq!(pixel(LumaKey,50.0,Some(lum),[240,240,240])[3],0);
        let mut hsl=Effect::new(HslKeyRed).expanded_params().unwrap();
        hsl[8]=1.0;hsl[1]=0.95;
        assert!(pixel(HslKeyRed,50.0,Some(hsl),[180,90,90])[3]>pixel(HslKeyRed,50.0,None,[180,90,90])[3]);
        let mut glow=Effect::new(Glow).expanded_params().unwrap();
        glow[8]=1.0;glow[0]=0.1;
        assert!(pixel(Glow,100.0,Some(glow),[100,100,100])[0]>pixel(Glow,100.0,None,[100,100,100])[0]);
        glow[0]=f32::INFINITY;glow[1]=10000.0;
        let mut e=Effect::new(Glow);e.params=glow;
        let sanitized=e.sanitized();
        assert!(sanitized.params[0].is_finite());
        assert_eq!(sanitized.params[1],100.0);
    }
}
