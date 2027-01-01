//! Optional offline Depth Anything V2 Small, pinned official Apache-2.0 HF conversion.
//! No Python code from the model, pickle, downloads or model files in Studio packages.
//! The operator selects an installed trusted Python environment and exact local files.
//! Only private reduced RGB and the three digest-verified model files enter the fixed worker.
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const DEPTH_SIDE: usize = 320;
pub const DEPTH_SAMPLES: usize = DEPTH_SIDE * DEPTH_SIDE;
pub const DEPTH_MODEL_NAME: &str = "Depth Anything V2 Small (relative inverse depth)";
pub const DEPTH_MODEL_REPOSITORY: &str = "depth-anything/Depth-Anything-V2-Small-hf";
pub const DEPTH_MODEL_REVISION: &str = "5426e4f0f36572d16453bbda7a8389317b1bef99";
const FILES: [(&str, u64, &str); 3] = [
    (
        "config.json",
        950,
        "c56698d3643dde1f83ea2212759e6b31a22b8f827246a36dd007ee8a22b3ff75",
    ),
    (
        "preprocessor_config.json",
        775,
        "d41175c0d889477ca8fc67191e540faef14baf6275157b3fdecf78469e6bbf84",
    ),
    (
        "model.safetensors",
        99_173_660,
        "3152477ce0d8d6978d76b995120de97cb5b928701fd0f817769f59e249a16b70",
    ),
];

fn verified_files(dir: &Path, copy_to: Option<&Path>) -> Result<(), String> {
    for (name, size, hash) in FILES {
        let path = dir.join(name);
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|_| format!("Missing official depth model file: {name}"))?;
        if !meta.file_type().is_file() || meta.len() != size {
            return Err(format!(
                "Incorrect size or nonregular depth model file: {name}"
            ));
        }
        let mut input = File::open(&path).map_err(|e| e.to_string())?.take(size + 1);
        let mut output = if let Some(target) = copy_to {
            Some(
                OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(target.join(name))
                    .map_err(|e| e.to_string())?,
            )
        } else {
            None
        };
        let mut sha = Sha256::new();
        let mut actual = 0u64;
        let mut buf = [0u8; 65536];
        loop {
            let n = input.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            actual += n as u64;
            sha.update(&buf[..n]);
            if let Some(f) = output.as_mut() {
                f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            }
        }
        if actual != size || format!("{:x}", sha.finalize()) != hash {
            return Err(format!("Unsupported depth model checksum: {name}"));
        }
    }
    Ok(())
}
pub fn verify_depth_model(dir: &Path) -> Result<(), String> {
    verified_files(dir, None)
}

const WORKER: &str = r#"
import os, sys
from pathlib import Path
os.environ['HF_HUB_OFFLINE']='1'
os.environ['TRANSFORMERS_OFFLINE']='1'
os.environ['CUDA_VISIBLE_DEVICES']=''
os.environ['TOKENIZERS_PARALLELISM']='false'
root=Path(sys.argv[1])
try:
    if sys.platform.startswith('linux'):
        import resource
        for kind,bound in [(resource.RLIMIT_AS,12*1024**3),(resource.RLIMIT_CPU,100),(resource.RLIMIT_FSIZE,16*1024**2)]:
            soft,hard=resource.getrlimit(kind)
            ceiling=min(bound,hard) if hard!=resource.RLIM_INFINITY else bound
            if soft!=resource.RLIM_INFINITY: ceiling=min(ceiling,soft)
            resource.setrlimit(kind,(ceiling,hard))
    import numpy as np
    import torch
    from PIL import Image
    from transformers import AutoImageProcessor, AutoModelForDepthEstimation
    torch.set_num_threads(4)
    torch.set_num_interop_threads(1)
    w,h=int(sys.argv[2]),int(sys.argv[3])
    if not (1<=w<=1024 and 1<=h<=1024 and max(w,h)<=8*min(w,h)):
        raise ValueError('unsupported depth picture dimensions')
    raw=(root/'picture.rgb').read_bytes()
    if len(raw)!=w*h*3: raise ValueError('invalid depth picture')
    image=Image.frombytes('RGB',(w,h),raw)
    modeldir=root/'model'
    processor=AutoImageProcessor.from_pretrained(modeldir,local_files_only=True,trust_remote_code=False,use_fast=False)
    model=AutoModelForDepthEstimation.from_pretrained(modeldir,local_files_only=True,trust_remote_code=False,use_safetensors=True).to(device='cpu').eval()
    # Original aspect ratio to the nearest model patch multiple, long side <=518.
    # This avoids huge input tensors on ultrawide footage and stretched shapes.
    tw=max(14,round(w/max(w,h)*518/14)*14)
    th=max(14,round(h/max(w,h)*518/14)*14)
    inputs=processor(images=image,size={'height':th,'width':tw},keep_aspect_ratio=False,ensure_multiple_of=14,return_tensors='pt')
    if tuple(inputs['pixel_values'].shape)!=(1,3,th,tw): raise ValueError('unexpected model input size')
    with torch.inference_mode():
        pred=model(**inputs).predicted_depth
    if pred.ndim!=3 or pred.shape[0]!=1 or not torch.isfinite(pred).all():
        raise ValueError('invalid predicted relative depth')
    a=torch.nn.functional.interpolate(pred[:,None].float(),size=(320,320),mode='bilinear',align_corners=False)[0,0].cpu().numpy()
    if a.shape!=(320,320) or not np.isfinite(a).all(): raise ValueError('invalid depth output')
    lo,hi=np.percentile(a,[2.,98.])
    if hi-lo<max(1e-6,abs(float(hi))*1e-6): raise ValueError('depth prediction is flat')
    depth=np.clip((a-lo)/(hi-lo),0.,1.)
    # Relative inverse depth: near white, far black. Persist 16-bit values, not metres.
    payload=np.rint(depth*65535.).astype('<u2').tobytes()
    with (root/'depth.raw').open('xb') as f: f.write(payload)
