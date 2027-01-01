//! The primary colour correction of a clip.

use serde::{Deserialize, Serialize};

use crate::color_space::{ColorSpaceTransform, PreparedColorTransform};
use crate::curves::{CurveTables, Curves};
use crate::mask::{node_key, PowerWindow, Qualifier, MAX_WINDOWS};
use crate::{HueWarpGrade, LogGrade, Lut, RgbMixerGrade, TonalGrade, LUMA};

/// Gamma below this would divide by (almost) zero.
const MIN_GAMMA: f32 = 0.05;
/// How far the temperature control reaches either way.
pub const TEMPERATURE_RANGE: f32 = 4000.0;
/// How far the tint, midtone detail, colour boost, shadows and highlights controls reach.
pub const PERCENT_RANGE: f32 = 100.0;

fn luma(rgb: [f32; 3]) -> f32 {
    rgb[0] * LUMA[0] + rgb[1] * LUMA[1] + rgb[2] * LUMA[2]
}

/// The primary correction of a clip: lift, gamma, gain and offset per channel, with white
/// balance, contrast, tone, hue, saturation, midtone detail and a look-up table.
///
/// Per channel `c` (0..1) the order is
/// 0. Optional explicit color-space transform, then operations in its output encoding.
/// 1. white balance: temperature scales red up and blue down (or the other way), tint scales
///    green down (towards magenta) or up;
/// 2. `v = v * gain; v = v + lift * (1 - v); v = v ^ (1 / gamma); v = v + offset;`
/// 3. `v = (v - pivot) * contrast + pivot`;
/// 4. shadows and highlights bend the lower and upper part of the range, leaving black and
///    white where they are.
///
/// Then for the whole pixel: hue rotation around the grey axis, saturation (with colour boost
/// adding more to pixels that have little colour), luma mix (below 100 the luma of the input
/// comes back), midtone detail (local contrast in the midtones, frames only, see
/// [`ColorGrade::apply_frame`]), the custom curves ([`Curves`]), the hue/sat/lum curves and last
/// the look-up table, if there is one.
/// The default grade changes nothing.
/// How a node takes its input and hands on its result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeMode {
    /// Grades the picture the node before it produced.
    #[default]
    Serial,
    /// Grades the same input as the node before it; its change is added to the result, scaled
    /// by `mix`.
    Parallel,
    /// Grades the picture like a serial node, then lays the result over it by `mix`.
    Layer,
    /// A monochrome branch of the RGB splitter; only its own channel is recombined.
    RedChannel,
    GreenChannel,
    BlueChannel,
}

impl NodeMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Serial => "Serial",
            Self::Parallel => "Parallel",
            Self::Layer => "Layer",
            Self::RedChannel => "Red channel",
            Self::GreenChannel => "Green channel",
            Self::BlueChannel => "Blue channel",
        }
    }

    pub const RGB_BRANCHES: [Self; 3] = [Self::RedChannel, Self::GreenChannel, Self::BlueChannel];

    /// The source and destination index of an independently graded monochrome branch.
    pub fn channel(self) -> Option<usize> {
        match self {
            Self::RedChannel => Some(0),
            Self::GreenChannel => Some(1),
            Self::BlueChannel => Some(2),
            _ => None,
        }
    }
}

fn full_mix() -> f32 {
    100.0
}

fn is_full_mix(v: &f32) -> bool {
    *v == 100.0
}

/// Independent node matte output. The qualifier/window key (or a full white key without
/// either) is inverted first, then multiplied by gain and shifted by offset. Node Mix is
/// a separate graph-compositing control and is not changed by these settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NodeKeyOutput {
    pub gain: f32,
    pub offset: f32,
    pub invert: bool,
}

