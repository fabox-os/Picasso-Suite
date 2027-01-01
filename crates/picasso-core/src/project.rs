//! The project as pure data, and reading and writing it as JSON.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::error::EditError;
use crate::time::Fps;
use picasso_color::ColorGrade;

/// The newest project file version this build writes and reads.
pub const FILE_VERSION: u32 = 1;
/// A project file bigger than this is refused before it is parsed.
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
/// Positions and lengths are kept below this, so adding two of them cannot overflow.
pub const MAX_FRAMES: u64 = 1 << 40;
const MAX_MEDIA: usize = 100_000;
const MAX_TRACKS: usize = 256;
const MAX_CLIPS: usize = 1_000_000;
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u64 = 100_000_000;

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);
    };
}

id_type!(
    /// Names an item of the media pool.
    MediaId
);
id_type!(
    /// Names a track.
    TrackId
);
id_type!(
    /// Names a clip; stays the same when the clip moves.
    ClipId
);

/// Where the pictures of a media item come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MediaSource {
    /// One colour.
    Solid { rgb: [u8; 3] },
    /// A left-to-right gradient.
    Gradient { from: [u8; 3], to: [u8; 3] },
    /// Colour bars for checking a monitor.
    ColorBars,
    /// A picture made from a formula: a gradient, test pattern, noise, window, grid, countdown
    /// or timecode. `colors` are the colours the kind uses (see `GeneratorKind::default_colors`).
    Generator {
        pattern: crate::GeneratorKind,
        colors: [[u8; 3]; 4],
        #[serde(default, skip_serializing_if = "crate::GeneratorSettings::is_default")]
        settings: crate::GeneratorSettings,
    },
    /// A still image. `path` is where it was imported from; the bytes are not in the project.
    Image { path: String },
    /// A video file (desktop only). Read from `path` when a picture is needed.
    Video { path: String },
    /// A sound file with no picture (desktop only). It goes on audio tracks.
    Audio { path: String },
    /// A compound clip: the clips of timeline `timeline` (one of the project's timelines that
    /// is kept for it), shown and heard as one clip.
    Compound { timeline: u64, #[serde(default, skip_serializing_if = "std::ops::Not::not")] audio_only: bool },
    /// An effects clip: transparent, with no picture of its own. Its grade and effects apply to
    /// the composite of the tracks below it, like Resolve's Effects Clip.
    EffectsClip,
    /// Text over the picture (a title): transparent where there is no text.
    Title(TitleText),
}

/// The words of a title and how they look. Sizes and places are in thousandths of the picture,
/// so a title looks the same at any resolution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleText {
    pub text: String,
    /// The height of a line, in thousandths of the picture's height.
    #[serde(default = "title_size")]
    pub size: u32,
    #[serde(default = "title_white")]
    pub color: [u8; 3],
    /// Where the middle of the text is, from the left and from the top.
    #[serde(default = "title_half")]
    pub x: u32,
    #[serde(default = "title_half")]
    pub y: u32,
    #[serde(default)]
    pub bold: bool,
    /// The Text+ look: outline, shadow, background, spacing and alignment.
    #[serde(default, skip_serializing_if = "TextStyle::is_plain")]
    pub style: TextStyle,
}

/// How a title's lines line up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

/// The Text+ look of a title. Widths and offsets are in thousandths of the picture's height,
/// opacities in percent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextStyle {
    /// The width of the outline (0: none) and its colour.
    pub outline: u32,
    pub outline_color: [u8; 3],
    /// How far down and right the shadow falls (0: none), its colour, opacity and softness.
    pub shadow: u32,
    pub shadow_color: [u8; 3],
    pub shadow_opacity: u32,
    pub shadow_blur: u32,
    /// A box behind the text, its colour, opacity and the room around the text.
    pub background: bool,
    pub background_color: [u8; 3],
    pub background_opacity: u32,
    pub padding: u32,
    /// Extra room between letters, in thousandths of the text's size (may be negative).
    pub tracking: i32,
    /// The distance between lines, in percent of the usual.
    pub line_spacing: u32,
    pub align: TextAlign,
    /// The text's own opacity, in percent.
    pub opacity: u32,
    /// How the title comes in, and over how many milliseconds from the start of its clip.
    pub animation: crate::title_animation::TitleAnimation,
    pub animation_ms: u32,
    /// Independent exit animation, applied near the end of the actual timeline clip.
    pub animation_out: crate::title_animation::TitleAnimation,
    pub animation_out_ms: u32,
    /// Independent title finish/layout, with an editable highlight or accent.
    pub look: crate::TitleLook,
    pub accent: [u8;3],
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            outline: 0,
            outline_color: [0, 0, 0],
            shadow: 0,
            shadow_color: [0, 0, 0],
            shadow_opacity: 75,
            shadow_blur: 0,
            background: false,
            background_color: [0, 0, 0],
            background_opacity: 60,
            padding: 20,
            tracking: 0,
            line_spacing: 100,
            align: TextAlign::Center,
            opacity: 100,
            animation: crate::title_animation::TitleAnimation::None,
            animation_ms: 600,
            animation_out: crate::title_animation::TitleAnimation::None,
            animation_out_ms: 600,
            look: crate::TitleLook::Plain,
            accent: [255,197,68],
        }
    }
}

impl TextStyle {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// The same style with its numbers in range.
    pub fn sanitized(mut self) -> Self {
        self.outline = self.outline.min(100);
        self.shadow = self.shadow.min(200);
        self.shadow_opacity = self.shadow_opacity.min(100);
        self.shadow_blur = self.shadow_blur.min(100);
        self.background_opacity = self.background_opacity.min(100);
        self.padding = self.padding.min(300);
        self.tracking = self.tracking.clamp(-300, 1000);
        self.line_spacing = self.line_spacing.clamp(50, 400);
        self.opacity = self.opacity.min(100);
        self.animation_ms = self
            .animation_ms
            .clamp(*crate::title_animation::ANIMATION_MS.start(), *crate::title_animation::ANIMATION_MS.end());
        self.animation_out_ms = self.animation_out_ms.clamp(100, 5000);
        self
    }
}

/// The most characters a title holds.
pub const MAX_TITLE_CHARS: usize = 2000;

fn title_size() -> u32 {
    80
}

fn title_white() -> [u8; 3] {
    [255, 255, 255]
}

fn title_half() -> u32 {
    500
}

impl Default for TitleText {
    fn default() -> Self {
        Self {
            text: "Basic Title".into(),
            size: title_size(),
            color: title_white(),
            x: title_half(),
            y: title_half(),
            bold: false,
            style: TextStyle::default(),
        }
    }
}

impl TitleText {
    /// The same title with its values in range: at most [`MAX_TITLE_CHARS`] characters, a size
    /// of 10 to 500 and a place inside the picture.
    pub fn sanitized(mut self) -> Self {
        if self.text.chars().count() > MAX_TITLE_CHARS {
            self.text = self.text.chars().take(MAX_TITLE_CHARS).collect();
        }
        self.size = self.size.clamp(10, 500);
        self.x = self.x.min(1000);
        self.y = self.y.min(1000);
        self.style = self.style.sanitized();
        self
    }
}

impl MediaSource {
    /// The kind of track this media goes on first: sound files on audio tracks, everything else
    /// on video tracks.
    pub fn track_kind(&self) -> TrackKind {
        match self {
            Self::Audio { .. } | Self::Compound { audio_only: true, .. } => TrackKind::Audio,
            _ => TrackKind::Video,
        }
    }

    /// Whether a clip of this media may sit on a track of `kind`. A video's sound may also have
    /// a clip of its own on an audio track, linked to the picture, so it can be cut apart from
    /// it (a J-cut or an L-cut).
    pub fn fits(&self, kind: TrackKind) -> bool {
        kind == self.track_kind()
            || (kind == TrackKind::Audio && matches!(self, Self::Video { .. }))
    }
}

/// An item of the media pool.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: MediaId,
    pub name: String,
    pub source: MediaSource,
    /// Length of the source in frames; `None` for a still, which can be held for any time.
    pub length: Option<u64>,
    /// How long a clip of this media is when it is first placed.
    pub default_duration: u64,
    /// The bin it is kept in (None: the Master bin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin: Option<u64>,
    /// The start timecode the file carries ("01:00:00:00"), when it has one. Used by
    /// Audio > Auto Align Clips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timecode: Option<String>,
}

/// A bin of the media pool: a folder that media can be kept in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bin {
    pub id: u64,
    pub name: String,
}

/// A smart bin: it shows the media whose name contains `contains` (any name when empty) and,
/// when `kind` is set, only media of that type ("Video", "Audio", "Still", "Title"...).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartBin {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub contains: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// The most bins (and smart bins) a project keeps.
pub const MAX_BINS: usize = 500;
/// The longest bin name, in characters.
pub const MAX_BIN_NAME: usize = 120;

/// The type of a media item, as the pool and smart bins name it.
pub fn media_kind(source: &MediaSource) -> &'static str {
    match source {
        MediaSource::Video { .. } => "Video",
        MediaSource::Audio { .. } => "Audio",
        MediaSource::Image { .. } => "Still",
        MediaSource::Title(_) => "Title",
        MediaSource::Compound { .. } => "Compound Clip",
        MediaSource::EffectsClip => "Effects Clip",
        _ => "Generator",
    }
}

impl SmartBin {
    /// Whether `item` belongs in the smart bin.
    pub fn matches(&self, item: &MediaItem) -> bool {
        let needle = self.contains.trim().to_lowercase();
        (needle.is_empty() || item.name.to_lowercase().contains(&needle))
            && self
                .kind
                .as_deref()
                .is_none_or(|k| k == media_kind(&item.source))
    }
}

/// A bin name with control characters taken out, cut to [`MAX_BIN_NAME`].
pub(crate) fn bin_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_BIN_NAME)
        .collect();
    let name = name.trim().to_string();
    if name.is_empty() {
        "Bin".to_string()
    } else {
        name
    }
}

/// Only video exists so far; audio tracks come with the audio page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
}

/// The quietest and loudest gain a clip or a track can have, in decibels.
pub const MIN_GAIN_DB: f32 = -60.0;
pub const MAX_GAIN_DB: f32 = 24.0;

/// How a clip sounds: a gain, and fades at its two ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClipAudio {
    /// Gain in decibels; 0 leaves the sound as it is.
    pub gain_db: f32,
    /// Frames over which the sound rises from silence at the start of the clip.
    pub fade_in: u64,
    /// Frames over which it falls to silence at the end.
    pub fade_out: u64,
    /// How the two fades go: straight, even power, midway, late or early rise, silk.
    #[serde(default, skip_serializing_if = "is_straight")]
    pub fade_curve: crate::FadeCurve,
    /// Opt-in pitch preservation for retimed compound sources; older edits retain tape speed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compound_pitch_lock: bool,
}

fn is_straight(shape: &crate::FadeCurve) -> bool {
    *shape == crate::FadeCurve::Straight
}

impl ClipAudio {
    /// The same values made safe for a clip of `duration` frames: a gain in range (zero if it is
    /// not a number) and fades that fit in the clip together.
    pub fn sanitized(self, duration: u64) -> Self {
        let gain_db = if self.gain_db.is_finite() {
            self.gain_db.clamp(MIN_GAIN_DB, MAX_GAIN_DB)
        } else {
            0.0
        };
        let fade_in = self.fade_in.min(duration);
        let fade_out = self.fade_out.min(duration - fade_in);
        Self {
            gain_db,
            fade_in,
            fade_out,
            fade_curve: self.fade_curve,
            compound_pitch_lock: self.compound_pitch_lock,
        }
    }
}

