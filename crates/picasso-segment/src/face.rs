//! Explicit optional MediaPipe Face Landmarker, CPU only, one face in one still.
//! Runtime ABI and model are pinned to Google's official 0.10.32 Linux x64 wheel and
//! official model version 1. Neither is distributed by Picasso or fetched by this code.
//! MediaPipe C interface and face topology: Google MediaPipe contributors, Apache-2.0.
//! Facial coordinates never leave the worker; only a feathered skin-region matte is saved.
use crate::{
    native::{bound_process, read_exact_file, write_new},
    MATTE_BYTES, MATTE_SIDE,
};
use sha2::{Digest, Sha256};
use std::{
    ffi::{c_char, c_int, c_void},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const FACE_RUNTIME_SHA256: &str =
    "97c19aa3e4c9da5d4e6a28d90d0a9a388cfcbc293c4ab599cb353b5d5d3a04d9";
pub const FACE_MODEL_SHA256: &str =
    "64184e229b263107bc2b804c6625db1341ff2bb731874b0bcc2fe6544e0bc9ff";
const RUNTIME_SIZE: usize = 28_650_160;
const MODEL_SIZE: usize = 3_758_596;
const MAX_EDGE: u32 = 640;
const MAX_RUNTIME: Duration = Duration::from_secs(90);
const MAX_INPUT_BYTES: usize = 32 * 1024 * 1024;
fn verified(path: &Path, len: usize, digest: &str) -> Result<Vec<u8>, String> {
    let bytes = read_exact_file(path, len)?;
    if format!("{:x}", Sha256::digest(&bytes)) != digest {
        return Err(
            "Unsupported MediaPipe runtime/model checksum; choose the verified official files"
                .into(),
        );
    }
    Ok(bytes)
}

/// The selected files must match the pinned official release. All data is read locally,
/// bounded, and copied into a private transient directory. A read-only filesystem and a
/// separate network namespace isolate inference; a second syscall barrier is installed
/// inside the worker. If isolation is unavailable, the operation fails closed.
#[allow(clippy::too_many_arguments)]
pub fn run_face_matte(
    executable: &Path,
    runtime: &Path,
    model: &Path,
    rgba: &[u8],
    width: u32,
    height: u32,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Face analysis cancelled".into());
    }
    if timeout.is_zero()
        || timeout > MAX_RUNTIME
        || width == 0
        || height == 0
        || u64::from(width) * u64::from(height) * 4 > MAX_INPUT_BYTES as u64
        || rgba.len() as u64 != u64::from(width) * u64::from(height) * 4
    {
        return Err("Invalid face analysis dimensions or timeout".into());
    }
    let runtime = verified(runtime, RUNTIME_SIZE, FACE_RUNTIME_SHA256)?;
    let model = verified(model, MODEL_SIZE, FACE_MODEL_SHA256)?;
    let input =
        image::RgbaImage::from_raw(width, height, rgba.to_vec()).ok_or("Invalid face picture")?;
    let long = width.max(height);
    let width = (u64::from(width) * u64::from(MAX_EDGE) / u64::from(long)).max(1) as u32;
    let height = (u64::from(height) * u64::from(MAX_EDGE) / u64::from(long)).max(1) as u32;
    let resized =
        image::imageops::resize(&input, width, height, image::imageops::FilterType::Lanczos3);
    let rgb: Vec<u8> = resized.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let scratch = tempfile::Builder::new()
        .prefix("picasso-face-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let dir = scratch.path();
    write_new(&dir.join("runtime.so"), &runtime)?;
    write_new(&dir.join("model.task"), &model)?;
    let mut frame = Vec::with_capacity(rgb.len() + 8);
    frame.extend_from_slice(&width.to_le_bytes());
    frame.extend_from_slice(&height.to_le_bytes());
    frame.extend_from_slice(&rgb);
    write_new(&dir.join("picture.rgb"), &frame)?;
    if cancel.load(Ordering::Acquire) {
        return Err("Face analysis cancelled".into());
    }
    let mut child = Command::new("/usr/bin/bwrap")
        .args([
            "--unshare-net",
            "--unshare-ipc",
            "--unshare-pid",
            "--die-with-parent",
            "--new-session",
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--bind",
        ])
        .arg(dir)
        .arg(dir)
        .arg("--")
        .arg(executable)
        .arg("--face-matte-worker")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Cannot launch isolated face analysis (requires bubblewrap): {e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancel.load(Ordering::Acquire) {
                "Face analysis cancelled"
            } else {
                "Face analysis timed out"
            }
            .into());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return read_exact_file(&dir.join("matte.raw"), MATTE_BYTES);
                }
                use std::io::Read;
                let mut detail = Vec::new();
                if let Ok(file) = std::fs::File::open(dir.join("error.txt")) {
                    let _ = file.take(4097).read_to_end(&mut detail);
                }
                return Err(if detail.is_empty() || detail.len() > 4096 {
                    format!("Isolated MediaPipe worker failed: {status}")
                } else {
                    String::from_utf8_lossy(&detail).into_owned()
                });
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    }
}