impl Default for NodeKeyOutput {
    fn default() -> Self {
        Self {
            gain: 100.,
            offset: 0.,
            invert: false,
        }
    }
}
impl NodeKeyOutput {
    pub fn is_identity(self) -> bool {
        self == Self::default()
    }
    pub fn sanitized(mut self) -> Self {
        self.gain = finite_or(self.gain, 100.).clamp(0., 100.);
        self.offset = finite_or(self.offset, 0.).clamp(-100., 100.);
        self
    }
    /// Applies this output transform to a normalized input matte.
    pub fn apply(self, matte: f32) -> f32 {
        self.sanitized().apply_sanitized(matte)
    }
    fn apply_sanitized(self, matte: f32) -> f32 {
        if !matte.is_finite() {
            return 0.;
        }
        let matte = matte.clamp(0., 1.);
        let value = if self.invert { 1. - matte } else { matte };
        (value * (self.gain / 100.) + self.offset / 100.).clamp(0., 1.)
    }
}
fn is_default_key_output(key: &NodeKeyOutput) -> bool {
    key.is_identity()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorGrade {
    /// Clip-local keyframes for this node's scalar/color-channel grade parameters.
    #[serde(skip_serializing_if = "crate::GradeAnimation::is_empty")]
    pub animation: crate::GradeAnimation,
    /// Explicit node input-space conversion, before primary wheels/curves/LUT. Use a
    /// separate final serial node to convert a graded working image to its output space.
    #[serde(skip_serializing_if = "ColorSpaceTransform::is_default")]
    pub color_space: ColorSpaceTransform,
    /// Raises the shadows; 0 is neutral.
    pub lift: [f32; 3],
    /// Bends the midtones; 1 is neutral, above 1 is brighter.
    pub gamma: [f32; 3],
    /// Scales the highlights; 1 is neutral.
    pub gain: [f32; 3],
    /// Added to the whole range; 0 is neutral.
    pub offset: [f32; 3],
    /// Stretches around `pivot`; 1 is neutral.
    pub contrast: f32,
    /// The value contrast leaves where it is.
    pub pivot: f32,
    /// 0 is greyscale, 1 is neutral.
    pub saturation: f32,
    /// Warmer above 0, cooler below; -4000 to 4000.
    pub temperature: f32,
    /// Towards magenta above 0, green below; -100 to 100.
    pub tint: f32,
    /// Local contrast in the midtones; -100 to 100.
    pub midtone_detail: f32,
    /// More saturation for the pixels with little colour; -100 to 100.
    pub color_boost: f32,
    /// Brightens (above 0) or darkens the lower part of the range; -100 to 100.
    pub shadows: f32,
    /// Brightens (above 0) or darkens the upper part of the range; -100 to 100.
    pub highlights: f32,
    /// Hue rotation: 50 is neutral, 0 and 100 are half a turn either way.
    pub hue: f32,
    /// How much the correction may change the luma: 100 is all of it, 0 keeps the input's.
    pub luma_mix: f32,
    /// Independent local log wheels, before hue/saturation and curves.
    #[serde(skip_serializing_if = "is_default_log")]
    pub log: LogGrade,
    /// Exposure and color in six log-luminance zones, operating in the SDR working space.
    #[serde(skip_serializing_if = "is_default_tonal")]
    pub tonal: TonalGrade,
    /// Node-level matrix; each row maps input RGB into one output.
    #[serde(skip_serializing_if = "is_default_mixer")]
    pub mixer: RgbMixerGrade,
    /// A periodic hue/saturation mesh in the node grade.
    #[serde(skip_serializing_if = "is_default_hue_warp")]
    pub hue_warp: HueWarpGrade,
    /// The custom curves (Y, R, G, B, intensities and soft clip), after the rest and before the
    /// table.
    #[serde(skip_serializing_if = "is_default_curves")]
    pub curves: Curves,
    /// A table applied after everything else.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lut: Option<Lut>,
    /// A node that is switched off passes the picture through unchanged, keeping its settings.
    #[serde(default = "switched_on")]
    pub enabled: bool,
    /// Grades only the colours it keys (secondary correction).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qualifier: Option<Qualifier>,
    /// Grades only inside these shapes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<PowerWindow>,
    /// A final gain/offset/invert on the real node key, before graph mixing.
    #[serde(skip_serializing_if = "is_default_key_output")]
    pub key_output: NodeKeyOutput,
    /// Explicit serial-node cutout: multiply source alpha by the real node key.
    #[serde(default, skip_serializing_if="std::ops::Not::not")]
    pub matte_alpha: bool,
    /// A frame-specific, user-generated relative depth map and finishing controls.
    #[serde(skip_serializing_if="Option::is_none")]
    pub depth: Option<crate::DepthEffect>,


    /// Shows the key: what the node grades in colour, the rest grey. Only the viewer sets it,
    /// on a copy of the project; a loaded or edited grade never has it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub highlight: bool,
    /// The node's name, shown on it in the node graph.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// How the node joins the ones before it.
    #[serde(skip_serializing_if = "is_serial")]
    pub mode: NodeMode,
    /// How strongly a parallel or layer node counts, 0 to 100.
    #[serde(default = "full_mix", skip_serializing_if = "is_full_mix")]
    pub mix: f32,
}

/// How a pixel goes through the curves: not at all, through tables made once for a whole
/// picture, or by evaluating them (one pixel at a time). Decided once, not for every pixel.
enum CurveStep<'a> {
    Off,
    Table(&'a CurveTables),
    Interpolated(&'a CurveTables),
    Direct,
}

fn is_default_hue_warp(g: &HueWarpGrade) -> bool {
    *g == HueWarpGrade::default()
}
fn is_default_log(g: &LogGrade) -> bool {
    *g == LogGrade::default()
}
fn is_default_tonal(g: &TonalGrade) -> bool {
    *g == TonalGrade::default()
}
fn is_default_mixer(g: &RgbMixerGrade) -> bool {
    *g == RgbMixerGrade::default()
}

fn is_default_curves(c: &Curves) -> bool {
    *c == Curves::default()
}

fn is_serial(m: &NodeMode) -> bool {
    *m == NodeMode::Serial
}

fn switched_on() -> bool {
    true
}

impl Default for ColorGrade {
    fn default() -> Self {
        Self {
            animation: crate::GradeAnimation::default(),
            color_space: ColorSpaceTransform::default(),
            lift: [0.0; 3],
            gamma: [1.0; 3],
            gain: [1.0; 3],
            offset: [0.0; 3],
            contrast: 1.0,
            pivot: 0.435,
            saturation: 1.0,
            temperature: 0.0,
            tint: 0.0,
            midtone_detail: 0.0,
            color_boost: 0.0,
            shadows: 0.0,
            highlights: 0.0,
            hue: 50.0,
            luma_mix: 100.0,
            log: LogGrade::default(),
            tonal: TonalGrade::default(),
            mixer: RgbMixerGrade::default(),
            hue_warp: HueWarpGrade::default(),
            curves: Curves::default(),
            lut: None,
            enabled: true,
            qualifier: None,
            windows: Vec::new(),
            key_output: NodeKeyOutput::default(),
            matte_alpha:false,
            depth:None,
            highlight: false,
            label: String::new(),
            mode: NodeMode::Serial,
            mix: 100.0,
        }
    }
}

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

impl ColorGrade {
    /// True when the grade changes the picture: it is switched on and not neutral.
    pub fn has_effect(&self) -> bool {
        self.enabled && !self.is_identity()
    }

    /// True when every setting is neutral (whether or not the node is switched on).
    pub fn is_identity(&self) -> bool {
        let d = Self::default();
        !self.matte_alpha
            && !self.depth.as_ref().is_some_and(crate::DepthEffect::active)
            && self.animation.is_empty()
            && self.color_space.is_identity()
            && self.lift == d.lift
            && self.gamma == d.gamma
            && self.gain == d.gain
            && self.offset == d.offset
            && self.contrast == d.contrast
            && self.saturation == d.saturation
            && self.temperature == d.temperature
            && self.tint == d.tint
            && self.midtone_detail == d.midtone_detail
            && self.color_boost == d.color_boost
            && self.shadows == d.shadows
            && self.highlights == d.highlights
            && self.hue == d.hue
            && self.luma_mix == d.luma_mix
            && self.log.is_identity()
            && self.tonal.is_identity()
            && self.mixer.is_identity()
            && self.hue_warp.is_identity()
            && self.curves.is_identity()
            && self.lut.is_none()
    }

    /// Replaces values that are not numbers, so a hostile project file cannot poison a render.
    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        for c in 0..3 {
            self.lift[c] = finite_or(self.lift[c], d.lift[c]).clamp(-2.0, 2.0);
            self.gamma[c] = finite_or(self.gamma[c], d.gamma[c]).clamp(MIN_GAMMA, 10.0);
            self.gain[c] = finite_or(self.gain[c], d.gain[c]).clamp(0.0, 10.0);
            self.offset[c] = finite_or(self.offset[c], d.offset[c]).clamp(-2.0, 2.0);
        }
        self.contrast = finite_or(self.contrast, d.contrast).clamp(0.0, 10.0);
        self.pivot = finite_or(self.pivot, d.pivot).clamp(0.01, 0.99);
        self.saturation = finite_or(self.saturation, d.saturation).clamp(0.0, 10.0);
        self.temperature =
            finite_or(self.temperature, d.temperature).clamp(-TEMPERATURE_RANGE, TEMPERATURE_RANGE);
        for v in [
            &mut self.tint,
            &mut self.midtone_detail,
            &mut self.color_boost,
            &mut self.shadows,
            &mut self.highlights,
        ] {
            *v = finite_or(*v, 0.0).clamp(-PERCENT_RANGE, PERCENT_RANGE);
        }
        self.hue = finite_or(self.hue, d.hue).clamp(0.0, 100.0);
        self.luma_mix = finite_or(self.luma_mix, d.luma_mix).clamp(0.0, 100.0);
        self.animation = self.animation.sanitized();
        self.log = self.log.sanitized();
        self.tonal = self.tonal.sanitized();
        self.mixer = self.mixer.sanitized();
        self.hue_warp = self.hue_warp.sanitized();
        self.curves = self.curves.sanitized();
        if self.lut.as_ref().is_some_and(|l| !l.is_valid()) {
            self.lut = None;
        }
        self.qualifier = self.qualifier.map(Qualifier::sanitized);
        self.key_output = self.key_output.sanitized();
        if self.mode != NodeMode::Serial {self.matte_alpha=false;}
        self.depth=self.depth.take().and_then(crate::DepthEffect::sanitized);
        self.mix = finite_or(self.mix, 100.0).clamp(0.0, 100.0);
        self.highlight = false;
        self.label = self
            .label
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect();
        self.windows.truncate(MAX_WINDOWS);
        self.windows = self
            .windows
            .into_iter()
            .map(PowerWindow::sanitized)
            .collect();
        self
    }

    /// The white balance factor of channel `c`.
    fn balance(&self, c: usize) -> f32 {
        let warm = self.temperature / TEMPERATURE_RANGE * 0.3;
        let magenta = self.tint / PERCENT_RANGE * 0.3;
        match c {
            0 => 1.0 + warm,
            1 => 1.0 - magenta,
            _ => 1.0 - warm,
        }
    }

    /// The per-channel part of the grade for channel `c`, clamped to 0..1.
    fn channel(&self, c: usize, v: f32) -> f32 {
        let mut v = v * self.balance(c) * self.gain[c];
        v += self.lift[c] * (1.0 - v);
        v = v.max(0.0).powf(1.0 / self.gamma[c].max(MIN_GAMMA));
        v += self.offset[c];
        v = (v - self.pivot) * self.contrast + self.pivot;
        let t = v.clamp(0.0, 1.0);
        // Both bends peak at 0.3 of the full range and leave 0 and 1 where they are.
        v += self.shadows / PERCENT_RANGE * 0.3 * 6.75 * t * (1.0 - t) * (1.0 - t);
        v += self.highlights / PERCENT_RANGE * 0.3 * 6.75 * t * t * (1.0 - t);
        v.clamp(0.0, 1.0)
    }

    /// The whole-pixel steps after the channels: hue, saturation with colour boost, luma mix,
    /// the curves and the table. `input` is the pixel before grading; `tables` are the curves
    /// sampled, when many pixels are graded.
    fn pixel(
        &self,
        input: [f32; 3],
        rgb: [f32; 3],
        curves: &CurveStep,
        advanced: [bool; 4],
    ) -> [f32; 3] {
        let mut rgb = rgb;
        if advanced[0] {
            rgb = self.log.apply_active(rgb);
        }
        if advanced[1] {
            rgb = self.tonal.apply_active(rgb);
        }
        if advanced[2] {
            rgb = self.mixer.apply_active(rgb);
        }
        if advanced[3] {
            rgb = self.hue_warp.apply_active(rgb);
        }
        if self.hue != 50.0 {
            rgb = rotate_hue(rgb, (self.hue - 50.0) / 50.0 * std::f32::consts::PI);
        }
        let boost = self.color_boost / PERCENT_RANGE;
        if self.saturation != 1.0 || boost != 0.0 {
            let max = rgb[0].max(rgb[1]).max(rgb[2]);
            let min = rgb[0].min(rgb[1]).min(rgb[2]);
            let s = (self.saturation * (1.0 + boost * (1.0 - (max - min)))).max(0.0);
            let y = luma(rgb);
            rgb = [0, 1, 2].map(|c| y + (rgb[c] - y) * s);
        }
        if self.luma_mix < 100.0 {
            let back = (1.0 - self.luma_mix / 100.0) * (luma(input) - luma(rgb));
            rgb = rgb.map(|v| v + back);
        }
        let mut rgb = rgb.map(|v| v.clamp(0.0, 1.0));
        // The hue/sat/lum curves act on the whole pixel: they key a hue, a saturation or a
        // luminance and turn or scale what is there.
        match curves {
            CurveStep::Off => {}
            CurveStep::Table(t) => {
                rgb = [0, 1, 2].map(|c| t.apply(c, rgb[c]));
                rgb = t.apply_hue_modes(rgb);
            }
            CurveStep::Interpolated(t) => {
                rgb = [0, 1, 2].map(|c| t.apply_interpolated(c, rgb[c]));
                rgb = t.apply_hue_modes_interpolated(rgb);
            }
            CurveStep::Direct => {
                rgb = [0, 1, 2].map(|c| self.curves.apply_channel(c, rgb[c]));
                rgb = self.curves.apply_hue_modes(rgb);
            }
        }
        match &self.lut {
            Some(lut) => lut.apply(rgb).map(|v| v.clamp(0.0, 1.0)),
            None => rgb,
        }
    }

    /// Whether a step needs the whole pixel (hue, saturation, colour boost, luma mix, the
    /// hue/sat/lum curves or the table), so the channels cannot be graded each on its own.
    fn advanced_steps(&self) -> [bool; 4] {
        [
            !self.log.is_identity(),
            !self.tonal.is_identity(),
            !self.mixer.is_identity(),
            !self.hue_warp.is_identity(),
        ]
    }
    fn mixes_channels(&self) -> bool {
        !self.color_space.is_identity()
            || self.hue != 50.0
            || self.saturation != 1.0
            || self.color_boost != 0.0
            || self.luma_mix < 100.0
            || self.lut.is_some()
            || self.advanced_steps().iter().any(|&active| active)
            || !self.curves.hue_is_identity()
    }

    /// Can this node participate in a continuous float serial chain? Spatial matte output,
    /// local detail, highlight diagnostics and graph compositing are explicit RGBA8 boundaries.
    /// Disabled serial nodes may be skipped even if their stored settings would be spatial.
    pub fn precision_compatible(&self) -> bool {
        self.mode == NodeMode::Serial && self.precision_graph_compatible()
            && (!self.enabled || !self.is_secondary())
    }

    /// The pure per-pixel Color graph can preserve precision across serial, layer, parallel
    /// and monochrome RGB branches. Spatial kernels and matte alpha require a frame boundary.
    pub fn precision_graph_compatible(&self) -> bool {
        !self.enabled
            || (!self.highlight
                && !self.matte_alpha
                && !self.depth.as_ref().is_some_and(crate::DepthEffect::active)
                && self.midtone_detail == 0.
                && !self.windows.iter().any(|w| w.enabled)
                && self.qualifier.as_ref().is_none_or(|q| q.takes_all() || q.blur == 0.))
    }

    /// Evaluate an entire compatible branching or keyed graph in float, allocating only per-node
    /// tables, not intermediate frames. Fewer than two active nodes retain the original
    /// byte-rendering path; incompatible graphs are handled by existing frame boundaries.
    pub fn apply_f32_graph(nodes: &[&ColorGrade], rgba: &mut [u8]) -> bool {
        if nodes.iter().all(|node| node.precision_compatible())
            || nodes.iter().any(|node| !node.precision_graph_compatible())
            || nodes.iter().filter(|node| node.has_effect()).count() < 2
            || !rgba.len().is_multiple_of(4)
        {
            return false;
        }
        let graph = PreparedPrecisionGraph::new(nodes);
        let process = |_: usize, band: &mut [u8]| {
            for px in band.chunks_exact_mut(4) {
                let rgb = graph.apply([0, 1, 2].map(|c| f32::from(px[c]) / 255.));
                for c in 0..3 {
                    px[c] = (rgb[c].clamp(0., 1.) * 255. + 0.5) as u8;
                }
            }
        };
        if rgba.len() >= 256 * 1024 * 4 {
            let stride = 4096;
            crate::par::par_rows(rgba, stride, rgba.len().div_ceil(stride), &process);
        } else {
            process(0, rgba);
        }
        true
    }

    /// Grades a run of pure serial nodes in one pass, carrying float RGB from one node to the
    /// next and quantizing only at the run boundary. Alpha stays byte-exact. Returns false
    /// without changing the picture if the run has incompatible nodes or fewer than two
    /// active corrections; callers can then use the original RGBA8 implementation.
    ///
    /// The working space remains bounded, display-referred SDR; only intermediate byte
    /// quantization is removed. This is not a float source decoder or an HDR master.
    pub fn apply_f32_chain(nodes: &[&ColorGrade], rgba: &mut [u8]) -> bool {
        if nodes.iter().any(|g| !g.precision_compatible()) {
            return false;
        }
        if nodes.iter().filter(|g| g.has_effect()).count() < 2 {
            return false;
        }
        let active: Vec<_> = nodes
            .iter()
            .copied()
            .filter(|g| g.has_effect())
            .map(PreparedPrecisionGrade::new)
            .collect();
        let process = |_: usize, band: &mut [u8]| {
            for px in band.chunks_exact_mut(4) {
                let mut rgb = [0, 1, 2].map(|c| f32::from(px[c]) / 255.);
                for grade in &active {
                    rgb = grade.apply(rgb);
                }
                for c in 0..3 {
                    px[c] = (rgb[c].clamp(0., 1.) * 255. + 0.5) as u8;
                }
            }
        };
        if rgba.len() >= 256 * 1024 * 4 {
            let stride = 4096;
            crate::par::par_rows(rgba, stride, rgba.len().div_ceil(stride), &process);
        } else {
            process(0, rgba);
        }
        true
    }

    /// Native 16-bit SDR still grading of an entire compatible Color graph. No intermediate
    /// byte quantization or synthetic upscaling from 8 bits. An empty/neutral graph leaves the
    /// original samples exact. Alpha remains unchanged.
    pub fn apply_rgba16_chain(nodes: &[&ColorGrade], rgba: &mut [u16]) -> bool {
        if nodes.iter().any(|g| !g.precision_graph_compatible()) || !rgba.len().is_multiple_of(4) {
            return false;
        }
        if !nodes.iter().any(|g| g.has_effect()) { return true; }
        let graph = PreparedPrecisionGraph::new(nodes);
        let process = |band: &mut [u16]| {
            for px in band.chunks_exact_mut(4) {
                let rgb = graph.apply([0, 1, 2].map(|c| f32::from(px[c]) / 65535.0));
                for c in 0..3 { px[c] = (rgb[c].clamp(0.0,1.0)*65535.0).round() as u16; }
            }
        };
        let workers=std::thread::available_parallelism().map_or(1,|n|n.get()).min(16);
        if workers>1 && rgba.len()>=256*1024*4 {
            let stride=(rgba.len()/4).div_ceil(workers)*4;
            std::thread::scope(|scope| {
                for band in rgba.chunks_mut(stride) {
                    let process=&process;
                    scope.spawn(move || process(band));
                }
            });
        } else { process(rgba); }
        true
    }

    /// Grades one pixel, `rgb` in 0..1. Midtone detail needs the pixels around, so it is left
    /// out here.
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        if !self.enabled {
            return rgb;
        }
        let rgb = if self.color_space.is_identity() {
            rgb
        } else {
            self.color_space.transform(rgb)
        };
        let curves = if self.curves.is_identity() {
            CurveStep::Off
        } else {
            CurveStep::Direct
        };
        self.pixel(
            rgb,
            [0, 1, 2].map(|c| self.channel(c, rgb[c])),
            &curves,
            self.advanced_steps(),
        )
    }

    /// Grades `rgba` (8 bits per channel, alpha untouched) in place, without midtone detail. A
    /// trailing partial pixel is left as it is.
    pub fn apply_rgba8(&self, rgba: &mut [u8]) {
        if !self.has_effect() {
            return;
        }
        if !self.mixes_channels() {
            // Every step works on each channel alone, so the whole grade is one table per
            // channel from 8 bits to 8 bits: three look-ups a pixel.
            let curves = !self.curves.is_identity();
            let tables: [[u8; 256]; 3] = [0, 1, 2].map(|c| {
                std::array::from_fn(|i| {
                    let mut v = self.channel(c, i as f32 / 255.0);
                    if curves {
                        v = self.curves.apply_channel(c, v);
                    }
                    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                })
            });
            for px in rgba.chunks_exact_mut(4) {
                for (v, table) in px.iter_mut().zip(&tables) {
                    *v = table[usize::from(*v)];
                }
            }
            return;
        }
        let curves: [[f32; 256]; 3] =
            [0, 1, 2].map(|c| std::array::from_fn(|i| self.channel(c, i as f32 / 255.0)));
        let tables = (!self.curves.is_identity()).then(|| self.curves.tables());
        let step = match &tables {
            Some(t) => CurveStep::Table(t),
            None => CurveStep::Off,
        };
        let advanced = self.advanced_steps();
        let cst = (!self.color_space.is_identity()).then(|| self.color_space.prepare());
        let process = |_: usize, band: &mut [u8]| {
            for px in band.chunks_exact_mut(4) {
                let original = [0, 1, 2].map(|c| f32::from(px[c]) / 255.);
                // The matrix/transfer conversion produces float channels. Don't index the
                // original 8-bit wheel LUT or quantize the intermediate CST result.
                let input = cst.map_or(original, |p| p.transform(original));
                let adjusted = if cst.is_some() {
                    [0, 1, 2].map(|c| self.channel(c, input[c]))
                } else {
                    [0, 1, 2].map(|c| curves[c][usize::from(px[c])])
                };
                let rgb = self.pixel(input, adjusted, &step, advanced);
                for c in 0..3 {
                    px[c] = (rgb[c] * 255. + 0.5) as u8;
                }
            }
        };
        // These tools perform whole-pixel math, including nonlinear light conversions. Use
        // existing parallel bands for large frames; all bands are complete pixels and pure.
        if (cst.is_some() || advanced.iter().any(|&active| active)) && rgba.len() >= 256 * 1024 * 4
        {
            let stride = 4096;
            crate::par::par_rows(rgba, stride, rgba.len().div_ceil(stride), &process);
        } else {
            process(0, rgba);
        }
    }

    /// Grades a whole frame of `width` x `height` pixels in place, with midtone detail, only
    /// where the qualifier, windows and node key output allow it. Invalid dimensions cannot
    /// provide a spatial matte: a keyed node passes through rather than affecting the whole
    /// buffer. An unkeyed grade can still process the complete pixels of a malformed buffer.
    pub fn apply_frame(&self, rgba: &mut [u8], width: usize, height: usize) {
        if !self.has_effect() && !(self.highlight && self.enabled) {
            return;
        }
        let frame_len = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .filter(|&n| n > 0 && n <= rgba.len());
        if frame_len.is_none() && self.is_secondary() {
            return;
        }
        let rgba = if let Some(len) = frame_len {
            &mut rgba[..len]
        } else {
            rgba
        };
        if let Some(channel) = self.mode.channel() {
            // Split the selected component into a monochrome frame, grade it, then recombine
            // only that component. Consecutive independent R/G/B branches receive their own
            // unchanged source component, so order does not create cross-talk. Their mixes
            // are independent. Alpha is deliberately not changed by a colour correction.
            let mut branch = rgba.to_vec();
            for px in branch.chunks_exact_mut(4) {
                let value = px[channel];
                px[..3].fill(value);
            }
            self.apply_full_frame(&mut branch, width, height);
            let mix = self.mix.clamp(0.0, 100.0) / 100.0;
            for (dst, src) in rgba.chunks_exact_mut(4).zip(branch.chunks_exact(4)) {
                let original = f32::from(dst[channel]);
                dst[channel] = (original + (f32::from(src[channel]) - original) * mix)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        } else {
            self.apply_full_frame(rgba, width, height);
        }
    }

    fn apply_full_frame(&self, rgba: &mut [u8], width: usize, height: usize) {
        let key = self.key(rgba, width, height);
        let before = key.as_ref().map(|_| rgba.to_vec());
        self.apply_rgba8(rgba);
        if self.midtone_detail != 0.0 {
            midtone_detail(rgba, width, height, self.midtone_detail / PERCENT_RANGE);
        }
        if let Some(depth)=&self.depth {depth.apply_frame(rgba,width,height);}
        if let (Some(key), Some(before)) = (key, before) {
            for ((px, old), k) in rgba
                .chunks_exact_mut(4)
                .zip(before.chunks_exact(4))
                .zip(key)
            {
                for c in 0..3 {
                    // Highlight shows grey where the node does not grade.
                    let a = if self.highlight {
                        128.0
                    } else {
                        f32::from(old[c])
                    };
                    let b = f32::from(px[c]);
                    px[c] = (a + (b - a) * k + 0.5) as u8;
                }
                // Alpha cutout is explicit and serial-only. Highlight mode keeps the
                // diagnostic grey background visible; normal preview/export uses real alpha.
                if self.matte_alpha && self.mode==NodeMode::Serial && !self.highlight {
                    px[3]=(f32::from(old[3])*k.clamp(0.,1.)+0.5) as u8;
                }
            }
        }
    }

    /// Where the node grades `rgba` (its input), one value 0..1 per pixel, or None when it
    /// grades everything. The enabled state of the node itself is handled by apply_frame.
    pub fn key(&self, rgba: &[u8], width: usize, height: usize) -> Option<Vec<f32>> {
        // An exclusively timed matte node has no measured key outside its range. Do not
        // turn that missing observation into a full-frame key via output invert/offset.
        let mut active=self.windows.iter().filter(|w|w.enabled);
        if active.clone().next().is_some() && active.all(|w|w.shape==crate::WindowShape::Raster && w.raster_frame==crate::RasterFrame::Outside) {
            let count=width.checked_mul(height)?;
            if count==0 || rgba.len()<count.checked_mul(4)? {return None;}
            return Some(vec![0.;count]);
        }
        let output = self.key_output.sanitized();
        let base = node_key(self.qualifier.as_ref(), &self.windows, rgba, width, height);
        // Keep the existing fast/no-allocation path on a neutral unmasked node.
        if output.is_identity() {
            return base;
        }
        let count = width.checked_mul(height)?;
        if count == 0 || rgba.len() < count.checked_mul(4)? {
            return None;
        }
        if let Some(mut matte) = base {
            for m in &mut matte {
                *m = output.apply_sanitized(*m);
            }
            Some(matte)
        } else {
            let uniform = output.apply_sanitized(1.);
            if uniform == 1. {
                None
            } else {
                Some(vec![uniform; count])
            }
        }
    }

    /// Whether the node grades only part of the picture.
    pub fn is_secondary(&self) -> bool {
        self.qualifier.as_ref().is_some_and(|q| !q.takes_all())
            || self.windows.iter().any(|w| w.enabled)
            || !self.key_output.sanitized().is_identity()
    }
}

/// Per-node work prepared once. Float channels are evaluated directly; curves use linear
/// interpolation in the 4096-step tables, and an optional CST is prepared once per node.
struct PreparedPrecisionGrade<'a> {
    grade: &'a ColorGrade,
    curves: Option<CurveTables>,
    cst: Option<PreparedColorTransform>,
    advanced: [bool; 4],
    qualifier: Option<&'a Qualifier>,
    key_output: NodeKeyOutput,
}
impl<'a> PreparedPrecisionGrade<'a> {
    fn new(grade: &'a ColorGrade) -> Self {
        Self {
            curves: (!grade.curves.is_identity()).then(|| grade.curves.tables()),
            cst: (!grade.color_space.is_identity()).then(|| grade.color_space.prepare()),
            advanced: grade.advanced_steps(),
            qualifier: grade.qualifier.as_ref().filter(|q| !q.takes_all()),
            key_output: grade.key_output.sanitized(),
            grade,
        }
    }
    fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let input = self.cst.as_ref().map_or(rgb, |t| t.transform(rgb));
        let channels = [0, 1, 2].map(|c| self.grade.channel(c, input[c]));
        let step = self
            .curves
            .as_ref()
            .map_or(CurveStep::Off, CurveStep::Interpolated);
        self.grade.pixel(input, channels, &step, self.advanced)
    }

    /// Qualify the unquantized input to this grade, just as the frame path qualifies its
    /// input before CST. Matte finesse with no spatial blur and node key output are scalar.
    fn apply_keyed(&self, rgb: [f32; 3]) -> [f32; 3] {
        let base = self.qualifier.map_or(1., |q| {
            let k = q.key(rgb);
            if q.clean_black > 0. || q.clean_white > 0. {
                let lo = q.clean_black;
                let hi = (1. - q.clean_white).max(lo + 0.01);
                ((k - lo) / (hi - lo)).clamp(0., 1.)
            } else {
                k
            }
        });
        let k = self.key_output.apply_sanitized(base);
        if k <= 0. { return rgb; }
        let corrected = self.apply(rgb);
        if k >= 1. { corrected } else {
            [0,1,2].map(|c| (rgb[c] + (corrected[c] - rgb[c]) * k).clamp(0., 1.))
        }
    }
}

