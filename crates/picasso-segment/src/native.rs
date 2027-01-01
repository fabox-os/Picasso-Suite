use crate::{MATTE_BYTES, MATTE_SIDE, MODEL_SHA256, MODEL_SIZE};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{Cursor, Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tract_onnx::prelude::*;

const RGB_BYTES: usize = MATTE_BYTES * 3;
const MAX_INPUT_BYTES: usize = 32 * 1024 * 1024;
const MAX_RUNTIME: Duration = Duration::from_secs(120);
const MAX_ERROR_BYTES: usize = 4096;

pub(super) fn read_exact_file(path: &Path, len: usize) -> Result<Vec<u8>, String> {
    let metadata = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !metadata.file_type().is_file() || metadata.len() != len as u64 {
        return Err("File is not a regular file of the expected size".into());
    }
    let mut bytes = Vec::with_capacity(len);
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(len as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() != len {
        return Err("Input file changed while reading".into());
    }
    Ok(bytes)
}
fn verified_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = read_exact_file(path, MODEL_SIZE as usize)
        .map_err(|e| format!("Choose the supported U²-NetP 4.57 MB ONNX model: {e}"))?;
    if format!("{:x}", Sha256::digest(&bytes)) != MODEL_SHA256 {
        return Err("Unsupported U²-NetP model checksum; no model was loaded".into());
    }
    Ok(bytes)
}
/// Validates the exact explicitly selected file without loading any model operators.
pub fn verify_model(path: &Path) -> Result<(), String> {
    verified_bytes(path).map(|_| ())
}

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())
}
fn resize_input(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let len = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4);
    if width == 0
        || height == 0
        || width > 4096
        || height > 4096
        || len > MAX_INPUT_BYTES as u64
        || len != rgba.len() as u64
    {
        return Err("The foreground sample exceeds the bounded RGBA input size".into());
    }
    let image = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or("Invalid RGBA dimensions")?;
    let sized = image::imageops::resize(
        &image,
        MATTE_SIDE as u32,
        MATTE_SIDE as u32,
        image::imageops::FilterType::Lanczos3,
    );
    Ok(sized.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect())
}

/// Runs a single, private, local inference in the worker-capable Studio executable. The
/// parent copies the verified model and reduced 320×320 image into a private transient
/// directory, and always removes the job's files after success, timeout or cancellation.
/// The returned bytes are top-row-first grayscale alpha in normalized clip coordinates.
pub fn run(
    executable: &Path,
    model_path: &Path,
    rgba: &[u8],
    width: u32,
    height: u32,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Foreground analysis cancelled".into());
    }
    if timeout.is_zero() || timeout > MAX_RUNTIME {
        return Err("Invalid foreground analysis timeout".into());
    }
    let model = verified_bytes(model_path)?;
    let input = resize_input(rgba, width, height)?;
    let scratch = tempfile::Builder::new()
        .prefix("picasso-foreground-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let dir = scratch.path();
    write_new(&dir.join("model.onnx"), &model)?;
    write_new(&dir.join("picture.rgb"), &input)?;
    if cancel.load(Ordering::Acquire) {
        return Err("Foreground analysis cancelled".into());
    }
    let mut child = Command::new(executable)
        .arg("--segment-worker")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancel.load(Ordering::Acquire) {
                "Foreground analysis cancelled"
            } else {
                "Foreground analysis timed out"
            }
            .into());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    let mut detail = Vec::new();
                    if let Ok(file) = File::open(dir.join("error.txt")) {
                        let _ = file.take(MAX_ERROR_BYTES as u64).read_to_end(&mut detail);
                    }
                    return Err(if detail.is_empty() {
                        format!("Foreground worker failed: {status}")
                    } else {
                        String::from_utf8_lossy(&detail).into_owned()
                    });
                }
                return read_exact_file(&dir.join("matte.raw"), MATTE_BYTES);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.to_string());
            }
        }
    }
}