// 0.10.32 exact ABI: the official fixed C data declarations, not copied runtime code.
#[repr(C)]
struct BaseOptions {
    model_buffer: *const u8,
    model_size: u32,
    model_path: *const c_char,
    delegate: c_int,
}
#[repr(C)]
struct Options {
    base: BaseOptions,
    mode: c_int,
    num_faces: c_int,
    min_detection: f32,
    min_presence: f32,
    min_tracking: f32,
    blendshapes: bool,
    transforms: bool,
    callback: *const c_void,
}
#[repr(C)]
struct Landmark {
    x: f32,
    y: f32,
    z: f32,
    has_visibility: bool,
    visibility: f32,
    has_presence: bool,
    presence: f32,
    name: *const c_char,
}
#[repr(C)]
struct LandmarkList {
    landmarks: *const Landmark,
    count: u32,
}
#[repr(C)]
struct ResultC {
    faces: *const LandmarkList,
    count: u32,
    blendshapes: *const c_void,
    blend_count: u32,
    transforms: *const c_void,
    transform_count: u32,
}
impl Default for ResultC {
    fn default() -> Self {
        Self {
            faces: std::ptr::null(),
            count: 0,
            blendshapes: std::ptr::null(),
            blend_count: 0,
            transforms: std::ptr::null(),
            transform_count: 0,
        }
    }
}

/// Enforce no sockets even when a caller invokes the private worker directly. The official
/// system libseccomp supplies the kernel filter. No untrusted code or network is loaded first.
fn deny_network() -> Result<(), String> {
    unsafe {
        let lib = libloading::Library::new("libseccomp.so.2")
            .map_err(|e| format!("Local face isolation needs libseccomp: {e}"))?;
        let init = lib
            .get::<unsafe extern "C" fn(u32) -> *mut c_void>(b"seccomp_init\0")
            .map_err(|e| e.to_string())?;
        let resolve = lib
            .get::<unsafe extern "C" fn(*const c_char) -> c_int>(b"seccomp_syscall_resolve_name\0")
            .map_err(|e| e.to_string())?;
        let rule = lib
            .get::<unsafe extern "C" fn(*mut c_void, u32, c_int, u32, ...) -> c_int>(
                b"seccomp_rule_add\0",
            )
            .map_err(|e| e.to_string())?;
        let load = lib
            .get::<unsafe extern "C" fn(*mut c_void) -> c_int>(b"seccomp_load\0")
            .map_err(|e| e.to_string())?;
        let release = lib
            .get::<unsafe extern "C" fn(*mut c_void)>(b"seccomp_release\0")
            .map_err(|e| e.to_string())?;
        let ctx = init(0x7fff0000);
        if ctx.is_null() {
            return Err("Cannot initialize local network isolation".into());
        }
        let result = (|| {
            for name in [c"socket", c"connect", c"sendto", c"sendmsg", c"sendmmsg"] {
                let n = resolve(name.as_ptr());
                if n < 0 || rule(ctx, 0x00050001, n, 0) != 0 {
                    return Err("Cannot enforce local network isolation".into());
                }
            }
            if load(ctx) != 0 {
                return Err("Cannot install local network isolation".into());
            }
            Ok(())
        })();
        release(ctx);
        result
    }
}