/// The slowest and fastest a clip can play, as a factor of normal speed.
pub const MIN_SPEED: f32 = 0.05;
pub const MAX_SPEED: f32 = 20.0;

fn speed_default() -> f32 {
    1.0
}

/// Where a clip's picture sits in the frame: moved, scaled, turned and cropped.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// Offset from the middle of the frame, as a fraction of its width and height (right and
    /// down are positive).
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    /// Degrees, clockwise, around the middle of the picture.
    pub rotation: f32,
    /// The part of each side of the picture that is cut off, as a fraction of the picture.
    pub crop_left: f32,
    pub crop_right: f32,
    pub crop_top: f32,
    pub crop_bottom: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            crop_left: 0.0,
            crop_right: 0.0,
            crop_top: 0.0,
            crop_bottom: 0.0,
        }
    }
}

impl Transform {
    /// True when the picture is left exactly as it is.
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// The same values made safe: numbers in range (anything that is not a number becomes the
    /// default), and crops that leave some picture.
    pub fn sanitized(self) -> Self {
        let d = Self::default();
        let fix = |v: f32, default: f32, lo: f32, hi: f32| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                default
            }
        };
        let mut t = Self {
            x: fix(self.x, d.x, -4.0, 4.0),
            y: fix(self.y, d.y, -4.0, 4.0),
            scale_x: fix(self.scale_x, d.scale_x, 0.01, 16.0),
            scale_y: fix(self.scale_y, d.scale_y, 0.01, 16.0),
            rotation: fix(self.rotation, d.rotation, -3600.0, 3600.0),
            crop_left: fix(self.crop_left, 0.0, 0.0, 0.95),
            crop_right: fix(self.crop_right, 0.0, 0.0, 0.95),
            crop_top: fix(self.crop_top, 0.0, 0.0, 0.95),
            crop_bottom: fix(self.crop_bottom, 0.0, 0.0, 0.95),
        };
        // Never crop everything away.
        let width = t.crop_left + t.crop_right;
        if width > 0.98 {
            t.crop_left *= 0.98 / width;
            t.crop_right *= 0.98 / width;
        }
        let height = t.crop_top + t.crop_bottom;
        if height > 0.98 {
            t.crop_top *= 0.98 / height;
            t.crop_bottom *= 0.98 / height;
        }
        t
    }
}

/// How a clip's picture is mixed with what is below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Difference,
}

impl BlendMode {
    pub const ALL: [Self; 8] = [
        Self::Normal,
        Self::Add,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::Darken,
        Self::Lighten,
        Self::Difference,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Add => "Add",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
            Self::Overlay => "Overlay",
            Self::Darken => "Darken",
            Self::Lighten => "Lighten",
            Self::Difference => "Difference",
        }
    }
}

/// Maximum number of third-party OpenFX filters on one clip. They are rendered in order
/// after the built-in effects. Projects store plugin identities, never executable paths.
pub const MAX_OPENFX_EFFECTS: usize = 4;
pub const MAX_OPENFX_KEYS: usize = 128;
const MAX_OPENFX_TOTAL_KEYS: usize = 1024;

/// The timeline chooses a parameter value per frame while an isolated Filter instance itself
/// still exposes a static value. A negative frame preserves the exact interpolation across a
/// cut or trim; it is outside the visible left edge of this clip.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenFxKeyframe {
    pub frame: i64,
    pub value: f64,
}

/// Explicit still-image routing to the exact named additional input exposed by a General OFX effect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenFxAuxiliary {
    pub name: String,
    pub media: MediaId,
}
impl OpenFxAuxiliary {
    pub fn is_valid(&self) -> bool {
        !self.name.is_empty()
            && self.name.len() <= 63
            && self.name != "Source"
            && self.name != "Output"
            && self.name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenFxEffect {
    pub identifier: String,
    pub version_major: u32,
    pub enabled: bool,
    #[serde(default)]
    pub parameters: std::collections::BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub animation: std::collections::BTreeMap<String, Vec<OpenFxKeyframe>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auxiliary: Option<OpenFxAuxiliary>,
}

impl OpenFxEffect {
    fn name_valid(name: &str) -> bool {
        !name.is_empty() && name.len() <= 255 && !name.chars().any(|c| c.is_control())
    }

    pub fn is_valid(&self) -> bool {
        Self::name_valid(&self.identifier)
            && self.auxiliary.as_ref().is_none_or(OpenFxAuxiliary::is_valid)
            && self.parameters.keys().chain(self.animation.keys()).collect::<HashSet<_>>().len() <= 32
            && self.parameters.iter().all(|(name, value)| {
                Self::name_valid(name) && value.is_finite()
            })
            && self.animation.values().map(Vec::len).sum::<usize>() <= MAX_OPENFX_TOTAL_KEYS
            && self.animation.iter().all(|(name, keys)| {
                Self::name_valid(name) && !keys.is_empty() && keys.len() <= MAX_OPENFX_KEYS
                    && keys.iter().all(|k| k.frame.unsigned_abs() <= MAX_FRAMES && k.value.is_finite())
                    && keys.windows(2).all(|pair| pair[0].frame < pair[1].frame)
            })
    }

    /// Return the animated value, if this parameter has keys. Discrete choices and switches
    /// use held values; numeric parameters interpolate linearly. Bounds outside the authored
    /// range hold the nearest endpoint.
    pub fn animated_value(&self, name: &str, frame: i64, hold: bool) -> Option<f64> {
        let keys = self.animation.get(name)?;
        let index = keys.partition_point(|k| k.frame <= frame);
        if index == 0 {
            return keys.first().map(|k| k.value);
        }
        let left = keys.get(index - 1)?;
        let Some(right) = keys.get(index) else { return Some(left.value); };
        if hold || frame == left.frame {
            return Some(left.value);
        }
        let t = (frame - left.frame) as f64 / (right.frame - left.frame) as f64;
        Some(left.value * (1.0 - t) + right.value * t)
    }

    /// Insert or replace a key without mutating the track on invalid input or over-budget data.
    pub fn set_key(&mut self, name: &str, frame: i64, value: f64) -> Result<(), &'static str> {
        let mut next = self.clone();
        let keys = next.animation.entry(name.into()).or_default();
        match keys.binary_search_by_key(&frame, |k| k.frame) {
            Ok(index) => keys[index].value = value,
            Err(index) => keys.insert(index, OpenFxKeyframe { frame, value }),
        }
        if !next.is_valid() {
            return Err("invalid OpenFX keyframe or keyframe limit reached");
        }
        self.animation = next.animation;
        Ok(())
    }

    pub fn remove_key(&mut self, name: &str, frame: i64) {
        if let Some(keys) = self.animation.get_mut(name) {
            keys.retain(|k| k.frame != frame);
            if keys.is_empty() {
                self.animation.remove(name);
            }
        }
    }

    /// Shift all keys while preserving those before the clip's new start. Keeping the original
    /// pair on either side of the edit is exact for both linear and held interpolation.
    pub(crate) fn shift_keys(&mut self, delta: i64) {
        for keys in self.animation.values_mut() {
            for k in keys.iter_mut() {
                k.frame = k.frame.saturating_add(delta).clamp(-(MAX_FRAMES as i64), MAX_FRAMES as i64);
            }
            keys.dedup_by_key(|k| k.frame);
        }
    }
}

/// A piece of media placed on a track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub media: MediaId,
    pub name: String,
    /// First frame on the timeline.
    pub start: u64,
    /// First frame of the media that is shown.
    pub source_in: u64,
    /// Number of frames; never zero.
    pub duration: u64,
    /// 0 is invisible, 1 covers what is below.
    pub opacity: f32,
    pub grade: ColorGrade,
    /// A disabled clip stays on the timeline but is not shown.
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    #[serde(default)]
    pub audio: ClipAudio,
    /// How many frames of the media pass in one frame of the timeline (1 is normal speed).
    #[serde(default = "speed_default")]
    pub speed: f32,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default)]
    pub blend: BlendMode,
    /// Clips that share a link move, trim, split and are deleted together, while Linked
    /// Selection is on: a video and its sound.
    #[serde(default)]
    pub link: Option<u64>,
    /// The serial nodes after the first one (`grade`), applied in order: node 02, 03 and on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<ColorGrade>,
    /// Opt-in float carry across compatible serial grading nodes, SDR working space only.
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub high_precision_grade:bool,
    /// Dedicated clip-local grade for native PQ/HLG Deliver, separate from SDR Color.
    #[serde(default, skip_serializing_if="crate::HdrGrade::is_identity")]
    pub hdr_grade: crate::HdrGrade,
    /// Whether the clip's sound is heard. A video clip whose sound has its own linked clip on an
    /// audio track is silent, so the sound is not heard twice.
    #[serde(default = "enabled_by_default")]
    pub sound: bool,
    /// The clip plays its footage backwards: its first frame shows the last frame it uses.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reverse: bool,
    /// The clip holds one frame of its footage (`source_in`) for its whole length.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub freeze: bool,
    /// A transition from the clip that ends where this one starts, centred on the cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<Transition>,
    /// A locked clip cannot be moved, trimmed, cut or deleted (it can still be graded).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// The clip's colour on the timeline, one of [`CLIP_COLORS`] (None is the track's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u8>,
    /// Animated properties: opacity, position, zoom and rotation over the clip.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<crate::keyframe::KeyTrack>,
    /// Video effects, applied in order after the grade.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<picasso_color::Effect>,
    /// Optional acyclic split/merge of two native-effect lanes. OpenFX and placement remain
    /// serial after the native stack.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub spectra_branch:Option<crate::SpectraBranch>,
    /// Native OpenFX CPU filters. Only expressly approved local plugins may render these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ofx_effects: Vec<OpenFxEffect>,
    /// Stabilization: whether it is on, how it is modeled and the measured frame transforms.
    #[serde(default)]
    pub stabilization: crate::StabilizationSettings,
    /// Tracked points/planes and their measured frames, used by Match Move and window tracking.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracking_data: Vec<crate::TrackData>,
    /// Voice dip: where the music of this clip is taken down, in frames of the timeline (they
    /// follow the speech, not the clip).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_dip: Option<crate::VoiceDip>,
}

/// The colours a clip can be given (Mark > Set Clip Color), as names and sRGB.
pub const CLIP_COLORS: [(&str, [u8; 3]); 16] = [
    ("Orange", [235, 110, 1]),
    ("Apricot", [255, 168, 51]),
    ("Yellow", [226, 169, 2]),
    ("Lime", [159, 198, 22]),
    ("Olive", [94, 153, 32]),
    ("Green", [68, 143, 101]),
    ("Teal", [0, 152, 153]),
    ("Navy", [21, 98, 132]),
    ("Blue", [67, 117, 196]),
    ("Purple", [144, 99, 203]),
    ("Violet", [209, 82, 152]),
    ("Pink", [233, 140, 181]),
    ("Tan", [185, 175, 151]),
    ("Beige", [198, 160, 119]),
    ("Brown", [153, 102, 0]),
    ("Chocolate", [140, 90, 63]),
];