except Exception as error:
    try:
        with (root/'error.txt').open('x') as f: f.write(str(error)[:4096])
    except OSError: pass
    sys.exit(1)
"#;

/// User-selected interpreter, no model installation or network requests by the application.
/// Input is reduced before entering the private worker. Exact 16-bit normalized inverse depth.
pub fn run_depth(
    python: &Path,
    model_dir: &Path,
    rgba: &[u8],
    w: u32,
    h: u32,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u16>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Depth analysis cancelled".into());
    }
    if w == 0
        || h == 0
        || w > 4096
        || h > 4096
        || w.max(h) > h.min(w).saturating_mul(8)
        || usize::try_from(u64::from(w) * u64::from(h) * 4).ok() != Some(rgba.len())
        || rgba.len() > 32 * 1024 * 1024
    {
        return Err("Invalid or oversized depth input".into());
    }
    if timeout.is_zero() || timeout > Duration::from_secs(120) {
        return Err("Invalid depth timeout".into());
    }
    let scratch = tempfile::Builder::new()
        .prefix("picasso-depth-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let dir = scratch.path();
    let model = dir.join("model");
    std::fs::create_dir(&model).map_err(|e| e.to_string())?;
    verified_files(model_dir, Some(&model))?;
    let image = image::RgbaImage::from_raw(w, h, rgba.to_vec()).ok_or("Invalid depth RGBA")?;
    let max = w.max(h);
    let tw = ((u64::from(w) * 640) / u64::from(max)).max(1) as u32;
    let th = ((u64::from(h) * 640) / u64::from(max)).max(1) as u32;
    let image = image::imageops::resize(&image, tw, th, image::imageops::FilterType::Lanczos3);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join("picture.rgb"))
        .map_err(|e| e.to_string())?;
    let rgb: Vec<u8> = image.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
    file.write_all(&rgb).map_err(|e| e.to_string())?;
    drop(file);
    if cancel.load(Ordering::Acquire) {
        return Err("Depth analysis cancelled".into());
    }
    let mut child = Command::new(python)
        .args(["-I", "-c", WORKER])
        .arg(dir)
        .arg(tw.to_string())
        .arg(th.to_string())
        .env("HF_HUB_OFFLINE", "1")
        .env("TRANSFORMERS_OFFLINE", "1")
        .env("CUDA_VISIBLE_DEVICES", "")
        .env("HF_HOME", dir.join("hf"))
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env_remove("HF_TOKEN")
        .env_remove("HUGGING_FACE_HUB_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Cannot start selected Python: {e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancel.load(Ordering::Acquire) {
                "Depth analysis cancelled"
            } else {
                "Depth analysis timed out"
            }
            .into());
        }
        match child.try_wait() {
            Ok(Some(s)) if s.success() => {
                let path = dir.join("depth.raw");
                let meta = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
                if !meta.file_type().is_file() || meta.len() != (DEPTH_SAMPLES * 2) as u64 {
                    return Err("Incomplete depth map".into());
                }
                let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                if bytes.len() != DEPTH_SAMPLES * 2 {
                    return Err("Invalid depth output length".into());
                }
                return Ok(bytes
                    .chunks_exact(2)
                    .map(|p| u16::from_le_bytes([p[0], p[1]]))
                    .collect());
            }
            Ok(Some(s)) => {
                let mut detail = Vec::new();
                if let Ok(f) = File::open(dir.join("error.txt")) {
                    let _ = f.take(4096).read_to_end(&mut detail);
                }
                return Err(if detail.is_empty() {
                    format!("Local depth worker failed ({s}); check selected Python with Torch, Pillow, NumPy and Transformers")
                } else {
                    String::from_utf8_lossy(&detail).into_owned()
                });
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_missing_or_invalid_explicit_model_without_inference() {
        let folder = tempfile::tempdir().unwrap();
        assert!(verify_depth_model(folder.path()).is_err());
        let cancelled = AtomicBool::new(true);
        assert!(run_depth(
            Path::new("not-running"),
            folder.path(),
            &[],
            1,
            1,
            Duration::from_secs(5),
            &cancelled
        )
        .unwrap_err()
        .contains("cancelled"));
    }
}
