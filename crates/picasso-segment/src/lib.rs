//! Local U²-NetP single-frame foreground matte. No model is included or fetched by the app.
//! The operator explicitly chooses the exact known U²-NetP ONNX weight. Only that digest and
//! fixed input dimensions may run. The original weights authors license their released models
//! with Apache-2.0; the hosted ONNX conversion/dataset provenance is not established for
//! redistribution, so this crate does not ship it or automatically fetch it.
//! Xuebin Qin et al., "U²-Net: Going Deeper with Nested U-Structure for Salient Object Detection"
//! (Pattern Recognition 2020); https://github.com/xuebinqin/U-2-Net.
pub const MATTE_SIDE: usize = 320;
pub const MATTE_BYTES: usize = MATTE_SIDE * MATTE_SIDE;
/// Explicit, independently inferred short range; no frame interpolation.
pub const MAX_SEQUENCE_FRAMES: usize = 24;
pub const MODEL_SIZE: u64 = 4_574_861;
pub const MODEL_SHA256: &str = "309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8";
pub const MODEL_NAME: &str = "U²-NetP (Xuebin Qin et al.)";

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{run, run_sequence, verify_model, worker_entry};

// Optional pinned MediaPipe Face Landmarker 0.10.32 CPU ABI; only verified Linux x64.
#[cfg(all(target_os="linux",target_arch="x86_64"))]
#[allow(unsafe_code)] // Fixed C ABI only in the isolated local worker process.
mod face;
#[cfg(all(target_os="linux",target_arch="x86_64"))]
pub use face::{run_face_matte,face_worker_entry,FACE_RUNTIME_SHA256,FACE_MODEL_SHA256};


#[cfg(not(target_arch = "wasm32"))]
mod depth;
#[cfg(not(target_arch = "wasm32"))]
pub use depth::{run_depth,verify_depth_model,DEPTH_MODEL_NAME,DEPTH_MODEL_REPOSITORY,DEPTH_MODEL_REVISION};