/// How one clip turns into the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransitionKind {
    /// The pictures mix (and the sounds cross-fade).
    #[default]
    CrossDissolve,
    /// The first picture fades to black, then the second fades in.
    DipToBlack,
    // The more transitions. Each is the first picture at its start and the second at its end.
    BrightnessFlash,
    ZoomIn,
    ZoomInOut,
    CrashZoom,
    Rotate,
    Rotate90,
    NoiseDissolve,
    Glitch,
    CameraShakeTransition,
    Circles,
    Flip3d,
    SlicePush,
    Warp,
    DropWarp,
    TunnelOfLight,
    BurnAway,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    PanLeft,
    PanRight,
    PanUp,
    PanDown,
    FallAndBounce,
    FilmStrip,
    ForegroundWipe,
    PaintOn,
    RoundAndDown,
    /// Both pictures blur, most in the middle, while they dissolve.
    BlurDissolve,
    /// Both pictures add up: brighter in the middle, back to normal at both ends.
    AdditiveDissolve,
    /// The brighter of the two pictures shows, per colour.
    NonAdditiveDissolve,
    /// Hides a jump cut by morphing along the motion between the pictures (a short transition).
    SmoothCut,
    // Motion: the picture moves off or in two parts.
    SlideOutLeft,
    SlideOutRight,
    SlideOutUp,
    SlideOutDown,
    BarnDoorVertical,
    BarnDoorHorizontal,
    BarnDoorVerticalReverse,
    BarnDoorHorizontalReverse,
    SplitHorizontal,
    SplitVertical,
    SplitHorizontalReverse,
    SplitVerticalReverse,
    // The wipes, irises and shapes: a moving edge (or a growing shape) shows the second picture.
    WipeLeft,
    WipeRight,
    WipeUp,
    WipeDown,
    PushLeft,
    PushRight,
    PushUp,
    PushDown,
    BandWipe,
    BandWipeVertical,
    BandWipeBilinear,
    BandWipeVerticalBilinear,
    CenterWipe,
    ClockWipe,
    RadialWipe,
    SpiralWipe,
    VenetianBlindWipe,
    XWipe,
    ArrowIris,
    CrossIris,
    DiamondIris,
    EyeIris,
    HexagonIris,
    OvalIris,
    PentagonIris,
    SquareIris,
    TriangleIris,
    ArrowIrisDown,
    ArrowIrisLeft,
    ArrowIrisRight,
    HexagonIrisVertical,
    OvalIrisTall,
    PentagonIrisDown,
    TriangleIrisDown,
    TriangleIrisLeft,
    TriangleIrisRight,
    BoxUpperLeft,
    BoxUpperRight,
    BoxLowerLeft,
    BoxLowerRight,
    BoxLeftCenter,
    BoxTopCenter,
    BoxRightCenter,
    BoxBottomCenter,
    HeartShape,
    StarShape,
    StarShape4,
    StarShape6,
    TriangleLeftShape,
    TriangleRightShape,
    // Looks made of noise, cells and light (the picture changes in blobs, cells, rain, ...).
    InterferenceBlast,
    Bubbles,
    ZoomSwirl,
    Honeycomb,
    InkBleed,
    KaleidoscopeSpin,
    LensFlareWipe,
    LiquidSmudge,
    LumaFade,
    DigitalRain,
    ParticleWind,
    PixelSwap,
    PlasmaBurn,
    RadialZoomBlur,
    RgbDisplacement,
    TriangleMosaic,
    VhsRoll,
    Shatter,
}

impl TransitionKind {
    pub fn supports_direction(self)->bool {
        matches!(self,Self::SlideLeft|Self::SlideRight|Self::SlideUp|Self::SlideDown|
            Self::PanLeft|Self::PanRight|Self::PanUp|Self::PanDown|
            Self::SlideOutLeft|Self::SlideOutRight|Self::SlideOutUp|Self::SlideOutDown|
            Self::WipeLeft|Self::WipeRight|Self::WipeUp|Self::WipeDown|
            Self::PushLeft|Self::PushRight|Self::PushUp|Self::PushDown|
            Self::BarnDoorHorizontal|Self::BarnDoorVertical|Self::BarnDoorHorizontalReverse|Self::BarnDoorVerticalReverse|
            Self::SplitHorizontal|Self::SplitVertical|Self::SplitHorizontalReverse|Self::SplitVerticalReverse|
            Self::BandWipe|Self::BandWipeVertical|Self::BandWipeBilinear|Self::BandWipeVerticalBilinear|
            Self::CenterWipe|Self::VenetianBlindWipe|Self::BurnAway|Self::FallAndBounce|Self::ParticleWind|Self::LensFlareWipe)
    }
    pub fn direction_is_axis(self)->bool {
        matches!(self,Self::BarnDoorHorizontal|Self::BarnDoorVertical|Self::BarnDoorHorizontalReverse|Self::BarnDoorVerticalReverse|
            Self::SplitHorizontal|Self::SplitVertical|Self::SplitHorizontalReverse|Self::SplitVerticalReverse|
            Self::BandWipe|Self::BandWipeVertical|Self::BandWipeBilinear|Self::BandWipeVerticalBilinear|Self::CenterWipe)
    }
    pub fn supports_zoom(self)->bool {
        matches!(self,Self::ZoomIn|Self::ZoomInOut|Self::CrashZoom|Self::FilmStrip|Self::ZoomSwirl|Self::RadialZoomBlur|Self::KaleidoscopeSpin|Self::ForegroundWipe)
    }
    pub fn supports_strength(self)->bool {
        !matches!(self,Self::CrossDissolve|Self::DipToBlack)
    }
    pub fn default_elements(self)->Option<u8> {
        match self {
            Self::Circles|Self::PaintOn|Self::BandWipe|Self::BandWipeVertical|Self::BandWipeBilinear|Self::BandWipeVerticalBilinear|Self::VenetianBlindWipe|Self::Honeycomb|Self::Shatter=>Some(8),
            Self::SlicePush|Self::KaleidoscopeSpin|Self::PixelSwap=>Some(6),
            Self::Glitch=>Some(24),Self::Bubbles=>Some(12),Self::DigitalRain=>Some(48),
            Self::RgbDisplacement=>Some(28),Self::TriangleMosaic=>Some(10),
            Self::NoiseDissolve=>Some(27),Self::InkBleed=>Some(6),Self::LiquidSmudge|Self::PlasmaBurn=>Some(5),Self::ParticleWind=>Some(30),
            _=>None,
        }
    }
    pub fn default_effect_color(self)->Option<[u8;3]>{
        match self {
            Self::BrightnessFlash | Self::ForegroundWipe | Self::ParticleWind=>Some([255;3]),
            Self::TunnelOfLight=>Some([255,242,204]),Self::BurnAway=>Some([255,115,26]),
            Self::FilmStrip=>Some([28,28,32]),Self::LensFlareWipe=>Some([255,217,153]),
            Self::InkBleed=>Some([10,10,26]),Self::DigitalRain=>Some([51,255,102]),Self::PlasmaBurn=>Some([255,191,64]),
            _=>None,
        }
    }
    pub fn supports_angle(self)->bool {
        matches!(self,Self::Rotate|Self::Rotate90|Self::ClockWipe|Self::RoundAndDown)
    }
    /// These kinds have explicit moving edges that can carry a border.
    pub fn supports_edge(self) -> bool {
        matches!(self,
            Self::ForegroundWipe | Self::SlideOutLeft | Self::SlideOutRight | Self::SlideOutUp | Self::SlideOutDown |
            Self::BarnDoorVertical | Self::BarnDoorHorizontal | Self::BarnDoorVerticalReverse | Self::BarnDoorHorizontalReverse |
            Self::SplitHorizontal | Self::SplitVertical | Self::SplitHorizontalReverse | Self::SplitVerticalReverse |
            Self::WipeLeft | Self::WipeRight | Self::WipeUp | Self::WipeDown | Self::PushLeft | Self::PushRight |
            Self::PushUp | Self::PushDown | Self::BandWipe | Self::BandWipeVertical | Self::BandWipeBilinear |
            Self::BandWipeVerticalBilinear | Self::CenterWipe | Self::ClockWipe | Self::RadialWipe | Self::SpiralWipe |
            Self::VenetianBlindWipe | Self::XWipe | Self::ArrowIris | Self::CrossIris | Self::DiamondIris |
            Self::EyeIris | Self::HexagonIris | Self::OvalIris | Self::PentagonIris | Self::SquareIris |
            Self::TriangleIris | Self::ArrowIrisDown | Self::ArrowIrisLeft | Self::ArrowIrisRight |
            Self::HexagonIrisVertical | Self::OvalIrisTall | Self::PentagonIrisDown | Self::TriangleIrisDown |
            Self::TriangleIrisLeft | Self::TriangleIrisRight | Self::BoxUpperLeft | Self::BoxUpperRight |
            Self::BoxLowerLeft | Self::BoxLowerRight | Self::BoxLeftCenter | Self::BoxTopCenter |
            Self::BoxRightCenter | Self::BoxBottomCenter | Self::HeartShape | Self::StarShape |
            Self::StarShape4 | Self::StarShape6 | Self::TriangleLeftShape | Self::TriangleRightShape)
    }

    /// Every kind: the two dissolves, then the more transitions.
    pub const ALL: [Self; 115] = [
        Self::CrossDissolve,
        Self::DipToBlack,
        Self::BrightnessFlash,
        Self::ZoomIn,
        Self::ZoomInOut,
        Self::CrashZoom,
        Self::Rotate,
        Self::Rotate90,
        Self::NoiseDissolve,
        Self::Glitch,
        Self::CameraShakeTransition,
        Self::Circles,
        Self::Flip3d,
        Self::SlicePush,
        Self::Warp,
        Self::DropWarp,
        Self::TunnelOfLight,
        Self::BurnAway,
        Self::SlideLeft,
        Self::SlideRight,
        Self::SlideUp,
        Self::SlideDown,
        Self::PanLeft,
        Self::PanRight,
        Self::PanUp,
        Self::PanDown,
        Self::FallAndBounce,
        Self::FilmStrip,
        Self::ForegroundWipe,
        Self::PaintOn,
        Self::RoundAndDown,
        Self::BlurDissolve,
        Self::AdditiveDissolve,
        Self::NonAdditiveDissolve,
        Self::SmoothCut,
        Self::SlideOutLeft,
        Self::SlideOutRight,
        Self::SlideOutUp,
        Self::SlideOutDown,
        Self::BarnDoorVertical,
        Self::BarnDoorHorizontal,
        Self::BarnDoorVerticalReverse,
        Self::BarnDoorHorizontalReverse,
        Self::SplitHorizontal,
        Self::SplitVertical,
        Self::SplitHorizontalReverse,
        Self::SplitVerticalReverse,
        Self::WipeLeft,
        Self::WipeRight,
        Self::WipeUp,
        Self::WipeDown,
        Self::PushLeft,
        Self::PushRight,
        Self::PushUp,
        Self::PushDown,
        Self::BandWipe,
        Self::BandWipeVertical,
        Self::BandWipeBilinear,
        Self::BandWipeVerticalBilinear,
        Self::CenterWipe,
        Self::ClockWipe,
        Self::RadialWipe,
        Self::SpiralWipe,
        Self::VenetianBlindWipe,
        Self::XWipe,
        Self::ArrowIris,
        Self::CrossIris,
        Self::DiamondIris,
        Self::EyeIris,
        Self::HexagonIris,
        Self::OvalIris,
        Self::PentagonIris,
        Self::SquareIris,
        Self::TriangleIris,
        Self::ArrowIrisDown,
        Self::ArrowIrisLeft,
        Self::ArrowIrisRight,
        Self::HexagonIrisVertical,
        Self::OvalIrisTall,
        Self::PentagonIrisDown,
        Self::TriangleIrisDown,
        Self::TriangleIrisLeft,
        Self::TriangleIrisRight,
        Self::BoxUpperLeft,
        Self::BoxUpperRight,
        Self::BoxLowerLeft,
        Self::BoxLowerRight,
        Self::BoxLeftCenter,
        Self::BoxTopCenter,
        Self::BoxRightCenter,
        Self::BoxBottomCenter,
        Self::HeartShape,
        Self::StarShape,
        Self::StarShape4,
        Self::StarShape6,
        Self::TriangleLeftShape,
        Self::TriangleRightShape,
        Self::InterferenceBlast,
        Self::Bubbles,
        Self::ZoomSwirl,
        Self::Honeycomb,
        Self::InkBleed,
        Self::KaleidoscopeSpin,
        Self::LensFlareWipe,
        Self::LiquidSmudge,
        Self::LumaFade,
        Self::DigitalRain,
        Self::ParticleWind,
        Self::PixelSwap,
        Self::PlasmaBurn,
        Self::RadialZoomBlur,
        Self::RgbDisplacement,
        Self::TriangleMosaic,
        Self::VhsRoll,
        Self::Shatter,
    ];

