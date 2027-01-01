//! Single-frame CPU hosting for Filter and restricted General effects.
use std::{collections::BTreeMap, ffi::OsString, path::Path, time::Duration};
use crate::BinaryStamp;

pub const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
const MAX_REQUEST_BYTES: u64 = 16 * 1024;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameRequest {
    pub plugin_index: usize,
    /// None negotiates Filter first, then General. A trusted host pins the inspected context.
    #[serde(default)]
    pub context: Option<EffectContext>,
    /// Negotiated native pixel format; independent of the RGBA8 caller boundary.
    #[serde(default)]
    pub pixel_depth: Option<PixelDepth>,
    pub width: u32,
    pub height: u32,
    /// OFX frame time, not seconds.
    pub time: f64,
    pub frame_rate: f64,
    /// Real available clip extent when rendering a bounded temporal filter.
    #[serde(default)]
    pub source_range: Option<[f64; 2]>,
    /// Neighboring Source frames provided in separate bounded files.
    #[serde(default)]
    pub neighbor_offsets: Vec<i8>,
    /// Exact named auxiliary input for the supplied still picture.
    #[serde(default)]
    pub auxiliary_name: Option<String>,
    pub parameters: BTreeMap<String, f64>,
}
impl FrameRequest {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            plugin_index: 0,
            context: None,
            pixel_depth: None,
            width,
            height,
            time: 0.0,
            frame_rate: 24.0,
            source_range: None,
            neighbor_offsets: Vec::new(),
            auxiliary_name: None,
            parameters: BTreeMap::new(),
        }
    }
    pub fn byte_len(&self) -> Result<usize, String> {
        if self.width == 0 || self.height == 0 || self.width > 8192 || self.height > 8192 {
            return Err("Frame dimensions must be between 1 and 8192".into());
        }
        let bytes = u64::from(self.width) * u64::from(self.height) * 4;
        if bytes.saturating_mul(self.pixel_depth.map_or(1, PixelDepth::bytes_per_channel))
            > MAX_FRAME_BYTES as u64
        {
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
        let mut offsets = self.neighbor_offsets.clone();
        offsets.sort_unstable();
        offsets.dedup();
        if offsets.len() != self.neighbor_offsets.len()
            || offsets.iter().any(|offset| !matches!(offset, -1 | 1))
            || self.source_range.is_none() && !offsets.is_empty()
            || self.source_range.is_some_and(|[first, last]| {
                !first.is_finite()
                    || !last.is_finite()
                    || first > self.time
                    || last < self.time
                    || offsets.iter().any(|offset| {
                        self.time + f64::from(*offset) < first
                            || self.time + f64::from(*offset) > last
                    })
            })
        {
            return Err("Invalid OpenFX temporal source range or neighbor offsets".into());
        }
        if self.auxiliary_name.as_ref().is_some_and(|name| {
            name.is_empty()
                || name.len() > 63
                || name == "Source"
                || name == "Output"
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
        }) {
            return Err("Invalid OpenFX auxiliary input name".into());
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
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EffectContext {
    #[default]
    Filter,
    General,
}
impl EffectContext {
    pub fn label(self) -> &'static str {
        match self {
            Self::Filter => "Filter",
            Self::General => "General",
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn native_code(self) -> i32 {
        match self {
            Self::Filter => 1,
            Self::General => 2,
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PixelDepth {
    #[default]
    Byte,
    Short,
    Float,
}
impl PixelDepth {
    pub fn label(self) -> &'static str {
        match self {
            Self::Byte => "8-bit byte",
            Self::Short => "16-bit integer",
            Self::Float => "32-bit float",
        }
    }
    fn bytes_per_channel(self) -> u64 {
        match self {
            Self::Byte => 1,
            Self::Short => 2,
            Self::Float => 4,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn native_code(self) -> i32 {
        match self {
            Self::Byte => 1,
            Self::Short => 2,
            Self::Float => 3,
        }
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
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AuxiliaryInput {
    pub name: String,
    pub optional: bool,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EffectDescription {
    pub plugin: crate::Plugin,
    #[serde(default)]
    pub context: EffectContext,
    #[serde(default)]
    pub pixel_depth: PixelDepth,
    #[serde(default)]
    pub temporal_access: bool,
    #[serde(default)]
    pub auxiliary_input: Option<AuxiliaryInput>,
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

#[derive(serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PinnedJob { job:Job, stamp:BinaryStamp }
use crate::process::bounded_file;

pub fn read_frame_request(path: &Path) -> Result<FrameRequest, String> {
    let request: FrameRequest = serde_json::from_slice(&bounded_file(path, MAX_REQUEST_BYTES)?)
        .map_err(|e| e.to_string())?;
    request.byte_len()?;
    Ok(request)
}

fn validate_job(job:&Job,input:Option<&[u8]>,neighbors:&[(i8,&[u8])],auxiliary:Option<&[u8]>)->Result<usize,String>{
    let expected = job.request.byte_len()?;
    if input.is_some_and(|bytes| bytes.len() != expected) {
        return Err("Input RGBA byte count does not match dimensions".into());
    }
    if neighbors.len() != job.request.neighbor_offsets.len()
        || neighbors
            .iter()
            .zip(&job.request.neighbor_offsets)
            .any(|((offset, bytes), requested)| offset != requested || bytes.len() != expected)
    {
        return Err("Temporal Source frame data does not match request".into());
    }
    if auxiliary.is_some() != job.request.auxiliary_name.is_some()
        || auxiliary.is_some_and(|bytes| bytes.len() != expected)
    {
        return Err("Auxiliary image does not match OpenFX request".into());
    }
    Ok(expected)
}

fn execute(
    executable: &Path,
    binary: &Path,
    job: Job,
    input: Option<&[u8]>,
    neighbors: &[(i8, &[u8])],
    auxiliary: Option<&[u8]>,
    timeout: Duration,
) -> Result<RenderedFrame, String> {
    validate_job(&job,input,neighbors,auxiliary)?;
    let binary=binary.canonicalize().map_err(|e|e.to_string())?;
    let stamp=BinaryStamp::read(&binary)?;
    execute_pinned(executable,&binary,&stamp,job,input,neighbors,auxiliary,timeout)
}
#[allow(clippy::too_many_arguments)]
fn execute_pinned(executable:&Path,binary:&Path,stamp:&BinaryStamp,job:Job,input:Option<&[u8]>,neighbors:&[(i8,&[u8])],auxiliary:Option<&[u8]>,timeout:Duration)->Result<RenderedFrame,String>{
    let expected=validate_job(&job,input,neighbors,auxiliary)?;
    stamp.verify(binary)?;
    let scratch = crate::process::scratch_directory().map_err(|e| e.to_string())?;
    let directory = scratch.path();
    let render=job.render;
    let request = serde_json::to_vec(&PinnedJob{job,stamp:stamp.clone()}).map_err(|e| e.to_string())?;
    if request.len() as u64 > MAX_REQUEST_BYTES {
        return Err("Worker request exceeds limit".into());
    }
    std::fs::write(directory.join("request.json"), request).map_err(|e| e.to_string())?;
    if let Some(input) = input {
        std::fs::write(directory.join("input.rgba"), input).map_err(|e| e.to_string())?;
    }
    for (offset, pixels) in neighbors {
        std::fs::write(directory.join(neighbor_name(*offset)), pixels)
            .map_err(|e| e.to_string())?;
    }
    if let Some(pixels) = auxiliary {
        std::fs::write(directory.join("auxiliary.rgba"), pixels).map_err(|e| e.to_string())?;
    }
    let args = [
        OsString::from("--ofx-cpu-worker"),
        binary.as_os_str().to_owned(),
        directory.as_os_str().to_owned(),
    ];
    crate::process::run_worker(executable, &args, timeout, || {
        stamp.verify(binary)?;
        let effect = crate::process::read_response(&directory.join("response.json"))?;
        let rgba = if render {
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
        &[],
        None,
        timeout,
    )
    .map(|result| result.effect)
}
/// Reuse one explicitly approved binary fingerprint across descriptor workers.
pub fn describe_pinned(executable:&Path,binary:&Path,stamp:&BinaryStamp,plugin_index:usize,timeout:Duration)->Result<EffectDescription,String>{
    let mut request=FrameRequest::new(1,1);request.plugin_index=plugin_index;
    execute_pinned(executable,binary,stamp,Job{request,render:false},None,&[],None,timeout).map(|result|result.effect)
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
        &[],
        None,
        timeout,
    )
}

fn neighbor_name(offset: i8) -> &'static str {
    if offset == -1 {
        "previous.rgba"
    } else {
        "next.rgba"
    }
}
/// Render real neighboring Source frames (one in each direction maximum).
pub fn render_temporal(
    executable: &Path,
    binary: &Path,
    request: FrameRequest,
    rgba: &[u8],
    neighbors: &[(i8, &[u8])],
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
        neighbors,
        None,
        timeout,
    )
}

/// Render with an explicitly named real still-image input and bounded Source neighbors.
#[allow(clippy::too_many_arguments)]
pub fn render_inputs(
    executable: &Path,
    binary: &Path,
    request: FrameRequest,
    rgba: &[u8],
    neighbors: &[(i8, &[u8])],
    auxiliary: Option<&[u8]>,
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
        neighbors,
        auxiliary,
        timeout,
    )
}

/// Render only against the fingerprint obtained from explicit user approval.
#[allow(clippy::too_many_arguments)]
pub fn render_inputs_pinned(executable:&Path,binary:&Path,stamp:&BinaryStamp,request:FrameRequest,rgba:&[u8],neighbors:&[(i8,&[u8])],auxiliary:Option<&[u8]>,timeout:Duration)->Result<RenderedFrame,String>{
    execute_pinned(executable,binary,stamp,Job{request,render:true},Some(rgba),neighbors,auxiliary,timeout)
}
/// The executable must dispatch this only in a fresh native subprocess.
#[cfg(not(target_arch = "wasm32"))]
pub fn cpu_worker_entry(binary: &Path, directory: &Path) -> Result<(), String> {
    let result: Result<EffectDescription, String> = (|| {
        let PinnedJob{job,stamp}:PinnedJob = serde_json::from_slice(&bounded_file(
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
        let mut previous = None;
        let mut next = None;
        for &offset in &job.request.neighbor_offsets {
            let pixels = bounded_file(&directory.join(neighbor_name(offset)), expected as u64)?;
            if pixels.len() != expected {
                return Err("Incomplete temporal Source frame".into());
            }
            if offset == -1 {
                previous = Some(pixels);
            } else {
                next = Some(pixels);
            }
        }
        let auxiliary = if job.request.auxiliary_name.is_some() {
            let pixels = bounded_file(&directory.join("auxiliary.rgba"), expected as u64)?;
            if pixels.len() != expected {
                return Err("Incomplete OpenFX auxiliary frame".into());
            }
            Some(pixels)
        } else {
            None
        };
        stamp.verify(binary)?;
        let result = crate::worker::cpu::run(
            binary,
            &job.request,
            input.as_deref(),
            previous.as_deref(),
            next.as_deref(),
            auxiliary.as_deref(),
        )?;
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
