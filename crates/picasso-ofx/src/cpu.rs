//! Single-frame, CPU-only Filter hosting. The editor does not use this API yet.
use std::{collections::BTreeMap, ffi::OsString, io::Read, path::Path, time::Duration};

pub const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
const MAX_REQUEST_BYTES: u64 = 16 * 1024;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameRequest {
    pub plugin_index: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_identifier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_version: Option<[u32; 2]>,
    pub width: u32,
    pub height: u32,
    /// OFX frame time, not seconds. Only this input frame is available.
    pub time: f64,
    pub frame_rate: f64,
    pub parameters: BTreeMap<String, f64>,
}
impl FrameRequest {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            plugin_index: 0,
            expected_identifier: None,
            expected_version: None,
            width,
            height,
            time: 0.0,
            frame_rate: 24.0,
            parameters: BTreeMap::new(),
        }
    }
    pub fn byte_len(&self) -> Result<usize, String> {
        if self.width == 0 || self.height == 0 || self.width > 8192 || self.height > 8192 {
            return Err("Frame dimensions must be between 1 and 8192".into());
        }
        let bytes = u64::from(self.width) * u64::from(self.height) * 4;
        if bytes > MAX_FRAME_BYTES as u64 {
            return Err("Frame exceeds the 64 MiB limit".into());
        }
        if self.plugin_index >= 1024
            || !self.time.is_finite()
            || !self.frame_rate.is_finite()
            || self.frame_rate <= 0.0
            || self.frame_rate > 1_000_000.0
        {
            return Err("Invalid plugin index, frame time or frame rate".into());
        }
        if self.parameters.len() > 32
            || self.parameters.iter().any(|(name, value)| {
                name.is_empty() || name.len() > 255 || name.contains('\0') || !value.is_finite()
            })
        {
            return Err("Invalid parameter name, count or value".into());
        }
        Ok(bytes as usize)
    }
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ParameterKind {
    Double,
    Integer,
    Boolean,
    Choice,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Parameter {
    pub name: String,
    pub label: String,
    pub kind: ParameterKind,
    pub default: f64,
    pub minimum: f64,
    pub maximum: f64,
    pub choices: Vec<String>,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EffectDescription {
    pub plugin: crate::Plugin,
    pub label: String,
    pub parameters: Vec<Parameter>,
}
#[derive(Debug)]
pub struct RenderedFrame {
    pub effect: EffectDescription,
    /// Packed RGBA8, straight alpha, square pixels, bottom row first.
    pub rgba: Vec<u8>,
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Job {
    pub request: FrameRequest,
    pub render: bool,
}

pub(crate) fn bounded_file(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("Worker input exceeds limit".into());
    }
    Ok(bytes)
}

pub fn read_frame_request(path: &Path) -> Result<FrameRequest, String> {
    let request: FrameRequest = serde_json::from_slice(&bounded_file(path, MAX_REQUEST_BYTES)?)
        .map_err(|e| e.to_string())?;
    request.byte_len()?;
    Ok(request)
}

fn execute(
    executable: &Path,
    binary: &Path,
    job: Job,
    input: Option<&[u8]>,
    timeout: Duration,
) -> Result<RenderedFrame, String> {
    let expected = job.request.byte_len()?;
    if input.is_some_and(|bytes| bytes.len() != expected) {
        return Err("Input RGBA byte count does not match dimensions".into());
    }
    let binary = binary.canonicalize().map_err(|e| e.to_string())?;
    let scratch = crate::process::scratch_directory().map_err(|e| e.to_string())?;
    let directory = scratch.path();
    let request = serde_json::to_vec(&job).map_err(|e| e.to_string())?;
    if request.len() as u64 > MAX_REQUEST_BYTES {
        return Err("Worker request exceeds limit".into());
    }
    std::fs::write(directory.join("request.json"), request).map_err(|e| e.to_string())?;
    if let Some(input) = input {
        std::fs::write(directory.join("input.rgba"), input).map_err(|e| e.to_string())?;
    }
    let args = [
        OsString::from("--ofx-cpu-worker"),
        binary.into_os_string(),
        directory.as_os_str().to_owned(),
    ];
    crate::process::run_worker(executable, &args, timeout, || {
        let effect = crate::process::read_response(&directory.join("response.json"))?;
        let rgba = if job.render {
            let pixels = bounded_file(&directory.join("output.rgba"), expected as u64)?;
            if pixels.len() != expected {
                return Err("Worker returned an incomplete RGBA frame".into());
            }
            pixels
        } else {
            Vec::new()
        };
        Ok(RenderedFrame { effect, rgba })
    })
}

pub fn describe(
    executable: &Path,
    binary: &Path,
    plugin_index: usize,
    timeout: Duration,
) -> Result<EffectDescription, String> {
    let mut request = FrameRequest::new(1, 1);
    request.plugin_index = plugin_index;
    execute(
        executable,
        binary,
        Job {
            request,
            render: false,
        },
        None,
        timeout,
    )
    .map(|result| result.effect)
}
pub fn render(
    executable: &Path,
    binary: &Path,
    request: FrameRequest,
    rgba: &[u8],
    timeout: Duration,
) -> Result<RenderedFrame, String> {
    execute(
        executable,
        binary,
        Job {
            request,
            render: true,
        },
        Some(rgba),
        timeout,
    )
}

/// The executable must dispatch this only in a fresh native subprocess.
#[cfg(not(target_arch = "wasm32"))]
pub fn cpu_worker_entry(binary: &Path, directory: &Path) -> Result<(), String> {
    let result: Result<EffectDescription, String> = (|| {
        let job: Job = serde_json::from_slice(&bounded_file(
            &directory.join("request.json"),
            MAX_REQUEST_BYTES,
        )?)
        .map_err(|e| e.to_string())?;
        let expected = job.request.byte_len()?;
        let input = if job.render {
            let input = bounded_file(&directory.join("input.rgba"), expected as u64)?;
            if input.len() != expected {
                return Err("Input RGBA byte count does not match dimensions".into());
            }
            Some(input)
        } else {
            None
        };
        let result = crate::worker::cpu::run(binary, &job.request, input.as_deref())?;
        if job.render {
            std::fs::write(directory.join("output.rgba"), result.rgba)
                .map_err(|e| e.to_string())?;
        }
        Ok(result.effect)
    })();
    let bytes = serde_json::to_vec(&result).map_err(|e| e.to_string())?;
    std::fs::write(directory.join("response.json"), bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_before_spawning_or_allocating() {
        let mut r = FrameRequest::new(1, 1);
        assert_eq!(r.byte_len(), Ok(4));
        r.width = 0;
        assert!(r.byte_len().is_err());
        r.width = 8192;
        r.height = 8192;
        assert!(r.byte_len().is_err());
        r.width = 1;
        r.height = 1;
        r.time = f64::NAN;
        assert!(r.byte_len().is_err());
        r.time = 0.0;
        r.parameters.insert("mix".into(), f64::INFINITY);
        assert!(r.byte_len().is_err());
    }
}

#[cfg(target_arch = "wasm32")]
pub fn cpu_worker_entry(_binary: &Path, _directory: &Path) -> Result<(), String> {
    Err("CPU OpenFX requires a native process".into())
}