/// The fixed official 478-point result is converted to a 2D face skin region only.
/// No face embeddings, recognition, identity inference, or landmark persistence.
fn detect(
    runtime: &Path,
    model: &[u8],
    rgb: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<[f32; 2]>, String> {
    unsafe {
        let lib = libloading::Library::new(runtime).map_err(|e| e.to_string())?;
        let create = lib
            .get::<unsafe extern "C" fn(*mut Options, *mut *mut c_void, *mut *mut c_char) -> c_int>(
                b"MpFaceLandmarkerCreate\0",
            )
            .map_err(|e| e.to_string())?;
        let image_create = lib
            .get::<unsafe extern "C" fn(
                c_int,
                c_int,
                c_int,
                *const u8,
                c_int,
                *mut *mut c_void,
                *mut *mut c_char,
            ) -> c_int>(b"MpImageCreateFromUint8Data\0")
            .map_err(|e| e.to_string())?;
        let image_free = lib
            .get::<unsafe extern "C" fn(*mut c_void)>(b"MpImageFree\0")
            .map_err(|e| e.to_string())?;
        let detect = lib
            .get::<unsafe extern "C" fn(
                *mut c_void,
                *mut c_void,
                *const c_void,
                *mut ResultC,
                *mut *mut c_char,
            ) -> c_int>(b"MpFaceLandmarkerDetectImage\0")
            .map_err(|e| e.to_string())?;
        let free_result = lib
            .get::<unsafe extern "C" fn(*mut ResultC)>(b"MpFaceLandmarkerCloseResult\0")
            .map_err(|e| e.to_string())?;
        let close = lib
            .get::<unsafe extern "C" fn(*mut c_void, *mut *mut c_char) -> c_int>(
                b"MpFaceLandmarkerClose\0",
            )
            .map_err(|e| e.to_string())?;
        let error_free = lib
            .get::<unsafe extern "C" fn(*mut c_char)>(b"MpErrorFree\0")
            .map_err(|e| e.to_string())?;
        let status = |code: c_int, error: *mut c_char| {
            if !error.is_null() {
                error_free(error);
            }
            if code == 0 {
                Ok(())
            } else {
                Err(format!("MediaPipe returned status {code}"))
            }
        };
        let mut options = Options {
            base: BaseOptions {
                model_buffer: model.as_ptr(),
                model_size: model.len() as u32,
                model_path: std::ptr::null(),
                delegate: 0,
            },
            mode: 1,
            num_faces: 1,
            min_detection: 0.6,
            min_presence: 0.6,
            min_tracking: 0.5,
            blendshapes: false,
            transforms: false,
            callback: std::ptr::null(),
        };
        let mut handle = std::ptr::null_mut();
        let mut error = std::ptr::null_mut();
        let code = create(&mut options, &mut handle, &mut error);
        status(code, error)?;
        if handle.is_null() {
            return Err("MediaPipe returned no landmarker".into());
        }
        let result = (|| {
            let mut image = std::ptr::null_mut();
            let mut error = std::ptr::null_mut();
            let code = image_create(
                1,
                width as c_int,
                height as c_int,
                rgb.as_ptr(),
                rgb.len() as c_int,
                &mut image,
                &mut error,
            );
            status(code, error)?;
            if image.is_null() {
                return Err("MediaPipe returned no image".into());
            }
            let mut output = ResultC::default();
            let mut error = std::ptr::null_mut();
            let code = detect(handle, image, std::ptr::null(), &mut output, &mut error);
            let result = status(code, error).and_then(|_| {
                if output.count == 0 {
                    return Err("No face detected at the requested confidence".into());
                }
                if output.count != 1 || output.faces.is_null() {
                    return Err("Unexpected face landmark count".into());
                }
                let face = &*output.faces;
                if face.count != 478 || face.landmarks.is_null() {
                    return Err("Unexpected landmark topology".into());
                }
                let pts = std::slice::from_raw_parts(face.landmarks, 478)
                    .iter()
                    .map(|p| [p.x, p.y])
                    .collect::<Vec<_>>();
                if pts
                    .iter()
                    .flatten()
                    .any(|v| !v.is_finite() || *v < -2.0 || *v > 3.0)
                {
                    return Err("Invalid MediaPipe landmark coordinates".into());
                }
                Ok(pts)
            });
            free_result(&mut output);
            image_free(image);
            result
        })();
        let mut error = std::ptr::null_mut();
        let code = close(handle, &mut error);
        status(code, error)?;
        result
    }
}

// Ordered cycles of official MediaPipe face oval, eye and outer lip topology. Rasterization
// and proportional feathering below are original code, not an approximation of landmark inference.
const OVAL: &[usize] = &[
    10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377, 152,
    148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109,
];
const LEFT_EYE: &[usize] = &[
    263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466,
];
const RIGHT_EYE: &[usize] = &[
    33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246,
];
const LIPS: &[usize] = &[
    61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185,
];
fn signed_distance(p: [f32; 2], polygon: &[[f32; 2]]) -> f32 {
    let mut inside = false;
    let mut best = f32::INFINITY;
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        let ab = [b[0] - a[0], b[1] - a[1]];
        let ap = [p[0] - a[0], p[1] - a[1]];
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        let k = ((ap[0] * ab[0] + ap[1] * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-10))
            .clamp(0., 1.);
        best = best.min(((ap[0] - k * ab[0]).powi(2) + (ap[1] - k * ab[1]).powi(2)).sqrt());
    }
    if inside {
        best
    } else {
        -best
    }
}
fn matte(points: &[[f32; 2]]) -> Result<Vec<u8>, String> {
    if points.len() != 478 {
        return Err("Unexpected face topology".into());
    }
    let poly = |idx: &[usize]| {
        idx.iter()
            .map(|&i| {
                [
                    points[i][0] * MATTE_SIDE as f32,
                    points[i][1] * MATTE_SIDE as f32,
                ]
            })
            .collect::<Vec<_>>()
    };
    let face = poly(OVAL);
    let eyes = [poly(LEFT_EYE), poly(RIGHT_EYE), poly(LIPS)];
    let min = face.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
    let max = face.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
    if max - min < 4.0 {
        return Err("Detected face is too small for a useful matte".into());
    }
    let feather = ((max - min) * 0.035).clamp(1.0, 8.0);
    let smooth = |x: f32| {
        let v = x.clamp(0., 1.);
        v * v * (3. - 2. * v)
    };
    let mask = (0..MATTE_BYTES)
        .map(|i| {
            let p = [(i % MATTE_SIDE) as f32 + 0.5, (i / MATTE_SIDE) as f32 + 0.5];
            let mut opacity = smooth(signed_distance(p, &face) / feather);
            if opacity > 0.0 {
                for h in &eyes {
                    opacity *= smooth(-signed_distance(p, h) / feather);
                }
            }
            (opacity * 255.0).round() as u8
        })
        .collect::<Vec<_>>();
    if mask.iter().filter(|&&v| v > 127).count() < 16 {
        return Err("Detected face did not cover a usable image region".into());
    }
    Ok(mask)
}