/// Same graph semantics as the byte renderer, but with floating RGB and only one saved
/// source pixel for the current parallel group. RGB channels are graded independently.
struct PreparedPrecisionGraph<'a> {
    nodes: Vec<(&'a ColorGrade, Option<PreparedPrecisionGrade<'a>>)>,
}
impl<'a> PreparedPrecisionGraph<'a> {
    fn new(nodes: &[&'a ColorGrade]) -> Self {
        Self { nodes: nodes.iter().map(|&g| (g, g.has_effect().then(|| PreparedPrecisionGrade::new(g)))).collect() }
    }
    fn apply(&self, mut rgb: [f32; 3]) -> [f32; 3] {
        let mut branch = rgb;
        for (i, (node, prepared)) in self.nodes.iter().enumerate() {
            if node.mode != NodeMode::Parallel || i == 0 {
                // Even a disabled/no-op ordinary node anchors the following parallel group.
                if self.nodes.get(i + 1).is_some_and(|(next, _)| next.mode == NodeMode::Parallel) {
                    branch = rgb;
                }
            }
            let Some(grade) = prepared else { continue; };
            let mix = node.mix.clamp(0., 100.) / 100.;
            if node.mode == NodeMode::Parallel && i > 0 {
                let corrected = grade.apply_keyed(branch);
                for c in 0..3 {
                    rgb[c] = (rgb[c] + (corrected[c] - branch[c]) * mix).clamp(0., 1.);
                }
            } else if let Some(c) = node.mode.channel() {
                let corrected = grade.apply_keyed([rgb[c]; 3]);
                rgb[c] = (rgb[c] + (corrected[c] - rgb[c]) * mix).clamp(0., 1.);
            } else {
                let corrected = grade.apply_keyed(rgb);
                if node.mode == NodeMode::Layer && i > 0 {
                    for c in 0..3 {
                        rgb[c] = (rgb[c] + (corrected[c] - rgb[c]) * mix).clamp(0., 1.);
                    }
                } else {
                    rgb = corrected;
                }
            }
        }
        rgb
    }
}

/// Turns the hue of `rgb` by `angle` radians around the grey axis.
pub(crate) fn rotate_hue(rgb: [f32; 3], angle: f32) -> [f32; 3] {
    let (s, c) = angle.sin_cos();
    let third = (1.0 - c) / 3.0;
    let root = s / 3f32.sqrt();
    let m = [
        [c + third, third - root, third + root],
        [third + root, c + third, third - root],
        [third - root, third + root, c + third],
    ];
    m.map(|row| row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2])
}