    /// The 45 more transitions (zooms, glitch, slides, blur dissolve, ...), in the order of the
    /// More Transitions menu.
    pub fn extra() -> &'static [Self] {
        &Self::ALL[2..47]
    }

    /// The 50 wipes, irises and shapes, in the order of the Wipe, Iris and Shape menus.
    pub fn wipes() -> &'static [Self] {
        &Self::ALL[47..97]
    }

    /// The 18 looks made of noise, cells and light (ink, bubbles, honeycomb, rain, shatter...), in
    /// the order of the Looks menu.
    pub fn looks() -> &'static [Self] {
        &Self::ALL[97..]
    }

    /// The name people know it by.
    pub fn label(self) -> &'static str {
        match self {
            Self::CrossDissolve => "Cross Dissolve",
            Self::DipToBlack => "Dip to Color",
            Self::BrightnessFlash => "Brightness Flash",
            Self::ZoomIn => "Zoom In",
            Self::ZoomInOut => "Zoom In and Out",
            Self::CrashZoom => "Crash Zoom",
            Self::Rotate => "Rotate",
            Self::Rotate90 => "Rotate 90",
            Self::NoiseDissolve => "Noise Dissolve",
            Self::Glitch => "Glitch",
            Self::CameraShakeTransition => "Camera Shake",
            Self::Circles => "Circles",
            Self::Flip3d => "Flip 3D",
            Self::SlicePush => "Slice Push",
            Self::Warp => "Warp",
            Self::DropWarp => "Drop Warp",
            Self::TunnelOfLight => "Tunnel of Light",
            Self::BurnAway => "Burn Away",
            Self::SlideLeft => "Slide Left",
            Self::SlideRight => "Slide Right",
            Self::SlideUp => "Slide Up",
            Self::SlideDown => "Slide Down",
            Self::PanLeft => "Pan Left",
            Self::PanRight => "Pan Right",
            Self::PanUp => "Pan Up",
            Self::PanDown => "Pan Down",
            Self::FallAndBounce => "Fall and Bounce",
            Self::FilmStrip => "Film Strip",
            Self::ForegroundWipe => "Foreground Wipe",
            Self::PaintOn => "Paint On",
            Self::RoundAndDown => "Round and Down",
            Self::BlurDissolve => "Blur Dissolve",
            Self::AdditiveDissolve => "Additive Dissolve",
            Self::NonAdditiveDissolve => "Non-Additive Dissolve",
            Self::SmoothCut => "Smooth Cut",
            Self::SlideOutLeft => "Slide Out Left",
            Self::SlideOutRight => "Slide Out Right",
            Self::SlideOutUp => "Slide Out Up",
            Self::SlideOutDown => "Slide Out Down",
            Self::BarnDoorVertical => "Barn Door Vertical",
            Self::BarnDoorHorizontal => "Barn Door Horizontal",
            Self::BarnDoorVerticalReverse => "Barn Door Vertical Reverse",
            Self::BarnDoorHorizontalReverse => "Barn Door Horizontal Reverse",
            Self::SplitHorizontal => "Split Horizontal",
            Self::SplitVertical => "Split Vertical",
            Self::SplitHorizontalReverse => "Split Horizontal Reverse",
            Self::SplitVerticalReverse => "Split Vertical Reverse",
            Self::WipeLeft => "Wipe Left",
            Self::WipeRight => "Wipe Right",
            Self::WipeUp => "Wipe Up",
            Self::WipeDown => "Wipe Down",
            Self::PushLeft => "Push Left",
            Self::PushRight => "Push Right",
            Self::PushUp => "Push Up",
            Self::PushDown => "Push Down",
            Self::BandWipe => "Band Wipe",
            Self::BandWipeVertical => "Band Wipe Vertical",
            Self::BandWipeBilinear => "Band Wipe Bilinear",
            Self::BandWipeVerticalBilinear => "Band Wipe Vertical Bilinear",
            Self::CenterWipe => "Center Wipe",
            Self::ClockWipe => "Clock Wipe",
            Self::RadialWipe => "Radial Wipe",
            Self::SpiralWipe => "Spiral Wipe",
            Self::VenetianBlindWipe => "Venetian Blind Wipe",
            Self::XWipe => "X Wipe",
            Self::ArrowIris => "Arrow Iris",
            Self::CrossIris => "Cross Iris",
            Self::DiamondIris => "Diamond Iris",
            Self::EyeIris => "Eye Iris",
            Self::HexagonIris => "Hexagon Iris",
            Self::OvalIris => "Oval Iris",
            Self::PentagonIris => "Pentagon Iris",
            Self::SquareIris => "Square Iris",
            Self::TriangleIris => "Triangle Iris",
            Self::ArrowIrisDown => "Arrow Iris Down",
            Self::ArrowIrisLeft => "Arrow Iris Left",
            Self::ArrowIrisRight => "Arrow Iris Right",
            Self::HexagonIrisVertical => "Hexagon Iris Vertical",
            Self::OvalIrisTall => "Oval Iris Tall",
            Self::PentagonIrisDown => "Pentagon Iris Down",
            Self::TriangleIrisDown => "Triangle Iris Down",
            Self::TriangleIrisLeft => "Triangle Iris Left",
            Self::TriangleIrisRight => "Triangle Iris Right",
            Self::BoxUpperLeft => "Box Upper Left",
            Self::BoxUpperRight => "Box Upper Right",
            Self::BoxLowerLeft => "Box Lower Left",
            Self::BoxLowerRight => "Box Lower Right",
            Self::BoxLeftCenter => "Box Left Center",
            Self::BoxTopCenter => "Box Top Center",
            Self::BoxRightCenter => "Box Right Center",
            Self::BoxBottomCenter => "Box Bottom Center",
            Self::HeartShape => "Heart",
            Self::StarShape => "Star",
            Self::StarShape4 => "Star 4-Point",
            Self::StarShape6 => "Star 6-Point",
            Self::TriangleLeftShape => "Triangle Left",
            Self::TriangleRightShape => "Triangle Right",
            Self::InterferenceBlast => "Interference Blast",
            Self::Bubbles => "Bubbles",
            Self::ZoomSwirl => "Zoom Swirl",
            Self::Honeycomb => "Honeycomb",
            Self::InkBleed => "Ink Bleed",
            Self::KaleidoscopeSpin => "Kaleidoscope Spin",
            Self::LensFlareWipe => "Lens Flare Wipe",
            Self::LiquidSmudge => "Liquid Smudge",
            Self::LumaFade => "Luma Fade",
            Self::DigitalRain => "Digital Rain",
            Self::ParticleWind => "Particle Wind",
            Self::PixelSwap => "Pixel Swap",
            Self::PlasmaBurn => "Plasma Burn",
            Self::RadialZoomBlur => "Radial Zoom Blur",
            Self::RgbDisplacement => "RGB Displacement",
            Self::TriangleMosaic => "Triangle Mosaic",
            Self::VhsRoll => "VHS Roll",
            Self::Shatter => "Shatter",
        }
    }

    /// The kind with this variant name (as `{:?}` writes it), for files that carry it.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| format!("{k:?}") == name)
    }
}

/// A transition at the start of a clip: `frames` long, half before the cut and half after.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    #[serde(default)]
    pub kind: TransitionKind,
    pub frames: u64,
    #[serde(default, skip_serializing_if = "TransitionSettings::is_default")]
    pub settings: TransitionSettings,
}

/// Cardinal direction of a travelling transition. None keeps each original preset.
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub enum TransitionDirection { Left,Right,Up,Down }
impl TransitionDirection {
    pub const ALL:[Self;4]=[Self::Left,Self::Right,Self::Up,Self::Down];
    pub fn label(self)->&'static str {match self {Self::Left=>"Left",Self::Right=>"Right",Self::Up=>"Up",Self::Down=>"Down"}}
    pub fn vector(self)->(f32,f32){match self {Self::Left=>(-1.0,0.0),Self::Right=>(1.0,0.0),Self::Up=>(0.0,-1.0),Self::Down=>(0.0,1.0)}}
}

/// Non-destructive transition parameters; percentages are normalized in the renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransitionSettings {
    pub reverse: bool,
    pub direction: Option<TransitionDirection>,
    /// Relative zoom amplitude in percent of the original look.
    pub zoom: Option<u16>,
    /// Effect mix in percent; zero is a clean dissolve, 100 is the complete effect.
    pub strength: Option<u8>,
    /// Number of bands/cells/rings where the effect uses a repeating field.
    pub elements: Option<u8>,
    /// Absolute rotation in degrees for rotate, clock and round-and-down.
    pub angle: Option<i16>,
    /// Color of an intrinsic light, film edge, ink or plasma (None uses the original preset).
    pub effect_color: Option<[u8;3]>,
    /// Temporal shutter width (0–100 percent of a transition frame).
    pub motion_blur: u8,
    /// Width of the colored edge (0–20 percent of the wipe's travel).
    pub border: u8,
    pub border_color: [u8; 3],
    /// Dip to Color Dissolve midpoint (None retains the historical black dip).
    pub dip_color: Option<[u8;3]>,
    /// Additional feather, in percent of the wipe travel.
    pub feather: u8,
}
impl TransitionSettings {
    pub fn is_default(&self) -> bool { *self == Self::default() }
    pub fn sanitized(mut self) -> Self {
        self.zoom=self.zoom.map(|v|v.min(200));
        self.strength=self.strength.map(|v|v.min(100));
        self.elements=self.elements.map(|v|v.clamp(2,64));
        self.angle=self.angle.map(|v|v.clamp(-360,360));
        self.motion_blur = self.motion_blur.min(100);
        self.border = self.border.min(20);
        self.feather = self.feather.min(25);
        self
    }
}

/// The longest transition, in frames.
pub const MAX_TRANSITION: u64 = 100_000;

/// A track of a timeline read from another program, for [`crate::Command::ImportTimeline`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportedTrack {
    pub kind: TrackKind,
    pub muted: bool,
    pub clips: Vec<ImportedClip>,
}

