//! Renders a frame of a project.
//!
//! The same code makes the viewer's picture and the exported frames, so an export is the
//! viewer's picture at full size. Tracks are composited from the bottom up; each clip's media is
//! drawn, graded and blended with its opacity. Everything is on the CPU and has no platform
//! code, so it runs the same natively and in WebAssembly.

mod cache;
mod compose;
mod spectra;
mod frames;
mod generators;
mod looks;
mod photo;
pub use photo::render_photo;
#[cfg(not(target_arch = "wasm32"))]
pub mod openfx;
#[cfg(test)]
mod sheets;
mod smooth_cut;
mod temporal;
mod source;
mod text;
mod title_motion;
mod transform;
pub mod transitions;
mod wipes;

pub use cache::{AudioWindow, AUDIO_VISUALIZER_SAMPLES, Decoded, FrameSource, MediaCache, VideoFrame};
mod audio_visualizer;
pub use compose::{
    encode_png, export_sequence, render_frame, render_frame_alpha, render_frame_exact,
    render_clip_thumbnail_exact, render_media_frame, render_thumbnail, render_thumbnail_exact, Frame, RenderError,
};
pub use frames::{content_hash, FrameCache, FrameKey};

#[cfg(not(target_arch = "wasm32"))]
mod precision_still;
#[cfg(not(target_arch = "wasm32"))]
pub use precision_still::export_native_png16;