/// Adds local contrast to the midtones: each pixel moves away from the mean luma around it, by
/// `amount` (-1 to 1) times how mid-grey it is.
fn midtone_detail(rgba: &mut [u8], width: usize, height: usize, amount: f32) {
    let Some(len) = width.checked_mul(height) else {
        return;
    };
    if len == 0 || rgba.len() < len * 4 {
        return;
    }
    let y: Vec<f32> = rgba
        .chunks_exact(4)
        .take(len)
        .map(|px| luma([0, 1, 2].map(|c| f32::from(px[c]) / 255.0)))
        .collect();
    let radius = (width.max(height) / 150).max(1);
    let rows = blur_rows(&y, width, radius);
    let blurred = blur_columns(&rows, width, height, radius);
    for ((px, &l), &b) in rgba.chunks_exact_mut(4).zip(&y).zip(&blurred) {
        let weight = 4.0 * l * (1.0 - l);
        let d = amount * 1.5 * (l - b) * weight;
        for v in px.iter_mut().take(3) {
            *v = ((f32::from(*v) / 255.0 + d).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
}

/// The mean of `line` over `radius` either side of each place.
fn running_mean(
    line: impl Fn(usize) -> f32,
    n: usize,
    radius: usize,
    mut out: impl FnMut(usize, f32),
) {
    let mut sum = 0.0;
    let mut count = 0.0;
    for i in 0..radius.min(n) {
        sum += line(i);
        count += 1.0;
    }
    for i in 0..n {
        if i + radius < n {
            sum += line(i + radius);
            count += 1.0;
        }
        if i > radius {
            sum -= line(i - radius - 1);
            count -= 1.0;
        }
        out(i, sum / count);
    }
}

pub(crate) fn blur_rows(v: &[f32], width: usize, radius: usize) -> Vec<f32> {
    let mut out = vec![0.0; v.len()];
    for (row, line) in v.chunks_exact(width).enumerate() {
        running_mean(|i| line[i], width, radius, |i, m| out[row * width + i] = m);
    }
    out
}

pub(crate) fn blur_columns(v: &[f32], width: usize, height: usize, radius: usize) -> Vec<f32> {
    let mut out = vec![0.0; v.len()];
    for col in 0..width {
        running_mean(
            |i| v[i * width + col],
            height,
            radius,
            |i, m| out[i * width + col] = m,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn color_space_precedes_primary_grade_and_never_quantizes_between_them() {
        use crate::color_space::{ColorSpaceTransform, TransferCurve};
        let grade = ColorGrade {
            color_space: ColorSpaceTransform {
                enabled: true,
                input_transfer: TransferCurve::Srgb,
                output_transfer: TransferCurve::Linear,
                ..Default::default()
            },
            gain: [0.5; 3],
            ..Default::default()
        };
        let pixel = grade.apply([0.5; 3]);
        assert!(close(pixel, [0.10702057; 3]));
        // A 128-code input decodes to 0.21586, then gain 0.5 -> 27.52 codes.
        // Transfer applied after gain or an early 8-bit CST loses this exact behavior.
        let mut frame = [128, 64, 200, 77].repeat(4);
        grade.apply_frame(&mut frame, 2, 2);
        assert!(frame.chunks_exact(4).all(|p| p == [28, 7, 74, 77]));
        // A 7-code sample decodes to 0.5418 codes: half gain should round to zero.
        // Quantizing immediately after the CST would instead round to 1, then to 1.
        let mut dark = [7, 7, 7, 13];
        grade.apply_frame(&mut dark, 1, 1);
        assert_eq!(dark, [0, 0, 0, 13]);
        // Large frame exercises the parallel float path; its alpha and output are identical.
        let mut large = [128, 64, 200, 77].repeat(512 * 512);
        grade.apply_frame(&mut large, 512, 512);
        assert!(large.chunks_exact(4).all(|p| p == [28, 7, 74, 77]));
        let expected = serde_json::to_string(&grade).unwrap();
        assert_eq!(
            serde_json::from_str::<ColorGrade>(&expected).unwrap(),
            grade
        );
        assert!(!serde_json::to_string(&ColorGrade::default())
            .unwrap()
            .contains("color_space"));
        let old: ColorGrade = serde_json::from_str("{}").unwrap();
        assert!(old.color_space.is_default());
    }

    #[test]
    fn color_space_only_is_a_real_node_and_bypass_preserves_settings() {
        use crate::color_space::{ColorSpaceTransform, RgbPrimaries, TransferCurve};
        let mut g = ColorGrade {
            color_space: ColorSpaceTransform {
                enabled: true,
                input_primaries: RgbPrimaries::Rec709,
                output_primaries: RgbPrimaries::DisplayP3,
                input_transfer: TransferCurve::Linear,
                output_transfer: TransferCurve::Linear,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(g.has_effect());
        let mut px = [255, 0, 0, 42];
        g.apply_frame(&mut px, 1, 1);
        assert_eq!(px, [210, 8, 4, 42]);
        g.color_space.enabled = false;
        assert!(g.is_identity());
        let json = serde_json::to_string(&g).unwrap();
        assert!(json.contains("color_space"));
        let reloaded: ColorGrade = serde_json::from_str(&json).unwrap();
        let mut px = [255, 0, 0, 42];
        reloaded.apply_frame(&mut px, 1, 1);
        assert_eq!(px, [255, 0, 0, 42]);
    }

    #[test]
    fn raster_sequence_uses_exact_node_alpha_and_never_grades_unmeasured_frame(){
        let mut a=vec![0;crate::MATTE_SEQUENCE_BYTES];
        let mut b=a.clone();
        for y in 0..320 {a[y*320..y*320+160].fill(255);b[y*320+160..(y+1)*320].fill(255);}
        let mut w=crate::PowerWindow::from_subject_matte(a.clone()).unwrap();
        w.raster_sequence=crate::RasterSequence::new(2,vec![a,b]);
        let mut grade=ColorGrade{windows:vec![w],matte_alpha:true,..Default::default()};
        assert!(grade.has_effect()&&!grade.precision_compatible());
        let make=|at|{let mut p=[100u8,120,140,80].repeat(4);grade.at_frame(at).apply_frame(&mut p,4,1);p};
        let alpha=|p:&[u8]|p.chunks_exact(4).map(|p|p[3]).collect::<Vec<_>>();
        assert_eq!(alpha(&make(2)),vec![80,80,0,0]);
        assert_eq!(alpha(&make(3)),vec![0,0,80,80]);
        assert_eq!(alpha(&make(4)),vec![0,0,0,0]);
        grade.matte_alpha=false;grade.gain=[2.;3];
        let mut p=[100u8,120,140,80].repeat(4);grade.at_frame(4).apply_frame(&mut p,4,1);
        assert!(p.chunks_exact(4).all(|p|p==[100,120,140,80]));
    }

    #[test]
    fn default_is_identity() {
        let g = ColorGrade::default();
        assert!(g.is_identity());
        for v in [0.0, 0.2, 0.5, 0.9, 1.0] {
            assert!(close(g.apply([v, v, v]), [v, v, v]));
        }
        let mut px = [10, 120, 250, 77];
        g.apply_rgba8(&mut px);
        assert_eq!(px, [10, 120, 250, 77]);
    }

    #[test]
    fn gain_scales_and_clamps() {
        let g = ColorGrade {
            gain: [0.5, 2.0, 1.0],
            ..Default::default()
        };
        assert!(close(g.apply([0.8, 0.8, 0.8]), [0.4, 1.0, 0.8]));
    }

    #[test]
    fn lift_raises_black_and_leaves_white() {
        let g = ColorGrade {
            lift: [0.2; 3],
            ..Default::default()
        };
        assert!(close(g.apply([0.0; 3]), [0.2; 3]));
        assert!(close(g.apply([1.0; 3]), [1.0; 3]));
    }

    #[test]
    fn gamma_above_one_brightens_midtones() {
        let g = ColorGrade {
            gamma: [2.0; 3],
            ..Default::default()
        };
        let out = g.apply([0.25; 3]);
        assert!(close(out, [0.5; 3]));
    }

    #[test]
    fn zero_saturation_is_grey() {
        let g = ColorGrade {
            saturation: 0.0,
            ..Default::default()
        };
        let out = g.apply([1.0, 0.0, 0.0]);
        assert!((out[0] - out[1]).abs() < 1e-5 && (out[1] - out[2]).abs() < 1e-5);
        assert!((out[0] - LUMA[0]).abs() < 1e-5);
    }

    #[test]
    fn contrast_leaves_the_pivot() {
        let g = ColorGrade {
            contrast: 2.0,
            ..Default::default()
        };
        assert!(close(g.apply([0.435; 3]), [0.435; 3]));
        assert!(g.apply([0.6; 3])[0] > 0.6);
    }

    #[test]
    fn rgba8_matches_the_float_path_and_keeps_alpha() {
        let g = ColorGrade {
            gain: [1.2, 0.9, 1.0],
            saturation: 1.3,
            lift: [0.0, 0.05, 0.0],
            ..Default::default()
        };
        let mut px = [200u8, 100, 50, 9];
        g.apply_rgba8(&mut px);
        let f = g.apply([200.0 / 255.0, 100.0 / 255.0, 50.0 / 255.0]);
        for c in 0..3 {
            assert!(
                (f32::from(px[c]) - f[c] * 255.0).abs() <= 1.5,
                "channel {c}"
            );
        }
        assert_eq!(px[3], 9);
    }

    #[test]
    fn rgb_splitter_channels_grade_independently_and_recombine() {
        let original = [80, 120, 160, 90];
        let mut out = original;
        let red = ColorGrade {
            mode: NodeMode::RedChannel,
            gain: [2.0; 3],
            mix: 50.0,
            ..Default::default()
        };
        red.apply_frame(&mut out, 1, 1);
        assert_eq!(out, [120, 120, 160, 90]);
        let green = ColorGrade {
            mode: NodeMode::GreenChannel,
            gain: [0.5; 3],
            ..Default::default()
        };
        green.apply_frame(&mut out, 1, 1);
        assert_eq!(out, [120, 60, 160, 90]);
        let blue = ColorGrade {
            mode: NodeMode::BlueChannel,
            gain: [0.5; 3],
            ..Default::default()
        };
        blue.apply_frame(&mut out, 1, 1);
        assert_eq!(out, [120, 60, 80, 90]);
        let mut reversed = original;
        for branch in [blue, green, red] {
            branch.apply_frame(&mut reversed, 1, 1);
        }
        assert_eq!(out, reversed);
        let neutral = ColorGrade {
            mode: NodeMode::RedChannel,
            ..Default::default()
        };
        neutral.apply_frame(&mut out, 1, 1);
        assert_eq!(out, reversed);
        assert_eq!(
            serde_json::from_str::<ColorGrade>(&serde_json::to_string(&neutral).unwrap())
                .unwrap()
                .mode,
            NodeMode::RedChannel
        );
    }

    #[test]
    fn sanitized_replaces_hostile_numbers() {
        let g = ColorGrade {
            gamma: [f32::NAN, 0.0, f32::INFINITY],
            contrast: f32::NAN,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(g.gamma[0], 1.0);
        assert!(g.gamma[1] >= MIN_GAMMA);
        assert_eq!(g.gamma[2], 1.0);
        assert_eq!(g.contrast, 1.0);
        let mut px = [1u8, 2, 3, 4];
        g.apply_rgba8(&mut px);
    }

    #[test]
    fn serde_round_trip_and_missing_fields_default() {
        let g = ColorGrade {
            gain: [1.5, 1.0, 0.7],
            saturation: 0.8,
            ..Default::default()
        };
        let text = serde_json::to_string(&g).unwrap();
        assert_eq!(serde_json::from_str::<ColorGrade>(&text).unwrap(), g);
        // A file from an older version that knows fewer fields still loads.
        let partial: ColorGrade = serde_json::from_str(r#"{"saturation": 0.5}"#).unwrap();
        assert_eq!(partial.saturation, 0.5);
        assert_eq!(partial.gain, [1.0; 3]);
    }

    #[test]
    fn the_lut_comes_last_and_survives_a_round_trip() {
        let text = "LUT_1D_SIZE 2
1 1 1
0 0 0
";
        let g = ColorGrade {
            gain: [0.5; 3],
            lut: Some(Lut::parse_cube(text, "invert").unwrap()),
            ..Default::default()
        };
        assert!(!g.is_identity());
        // Gain first (0.8 -> 0.4), then the inverting table (0.4 -> 0.6).
        assert!(close(g.apply([0.8; 3]), [0.6; 3]));
        let mut px = [204u8, 204, 204, 1];
        g.apply_rgba8(&mut px);
        assert!((i32::from(px[0]) - 153).abs() <= 1);
        let text = serde_json::to_string(&g).unwrap();
        assert_eq!(serde_json::from_str::<ColorGrade>(&text).unwrap(), g);
        // A grade without a table does not write the field at all.
        assert!(!serde_json::to_string(&ColorGrade::default())
            .unwrap()
            .contains("lut"));
    }

    #[test]
    fn a_broken_lut_in_a_file_is_dropped() {
        let mut lut = Lut::parse_cube(
            "LUT_1D_SIZE 2
0 0 0
1 1 1
",
            "x",
        )
        .unwrap();
        lut.table.truncate(1);
        let g = ColorGrade {
            lut: Some(lut),
            ..Default::default()
        }
        .sanitized();
        assert!(g.lut.is_none());
    }
    #[test]
    fn white_balance_moves_red_and_blue() {
        let warm = ColorGrade {
            temperature: 2000.0,
            ..Default::default()
        };
        let out = warm.apply([0.5; 3]);
        assert!(out[0] > 0.5 && out[2] < 0.5 && (out[1] - 0.5).abs() < 1e-5);
        let magenta = ColorGrade {
            tint: 50.0,
            ..Default::default()
        };
        assert!(magenta.apply([0.5; 3])[1] < 0.5);
    }

    #[test]
    fn shadows_and_highlights_keep_black_and_white() {
        let g = ColorGrade {
            shadows: 100.0,
            highlights: -100.0,
            ..Default::default()
        };
        assert!(close(g.apply([0.0; 3]), [0.0; 3]));
        assert!(close(g.apply([1.0; 3]), [1.0; 3]));
        assert!(g.apply([0.25; 3])[0] > 0.25);
        assert!(g.apply([0.75; 3])[0] < 0.75);
    }

    #[test]
    fn hue_turns_colours_and_leaves_grey() {
        let g = ColorGrade {
            hue: 100.0,
            ..Default::default()
        };
        assert!(close(g.apply([0.4; 3]), [0.4; 3]));
        // Half a turn takes red towards cyan.
        let out = g.apply([0.8, 0.2, 0.2]);
        assert!(out[0] < out[1] && out[0] < out[2]);
    }

    #[test]
    fn colour_boost_saturates_dull_pixels_more() {
        let g = ColorGrade {
            color_boost: 100.0,
            ..Default::default()
        };
        let dull = g.apply([0.5, 0.45, 0.45]);
        assert!(dull[0] - dull[1] > 0.075);
        assert!(close(g.apply([0.3; 3]), [0.3; 3]));
    }

    #[test]
    fn luma_mix_zero_keeps_the_input_luma() {
        let g = ColorGrade {
            gain: [1.5; 3],
            luma_mix: 0.0,
            ..Default::default()
        };
        assert!(close(g.apply([0.4; 3]), [0.4; 3]));
    }

    #[test]
    fn midtone_detail_adds_local_contrast_and_tolerates_bad_sizes() {
        // A vertical edge between two greys.
        let (w, h) = (16, 4);
        let mut frame = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                let v = if x < w / 2 { 100u8 } else { 150 };
                frame.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let g = ColorGrade {
            midtone_detail: 100.0,
            ..Default::default()
        };
        let mut graded = frame.clone();
        g.apply_frame(&mut graded, w, h);
        // Next to the edge the dark side gets darker and the light side lighter.
        assert!(graded[(w / 2 - 1) * 4] < 100);
        assert!(graded[(w / 2) * 4] > 150);
        // A buffer smaller than its size says is left alone, not read past its end.
        let mut short = frame[..8].to_vec();
        g.apply_frame(&mut short, w, h);
        assert_eq!(short, frame[..8].to_vec());
    }

    #[test]
    fn the_new_controls_are_sanitized() {
        let g = ColorGrade {
            temperature: f32::INFINITY,
            hue: f32::NAN,
            shadows: 1e9,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(g.temperature, 0.0);
        assert_eq!(g.hue, 50.0);
        assert_eq!(g.shadows, PERCENT_RANGE);
    }

    #[test]
    fn a_window_grades_only_inside_it() {
        // A grey frame 4 pixels wide; a rectangle over the right half.
        let mut rgba = [100u8, 100, 100, 255].repeat(4);
        let g = ColorGrade {
            gain: [2.0; 3],
            windows: vec![PowerWindow {
                shape: crate::WindowShape::Linear,
                center: [0.75, 0.5],
                size: [0.5, 1.0],
                softness: 0.0,
                ..PowerWindow::default()
            }],
            ..Default::default()
        };
        assert!(g.is_secondary());
        g.apply_frame(&mut rgba, 4, 1);
        let reds: Vec<u8> = rgba.chunks_exact(4).map(|p| p[0]).collect();
        assert_eq!(reds, vec![100, 100, 200, 200]);
        // A qualifier for red leaves the grey alone.
        let mut grey = [100u8, 100, 100, 255];
        let q = ColorGrade {
            gain: [2.0; 3],
            qualifier: Some(Qualifier::pick([0.9, 0.1, 0.1])),
            ..Default::default()
        };
        q.apply_frame(&mut grey, 1, 1);
        assert_eq!(grey, [100, 100, 100, 255]);
        let back = serde_json::to_string(&g).unwrap();
        assert_eq!(serde_json::from_str::<ColorGrade>(&back).unwrap(), g);
    }

    #[test]
    fn a_hue_curve_changes_the_picture_and_survives_a_round_trip() {
        let mut g = ColorGrade::default();
        g.curves.add_hue_point(crate::curves::HUE_VS_SAT, 0.5, 0.8);
        assert!(g.has_effect());
        // A cyan pixel gets more colourful; a grey one is unchanged.
        let mut px = [51u8, 128, 128, 255];
        g.apply_rgba8(&mut px);
        assert!(px[0] < 51, "{px:?}");
        let mut grey = [128u8, 128, 128, 255];
        g.apply_rgba8(&mut grey);
        assert_eq!(grey, [128, 128, 128, 255]);
        let json = serde_json::to_string(&g).unwrap();
        assert_eq!(serde_json::from_str::<ColorGrade>(&json).unwrap(), g);
    }
    #[test]
    fn output_key_gain_offset_invert_and_highlight_apply_to_uniform_matte() {
        let mut grade = ColorGrade {
            gain: [2.; 3],
            key_output: NodeKeyOutput {
                gain: 50.,
                ..Default::default()
            },
            ..Default::default()
        };
        let input = [100u8, 100, 100, 77];
        let mut out = input;
        assert_eq!(grade.key(&out, 1, 1), Some(vec![0.5]));
        grade.apply_frame(&mut out, 1, 1);
        assert_eq!(out, [150, 150, 150, 77]);
        grade.key_output.offset = 25.;
        out = input;
        grade.apply_frame(&mut out, 1, 1);
        assert_eq!(out, [175, 175, 175, 77]);
        grade.key_output.invert = true;
        grade.key_output.offset = 0.;
        out = input;
        grade.apply_frame(&mut out, 1, 1);
        assert_eq!(out, input);
        grade.highlight = true;
        out = input;
        grade.apply_frame(&mut out, 1, 1);
        assert_eq!(out, [128, 128, 128, 77]);
        grade.highlight = false;
        grade.key_output.offset = 50.;
        out = input;
        grade.apply_frame(&mut out, 1, 1);
        assert_eq!(out, [150, 150, 150, 77]);
        grade.enabled = false;
        out = input;
        grade.apply_frame(&mut out, 1, 1);
        assert_eq!(out, input);
    }
    #[test]
    fn output_key_transforms_real_qualifier_and_does_not_change_graph_mix() {
        let mut grade = ColorGrade {
            gain: [2.; 3],
            qualifier: Some(Qualifier {
                hue_center: 0.,
                hue_width: 25.,
                hue_soft: 0.,
                sat_low: 0.2,
                ..Default::default()
            }),
            key_output: NodeKeyOutput {
                gain: 60.,
                offset: -10.,
                invert: false,
            },
            ..Default::default()
        };
        let input = [100u8, 10, 10, 111, 10, 10, 100, 222];
        assert_eq!(grade.key(&input, 2, 1), Some(vec![0.5, 0.]));
        let mut out = input;
        grade.apply_frame(&mut out, 2, 1);
        assert_eq!(out, [150, 15, 15, 111, 10, 10, 100, 222]);
        grade.key_output.invert = true;
        out = input;
        grade.apply_frame(&mut out, 2, 1);
        assert_eq!(out, [100, 10, 10, 111, 15, 15, 150, 222]);
        let branch = ColorGrade {
            gain: [2.; 3],
            mode: NodeMode::RedChannel,
            mix: 50.,
            key_output: NodeKeyOutput {
                gain: 50.,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut rgb = [100, 50, 25, 77];
        branch.apply_frame(&mut rgb, 1, 1);
        assert_eq!(rgb, [125, 50, 25, 77]);
        assert_eq!(branch.mix, 50.);
    }
    #[test]
    fn default_output_key_is_omitted_and_invalid_mask_frames_are_safe() {
        let grade = ColorGrade::default();
        assert_eq!(grade.key(&[20, 30, 40, 255], 1, 1), None);
        let old_json = serde_json::to_string(&grade).unwrap();
        assert!(!old_json.contains("key_output"));
        assert_eq!(
            serde_json::from_str::<ColorGrade>(&old_json).unwrap(),
            grade
        );
        let key = NodeKeyOutput {
            gain: f32::NAN,
            offset: f32::INFINITY,
            invert: false,
        }
        .sanitized();
        assert_eq!(key, NodeKeyOutput::default());
        let grade = ColorGrade {
            gain: [2.; 3],
            key_output: NodeKeyOutput {
                gain: 35.,
                offset: -15.,
                invert: true,
            },
            ..Default::default()
        };
        let saved = serde_json::to_string(&grade).unwrap();
        let loaded: ColorGrade = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded, grade);
        let mut malformed = [100, 30, 40, 200];
        assert_eq!(loaded.key(&malformed, usize::MAX, 2), None);
        loaded.apply_frame(&mut malformed, usize::MAX, 2);
        assert_eq!(malformed, [100, 30, 40, 200]);
        let mut longer = [100, 30, 40, 200, 7, 8, 9, 10];
        grade.apply_frame(&mut longer, 1, 1);
        assert_eq!(&longer[4..], &[7, 8, 9, 10]);
    }
    #[test]
    fn output_key_gain_and_highlight_apply_after_real_power_window() {
        let mut grade = ColorGrade {
            gain: [2.; 3],
            windows: vec![PowerWindow {
                shape: crate::WindowShape::Linear,
                center: [0.25, 0.5],
                size: [0.49, 0.99],
                softness: 0.,
                ..Default::default()
            }],
            key_output: NodeKeyOutput {
                gain: 50.,
                ..Default::default()
            },
            ..Default::default()
        };
        let input = [100, 100, 100, 66, 100, 100, 100, 77];
        assert_eq!(grade.key(&input, 2, 1), Some(vec![0.5, 0.]));
        let mut out = input;
        grade.apply_frame(&mut out, 2, 1);
        assert_eq!(out, [150, 150, 150, 66, 100, 100, 100, 77]);
        grade.highlight = true;
        out = input;
        grade.apply_frame(&mut out, 2, 1);
        assert_eq!(out, [164, 164, 164, 66, 128, 128, 128, 77]);
    }
    #[test]
    fn float_serial_chain_keeps_subbyte_adjustments_and_alpha() {
        let grade = ColorGrade {
            offset: [0.0015; 3],
            ..Default::default()
        };
        let nodes = [&grade; 8];
        let input = [100u8, 100, 100, 127, 7, 9, 13, 31];
        let mut legacy = input;
        for node in nodes {
            node.apply_frame(&mut legacy, 2, 1);
        }
        assert_eq!(legacy, input, "each fractional change is below one byte");
        let mut precise = input;
        assert!(ColorGrade::apply_f32_chain(&nodes, &mut precise));
        assert_eq!(precise, [103, 103, 103, 127, 10, 12, 16, 31]);
        let mut one = input;
        assert!(!ColorGrade::apply_f32_chain(&[&grade], &mut one));
        assert_eq!(one, input);
        let masked = ColorGrade {
            windows: vec![PowerWindow::default()],
            ..grade.clone()
        };
        assert!(!ColorGrade::apply_f32_chain(&[&grade, &masked], &mut one));
        assert_eq!(one, input);
        let disabled = ColorGrade {
            enabled: false,
            ..masked
        };
        let mut with_disabled = input;
        assert!(ColorGrade::apply_f32_chain(
            &[&grade, &disabled, &grade],
            &mut with_disabled
        ));
        assert_eq!(with_disabled, [101, 101, 101, 127, 8, 10, 14, 31]);
    }
    #[test]
    fn float_chain_interpolated_curves_and_advanced_tools_match_direct_pixel_evaluation() {
        let mut first = ColorGrade {
            offset: [0.01, -0.01, 0.005],
            ..Default::default()
        };
        first.curves.points[0] = vec![[0., 0.], [0.42, 0.47], [0.7, 0.76], [1., 1.]];
        first.curves.hue_points[1] = vec![[0., 0.], [0.25, 0.38], [0.7, 0.6], [1., 1.]];
        let second = ColorGrade {
            log: LogGrade {
                midtones: [0.15, 0., -0.1],
                ..Default::default()
            },
            ..Default::default()
        };
        let input = [36, 129, 180, 73, 170, 54, 30, 200];
        let mut precise = input;
        assert!(ColorGrade::apply_f32_chain(
            &[&first, &second],
            &mut precise
        ));
        for (src, dst) in input.chunks_exact(4).zip(precise.chunks_exact(4)) {
            let source = [0, 1, 2].map(|c| f32::from(src[c]) / 255.);
            let expected = second.apply(first.apply(source));
            for c in 0..3 {
                assert!((f32::from(dst[c]) - (expected[c] * 255.).round()).abs() <= 1.);
            }
            assert_eq!(src[3], dst[3]);
        }
    }
}
