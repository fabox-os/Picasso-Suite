//! Colour grading maths and video scopes.
//!
//! A [`ColorGrade`] is the primary correction of one clip: lift, gamma, gain and offset per
//! channel, contrast around a pivot, saturation and an optional look-up table read from a `.cube`
//! file ([`Lut`]). [`ColorGrade::apply_rgba8`] grades a whole
//! frame. The scopes in [`scopes`] measure a frame (histogram, waveform, vectorscope).
//!
//! Nothing here allocates per pixel, does I/O or can panic, so it is safe to run on any thread.

mod advanced_fx;
mod blur;
mod cinema;
pub mod curves;
pub mod color_space;
pub mod fx;
pub mod grade;
pub mod depth;
pub mod grade_animation;
pub mod grading_tools;
pub use grading_tools::{HueWarpGrade,LogGrade, RgbMixerGrade, TonalGrade, ToneZone};
pub mod hdr;
pub mod key;
mod keys;
mod light;
mod look;
mod paint;
mod restore;
mod sharpen;
mod texture;
mod transform;
mod warp;
mod mesh_warp;
mod effect_parameters;
pub mod par;
pub mod lut;
pub mod mask;
pub mod raster_motion;
pub mod raster_sequence;
pub mod scopes;

pub use curves::Curves;
pub use color_space::{ColorSpaceTransform, RgbPrimaries, TransferCurve, GamutMapping, PreparedColorTransform};
pub use fx::{apply_effects, apply_effects_at, Effect, EffectKind, DEFAULT_RATE, MAX_EFFECTS};
pub use depth::{DepthEffect, DepthMode, DEPTH_SIDE, DEPTH_SAMPLES, MAX_DEPTH_FRAMES};
pub use grade_animation::{GradeAnimation, GradeCurve, GradeKey, GradeParam, GradeTrack, MAX_GRADE_KEYS};
pub use grade::{ColorGrade,NodeKeyOutput,NodeMode};
pub use hdr::{map_rgba64le_to_sdr, map_rgba8_to_sdr, map_to_sdr, HdrMapping, HdrSignal, HdrExposure, HdrGrade, PreparedHdrGrade};
pub use lut::{Lut, LutError, LutKind};
pub use raster_sequence::{RasterSequence, MAX_MATTE_SEQUENCE_FRAMES, MATTE_SEQUENCE_BYTES};
pub use raster_motion::{RasterFrame, RasterMotion, RasterMatrix, RasterTrackingMode, RASTER_IDENTITY, MAX_RASTER_MOTION_FRAMES};
pub use mask::{PowerWindow, Qualifier, WindowShape, MAX_WINDOWS, MAX_WINDOW_POINTS, MAX_BRUSH_POINTS, BRUSH_BREAK};
pub use scopes::{curve_histogram, CurveInput, Histogram, Parade, Vectorscope, Waveform};

/// Rec. 709 luma weights.
pub const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