/// A clip of an imported timeline: media of the pool, where it sits and what of it it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportedClip {
    pub media: MediaId,
    pub name: String,
    /// First frame on the timeline.
    pub start: u64,
    /// First frame of the media that is shown.
    pub source_in: u64,
    /// Frames on the timeline.
    pub duration: u64,
    pub speed: f32,
    pub reverse: bool,
    pub freeze: bool,
    pub enabled: bool,
    /// A discrete source picture slot: do not infer embedded sound from its file.
    #[serde(default)]
    pub picture_only: bool,
    /// Constant clip audio level from supported external interchange operations.
    #[serde(default)]
    pub audio_gain_db: Option<f32>,
    /// A transition from the clip before, centred on the cut.
    pub transition: Option<Transition>,
}

/// How long the transition between `left` and the clip after it, `right`, plays: None when
/// there is none, or the clips do not touch. It is never longer than twice either clip, since
/// each gives at most its whole length to it.
pub fn transition_frames(left: &Clip, right: &Clip) -> Option<u64> {
    let t = right.transition?;
    if left.end() != right.start {
        return None;
    }
    let frames = t
        .frames
        .min(left.duration.saturating_mul(2))
        .min(right.duration.saturating_mul(2));
    (frames >= 2).then_some(frames)
}

/// The transition at frame `at` of `track`, if one is playing there: the clip before the cut,
/// the clip after it, and how far through the transition `at` is (0 to 1).
pub fn transition_at(track: &Track, at: u64) -> Option<(&Clip, &Clip, TransitionKind, f32)> {
    track.clips.windows(2).find_map(|pair| {
        let (left, right) = (&pair[0], &pair[1]);
        let t = right.transition?;
        let frames = transition_frames(left, right)?;
        let first = right.start.checked_sub(frames / 2)?;
        if at < first || at >= first + frames {
            return None;
        }
        let progress = ((at - first) as f32 + 0.5) / frames as f32;
        Some((left, right, t.kind, progress))
    })
}

fn enabled_by_default() -> bool {
    true
}

/// A marker on the timeline: a frame, a name and one of eight colours.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub frame: u64,
    pub name: String,
    /// 0 to 7.
    pub color: u8,
}

/// The most markers a project may have.
pub const MAX_MARKERS: usize = 10_000;
/// The number of marker colours.
pub const MARKER_COLORS: u8 = 8;

impl Clip {
    /// How many frames of the media `frames` frames of the timeline use at this clip's speed.
    pub fn source_frames(&self, frames: u64) -> u64 {
        if self.freeze {
            return 0;
        }
        (frames as f64 * f64::from(self.speed)).round() as u64
    }

    /// How many frames of the media the whole clip uses.
    pub fn source_span(&self) -> u64 {
        if self.freeze {
            return 1;
        }
        (self.duration as f64 * f64::from(self.speed)).ceil() as u64
    }

    /// The frame of the media shown at timeline frame `frame`.
    pub fn source_frame_at(&self, frame: u64) -> u64 {
        let along = self.source_frames(frame.saturating_sub(self.start));
        if self.reverse {
            // Counted back from the last frame the clip uses.
            let last = self.source_in.saturating_add(self.source_span().saturating_sub(1));
            return last.saturating_sub(along).max(self.source_in);
        }
        self.source_in.saturating_add(along)
    }

    /// The first frame after the clip.
    pub fn end(&self) -> u64 {
        self.start.saturating_add(self.duration)
    }

    pub fn contains(&self, frame: u64) -> bool {
        frame >= self.start && frame < self.end()
    }

    /// How many colour nodes the clip has: the first (`grade`) and the serial ones after it.
    pub fn node_count(&self) -> usize {
        1 + self.nodes.len()
    }

    /// Node `n` (0 is the first, `grade`).
    pub fn node(&self, n: usize) -> Option<&ColorGrade> {
        match n {
            0 => Some(&self.grade),
            n => self.nodes.get(n - 1),
        }
    }

    pub fn node_mut(&mut self, n: usize) -> Option<&mut ColorGrade> {
        match n {
            0 => Some(&mut self.grade),
            n => self.nodes.get_mut(n - 1),
        }
    }

    /// Whether any node changes the picture.
    pub fn is_graded(&self) -> bool {
        self.grade.has_effect() || self.nodes.iter().any(ColorGrade::has_effect)
    }

    /// Legacy direct grading entry: sample the first clip frame.
    pub fn apply_nodes(&self, rgba: &mut [u8], width: usize, height: usize) {
        self.apply_nodes_at(rgba,width,height,self.start);
    }

    /// Grade each node at the timeline frame shown by the renderer. Animation is clip-local
    /// and holds the first/last visible frame when a transition samples beyond its edge.
    pub fn apply_nodes_at(&self, rgba:&mut [u8], width:usize, height:usize, at:u64) {
        let local=at.saturating_sub(self.start).min(self.duration.saturating_sub(1));
        let all:Vec<_>=std::iter::once(&self.grade).chain(&self.nodes).map(|g|g.at_frame(local)).collect();
        let refs:Vec<_>=all.iter().map(|g|g.as_ref()).collect();
        crate::grade_precision::apply_nodes(&refs,rgba,width,height,self.high_precision_grade);
    }
}

/// A track's picture is on unless the project was saved before the switch existed.
fn picture_on() -> bool {
    true
}

/// Maximum channels exposed from one physical capture device. One hardware clock
/// keeps all routed takes aligned; devices and system defaults are machine-specific.
pub const MAX_RECORD_CHANNELS: u16 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingInput {
    Mono { channel: u16 },
    Stereo { first: u16 },
}
impl RecordingInput {
    pub fn required_channels(self) -> Option<u16> {
        match self {
            Self::Mono { channel } if (1..=MAX_RECORD_CHANNELS).contains(&channel) => Some(channel),
            Self::Stereo { first } if (1..MAX_RECORD_CHANNELS).contains(&first) => Some(first + 1),
            _ => None,
        }
    }
}

/// A stereo submix whose single destination is Main or another named bus.
pub const MAX_AUDIO_BUSES: usize = 16;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioBus {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    /// EQ, dynamics, ordered native inserts and parameter automation applied to the summed bus.
    #[serde(default, skip_serializing_if = "crate::audio_fx::TrackFx::is_plain")]
    pub fx: crate::audio_fx::TrackFx,
}
impl AudioBus {
    pub fn clean_name(name: &str) -> String {
        name.trim().chars().filter(|c| !c.is_control()).take(64).collect()
    }
    pub fn gain(&self) -> [f32;2] {
        let gain = if self.muted || self.gain_db <= MIN_GAIN_DB { 0.0 } else { 10f32.powf(self.gain_db.clamp(MIN_GAIN_DB, MAX_GAIN_DB) / 20.0) };
        [gain * (1.0-self.pan.max(0.0)), gain * (1.0+self.pan.min(0.0))]
    }
}

/// A row of clips, sorted by start and never overlapping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub kind: TrackKind,
    pub clips: Vec<Clip>,
    pub muted: bool,
    pub locked: bool,
    /// When any track is soloed, only the soloed tracks are heard.
    #[serde(default)]
    pub solo: bool,
    /// Whether the track's picture is drawn. Off keeps it out of the program.
    #[serde(default = "picture_on")]
    pub picture: bool,
    /// What the track adds to the mix of its clips, in decibels.
    #[serde(default)]
    pub gain_db: f32,
    /// -1 is all left, 0 the middle, 1 all right.
    #[serde(default)]
    pub pan: f32,
    /// The track's EQ and dynamics.
    #[serde(default, skip_serializing_if = "crate::audio_fx::TrackFx::is_plain")]
    pub fx: crate::audio_fx::TrackFx,
    /// A linked audio mixer group. The tracks keep their own clips and pan; gain/mute/solo
    /// changes can be made together. Older projects have no groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_link: Option<u64>,
    /// Per-track mono channel or adjacent stereo pair on the selected physical recording device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_input: Option<RecordingInput>,
    /// A named stereo submix; None routes this track directly to Main.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_output: Option<u64>,
}

/// The whole project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub name: String,
    pub fps: Fps,
    pub width: u32,
    pub height: u32,
    pub media: Vec<MediaItem>,
    /// Non-destructive adjustments to imported still photos.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub photo_edits: std::collections::BTreeMap<MediaId, crate::PhotoEdit>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub media_notes: std::collections::BTreeMap<MediaId, crate::MediaNotes>,
    /// Bottom track first: `tracks[0]` is V1 and later tracks are drawn over it.
    pub tracks: Vec<Track>,
    /// Project-wide logical stereo buses used by tracks on any timeline.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_buses: Vec<AudioBus>,
    /// Sorted by frame, at most one per frame.
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// The start of the range that playback and export use, when set.
    #[serde(default)]
    pub mark_in: Option<u64>,
    /// The end of that range (the first frame after it), when set.
    #[serde(default)]
    pub mark_out: Option<u64>,
    /// Whether editing a linked clip also edits the clips linked to it (Timeline › Timeline
    /// Settings › Linked Selection).
    #[serde(default = "enabled_by_default")]
    pub linked_selection: bool,
    /// The name of the timeline being edited (the one in `tracks`, `markers` and the marks).
    #[serde(default = "first_timeline_name")]
    pub timeline_name: String,
    /// Its id; 0 for the first timeline of a project.
    #[serde(default)]
    pub timeline_id: u64,
    /// The bins of the media pool, besides Master, and the smart bins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bins: Vec<Bin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smart_bins: Vec<SmartBin>,
    /// The multicam clips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub multicams: Vec<crate::Multicam>,
    /// The gallery: stills grabbed on the Color page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stills: Vec<Still>,
    /// The project's other timelines, kept as they were left.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timelines: Vec<Timeline>,
    next_id: u64,
}

/// A still of the gallery: a small picture of a frame and the grade it had, which can be
/// applied to another clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Still {
    pub id: u64,
    pub name: String,
    /// The timeline frame it was grabbed at.
    pub frame: u64,
    /// The clip's nodes: the first, then the serial ones.
    pub grade: ColorGrade,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<ColorGrade>,
    /// The picture, a PNG in base64.
    pub png: String,
}

/// The most stills a gallery holds, and the largest picture of one (base64 characters).
pub const MAX_STILLS: usize = 200;
pub const MAX_STILL_PNG: usize = 2 << 20;

/// A timeline that is not being edited: its tracks, markers and marks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    pub id: u64,
    pub name: String,
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub mark_in: Option<u64>,
    #[serde(default)]
    pub mark_out: Option<u64>,
    /// The timeline holds the clips of a compound clip; it is not listed with the others.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compound: bool,
}

/// The most timelines one project may have.
pub const MAX_TIMELINES: usize = 64;

fn first_timeline_name() -> String {
    "Timeline 1".into()
}

impl Project {
    /// An empty 1920 x 1080, 24 fps project with two video tracks.
    pub fn new(name: impl Into<String>) -> Self {
        let mut p = Self {
            version: FILE_VERSION,
            name: name.into(),
            fps: Fps::FPS_24,
            width: 1920,
            height: 1080,
            media: Vec::new(),
            photo_edits: Default::default(),
            media_notes: Default::default(),
            tracks: Vec::new(),
            audio_buses: Vec::new(),
            markers: Vec::new(),
            mark_in: None,
            mark_out: None,
            linked_selection: true,
            timeline_name: first_timeline_name(),
            timeline_id: 0,
            stills: Vec::new(),
            bins: Vec::new(),
            smart_bins: Vec::new(),
            multicams: Vec::new(),
            timelines: Vec::new(),
            next_id: 1,
        };
        for n in 1..=2 {
            let id = TrackId(p.fresh_id());
            p.tracks.push(Track {
                id,
                name: format!("V{n}"),
                kind: TrackKind::Video,
                clips: Vec::new(),
                muted: false,
                locked: false,
                solo: false,
                picture: true,
                gain_db: 0.0,
                pan: 0.0,
                fx: Default::default(),
                audio_link: None,
                audio_input: None,
                audio_output: None,
            });
        }
        p
    }

