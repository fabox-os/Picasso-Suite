//! Optional Linux-only video probe/frame preview. Decoder runs in an empty mount and network
//! namespace containing only the selected source file, fixed system executables and libraries.
//! Never fall back to an unconfined decoder if bubblewrap or resource limits are unavailable.
use serde_json::Value;
use std::path::Path;

type Result<T> = std::result::Result<T, String>;

#[derive(Debug)]
pub struct CfrPictureSet {
    pub source_width: u32,
    pub source_height: u32,
    pub width: u32,
    pub height: u32,
    pub frame_count: usize,
    pub rgba: Vec<u8>,
}
#[derive(Debug, Clone, Copy)]
pub struct CfrProbe {
    pub width: u32,
    pub height: u32,
    pub frames: usize,
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::{
        io::Read,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    const BWRAP: &str = "/usr/bin/bwrap";
    const PROBE: &str = "/usr/bin/ffprobe";
    const FFMPEG: &str = "/usr/bin/ffmpeg";
    const LIMIT: &str = "/usr/bin/prlimit";
    const INPUT: &str = "/input.mov";
    const INPUT_FLAGS: &[&str] = &[
        "-max_alloc",
        "67108864",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "mov",
        "-enable_drefs",
        "0",
        "-use_absolute_path",
        "0",
        "-probesize",
        "8388608",
        "-analyzeduration",
        "5000000",
    ];

    pub fn available() -> bool {
        [BWRAP, PROBE, FFMPEG, LIMIT]
            .iter()
            .all(|p| Path::new(p).is_file())
    }

    fn execute(input: &Path, program: &str, arguments: &[&str], max: u64) -> Result<Vec<u8>> {
        execute_inner(input, program, arguments, max, None)
    }
    fn execute_inner(
        input: &Path,
        program: &str,
        arguments: &[&str],
        max: u64,
        mux: Option<(&Path, &Path)>,
    ) -> Result<Vec<u8>> {
        if !available() {
            return Err("Install system bubblewrap, ffprobe, ffmpeg and prlimit to use isolated video tools".into());
        }
        // All programs/arguments are fixed by these tools. No user-controlled command, environment,
        // protocol, demuxer or mounted directory. The sole user path was checked by Workspace::path.
        let mut command = Command::new(BWRAP);
        command.args([
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
        ]);
        for lib in ["/usr/lib", "/usr/lib64", "/lib", "/lib64"] {
            if Path::new(lib).is_dir() {
                command.args(["--ro-bind", lib, lib]);
            }
        }
        for binary in [PROBE, FFMPEG, LIMIT] {
            command.args(["--ro-bind", binary, binary]);
        }
        command
            .args([
                "--dev",
                "/dev",
                "--proc",
                "/proc",
                "--tmpfs",
                "/tmp",
                "--ro-bind",
            ])
            .arg(input)
            .arg(INPUT);
        if let Some((audio, output)) = mux {
            // Exactly two verified job inputs and one pre-created private output file. No
            // writable directory or arbitrary user-controlled command reaches the sandbox.
            command
                .arg("--ro-bind")
                .arg(audio)
                .arg("/audio.wav")
                .arg("--bind")
                .arg(output)
                .arg("/output.mp4");
        }
        command
            .args([
                "--clearenv",
                "--setenv",
                "HOME",
                "/tmp",
                "--setenv",
                "PATH",
                "/usr/bin",
                LIMIT,
                "--as=1610612736",
                "--cpu=15",
                "--fsize=67108864",
                "--",
                program,
            ])
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|e| format!("Cannot start isolated decoder: {e}"))?;
        let Some(output) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cannot open isolated decoder output".into());
        };
        let reader = std::thread::spawn(move || {
            let mut data = Vec::new();
            output.take(max + 1).read_to_end(&mut data).map(|_| data)
        });
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if start.elapsed() < Duration::from_secs(20) => {
                    std::thread::sleep(Duration::from_millis(25))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err("Isolated decoder timed out or failed");
                }
            }
        };
        let data = reader
            .join()
            .map_err(|_| "Decoder output failed")?
            .map_err(|e| e.to_string())?;
        if !status?.success() {
            return Err("Isolated decoding failed or bubblewrap was refused; no unsandboxed fallback was used".into());
        }
        if (data.is_empty() && mux.is_none()) || data.len() as u64 > max {
            return Err("Decoder output was empty or exceeds its bound".into());
        }
        Ok(data)
    }

    pub fn inspect(input: &Path) -> Result<Value> {
        let mut arguments = vec!["-v", "error"];
        arguments.extend(INPUT_FLAGS);
        arguments.extend(["-show_entries","format=duration,size:stream=index,codec_type,codec_name,width,height,avg_frame_rate,duration,sample_rate,channels,start_time,time_base,duration_ts","-of","json","-i",INPUT]);
        let result = execute(input, PROBE, &arguments, 128 * 1024)?;
        serde_json::from_slice(&result).map_err(|e| format!("Invalid decoder metadata: {e}"))
    }

    /// Mux the already verified generated H264 and canonical PCM24 stereo WAV; the only
    /// writable file is a newly created private job output. AAC uses the actual native mix.
    pub fn mux_pcm(video: &Path, audio: &Path, output: &Path) -> Result<()> {
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(output)
            .map_err(|e| e.to_string())?;
        let mut args = vec!["-v", "error", "-nostdin", "-threads", "2"];
        args.extend(INPUT_FLAGS);
        args.extend([
            "-i",
            INPUT,
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "wav",
            "-i",
            "/audio.wav",
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-sn",
            "-dn",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
            "-y",
            "/output.mp4",
        ]);
        execute_inner(video, FFMPEG, &args, 4096, Some((audio, output)))?;
        let bytes = output.metadata().map_err(|e| e.to_string())?.len();
        if bytes == 0 || bytes > 64 * 1024 * 1024 {
            return Err("Isolated mux returned an invalid output size".into());
        }
        Ok(())
    }

    fn rational(value: &Value) -> Result<(u64, u64)> {
        let raw = value.as_str().ok_or("Missing video rational")?;
        let (a, b) = raw.split_once('/').ok_or("Invalid video rational")?;
        let a = a.parse::<u64>().map_err(|_| "Invalid video rational")?;
        let b = b.parse::<u64>().map_err(|_| "Invalid video rational")?;
        if a == 0 || b == 0 || a > 1_000_000_000 || b > 1_000_000_000 {
            return Err("Unsupported video rational".into());
        }
        Ok((a, b))
    }
    fn integer(value: &Value) -> Option<i64> {
        value.as_i64().or_else(|| value.as_str()?.parse().ok())
    }
    /// Check actual decoded presentation timestamps, not only reported average frame rate.
    /// Exact CFR at the project rate, full selected ordinary file, first PTS zero, integral ticks.
    pub fn probe_cfr(input: &Path, num: u32, den: u32) -> Result<CfrProbe> {
        if num == 0 || den == 0 {
            return Err("Invalid timeline frame rate".into());
        }
        let mut args = vec!["-v", "error", "-threads", "2"];
        args.extend(INPUT_FLAGS);
        args.extend(["-select_streams","v:0","-show_frames","-show_streams","-show_entries","stream=codec_type,width,height,time_base,r_frame_rate,avg_frame_rate,start_pts,duration_ts,nb_frames,sample_aspect_ratio,field_order,color_transfer:stream_side_data=rotation:stream_disposition=attached_pic:frame=best_effort_timestamp,width,height,interlaced_frame","-of","json","-i",INPUT]);
        let data = execute(input, PROBE, &args, 256 * 1024)?;
        let report: Value = serde_json::from_slice(&data)
            .map_err(|e| format!("Invalid isolated frame timing: {e}"))?;
        let stream = report["streams"]
            .as_array()
            .and_then(|v| if v.len() == 1 { v.first() } else { None })
            .ok_or("Expected a single primary video stream")?;
        let frames = report["frames"]
            .as_array()
            .ok_or("No decoded video timestamps")?;
        let width = stream["width"].as_u64().unwrap_or(0);
        let height = stream["height"].as_u64().unwrap_or(0);
        if width == 0
            || height == 0
            || width > 3840
            || height > 2160
            || frames.is_empty()
            || frames.len() > 240
            || frames.len() as u128 * u128::from(den) > 10 * u128::from(num)
        {
            return Err("Exact isolated delivery requires short sources (up to 240 frames/10 s, up to 3840 × 2160)".into());
        }
        if integer(&stream["start_pts"]) != Some(0)
            || stream["disposition"]["attached_pic"].as_u64() == Some(1)
            || matches!(
                stream["color_transfer"].as_str(),
                Some("smpte2084" | "arib-std-b67")
            )
            || !matches!(
                stream["sample_aspect_ratio"].as_str(),
                None | Some("1:1" | "N/A")
            )
            || stream["side_data_list"]
                .as_array()
                .is_some_and(|s| s.iter().any(|d| d["rotation"].as_i64().unwrap_or(0) != 0))
        {
            return Err("Exact isolated delivery refuses nonzero start, rotated, non-square-pixel, HDR or attached-picture sources".into());
        }
        for key in ["avg_frame_rate", "r_frame_rate"] {
            let (a, b) = rational(&stream[key])?;
            if u128::from(a) * u128::from(den) != u128::from(b) * u128::from(num) {
                return Err(
                    "Source frame rate must equal the project rate for exact isolated delivery"
                        .into(),
                );
            }
        }
        let (tb_num, tb_den) = rational(&stream["time_base"])?;
        let ticks = u128::from(den) * u128::from(tb_den);
        let divisor = u128::from(num) * u128::from(tb_num);
        if ticks % divisor != 0 || ticks / divisor == 0 {
            return Err("Source timestamp grid is not exactly representable at project FPS".into());
        }
        let step = ticks / divisor;
        for (index, f) in frames.iter().enumerate() {
            if integer(&f["best_effort_timestamp"]).and_then(|v| u128::try_from(v).ok())
                != Some(step * index as u128)
                || f["width"].as_u64() != Some(width)
                || f["height"].as_u64() != Some(height)
                || f["interlaced_frame"].as_u64() != Some(0)
            {
                return Err("Source has variable/invalid frame timestamps, changing dimensions or interlaced frames".into());
            }
        }
        if integer(&stream["duration_ts"]).and_then(|v| u128::try_from(v).ok())
            != Some(step * frames.len() as u128)
            || integer(&stream["nb_frames"])
                .and_then(|v| usize::try_from(v).ok())
                .is_some_and(|n| n != frames.len())
        {
            return Err("Source duration does not match the fully decoded CFR frame grid".into());
        }
        Ok(CfrProbe {
            width: width as u32,
            height: height as u32,
            frames: frames.len(),
        })
    }
    pub fn decode_cfr(
        input: &Path,
        probe: CfrProbe,
        max_w: u32,
        max_h: u32,
        max_bytes: u64,
    ) -> Result<CfrPictureSet> {
        // Fit down to delivery size, retaining the source aspect ratio. Never enlarge source.
        let (width, height) = if probe.width <= max_w && probe.height <= max_h {
            (probe.width, probe.height)
        } else if u64::from(probe.width) * u64::from(max_h)
            > u64::from(probe.height) * u64::from(max_w)
        {
            (
                max_w,
                ((u64::from(probe.height) * u64::from(max_w)) / u64::from(probe.width)).max(1)
                    as u32,
            )
        } else {
            (
                ((u64::from(probe.width) * u64::from(max_h)) / u64::from(probe.height)).max(1)
                    as u32,
                max_h,
            )
        };
        let expected = u64::from(width) * u64::from(height) * 4 * probe.frames as u64;
        if expected > max_bytes || expected == 0 {
            return Err("Decoded footage exceeds the bounded delivery memory budget; choose a lower resolution or shorter source".into());
        }
        let scale = format!("scale={width}:{height}:flags=lanczos");
        let count = (probe.frames + 1).to_string();
        let mut args = vec![
            "-v",
            "error",
            "-nostdin",
            "-threads",
            "2",
            "-filter_threads",
            "1",
        ];
        args.extend(INPUT_FLAGS);
        args.extend([
            "-noautorotate",
            "-i",
            INPUT,
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &scale,
            "-pix_fmt",
            "rgba",
            "-fps_mode",
            "passthrough",
            "-frames:v",
            &count,
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
        let rgba = execute(input, FFMPEG, &args, expected)?;
        if rgba.len() as u64 != expected {
            return Err("Isolated decoder returned an incomplete or extra CFR picture set".into());
        }
        Ok(CfrPictureSet {
            source_width: probe.width,
            source_height: probe.height,
            width,
            height,
            frame_count: probe.frames,
            rgba,
        })
    }
    /// Decode one complete, contiguous zero-origin 48 kHz mono/stereo AAC or PCM stream.
    /// Reject ambiguous audio timing instead of silently shifting, filling, or resampling it.
    pub fn embedded_pcm(input: &Path) -> Result<Vec<f32>> {
        let mut args = vec!["-v", "error", "-threads", "2"];
        args.extend(INPUT_FLAGS);
        args.extend(["-select_streams", "a", "-show_frames", "-show_streams",
            "-show_entries", "stream=codec_name,channels,sample_rate,time_base,start_pts,duration_ts:frame=best_effort_timestamp,nb_samples", "-of", "json", "-i", INPUT]);
        let data = execute(input, PROBE, &args, 512 * 1024)?;
        let metadata: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        let stream = metadata["streams"].as_array().and_then(|s| if s.len()==1 { s.first() } else {None})
            .ok_or("Embedded mix requires exactly one audio stream")?;
        let codec = stream["codec_name"].as_str().unwrap_or("");
        if !matches!(codec, "aac" | "pcm_s16le" | "pcm_s16be" | "pcm_s24le" | "pcm_s24be")
            || integer(&stream["sample_rate"]) != Some(48000)
            || !matches!(stream["channels"].as_u64(), Some(1 | 2))
            || integer(&stream["start_pts"]) != Some(0) {
            return Err("Embedded mix requires zero-origin mono/stereo AAC or PCM16/24 at 48 kHz".into());
        }
        let (num, den) = rational(&stream["time_base"])?;
        let sample_position = |ticks: i64| -> Option<u64> {
            let n = u128::try_from(ticks).ok()?.checked_mul(u128::from(num))?.checked_mul(48000)?;
            if n % u128::from(den) != 0 {return None;}
            u64::try_from(n/u128::from(den)).ok()
        };
        let declared = integer(&stream["duration_ts"]).and_then(sample_position)
            .filter(|n| (1..=480000).contains(n)).ok_or("Embedded audio duration must be an exact sample count up to 10 seconds")?;
        let frames=metadata["frames"].as_array().ok_or("No decoded embedded audio frames")?;
        let mut count=0u64;
        for frame in frames {
            let at=integer(&frame["best_effort_timestamp"]).and_then(sample_position);
            let len=frame["nb_samples"].as_u64().filter(|n| *n>0 && *n<=480000).ok_or("Invalid embedded audio sample block")?;
            if at!=Some(count) {return Err("Embedded audio has missing, overlapping or nonzero-origin timestamps".into());}
            count=count.checked_add(len).filter(|n| *n<=481024).ok_or("Embedded audio exceeds its decoded sample bound")?;
        }
        let padding=if codec=="aac" {1023} else {0};
        if count<declared || count-declared>padding {return Err("Embedded audio duration does not match contiguous decoded samples".into());}
        let mut args=vec!["-v","error","-nostdin","-threads","2","-filter_threads","1"];
        args.extend(INPUT_FLAGS);
        args.extend(["-i",INPUT,"-map","0:a:0","-vn","-sn","-dn","-ac","2","-ar","48000","-c:a","pcm_f32le","-f","f32le","pipe:1"]);
        let raw=execute(input,FFMPEG,&args,count*8)?;
        if raw.len() as u64!=count*8 {return Err("Embedded audio decode disagrees with verified frame sample count".into());}
        let pcm=raw[..declared as usize*8].chunks_exact(4).map(|p|f32::from_le_bytes([p[0],p[1],p[2],p[3]])).collect::<Vec<_>>();
        if pcm.iter().any(|v|!v.is_finite() || v.abs()>1.0) {return Err("Embedded audio contains nonfinite or above-full-scale samples; normalize separately before this PCM delivery".into());}
        Ok(pcm)
    }
    pub fn pcm(input: &Path, start_ms: u64, duration_ms: u64) -> Result<Vec<f32>> {
        if start_ms > 7_200_000 || duration_ms == 0 || duration_ms > 10_000 {
            return Err("PCM analysis accepts a non-empty interval of up to ten seconds".into());
        }
        let start = format!("{:.3}", start_ms as f64 / 1000.);
        let length = format!("{:.3}", duration_ms as f64 / 1000.);
        let mut args = vec![
            "-v",
            "error",
            "-nostdin",
            "-threads",
            "2",
            "-filter_threads",
            "1",
        ];
        args.extend(INPUT_FLAGS);
        args.extend([
            "-ss",
            &start,
            "-i",
            INPUT,
            "-map",
            "0:a:0",
            "-vn",
            "-sn",
            "-dn",
            "-t",
            &length,
            "-ac",
            "2",
            "-ar",
            "48000",
            "-c:a",
            "pcm_f32le",
            "-f",
            "f32le",
            "pipe:1",
        ]);
        let bytes = execute(input, FFMPEG, &args, duration_ms * 48 * 8 + 32)?;
        if !bytes.len().is_multiple_of(8) {
            return Err("Isolated PCM is not complete stereo samples".into());
        }
        let data = bytes
            .chunks_exact(4)
            .map(|p| f32::from_le_bytes([p[0], p[1], p[2], p[3]]))
            .collect::<Vec<_>>();
        if data.iter().any(|v| !v.is_finite()) {
            return Err("Nonfinite PCM returned by isolated decoder".into());
        }
        Ok(data)
    }

    pub fn preview(input: &Path, time_ms: u64) -> Result<Vec<u8>> {
        let at = format!("{:.3}", time_ms as f64 / 1000.0);
        let mut arguments = vec![
            "-v",
            "error",
            "-nostdin",
            "-threads",
            "2",
            "-filter_threads",
            "1",
        ];
        arguments.extend(INPUT_FLAGS);
        arguments.extend([
            "-ss",
            &at,
            "-i",
            INPUT,
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-frames:v",
            "1",
            "-vf",
            "scale=640:640:force_original_aspect_ratio=decrease",
            "-c:v",
            "png",
            "-threads",
            "1",
            "-f",
            "image2pipe",
            "pipe:1",
        ]);
        let png = execute(input, FFMPEG, &arguments, 2 * 1024 * 1024)?;
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("Decoder did not return a PNG frame".into());
        }
        Ok(png)
    }
}
#[cfg(target_os = "linux")]
pub use linux::{available, decode_cfr, embedded_pcm, inspect, mux_pcm, pcm, preview, probe_cfr};