pub fn face_worker_entry(dir: &Path) -> Result<(), String> {
    let result = (|| {
        bound_process()?;
        deny_network()?;
        let runtime = dir.join("runtime.so");
        let _ = verified(&runtime, RUNTIME_SIZE, FACE_RUNTIME_SHA256)?;
        let model = verified(&dir.join("model.task"), MODEL_SIZE, FACE_MODEL_SHA256)?;
        use std::io::Read;
        let mut frame = Vec::new();
        std::fs::File::open(dir.join("picture.rgb"))
            .map_err(|e| e.to_string())?
            .take(u64::from(MAX_EDGE) * u64::from(MAX_EDGE) * 3 + 9)
            .read_to_end(&mut frame)
            .map_err(|e| e.to_string())?;
        if frame.len() < 8 {
            return Err("Missing face picture dimensions".into());
        }
        let width = u32::from_le_bytes(frame[0..4].try_into().map_err(|_| "width")?);
        let height = u32::from_le_bytes(frame[4..8].try_into().map_err(|_| "height")?);
        if width == 0
            || height == 0
            || width > MAX_EDGE
            || height > MAX_EDGE
            || frame.len() != 8 + (width * height * 3) as usize
        {
            return Err("Wrong face picture dimensions".into());
        }
        let result = matte(&detect(&runtime, &model, &frame[8..], width, height)?)?;
        write_new(&dir.join("matte.raw"), &result)
    })();
    if let Err(error) = &result {
        let b = error.as_bytes();
        let _ = write_new(&dir.join("error.txt"), &b[..b.len().min(4096)]);
    }
    result
}