    /// An empty project as Resolve starts one: a picture track, V1, and a sound track, A1.
    pub fn start(name: impl Into<String>) -> Self {
        let mut p = Self::new(name);
        p.tracks.truncate(1);
        let id = TrackId(p.fresh_id());
        p.tracks.push(Track {
            id,
            name: "A1".into(),
            kind: TrackKind::Audio,
            clips: Vec::new(),
            muted: false,
            locked: false,
            solo: false,
            picture: true,
            gain_db: 0.0,
            pan: 0.0,
            fx: Default::default(),
            audio_link: None,
                audio_input: None,
                audio_output: None,
        });
        p
    }

    /// A small project to start with: three generated media items and a few clips.
    pub fn demo() -> Self {
        let mut p = Self::new("Demo Project");
        let fps = p.fps.nominal();
        let sources = [
            ("Color Bars", MediaSource::ColorBars),
            (
                "Sunset",
                MediaSource::Gradient {
                    from: [250, 120, 40],
                    to: [60, 20, 110],
                },
            ),
            (
                "Teal",
                MediaSource::Solid {
                    rgb: [20, 140, 150],
                },
            ),
        ];
        let mut ids = Vec::new();
        for (name, source) in sources {
            let id = MediaId(p.fresh_id());
            p.media.push(MediaItem {
                id,
                name: name.into(),
                source,
                length: None,
                default_duration: fps * 4,
                bin: None,
                timecode: None,
            });
            ids.push(id);
        }
        let v1 = p.tracks[0].id;
        let mut at = 0;
        for id in &ids {
            let clip_id = ClipId(p.fresh_id());
            let name = p.media(*id).map(|m| m.name.clone()).unwrap_or_default();
            if let Some(track) = p.track_mut(v1) {
                track.clips.push(Clip {
                    id: clip_id,
                    media: *id,
                    name,
                    start: at,
                    source_in: 0,
                    duration: fps * 4,
                    opacity: 1.0,
                    grade: ColorGrade::default(),
                    enabled: true,
                    audio: ClipAudio::default(),
                    speed: 1.0,
                    transform: Transform::default(),
                    blend: BlendMode::Normal,
                    link: None,
                    sound: true,
                    nodes: Vec::new(),
                    high_precision_grade:false,
                    hdr_grade:Default::default(),
                    reverse: false,
                    freeze: false,
                    transition: None,
                    locked: false,
                    color: None,
                    keyframes: Vec::new(),
                    effects: Vec::new(),
                    spectra_branch:None,
                    ofx_effects: Vec::new(),
                    stabilization: crate::StabilizationSettings::default(),
                    tracking_data: Vec::new(),
                    voice_dip: None,
                });
            }
            at += fps * 4;
        }
        p
    }

    /// Swaps the timeline being edited with `other`.
    pub(crate) fn swap_timeline(&mut self, other: &mut Timeline) {
        std::mem::swap(&mut self.timeline_id, &mut other.id);
        std::mem::swap(&mut self.timeline_name, &mut other.name);
        std::mem::swap(&mut self.tracks, &mut other.tracks);
        std::mem::swap(&mut self.markers, &mut other.markers);
        std::mem::swap(&mut self.mark_in, &mut other.mark_in);
        std::mem::swap(&mut self.mark_out, &mut other.mark_out);
    }

    /// Every timeline as (id, name), in the order they were made; the one being edited is
    /// among them.
    pub fn timeline_list(&self) -> Vec<(u64, String)> {
        let mut list: Vec<(u64, String)> = self
            .timelines
            .iter()
            .filter(|t| !t.compound)
            .map(|t| (t.id, t.name.clone()))
            .chain(std::iter::once((
                self.timeline_id,
                self.timeline_name.clone(),
            )))
            .collect();
        list.sort_by_key(|(id, _)| *id);
        list
    }