#[cfg(not(target_os = "linux"))]
pub fn available() -> bool {
    false
}
#[cfg(not(target_os = "linux"))]
pub fn inspect(_: &Path) -> Result<Value> {
    Err("Isolated video inspection is currently Linux only".into())
}
#[cfg(not(target_os = "linux"))]
pub fn preview(_: &Path, _: u64) -> Result<Vec<u8>> {
    Err("Isolated video preview is currently Linux only".into())
}

#[cfg(not(target_os = "linux"))]
pub fn probe_cfr(_: &Path, _: u32, _: u32) -> Result<CfrProbe> {
    Err("Isolated exact video decoding is Linux only".into())
}
#[cfg(not(target_os = "linux"))]
pub fn decode_cfr(_: &Path, _: CfrProbe, _: u32, _: u32, _: u64) -> Result<CfrPictureSet> {
    Err("Isolated exact video decoding is Linux only".into())
}
#[cfg(not(target_os = "linux"))]
pub fn pcm(_: &Path, _: u64, _: u64) -> Result<Vec<f32>> {
    Err("Isolated PCM is Linux only".into())
}

#[cfg(not(target_os = "linux"))]
pub fn mux_pcm(_: &Path, _: &Path, _: &Path) -> Result<()> {
    Err("Isolated PCM muxing is Linux only".into())
}

#[cfg(not(target_os = "linux"))]
pub fn embedded_pcm(_: &Path) -> Result<Vec<f32>> {
    Err("Isolated embedded PCM decoding is Linux only".into())
}