/// A short exact frame range. Every sample is independently inferred by the existing isolated,
/// digest-pinned worker; no propagation, interpolation or semantic identity is invented.
/// Frames are fetched one at a time so decoded video cannot accumulate in memory.
pub fn run_sequence(
    executable: &Path,
    model_path: &Path,
    count: usize,
    mut frame: impl FnMut(usize) -> Result<(Vec<u8>, u32, u32), String>,
    mut progress: impl FnMut(usize, usize),
    cancel: &AtomicBool,
) -> Result<Vec<Vec<u8>>, String> {
    if !(2..=crate::MAX_SEQUENCE_FRAMES).contains(&count) {
        return Err("Select a range of 2–24 exact frames".into());
    }
    verify_model(model_path)?;
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut mattes = Vec::with_capacity(count);
    for i in 0..count {
        if cancel.load(Ordering::Acquire) {
            return Err("Foreground sequence cancelled".into());
        }
        let (rgba, width, height) = frame(i)?;
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(90));
        if remaining.is_zero() {
            return Err("Foreground sequence timed out".into());
        }
        mattes.push(run(
            executable, model_path, &rgba, width, height, remaining, cancel,
        )?);
        progress(i + 1, count);
    }
    Ok(mattes)
}

fn probabilities_to_matte(pred: &[f32]) -> Result<Vec<u8>, String> {
    if pred.len() != MATTE_BYTES
        || pred
            .iter()
            .any(|v| !v.is_finite() || *v < -0.001 || *v > 1.001)
    {
        return Err("Invalid foreground probability tensor".into());
    }
    // Preserve confidence rather than stretching an almost-empty prediction to full opacity.
    Ok(pred
        .iter()
        .map(|&v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect())
}
/// Exact bilinear NCHW Resize for the audited ONNX U²-NetP graph.
/// The backend otherwise omits resizing when an empty scales tensor and
/// nonempty sizes tensor coexist. Sampling uses ONNX edge clamping.
#[derive(Clone, Debug)]
struct SubjectResize {
    source: [usize; 4],
    target: [usize; 4],
}
impl tract_onnx::tract_core::ops::Op for SubjectResize {
    fn name(&self) -> tract_onnx::tract_core::internal::StaticName {
        "SubjectResize".into()
    }
    fn as_typed(&self) -> Option<&dyn tract_onnx::tract_core::ops::TypedOp> {
        Some(self)
    }
}
impl tract_onnx::tract_core::ops::EvalOp for SubjectResize {
    fn is_stateless(&self) -> bool {
        true
    }
    fn eval(&self, inputs: TVec<TValue>) -> TractResult<TVec<TValue>> {
        use tract_onnx::tract_core::internal::{bail, ensure};
        let source = inputs
            .first()
            .ok_or_else(|| tract_onnx::tract_core::internal::format_err!("Missing Resize image"))?;
        ensure!(
            source.shape() == self.source,
            "Unexpected Resize input dimensions"
        );
        let data = source.as_slice::<f32>()?;
        let [n, channels, ih, iw] = self.source;
        let [_, _, oh, ow] = self.target;
        if ih == 0 || iw == 0 || oh == 0 || ow == 0 {
            bail!("Empty Resize dimensions");
        }
        let coord = |index: usize, input: usize, output: usize| {
            let x = if output == 1 {
                0.0
            } else {
                (index as f32 + 0.5) * input as f32 / output as f32 - 0.5
            };
            let x = x.clamp(0.0, (input - 1) as f32);
            let a = x.floor() as usize;
            (a, (a + 1).min(input - 1), x - a as f32)
        };
        let mut result = Vec::with_capacity(n * channels * oh * ow);
        for plane in 0..n * channels {
            let base = plane * ih * iw;
            for y in 0..oh {
                let (y0, y1, t) = coord(y, ih, oh);
                for x in 0..ow {
                    let (x0, x1, u) = coord(x, iw, ow);
                    let a = data[base + y0 * iw + x0] * (1.0 - u) + data[base + y0 * iw + x1] * u;
                    let b = data[base + y1 * iw + x0] * (1.0 - u) + data[base + y1 * iw + x1] * u;
                    result.push(a * (1.0 - t) + b * t);
                }
            }
        }
        Ok(tvec!(
            Tensor::from_shape(&self.target, &result)?.into_tvalue()
        ))
    }
}
impl tract_onnx::tract_core::ops::TypedOp for SubjectResize {
    fn as_op(&self) -> &dyn tract_onnx::tract_core::ops::Op {
        self
    }
    fn as_op_mut(&mut self) -> &mut dyn tract_onnx::tract_core::ops::Op {
        self
    }
    fn output_facts(&self, inputs: &[&TypedFact]) -> TractResult<TVec<TypedFact>> {
        use tract_onnx::tract_core::internal::ensure;
        ensure!(
            inputs
                .first()
                .is_some_and(|fact| fact.datum_type == f32::datum_type()
                    && fact.shape.as_concrete() == Some(&self.source)),
            "Unexpected Resize input type or dimensions"
        );
        Ok(tvec!(f32::datum_type().fact(self.target)))
    }
}

fn infer(model: &[u8], rgb: &[u8]) -> Result<Vec<u8>, String> {
    if rgb.len() != RGB_BYTES {
        return Err("Invalid foreground picture".into());
    }
    // U²-NetP expects NCHW RGB at 320×320, normalized with its published channel means and deviations.
    let max_value = f32::from(rgb.iter().copied().max().unwrap_or(1)).max(1.0);
    let means = [0.485f32, 0.456, 0.406];
    let deviations = [0.229f32, 0.224, 0.225];
    let mut input = vec![0.0f32; MATTE_BYTES * 3];
    for (i, pixel) in rgb.chunks_exact(3).enumerate() {
        for c in 0..3 {
            input[c * MATTE_BYTES + i] =
                (f32::from(pixel[c]) / max_value - means[c]) / deviations[c];
        }
    }
    // Tract 0.22 has no PyTorch-half-pixel spelling. ONNX specifies identical
    // sampling to half_pixel except for an output axis of length one. Limit
    // the translation to the exact known model, then prove all translated
    // Resize shapes are equivalent before compiling or running any graph.
    let framework = tract_onnx::onnx();
    let mut proto = framework
        .proto_model_for_read(&mut Cursor::new(model))
        .map_err(|e| format!("ONNX parse failed: {e:#}"))?;
    let mut resized = Vec::new();
    let graph = proto.graph.as_mut().ok_or("Missing ONNX graph")?;
    for node in &mut graph.node {
        if node.op_type == "Resize" {
            if !node
                .attribute
                .iter()
                .any(|a| a.name == "mode" && a.s == b"linear")
            {
                return Err("Unsupported foreground Resize interpolation".into());
            }
            for attribute in &mut node.attribute {
                if attribute.name == "coordinate_transformation_mode"
                    && attribute.s == b"pytorch_half_pixel"
                {
                    attribute.s = b"half_pixel".to_vec();
                    resized.push(node.name.clone());
                }
            }
        }
    }
    if resized.len() != 38 {
        return Err("Unexpected foreground model Resize layout".into());
    }
    let mut parsed = framework
        .model_for_proto_model(&proto)
        .map_err(|e| format!("ONNX load failed: {e:#}"))?;
    parsed = parsed
        .with_input_fact(
            0,
            InferenceFact::dt_shape(f32::datum_type(), tvec!(1, 3, MATTE_SIDE, MATTE_SIDE)),
        )
        .map_err(|e| format!("Foreground input shape failed: {e:#}"))?;
    parsed
        .analyse(false)
        .map_err(|e| format!("Foreground shape analysis failed: {e:#}"))?;
    let mut resize_ops = Vec::new();
    for name in resized {
        let node = parsed.node_by_name(&name).map_err(|e| e.to_string())?;
        let inlet = *node.inputs.first().ok_or("Missing Resize input")?;
        let before = parsed
            .outlet_fact(inlet)
            .and_then(|f| f.shape.as_concrete_finite())
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Unknown input Resize shape: {name}"))?;
        let after = parsed
            .outlet_fact(OutletId::new(node.id, 0))
            .and_then(|f| f.shape.as_concrete_finite())
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Unknown output Resize shape: {name}"))?;
        if before.len() != 4
            || after.len() != 4
            || before[..2] != after[..2]
            || before
                .iter()
                .zip(&after)
                .any(|(&i, &o)| i == 0 || o < i || o > MATTE_SIDE.max(before[1]))
        {
            return Err(format!(
                "Unsupported PyTorch Resize dimensions {name}: {before:?} -> {after:?}"
            ));
        }
        resize_ops.push((
            name,
            SubjectResize {
                source: [before[0], before[1], before[2], before[3]],
                target: [after[0], after[1], after[2], after[3]],
            },
        ));
    }
    let mut parsed = parsed
        .into_typed()
        .map_err(|e| format!("Foreground typing failed: {e:#}"))?;
    for (name, op) in resize_ops {
        let node = parsed.node_by_name_mut(&name).map_err(|e| e.to_string())?;
        if node.op.name() != "Resize" {
            return Err(format!("Unexpected typed Resize: {name}"));
        }
        node.op = Box::new(op);
    }
    // The exported model has seven side outputs, its first is the fused foreground probability.
    let first = parsed
        .output_outlets()
        .map_err(|e| e.to_string())?
        .first()
        .copied()
        .ok_or("Missing foreground output")?;
    parsed
        .set_output_outlets(&[first])
        .map_err(|e| e.to_string())?;
    let runner = parsed
        .into_optimized()
        .and_then(|model| model.into_runnable())
        .map_err(|e| format!("Foreground network preparation failed: {e:#}"))?;
    let tensor =
        Tensor::from_shape(&[1, 3, MATTE_SIDE, MATTE_SIDE], &input).map_err(|e| e.to_string())?;
    let outputs = runner
        .run(tvec!(tensor.into_tvalue()))
        .map_err(|e| format!("Foreground inference failed: {e:#}"))?;
    let prediction = outputs.first().ok_or("Missing predicted matte")?;
    if prediction.shape() != [1, 1, MATTE_SIDE, MATTE_SIDE] {
        return Err("Unexpected foreground output shape".into());
    }
    probabilities_to_matte(prediction.as_slice::<f32>().map_err(|e| e.to_string())?)
}

#[cfg(target_os = "linux")]
pub(super) fn bound_process() -> Result<(), String> {
    use nix::sys::resource::{getrlimit, setrlimit, Resource};
    // In addition to the pinned model and image shape, an OS-enforced memory and CPU
    // ceiling prevents unexpected model-runtime allocations taking down the editor.
    for (resource, limit) in [
        (Resource::RLIMIT_AS, 3 * 1024 * 1024 * 1024u64),
        (Resource::RLIMIT_CPU, 120u64),
    ] {
        let (soft, hard) = getrlimit(resource).map_err(|e| e.to_string())?;
        setrlimit(resource, soft.min(hard).min(limit), hard)
            .map_err(|e| format!("Could not limit foreground worker: {e}"))?;
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn bound_process() -> Result<(), String> {
    Ok(())
}

/// Internal worker entry: must run in a fresh native process, before any window or audio setup.
/// It re-verifies the model digest after copying, limits input dimensions, and publishes only a
/// complete matte. The graph is fixed; arbitrary models, external weights and custom operators
/// are not supported.
pub fn worker_entry(dir: &Path) -> Result<(), String> {
    let result = (|| {
        bound_process()?;
        let model = verified_bytes(&dir.join("model.onnx"))?;
        let rgb = read_exact_file(&dir.join("picture.rgb"), RGB_BYTES)?;
        let matte = infer(&model, &rgb)?;
        write_new(&dir.join("matte.raw"), &matte)
    })();
    if let Err(error) = &result {
        let bytes = error.as_bytes();
        let _ = write_new(
            &dir.join("error.txt"),
            &bytes[..bytes.len().min(MAX_ERROR_BYTES)],
        );
    }
    result
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_size_hash_and_probability_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.onnx");
        std::fs::write(&path, vec![0; MODEL_SIZE as usize]).unwrap();
        assert!(verify_model(&path).unwrap_err().contains("checksum"));
        assert!(resize_input(&[], 4096, 4096).is_err());
        assert!(probabilities_to_matte(&[f32::NAN]).is_err());
        let mut pred = vec![0.015; MATTE_BYTES];
        pred[0] = 0.5;
        let matte = probabilities_to_matte(&pred).unwrap();
        assert_eq!(matte[0], 128);
        assert!(matte[1] < 5);
    }
    #[test]
    fn subject_resize_clamps_edges_and_preserves_channel_planes() {
        use tract_onnx::tract_core::ops::EvalOp;
        let op = SubjectResize {
            source: [1, 2, 2, 2],
            target: [1, 2, 4, 4],
        };
        let input = Tensor::from_shape(
            &op.source,
            &[0.0f32, 4.0, 8.0, 12.0, 20.0, 24.0, 28.0, 32.0],
        )
        .unwrap();
        let output = op.eval(tvec!(input.into_tvalue())).unwrap();
        let expected = [
            0.0, 1.0, 3.0, 4.0, 2.0, 3.0, 5.0, 6.0, 6.0, 7.0, 9.0, 10.0, 8.0, 9.0, 11.0, 12.0,
        ];
        let pixels = output[0].as_slice::<f32>().unwrap();
        assert_eq!(&pixels[..16], &expected);
        assert!(pixels[16..]
            .iter()
            .zip(expected)
            .all(|(&actual, e)| actual == e + 20.0));
    }
    #[test]
    fn resize_preserves_rgb_channel_order_and_fixed_size() {
        let input = [206, 101, 32, 255, 206, 101, 32, 0];
        let resized = resize_input(&input, 2, 1).unwrap();
        assert_eq!(resized.len(), RGB_BYTES);
        // Alpha is intentionally not an input channel; the saved matte is multiplied with source alpha.
        assert_eq!(&resized[..3], &[206, 101, 32]);
    }
    #[test]
    #[ignore = "requires explicit verified U2NetP model via PICASSO_SEGMENT_TEST_MODEL"]
    fn real_model_infers_nonconstant_foreground_on_synthetic_picture() {
        let path = std::env::var("PICASSO_SEGMENT_TEST_MODEL").expect("explicit model path");
        let model = verified_bytes(Path::new(&path)).unwrap();
        let rgb: Vec<u8> = (0..MATTE_BYTES)
            .flat_map(|i| {
                let x = (i % MATTE_SIDE) as f32 - 160.0;
                let y = (i / MATTE_SIDE) as f32 - 155.0;
                let ellipse = x * x / 65.0f32.powi(2) + y * y / 100.0f32.powi(2);
                if ellipse < 1.0 {
                    let light = (195.0 + 38.0 * (-x / 65.0)).clamp(0.0, 255.0) as u8;
                    [light, 62, 38]
                } else {
                    let b = 24 + ((i % MATTE_SIDE) / 22 % 2 * 4) as u8;
                    [b, b + 6, b + 10]
                }
            })
            .collect();
        let start = Instant::now();
        let matte = infer(&model, &rgb).unwrap();
        assert_eq!(matte.len(), MATTE_BYTES);
        let center = (120..200)
            .flat_map(|y| (130..190).map(move |x| y * MATTE_SIDE + x))
            .map(|i| matte[i] as u64)
            .sum::<u64>()
            / (80 * 60);
        let outer = (0..40)
            .flat_map(|y| (0..40).map(move |x| y * MATTE_SIDE + x))
            .map(|i| matte[i] as u64)
            .sum::<u64>()
            / 1600;
        println!(
            "real U2NetP model center {center}, border {outer}, elapsed {:?}",
            start.elapsed()
        );
        assert!(
            center > outer + 40,
            "real foreground prediction did not distinguish subject and background"
        );
    }
    #[test]
    fn cancellation_prevents_worker_creation() {
        let cancel = AtomicBool::new(true);
        assert!(run(
            Path::new("/no-worker"),
            Path::new("/no-model"),
            &[],
            0,
            0,
            Duration::from_secs(1),
            &cancel
        )
        .unwrap_err()
        .contains("cancelled"));
    }
}