    /// The tracks of timeline `id`, the edited one or a stored one.
    pub fn timeline_tracks(&self, id: u64) -> Option<&[Track]> {
        if id == self.timeline_id {
            return Some(&self.tracks);
        }
        self.timelines
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.tracks.as_slice())
    }

    /// Whether some timeline, edited or not, uses media `media`.
    pub fn uses_media(&self, media: MediaId) -> bool {
        self.tracks
            .iter()
            .chain(self.timelines.iter().flat_map(|t| t.tracks.iter()))
            .flat_map(|t| t.clips.iter())
            .any(|c| c.media == media || c.ofx_effects.iter().any(|e|e.auxiliary.as_ref().is_some_and(|a|a.media==media)))
    }

    pub(crate) fn fresh_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn media(&self, id: MediaId) -> Option<&MediaItem> {
        self.media.iter().find(|m| m.id == id)
    }

    /// Track IDs controlled by a mixer group, including the requested track. An ordinary track
    /// is its own group; group IDs are local to the active timeline.
    pub fn audio_link_members(&self, id: TrackId) -> Vec<TrackId> {
        let Some(track) = self.track(id) else { return Vec::new(); };
        match track.audio_link {
            None => vec![id],
            Some(group) => self.tracks.iter().filter(|t| t.kind == TrackKind::Audio && t.audio_link == Some(group)).map(|t| t.id).collect(),
        }
    }

    pub(crate) fn normalize_audio_links(&mut self) {
        let mut counts = std::collections::HashMap::new();
        for track in &self.tracks { if let Some(group) = track.audio_link { *counts.entry(group).or_insert(0usize) += 1; } }
        for track in &mut self.tracks { if track.audio_link.is_some_and(|group| counts.get(&group).copied().unwrap_or(0) < 2) { track.audio_link = None; } }
    }

    pub fn audio_bus(&self, id: u64) -> Option<&AudioBus> {
        self.audio_buses.iter().find(|b| b.id == id)
    }
    /// Validate a proposed single output, stopping on invalid IDs or cycles.
    pub fn can_route_bus(&self, bus: u64, parent: Option<u64>) -> bool {
        let mut next = parent;
        for _ in 0..=MAX_AUDIO_BUSES {
            let Some(id) = next else { return true; };
            if id == bus { return false; }
            let Some(b) = self.audio_bus(id) else { return false; };
            next = b.parent;
        }
        false
    }
    /// Cumulative linear gain for internal compound tracks and audible-tail checks.
    pub fn bus_gain(&self, output: Option<u64>) -> [f32;2] {
        let mut result = [1.0,1.0];
        let mut next = output;
        for _ in 0..=MAX_AUDIO_BUSES {
            let Some(id) = next else { return result; };
            let Some(bus) = self.audio_bus(id) else { return [0.0;2]; };
            let gain = bus.gain();
            result = [result[0]*gain[0], result[1]*gain[1]];
            next = bus.parent;
        }
        [0.0;2]
    }

    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    /// Whether any track is soloed: only the soloed tracks are heard then.
    pub fn any_soloed(&self) -> bool {
        self.tracks.iter().any(|t| t.solo)
    }

    pub(crate) fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    /// The track and the clip with this id.
    pub fn clip(&self, id: ClipId) -> Option<(&Track, &Clip)> {
        self.tracks
            .iter()
            .find_map(|t| t.clips.iter().find(|c| c.id == id).map(|c| (t, c)))
    }

    /// Index of the track and of the clip in it.
    /// The clip `id`, to change it (outside commands, only on a copy of the project).
    pub fn clip_mut(&mut self, id: ClipId) -> Option<&mut Clip> {
        let (t, c) = self.locate(id)?;
        self.tracks.get_mut(t)?.clips.get_mut(c)
    }

    pub(crate) fn locate(&self, id: ClipId) -> Option<(usize, usize)> {
        self.tracks
            .iter()
            .enumerate()
            .find_map(|(ti, t)| t.clips.iter().position(|c| c.id == id).map(|ci| (ti, ci)))
    }

    /// The other clips linked to clip `id`. Empty when Linked Selection is off, so edits then
    /// touch only the clip itself.
    pub fn partners(&self, id: ClipId) -> Vec<ClipId> {
        if !self.linked_selection {
            return Vec::new();
        }
        self.linked_to(id)
    }

    /// The other clips linked to clip `id`, whatever Linked Selection says.
    pub fn linked_to(&self, id: ClipId) -> Vec<ClipId> {
        let Some(link) = self.clip(id).and_then(|(_, c)| c.link) else {
            return Vec::new();
        };
        self.tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter(|c| c.link == Some(link) && c.id != id)
            .map(|c| c.id)
            .collect()
    }

    /// The media that clips and their explicit OFX image inputs on every timeline use, without repeats and
    /// in pool order. Media that no clip uses is left out, and so is a clip whose media is gone.
    pub fn media_used(&self) -> Vec<MediaId> {
        let mut used: Vec<MediaId> = self
            .tracks
            .iter()
            .chain(self.timelines.iter().flat_map(|t| t.tracks.iter()))
            .flat_map(|t| t.clips.iter())
            .flat_map(|c| std::iter::once(c.media).chain(c.ofx_effects.iter().filter_map(|e|e.auxiliary.as_ref().map(|a|a.media))))
            .collect();
        used.sort_by_key(|m| m.0);
        used.dedup();
        used.retain(|m| self.media(*m).is_some());
        used
    }

    /// The first frame after the last clip.
    pub fn duration(&self) -> u64 {
        let edit_end = self.tracks.iter().flat_map(|t| t.clips.iter()).map(Clip::end).max().unwrap_or(0);
        // Ring-out is opt-in. Only an enabled, audible clip can extend the edit; no compound
        // recursion is needed because the outer clip's exact placement is already known.
        let soloed = self.any_soloed();
        self.tracks.iter().filter(|t| !t.muted && (!soloed || t.solo) && t.gain_db > MIN_GAIN_DB && self.bus_gain(t.audio_output) != [0.0;2])
            .filter_map(|t| {
                let mut tail = t.fx.ring_out_seconds();
                let mut accumulated = if t.audio_output.is_some() { t.fx.natural_tail_seconds() } else { 0.0 };
                let mut next = t.audio_output;
                for _ in 0..MAX_AUDIO_BUSES {
                    let Some(bus) = next.and_then(|id| self.audio_bus(id)) else { break; };
                    let natural = bus.fx.natural_tail_seconds();
                    accumulated += natural;
                    if bus.fx.ring_out_seconds() > 0.0 { tail = tail.max(accumulated); }
                    next = bus.parent;
                }
                if tail <= 0.0 { return None; }
                let last = t.clips.iter().filter(|c| c.enabled && c.sound && !c.freeze && c.audio.gain_db > MIN_GAIN_DB && self.media(c.media).is_some_and(|m| matches!(m.source, MediaSource::Audio { .. } | MediaSource::Video { .. } | MediaSource::Compound { .. }))).map(Clip::end).max()?;
                let frames = (tail * self.fps.as_f64()).ceil() as u64;
                Some(last.saturating_add(frames).min(MAX_FRAMES))
            }).fold(edit_end, u64::max)
    }

    /// The clip of `track` that shows `frame`.
    pub fn clip_at(track: &Track, frame: u64) -> Option<&Clip> {
        track.clips.iter().find(|c| c.contains(frame))
    }

    /// Whether `[start, start + duration)` is free on the track, not counting the clip `ignore`.
    pub fn can_place(
        &self,
        track: TrackId,
        start: u64,
        duration: u64,
        ignore: Option<ClipId>,
    ) -> bool {
        let Some(track) = self.track(track) else {
            return false;
        };
        let Some(end) = start.checked_add(duration) else {
            return false;
        };
        duration > 0
            && end <= MAX_FRAMES
            && !track
                .clips
                .iter()
                .any(|c| Some(c.id) != ignore && c.start < end && start < c.end())
    }

    /// Writes the project as pretty JSON.
    pub fn to_json(&self) -> Result<String, EditError> {
        serde_json::to_string_pretty(self).map_err(|e| EditError::BadFile(e.to_string()))
    }

    /// Reads and checks a project. Numbers that cannot be right are repaired where that is safe
    /// (opacity, grades) and refused where it is not (overlapping clips, missing media).
    pub fn from_json(text: &str) -> Result<Self, EditError> {
        if text.len() > MAX_FILE_BYTES {
            return Err(EditError::BadFile("the file is too big".into()));
        }
        tracing::debug!(bytes = text.len(), "reading a project");
        let mut p: Project =
            serde_json::from_str(text).map_err(|e| EditError::BadFile(e.to_string()))?;
        if p.version == 0 || p.version > FILE_VERSION {
            return Err(EditError::BadFile(format!(
                "version {} is not supported",
                p.version
            )));
        }
        for clip in p.tracks.iter_mut().flat_map(|t| t.clips.iter_mut()) {
            clip.opacity = if clip.opacity.is_finite() {
                clip.opacity.clamp(0.0, 1.0)
            } else {
                1.0
            };
            clip.grade = std::mem::take(&mut clip.grade).sanitized();
            // A file may claim any number of nodes; keep the first ones a clip may have.
            clip.nodes.truncate(crate::command::MAX_NODES - 1);
            for node in &mut clip.nodes {
                *node = std::mem::take(node).sanitized();
            }
        }
        p.validate()?;
        Ok(p)
    }

    /// Checks everything a command relies on and makes `next_id` safe to use.
    /// Checks the timeline being edited (see [`Project::validate`]), noting its ids.
    fn check_timeline(
        &mut self,
        ids: &mut HashSet<u64>,
        max_id: &mut u64,
    ) -> Result<(), EditError> {
        let bad = |why: &str| Err(EditError::BadFile(why.to_string()));
        let mut clip_count = 0usize;
        for t in &self.tracks {
            if !ids.insert(t.id.0) {
                return bad("two items share an id");
            }
            *max_id = (*max_id).max(t.id.0);
            if let Some(group) = t.audio_link {
                if t.kind != TrackKind::Audio || group == 0 || group == u64::MAX {
                    return bad("invalid audio link group");
                }
                *max_id = (*max_id).max(group);
            }
            clip_count = clip_count.saturating_add(t.clips.len());
            if clip_count > MAX_CLIPS {
                return bad("too many clips");
            }
            if t.audio_output.is_some_and(|id| self.audio_bus(id).is_none()) { return bad("invalid audio output bus"); }
            if !t.gain_db.is_finite() || !t.pan.is_finite() {
                return bad("a track mix value is not a number");
            }
            let mut previous_end = 0;
            for c in &t.clips {
                if !ids.insert(c.id.0) {
                    return bad("two items share an id");
                }
                *max_id = (*max_id).max(c.id.0);
                if self.media(c.media).is_none() {
                    return bad("a clip uses media that is not in the pool");
                }
                let Some(end) = c.start.checked_add(c.duration) else {
                    return bad("a clip is too long");
                };
                if c.duration == 0 || end > MAX_FRAMES || c.source_in > MAX_FRAMES {
                    return bad("a clip has no length or is too long");
                }
                if c.start < previous_end {
                    return bad("clips overlap or are not in order");
                }
                if c.high_precision_grade && t.kind!=TrackKind::Video{
                    return bad("high precision grading requires a video clip");
                }
                if !c.hdr_grade.is_valid() || (!c.hdr_grade.is_identity() && (t.kind != TrackKind::Video
                    || !self.media(c.media).is_some_and(|m| matches!(m.source, MediaSource::Video{..})))) {
                    return bad("native HDR grading requires original video media and valid settings");
                }
                if c.spectra_branch.is_some_and(|branch|t.kind!=TrackKind::Video||!branch.is_valid(&c.effects)){
                    return bad("invalid Spectra split/merge routing");
                }
                if c.ofx_effects.len() > MAX_OPENFX_EFFECTS
                    || c.ofx_effects.iter().any(|effect| !effect.is_valid() || effect.auxiliary.as_ref().is_some_and(|a|self.media(a.media).is_none_or(|m|!matches!(m.source,MediaSource::Image{..}))))
                    || (t.kind != TrackKind::Video && !c.ofx_effects.is_empty())
                {
                    return bad("invalid OpenFX effect settings");
                }
                previous_end = end;
            }
        }
        // A group with only one track (e.g. from a deleted track) has nothing to link.
        self.normalize_audio_links();
        // Gains and fades that are out of range are brought back into it.
        for t in &mut self.tracks {
            t.gain_db = t.gain_db.clamp(MIN_GAIN_DB, MAX_GAIN_DB);
            t.pan = t.pan.clamp(-1.0, 1.0);
            t.fx = std::mem::take(&mut t.fx).sanitized();
            t.audio_input = t.audio_input.filter(|route| t.kind == TrackKind::Audio && route.required_channels().is_some());
            for c in &mut t.clips {
                // Stored/compound/imported timelines also enter here. Keep grade animation
                // sorted and bounded, not just the active timeline read from JSON.
                c.grade.animation = std::mem::take(&mut c.grade.animation).sanitized();
                for node in &mut c.nodes {
                    node.animation = std::mem::take(&mut node.animation).sanitized();
                }
                c.audio = c.audio.sanitized(c.duration);
                // A voice dip from a file is as untrusted as the rest: put in order, bounded.
                c.voice_dip = c
                    .voice_dip
                    .take()
                    .map(crate::VoiceDip::sanitized)
                    .filter(|d| !d.dips.is_empty());
                c.keyframes = std::mem::take(&mut c.keyframes)
                    .into_iter()
                    .map(crate::KeyTrack::sanitized)
                    .filter(|k| !k.keys.is_empty())
                    .collect();
                c.keyframes.sort_by_key(|k| k.param);
                c.effects.truncate(picasso_color::MAX_EFFECTS);
                for e in &mut c.effects {
                    *e = e.sanitized();
                }
                c.keyframes.retain(|track|match track.param{
                    crate::KeyParam::Effect{index,property}=>c.effects.get(usize::from(index)).is_some_and(|e|property.descriptor(e.kind).is_some()),
                    _=>true,
                });
                c.keyframes.dedup_by_key(|k| k.param);
                c.speed = if c.speed.is_finite() {
                    c.speed.clamp(MIN_SPEED, MAX_SPEED)
                } else {
                    1.0
                };
                c.transform = c.transform.sanitized();
            }
        }
        if self.markers.len() > MAX_MARKERS {
            return bad("too many markers");
        }
        let mut last: Option<u64> = None;
        for m in &self.markers {
            if m.frame > MAX_FRAMES
                || m.color >= MARKER_COLORS
                || last.is_some_and(|l| l >= m.frame)
            {
                return bad("the markers are not valid");
            }
            last = Some(m.frame);
        }
        for mark in [self.mark_in, self.mark_out].into_iter().flatten() {
            if mark > MAX_FRAMES {
                return bad("a mark is too far");
            }
        }
        if let (Some(a), Some(b)) = (self.mark_in, self.mark_out) {
            if a >= b {
                return bad("the in mark is not before the out mark");
            }
        }
        Ok(())
    }

    pub fn validate(&mut self) -> Result<(), EditError> {
        let bad = |why: &str| Err(EditError::BadFile(why.to_string()));
        if !self.fps.is_valid() {
            return bad("the frame rate is not valid");
        }
        let pixels = u64::from(self.width) * u64::from(self.height);
        if self.width == 0
            || self.height == 0
            || self.width > MAX_SIDE
            || self.height > MAX_SIDE
            || pixels > MAX_PIXELS
        {
            return bad("the picture size is not valid");
        }
        if self.media.len() > MAX_MEDIA || self.tracks.len() > MAX_TRACKS {
            return bad("too many media items or tracks");
        }
        let mut ids = HashSet::new();
        let mut max_id = 0;
        if self.audio_buses.len() > MAX_AUDIO_BUSES { return bad("too many audio buses"); }
        let mut names = HashSet::new();
        for bus in &self.audio_buses {
            if bus.id == 0 || !ids.insert(bus.id) || !bus.gain_db.is_finite() || !bus.pan.is_finite()
                || AudioBus::clean_name(&bus.name).is_empty() || !names.insert(AudioBus::clean_name(&bus.name).to_lowercase())
                || !self.can_route_bus(bus.id,bus.parent) {
                return bad("invalid or cyclic audio bus");
            }
            max_id = max_id.max(bus.id);
        }
        for bus in &mut self.audio_buses {
            bus.name = AudioBus::clean_name(&bus.name);
            bus.gain_db = bus.gain_db.clamp(MIN_GAIN_DB,MAX_GAIN_DB);
            bus.pan = bus.pan.clamp(-1.0,1.0);
            bus.fx = std::mem::take(&mut bus.fx).sanitized();
        }
        for m in &self.media {
            if !ids.insert(m.id.0) || m.default_duration == 0 || m.default_duration > MAX_FRAMES {
                return bad("a media item is not valid");
            }
            if m.length.is_some_and(|l| l == 0 || l > MAX_FRAMES) {
                return bad("a media length is not valid");
            }
            max_id = max_id.max(m.id.0);
        }
        let valid_media: HashSet<_> = self.media.iter().map(|m| m.id).collect();
        self.media_notes.retain(|media, notes| { *notes = notes.clone().sanitized(); valid_media.contains(media) && *notes != crate::MediaNotes::default() });
        let photo_ids: HashSet<_> = self.media.iter().filter(|m| matches!(m.source, MediaSource::Image {..})).map(|m|m.id).collect();
        self.photo_edits.retain(|media, _| photo_ids.contains(media));
        for edit in self.photo_edits.values_mut() { *edit = edit.clone().sanitized(); }
        if self.timelines.len() >= MAX_TIMELINES {
            return bad("too many timelines");
        }
        let mut timeline_ids = HashSet::from([self.timeline_id]);
        if self.timelines.iter().any(|t| !timeline_ids.insert(t.id)) {
            return bad("two timelines share an id");
        }
        for id in &timeline_ids {
            max_id = max_id.max(*id);
        }
        let mut stored = std::mem::take(&mut self.timelines);
        let mut checked = self.check_timeline(&mut ids, &mut max_id);
        for t in &mut stored {
            if checked.is_err() {
                break;
            }
            self.swap_timeline(t);
            checked = self.check_timeline(&mut ids, &mut max_id);
            self.swap_timeline(t);
        }
        self.timelines = stored;
        checked?;
        if self.stills.len() > MAX_STILLS || self.stills.iter().any(|s| s.png.len() > MAX_STILL_PNG)
        {
            return bad("the gallery is too big");
        }
        if self.bins.len() > MAX_BINS || self.smart_bins.len() > MAX_BINS {
            return bad("too many bins");
        }
        for b in &mut self.bins {
            max_id = max_id.max(b.id);
            b.name = bin_name(&b.name);
        }
        for b in &mut self.smart_bins {
            max_id = max_id.max(b.id);
            b.name = bin_name(&b.name);
            b.contains = b.contains.chars().take(MAX_BIN_NAME).collect();
        }
        if self.multicams.len() > crate::multicam::MAX_MULTICAMS {
            return bad("too many multicam clips");
        }
        let media_ids: Vec<MediaId> = self.media.iter().map(|m| m.id).collect();
        for m in &mut self.multicams {
            max_id = max_id.max(m.id);
            m.name = crate::Multicam::clean_name(&m.name);
            m.angles.retain(|a| media_ids.contains(&a.media));
            m.angles.truncate(crate::multicam::MAX_ANGLES);
            for a in &mut m.angles {
                a.offset = a.offset.clamp(
                    -crate::multicam::MAX_ANGLE_OFFSET,
                    crate::multicam::MAX_ANGLE_OFFSET,
                );
            }
        }
        self.multicams.retain(|m| m.angles.len() >= 2);
        let bin_ids: Vec<u64> = self.bins.iter().map(|b| b.id).collect();
        for m in &mut self.media {
            if m.bin.is_some_and(|b| !bin_ids.contains(&b)) {
                m.bin = None;
            }
        }
        for s in &mut self.stills {
            max_id = max_id.max(s.id);
            s.grade = s.grade.clone().sanitized();
            s.nodes.truncate(crate::command::MAX_NODES - 1);
            for n in &mut s.nodes {
                *n = n.clone().sanitized();
            }
        }
        for m in &mut self.media {
            if let MediaSource::Title(t) = &mut m.source {
                *t = t.clone().sanitized();
            }
        }
        // A compound clip's media names a timeline kept for it.
        for m in &self.media {
            if let MediaSource::Compound { timeline, audio_only } = m.source {
                if !self
                    .timelines
                    .iter()
                    .any(|t| t.id == timeline && t.compound && (!audio_only || t.tracks.iter().all(|track|track.kind!=TrackKind::Video || track.clips.is_empty())))
                {
                    return bad("a compound clip has no timeline");
                }
            }
        }
        self.next_id = self.next_id.max(max_id.saturating_add(1));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_is_valid_and_round_trips() {
        let p = Project::demo();
        assert!(p.clone().validate().is_ok());
        assert_eq!(p.duration(), 24 * 12);
        let text = p.to_json().unwrap();
        assert_eq!(Project::from_json(&text).unwrap(), p);
    }

    #[test]
    fn media_used_is_what_clips_use_on_every_timeline() {
        let mut p = Project::demo();
        let all: Vec<MediaId> = p.media.iter().map(|m| m.id).collect();
        assert_eq!(p.media_used(), all, "the demo uses all three");
        // Media that no clip uses is left out.
        p.media.push(MediaItem {
            id: MediaId(9999),
            name: "unused".into(),
            source: MediaSource::Solid { rgb: [0, 0, 0] },
            length: None,
            default_duration: 24,
            bin: None,
            timecode: None,
        });
        assert_eq!(p.media_used(), all, "nothing uses the fourth");
        // A clip on another timeline counts too.
        let first = p.tracks.remove(0);
        let id = p.fresh_id();
        p.timelines.push(Timeline {
            id,
            name: "T2".into(),
            tracks: vec![first],
            markers: Vec::new(),
            mark_in: None,
            mark_out: None,
            compound: false,
        });
        assert_eq!(p.media_used(), all, "the other timeline's clips count");
    }

    #[test]
    fn fresh_ids_are_unique_after_loading() {
        let mut loaded = Project::from_json(&Project::demo().to_json().unwrap()).unwrap();
        let used: HashSet<u64> = loaded.media.iter().map(|m| m.id.0).collect();
        assert!(!used.contains(&loaded.fresh_id()));
    }

    #[test]
    fn can_place_respects_neighbours_and_ignore() {
        let p = Project::demo();
        let v1 = p.tracks[0].id;
        let first = p.tracks[0].clips[0].id;
        assert!(!p.can_place(v1, 10, 5, None));
        assert!(p.can_place(v1, 10, 5, Some(first)));
        assert!(p.can_place(v1, 24 * 12, 10, None));
        assert!(!p.can_place(v1, 0, 0, None));
        assert!(!p.can_place(v1, u64::MAX, 2, None));
        assert!(!p.can_place(TrackId(9999), 0, 1, None));
    }

    fn broken(edit: impl FnOnce(&mut serde_json::Value)) -> Result<Project, EditError> {
        let mut v: serde_json::Value =
            serde_json::from_str(&Project::demo().to_json().unwrap()).unwrap();
        edit(&mut v);
        Project::from_json(&v.to_string())
    }

    #[test]
    fn malformed_files_are_refused_not_panicked_on() {
        assert!(Project::from_json("").is_err());
        assert!(Project::from_json("{").is_err());
        assert!(Project::from_json("[]").is_err());
        assert!(broken(|v| v["version"] = 99.into()).is_err());
        assert!(broken(|v| v["version"] = 0.into()).is_err());
        assert!(broken(|v| v["fps"]["den"] = 0.into()).is_err());
        assert!(broken(|v| v["width"] = 0.into()).is_err());
        assert!(broken(|v| {
            v["width"] = 16_384.into();
            v["height"] = 16_384.into();
        })
        .is_err()); // inside the side limit, over the pixel limit
        assert!(broken(|v| v["width"] = 16_385.into()).is_err());
        assert!(broken(|v| v["tracks"][0]["clips"][0]["duration"] = 0.into()).is_err());
        assert!(broken(|v| v["tracks"][0]["clips"][1]["start"] = 1.into()).is_err()); // overlap
        assert!(broken(|v| v["tracks"][0]["clips"][0]["media"] = 4242.into()).is_err());
        assert!(broken(
            |v| v["tracks"][0]["clips"][1]["id"] = v["tracks"][0]["clips"][0]["id"].clone()
        )
        .is_err());
        // Overflow of start + duration.
        assert!(broken(|v| {
            v["tracks"][0]["clips"][2]["start"] = u64::MAX.into();
            v["tracks"][0]["clips"][2]["duration"] = 5.into();
        })
        .is_err());
        assert!(broken(|v| v["media"][0]["default_duration"] = 0.into()).is_err());
        // A timeline that is not being edited is checked as carefully.
        let stored = |v: &mut serde_json::Value| {
            v["timelines"] = serde_json::json!([{
                "id": 900, "name": "Other", "tracks": v["tracks"].clone()
            }]);
        };
        assert!(
            broken(stored).is_err(),
            "its clips have the same ids as the edited timeline's"
        );
        assert!(broken(|v| {
            v["timelines"] = serde_json::json!([{ "id": 0, "name": "Same id", "tracks": [] }]);
        })
        .is_err());
        let ok = broken(|v| {
            v["timelines"] = serde_json::json!([{ "id": 900, "name": "Empty", "tracks": [] }]);
        })
        .unwrap();
        assert_eq!(ok.timeline_list().len(), 2);
        assert!(ok.clone().validate().is_ok());
    }

    #[test]
    fn bad_opacity_is_repaired() {
        let p = broken(|v| {
            v["tracks"][0]["clips"][0]["opacity"] = 7.5.into();
            v["tracks"][0]["clips"][0]["grade"]["gain"] = serde_json::json!([1e30, 1.0, 1.0]);
        })
        .unwrap();
        let clip = &p.tracks[0].clips[0];
        assert_eq!(clip.opacity, 1.0);
        assert!(clip.grade.gain[0] <= 10.0);
    }

    #[test]
    fn markers_and_marks_are_checked() {
        assert!(broken(
            |v| v["markers"] = serde_json::json!([{"frame": 5, "name": "a", "color": 1}])
        )
        .is_ok());
        // Out of order, duplicated, bad colour.
        assert!(broken(|v| v["markers"] = serde_json::json!([{"frame": 9, "name": "a", "color": 1}, {"frame": 5, "name": "b", "color": 1}])).is_err());
        assert!(broken(|v| v["markers"] = serde_json::json!([{"frame": 5, "name": "a", "color": 1}, {"frame": 5, "name": "b", "color": 1}])).is_err());
        assert!(broken(
            |v| v["markers"] = serde_json::json!([{"frame": 5, "name": "a", "color": 8}])
        )
        .is_err());
        assert!(broken(|v| v["mark_in"] = 10.into()).is_ok());
        assert!(broken(|v| {
            v["mark_in"] = 10.into();
            v["mark_out"] = 10.into();
        })
        .is_err());
        assert!(broken(|v| v["mark_out"] = u64::MAX.into()).is_err());
    }

    #[test]
    fn files_from_before_markers_and_enabling_still_open() {
        let mut v: serde_json::Value =
            serde_json::from_str(&Project::demo().to_json().unwrap()).unwrap();
        v.as_object_mut().unwrap().remove("markers");
        v.as_object_mut().unwrap().remove("mark_in");
        v.as_object_mut().unwrap().remove("mark_out");
        v["tracks"][0]["clips"][0]
            .as_object_mut()
            .unwrap()
            .remove("enabled");
        let p = Project::from_json(&v.to_string()).unwrap();
        assert!(p.markers.is_empty() && p.mark_in.is_none());
        assert!(p.tracks[0].clips[0].enabled);
    }

    #[test]
    fn oversized_text_is_refused() {
        let big = " ".repeat(MAX_FILE_BYTES + 1);
        assert!(matches!(
            Project::from_json(&big),
            Err(EditError::BadFile(_))
        ));
    }

    #[test]
    fn the_project_schema_has_its_expected_fields() {
        // A regression guard: if a top-level field is removed or renamed, this fails.
        let v: serde_json::Value =
            serde_json::from_str(&Project::demo().to_json().unwrap()).unwrap();
        let o = v.as_object().unwrap();
        for field in [
            "version", "width", "height", "fps", "name", "tracks", "media",
        ] {
            assert!(o.contains_key(field), "missing required field: {field}");
        }
        assert_eq!(v["version"], FILE_VERSION);
        assert_eq!(v["fps"]["num"], 24);
        assert_eq!(v["fps"]["den"], 1);
    }

    #[test]
    fn a_truncated_project_is_refused_without_panicking() {
        // Simulates a crash mid-write: the file is valid JSON up to a point, then cuts off.
        let full = Project::demo().to_json().unwrap();
        for cut in [10, 50, 200, 500, full.len() / 2].into_iter().take(5) {
            let truncated = &full[..cut];
            assert!(
                Project::from_json(truncated).is_err(),
                "truncated at {cut} should be refused, not panic"
            );
        }
    }

    #[test]
    fn unknown_fields_are_ignored() {
        // Forward compatibility: a project from a future version with extra fields still opens.
        let mut v: serde_json::Value =
            serde_json::from_str(&Project::demo().to_json().unwrap()).unwrap();
        v["future_feature"] = serde_json::json!({ "new_thing": 42 });
        v["tracks"][0]["clips"][0]["future_clip_field"] = "hello".into();
        let mut p = Project::from_json(&v.to_string()).unwrap();
        assert!(p.validate().is_ok());
    }
}
