//! Bounded edited-footage delivery from explicitly scoped, independently verified CFR sources.
//! No timestamp-seek approximation, direct native container decoder, arbitrary protocol, or
//! audio track is implicitly selected. Native rendering sees only validated RGBA/PCM snapshots.
use super::{object, string, tool, video, Result, Workspace};
use picasso_core::{MediaId, MediaSource, Project};
use picasso_render::{Decoded, FrameSource, MediaCache, VideoFrame};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
const MAX_DECODE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SNAPSHOT_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_VIDEO_SOURCES: usize = 4;
const MAX_TIME: Duration = Duration::from_secs(90);

pub(super) fn tools() -> Vec<Value> {
    if !video::available() {
        return Vec::new();
    }
    let path = json!({"type":"string","maxLength":4096});
    let frame = json!({"type":"integer","minimum":0});
    vec![
        tool("export_edited_footage","Deliver a real H.264 MP4 from the active edit using isolated verified short CFR MP4/MOV footage, scoped PNG/JPEG stills and the native compositor. Sources must match project FPS, have exact zero-origin timestamps, and be progressive, square-pixel, SDR, unrotated. Full input is independently decoded, fitted down to delivery resolution if necessary, with bounded memory. Up to 240 output frames/10 seconds, four short video sources; no OpenFX; explicitly select silent, scoped_pcm_mix (approved PCM WAV only), or scoped_av_mix (also one contiguous zero-origin 48 kHz mono/stereo AAC or PCM16/24 embedded MP4/MOV audio stream, up to 10 seconds per source; rejects ambiguous timing). Never overwrites.",object(vec![("revision",frame.clone()),("path",path.clone()),("start",frame.clone()),("end",json!({"type":"integer","minimum":1})),("width",json!({"type":"integer","minimum":16,"maximum":1280})),("height",json!({"type":"integer","minimum":16,"maximum":720})),("audio_mode",json!({"enum":["silent","scoped_pcm_mix","scoped_av_mix"]}))],vec!["revision","path","start","end","audio_mode"]),false),
        tool("analyse_media_pcm","Measure actual isolated first audio stream of an explicitly named local MP4/MOV interval, decoded stereo 48 kHz float PCM. Reports per-channel peak/RMS dBFS and counts at/above full scale; not LUFS or mixed-timeline audio, no raw audio returned. Timestamp-selected interval up to ten seconds.",object(vec![("path",path),("start_ms",json!({"type":"integer","minimum":0,"maximum":7200000})),("duration_ms",json!({"type":"integer","minimum":1,"maximum":10000}))],vec!["path","start_ms","duration_ms"]),true),
    ]
}
pub(super) fn call(w: &mut Workspace, name: &str, a: &Value) -> Option<Result<Value>> {
    match name {
        "export_edited_footage" => Some(deliver(w, a)),
        "analyse_media_pcm" => Some(analyse(w, a)),
        _ => None,
    }
}

/// Private system temporary directory for immutable bounded inputs and verified output.
pub(super) struct JobDir(pub(super) PathBuf);
impl JobDir {
    pub(super) fn new() -> Result<Self> {
        let parent = std::env::temp_dir();
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..64 {
            let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_nanos());
            let path = parent.join(format!(
                ".picasso-delivery-{}-{nonce:x}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("Cannot allocate private delivery folder".into())
    }
}
impl Drop for JobDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn scoped(w: &Workspace, path: &str, extensions: &[&str]) -> Result<PathBuf> {
    let raw = Path::new(path);
    let rel = if raw.is_absolute() {
        raw.strip_prefix(&w.root)
            .map_err(|_| "Media is outside the configured workspace")?
    } else {
        raw
    };
    let relative = rel.to_str().ok_or("Media path is not UTF-8")?;
    let ext = rel
        .extension()
        .and_then(|e| e.to_str())
        .ok_or("Media extension is missing")?;
    if !extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
        return Err("Unsupported scoped media extension".into());
    }
    w.path(relative, ext, true)
}
fn checked_read(w: &Workspace, path: &Path, max: u64) -> Result<(std::fs::File, u64)> {
    let file = w.open_scoped_read(path)?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > max {
        return Err("Scoped source is not a non-empty regular file within the size budget".into());
    }
    Ok((file, meta.len()))
}
pub(super) fn snapshot(w: &Workspace, path: &Path, dest: &Path, max: u64) -> Result<u64> {
    let (source, size) = checked_read(w, path, max)?;
    let mut out = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(dest)
        .map_err(|e| e.to_string())?;
    let copied = std::io::copy(&mut source.take(max + 1), &mut out).map_err(|e| e.to_string())?;
    if copied != size || copied > max {
        return Err("Scoped source changed while taking the bounded snapshot".into());
    }
    out.flush().map_err(|e| e.to_string())?;
    Ok(copied)
}

/// Strict presentation index, not nearest seek: project frame times are integer microseconds
/// obtained by floor(frame * 1e6 * den / num). Every request must round-trip exactly to that grid.
fn frame_index(us: i64, num: u32, den: u32) -> Option<usize> {
    if us < 0 || num == 0 || den == 0 {
        return None;
    }
    let us = us as u128;
    let base = 1_000_000u128 * u128::from(den);
    let rate = u128::from(num);
    let i = (us * rate + base / 2) / base;
    if i * base / rate != us {
        return None;
    }
    usize::try_from(i).ok()
}
#[derive(Debug)]
struct ExactSource {
    num: u32,
    den: u32,
    sets: BTreeMap<MediaId, video::CfrPictureSet>,
    failure: Mutex<Option<String>>,
}
impl ExactSource {
    fn fail(&self, text: &str) -> VideoFrame {
        if let Ok(mut error) = self.failure.lock() {
            if error.is_none() {
                *error = Some(text.into());
            }
        }
        VideoFrame::Offline
    }
    fn check(&self) -> Result<()> {
        let e = self
            .failure
            .lock()
            .map_err(|_| "Exact Source lock unavailable")?;
        if let Some(e) = &*e {
            Err(e.clone())
        } else {
            Ok(())
        }
    }
}
impl FrameSource for ExactSource {
    fn video_frame(
        &self,
        media: MediaId,
        _path: &str,
        time_us: i64,
        _reduce: u32,
        _wait: bool,
    ) -> VideoFrame {
        let Some(set) = self.sets.get(&media) else {
            return self.fail("Unscoped video source requested");
        };
        let Some(index) = frame_index(time_us, self.num, self.den) else {
            return self
                .fail("Timeline asks for a time outside the validated CFR presentation grid");
        };
        if index >= set.frame_count {
            return self
                .fail("Timeline source request exceeds the independently decoded footage extent");
        };
        let bytes = set.width as usize * set.height as usize * 4;
        let Some(pixels) = set.rgba.get(index * bytes..(index + 1) * bytes) else {
            return self.fail("Validated decoded footage was incomplete");
        };
        VideoFrame::Ready(Arc::new(Decoded {
            width: set.width,
            height: set.height,
            rgba: pixels.to_vec(),
        }))
    }
}
fn check_project(p: &Project) -> Result<()> {
    if p.tracks
        .iter()
        .chain(p.timelines.iter().flat_map(|t| t.tracks.iter()))
        .flat_map(|t| &t.clips)
        .any(|c| !c.ofx_effects.is_empty() || c.high_precision_grade || !c.hdr_grade.is_identity())
    {
        return Err("Edited-footage MCP delivery refuses external OpenFX or native high-precision mastering; use the desktop app".into());
    }
    Ok(())
}
fn cache(
    w: &Workspace,
    p: &Project,
    dir: &JobDir,
    width: u32,
    height: u32,
    started: Instant,
) -> Result<(MediaCache, Arc<ExactSource>, Vec<Value>)> {
    let mut sets = BTreeMap::new();
    let mut images = Vec::new();
    let mut report = Vec::new();
    let mut media_bytes = 0u64;
    let mut decoded_bytes = 0u64;
    let mut still_pixels = 0u64;
    for id in p.media_used() {
        if started.elapsed() > MAX_TIME {
            return Err("Edited-footage delivery time budget reached before decode".into());
        }
        let item = p.media(id).ok_or("Missing media item")?;
        match &item.source {
            MediaSource::Video { path } => {
                if sets.len() >= MAX_VIDEO_SOURCES {
                    return Err(
                        "Edited-footage delivery supports up to four scoped video media items"
                            .into(),
                    );
                }
                let full = scoped(w, path, &["mov", "mp4"])?;
                let saved = dir.0.join(format!("source-{}.mov", id.0));
                let available = MAX_SNAPSHOT_BYTES
                    .saturating_sub(media_bytes)
                    .min(MAX_SOURCE_BYTES);
                media_bytes += snapshot(w, &full, &saved, available)?;
                let probe = video::probe_cfr(&saved, p.fps.num, p.fps.den)?;
                let set = video::decode_cfr(
                    &saved,
                    probe,
                    width,
                    height,
                    MAX_DECODE_BYTES.saturating_sub(decoded_bytes),
                )?;
                decoded_bytes += set.rgba.len() as u64;
                report.push(json!({"media":id.0,"frames":set.frame_count,"source_width":set.source_width,"source_height":set.source_height,"decoded_width":set.width,"decoded_height":set.height,"downscaled":set.source_width!=set.width||set.source_height!=set.height}));
                sets.insert(id, set);
            }
            MediaSource::Image { path } => {
                let full = scoped(w, path, &["png", "jpg", "jpeg"])?;
                let (file, size) = checked_read(w, &full, MAX_SOURCE_BYTES)?;
                let mut data = Vec::new();
                file.take(MAX_SOURCE_BYTES + 1)
                    .read_to_end(&mut data)
                    .map_err(|e| e.to_string())?;
                if data.len() as u64 != size {
                    return Err("Scoped still image changed while reading".into());
                }
                let format = match full
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref()
                {
                    Some("png") => image::ImageFormat::Png,
                    Some("jpg" | "jpeg") => image::ImageFormat::Jpeg,
                    _ => return Err("Unsupported still format".into()),
                };
                let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(&data), format)
                    .into_dimensions()
                    .map_err(|e| e.to_string())?;
                still_pixels = still_pixels.saturating_add(u64::from(w) * u64::from(h));
                if w == 0 || h == 0 || w > 4096 || h > 4096 || still_pixels > 16_777_216 {
                    return Err("Scoped stills exceed bounded delivery image budget".into());
                }
                let decoded = Decoded::from_bytes(&data).map_err(|e| e.to_string())?;
                images.push((id, decoded));
            }
            // Silence is explicit. No arbitrary audio file path is opened by the render.
            _ => {}
        }
    }
    if sets.is_empty() {
        return Err(
            "No used video media; use export_video for generated/still-only delivery".into(),
        );
    }
    let source = Arc::new(ExactSource {
        num: p.fps.num,
        den: p.fps.den,
        sets,
        failure: Mutex::new(None),
    });
    let mut cache = MediaCache::with_video_source(source.clone());
    for (id, image) in images {
        cache.insert(id, image);
    }
    Ok((cache, source, report))
}
/// Native WAV is produced by the same stateful timeline mixer. Keep the approved source
/// snapshots separate from decoder inputs, and refuse unsupported sounding media rather
/// than silently dropping it. No arbitrary source decoder is called here.
fn prepare_native_mix(
    w: &Workspace,
    p: &Project,
    dir: &JobDir,
    start: u64,
    end: u64,
    embedded: bool,
) -> Result<(PathBuf, u64, [f64; 2])> {
    let mut total = 0u64;
    let mut files = 0usize;
    let mut resolve = |path:&str| {
        let is_video = Path::new(path).extension().and_then(|ext|ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("mov"));
        if embedded && is_video {
            // Reuse the exact privately snapshotted picture input, never a second read of mutable media.
            let id=p.media_used().into_iter().find(|id| p.media(*id).is_some_and(|item| matches!(&item.source,MediaSource::Video{path:source} if source==path))).ok_or("No approved embedded audio source in the used media pool")?;
            let source=dir.0.join(format!("source-{}.mov",id.0));
            if !source.is_file() {return Err("No exact picture snapshot for embedded audio".into());}
            let pcm=video::embedded_pcm(&source)?;
            let frames=pcm.len()/2;
            let format=picasso_audio::WavFormat::Pcm24;
            let mut wav=picasso_audio::wav_header(format,48000,frames as u64).ok_or("Cannot represent embedded audio PCM duration")?.to_vec();
            picasso_audio::encode_wav(format,&pcm,&mut wav);
            total=total.checked_add(wav.len() as u64).filter(|n|*n<=MAX_SOURCE_BYTES).ok_or("Embedded PCM exceeds mix snapshot budget")?;
            let copy=dir.0.join(format!("pcm-source-{files}.wav"));
            files+=1;
            super::write_new(&copy,&wav)?;
            return std::fs::File::open(&copy).map_err(|e|e.to_string());
        }
        let full = scoped(w, path, &["wav"])?;
        let copy = dir.0.join(format!("pcm-source-{files}.wav"));
        files += 1;
        total += snapshot(
            w,
            &full,
            &copy,
            MAX_SOURCE_BYTES.saturating_sub(total),
        )?;
        std::fs::File::open(&copy).map_err(|e|e.to_string())
    };
    let bytes=if embedded {super::audio_tools::render_mix_wav_converted(p,start,end,&mut resolve)?} else {super::audio_tools::render_mix_wav(p,start,end,&mut resolve)?};
    if files == 0 {
        return Err("No approved sounding audio source; choose silent delivery instead".into());
    }
    let wav = dir.0.join("native-mix.wav");
    super::write_new(&wav, &bytes)?;
    let (frames, bits) = super::audio_tools::probe_pcm_wav(std::fs::File::open(&wav).map_err(|e|e.to_string())?)?;
    if bits != 24
        || frames == 0
        || frames > 480_000
        || bytes.len() != 44 + frames as usize * 6
        || bytes.get(36..40) != Some(b"data")
    {
        return Err(
            "Native PCM mix did not have its expected canonical stereo PCM24 layout".into(),
        );
    }
    let mut energy = [0.; 2];
    for frame in bytes[44..].chunks_exact(6) {
        for (channel, accumulator) in energy.iter_mut().enumerate() {
            let i = channel * 3;
            let sign = if frame[i + 2] & 128 != 0 { 255 } else { 0 };
            let raw = i32::from_le_bytes([frame[i], frame[i + 1], frame[i + 2], sign]);
            let sample = f64::from(raw) / 8388608.;
            *accumulator += sample * sample;
        }
    }
    let rms = [
        (energy[0] / frames as f64).sqrt(),
        (energy[1] / frames as f64).sqrt(),
    ];
    Ok((wav, frames, rms))
}
fn verify_video(
    path: &Path,
    p: &Project,
    frames: u64,
    width: u64,
    height: u64,
    stream_count: usize,
) -> Result<Value> {
    let bytes = path.metadata().map_err(|e| e.to_string())?.len();
    if bytes == 0 || bytes > MAX_SOURCE_BYTES {
        return Err("Encoded delivery exceeds the bounded output size".into());
    }
    let probe = video::probe_cfr(path, p.fps.num, p.fps.den)?;
    let info = video::inspect(path)?;
    if probe.frames as u64 != frames
        || u64::from(probe.width) != width
        || u64::from(probe.height) != height
        || info["streams"].as_array().is_none_or(|s| {
            s.len() != stream_count
                || s.iter()
                    .filter(|v| {
                        v["codec_type"].as_str() == Some("video")
                            && v["codec_name"].as_str() == Some("h264")
                    })
                    .count()
                    != 1
        })
    {
        return Err("Output did not independently verify as exact H.264 delivery".into());
    }
    Ok(info)
}
fn verify_aac(path: &Path, info: &Value, frames: u64, expected_rms: [f64; 2]) -> Result<Value> {
    let streams = info["streams"]
        .as_array()
        .ok_or("Missing mux stream metadata")?;
    let audio = streams
        .iter()
        .find(|s| s["codec_type"].as_str() == Some("audio"))
        .ok_or("PCM mux produced no audio stream")?;
    let duration = audio["duration"]
        .as_str()
        .and_then(|v| v.parse::<f64>().ok())
        .ok_or("Missing decoded AAC duration")?;
    let start = audio["start_time"]
        .as_str()
        .and_then(|v| v.parse::<f64>().ok())
        .ok_or("Missing decoded AAC origin")?;
    let expected_duration = frames as f64 / 48000.;
    if audio["codec_name"].as_str() != Some("aac")
        || audio["sample_rate"].as_str() != Some("48000")
        || audio["channels"].as_u64() != Some(2)
        || !duration.is_finite()
        || !start.is_finite()
        || start.abs() > 1. / 48000.
        || (duration - expected_duration).abs() > 1025. / 48000.
    {
        return Err(
            "Muxed AAC codec, channel layout, time origin or duration did not verify".into(),
        );
    }
    let duration_ms = frames.div_ceil(48).clamp(1, 10_000);
    let pcm = video::pcm(path, 0, duration_ms)?;
    let decoded = pcm.len() / 2;
    if decoded == 0 || (decoded as u64).abs_diff(frames) > 1025 {
        return Err("Muxed AAC decoded sample count did not match the native PCM mix".into());
    }
    let mut energy = [0.; 2];
    for frame in pcm.chunks_exact(2) {
        for c in 0..2 {
            energy[c] += f64::from(frame[c]).powi(2);
        }
    }
    let rms = [
        (energy[0] / decoded as f64).sqrt(),
        (energy[1] / decoded as f64).sqrt(),
    ];
    // AAC is perceptually lossy. Compare actual decoded energy rather than falsely promising
    // exact PCM equality; generous tolerance accepts ordinary codec delay/loss but rejects
    // missing/incorrect silent audio for a meaningful native mix.
    for c in 0..2 {
        if (expected_rms[c] < 0.00001 && rms[c] > 0.003)
            || (expected_rms[c] >= 0.00001
                && (rms[c] < expected_rms[c] * 0.5 || rms[c] > expected_rms[c] * 2. + 0.005))
        {
            return Err("Decoded AAC signal does not agree with the native PCM mix".into());
        }
    }
    Ok(
        json!({"codec":"AAC","sample_rate":48000,"channels":2,"native_pcm_frames":frames,"decoded_aac_frames":decoded,"native_rms":expected_rms,"decoded_rms":rms,"duration_seconds":duration,"verified":true}),
    )
}

fn deliver(w: &Workspace, a: &Value) -> Result<Value> {
    if !video::available() {
        return Err("Exact isolated video delivery requires Linux system bubblewrap, ffmpeg, ffprobe and prlimit".into());
    }
    w.check_revision(a)?;
    let audio_mode = match a["audio_mode"].as_str() {
        Some("silent") => "silent",
        Some("scoped_pcm_mix") => "scoped_pcm_mix",
        Some("scoped_av_mix") => "scoped_av_mix",
        _ => return Err("Set audio_mode explicitly to silent, scoped_pcm_mix or scoped_av_mix".into()),
    };
    let p = w.session()?.project();
    check_project(p)?;
    let start = a["start"].as_u64().ok_or("Missing start frame")?;
    let end = a["end"].as_u64().ok_or("Missing exclusive end frame")?;
    if end <= start
        || end > p.duration()
        || end - start > 240
        || (end - start) as u128 * u128::from(p.fps.den) > 10 * u128::from(p.fps.num)
    {
        return Err("Choose a nonempty range of up to 240 frames and ten seconds".into());
    }
    let width = a["width"].as_u64().unwrap_or(640);
    let height = a["height"].as_u64().unwrap_or(360);
    if !(16..=1280).contains(&width)
        || !(16..=720).contains(&height)
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
    {
        return Err("Choose even delivery dimensions, up to 1280 × 720".into());
    }
    let output = string(a, "path")?;
    w.path(output, "mp4", false)?;
    let dir = JobDir::new()?;
    let started = Instant::now();
    let (cache, source, report) = cache(w, p, &dir, width as u32, height as u32, started)?;
    let mix = if audio_mode != "silent" {
        Some(prepare_native_mix(w, p, &dir, start, end, audio_mode=="scoped_av_mix")?)
    } else {
        None
    };
    // Unlike the native encoder's ordinary display render, strict MCP delivery preflights every
    // frame for exactness, so a missing source or nonfinal effect never becomes a published frame.
    let blocking = cache.blocking();
    for at in start..end {
        if started.elapsed() > MAX_TIME {
            return Err("Exact delivery preflight exceeded time budget".into());
        }
        let (_, exact) =
            picasso_render::render_frame_exact(p, &blocking, at, width as u32, height as u32)
                .map_err(|e| e.to_string())?;
        source.check()?;
        if !exact {
            return Err(
                "Timeline cannot produce an exact source picture; no video was published".into(),
            );
        }
    }
    let tmp = dir.0.join("video.mp4");
    let settings = picasso_export::Settings {
        preset: picasso_export::Preset::H264Web,
        path: tmp.clone(),
        start,
        end,
        options: picasso_export::Options {
            audio: false,
            size: Some((width as u32, height as u32)),
            hardware: picasso_export::Hardware::Native,
            frame_reordering: false,
            chapters: false,
            speed: picasso_export::Speed::Faster,
            ..Default::default()
        },
    };
    picasso_export::render(p, &blocking, &settings, &mut |_, _| {
        started.elapsed() < MAX_TIME
    })
    .map_err(|e| e.to_string())?;
    source.check()?;
    // Independently validate the temporary H264 before any audio mux.
    verify_video(&tmp, p, end - start, width, height, 1)?;
    let (final_path, audio_verification) = if let Some((wav, frames, rms)) = mix {
        let muxed = dir.0.join("muxed.mp4");
        video::mux_pcm(&tmp, &wav, &muxed)?;
        let info = verify_video(&muxed, p, end - start, width, height, 2)?;
        let verification = verify_aac(&muxed, &info, frames, rms)?;
        (muxed, Some(verification))
    } else {
        (tmp, None)
    };
    if started.elapsed() > MAX_TIME {
        return Err("Exact delivery exceeded the wall-time budget; no output was published".into());
    }
    let target = w.path(output, "mp4", false)?;
    // A verified, bounded private output is published through the same anchored,
    // exclusive workspace writer as other MCP artifacts. No target-parent re-open.
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(&final_path).map_err(|e| e.to_string())?.take(MAX_SOURCE_BYTES + 1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err("Verified output exceeded publication budget".into());
    }
    w.write_scoped_new(&target, &bytes)?;
    Ok(
        json!({"revision":w.revision,"output":output,"frames":end-start,"width":width,"height":height,"codec":"H.264","audio":audio_verification.is_some(),"audio_mode":audio_mode,"audio_verification":audio_verification,"verified_cfr":true,"source_timing":"full decoded presentation timestamps checked at exact project FPS; no seek approximation","quality":"source pictures fitted down to delivery size if needed; SDR 8-bit","sources":report}),
    )
}
fn analyse(w: &Workspace, a: &Value) -> Result<Value> {
    if !video::available() {
        return Err("Isolated local PCM analysis requires Linux system decoder tools".into());
    }
    let path = string(a, "path")?;
    if Path::new(path).is_absolute() {
        return Err("Choose a workspace-relative media path".into());
    }
    let full = scoped(w, path, &["mp4", "mov"])?;
    let start = a["start_ms"].as_u64().ok_or("Missing start_ms")?;
    let duration = a["duration_ms"].as_u64().ok_or("Missing duration_ms")?;
    if start > 7_200_000 || duration == 0 || duration > 10_000 {
        return Err(
            "PCM analysis requires a bounded nonempty interval of up to ten seconds".into(),
        );
    }
    let dir = JobDir::new()?;
    let saved = dir.0.join("pcm.mov");
    snapshot(w, &full, &saved, MAX_SOURCE_BYTES)?;
    let pcm = video::pcm(&saved, start, duration)?;
    let frames = pcm.len() / 2;
    if frames == 0 {
        return Err("No audio samples in selected interval".into());
    }
    let db = |v: f64| if v > 0. { Some(20. * v.log10()) } else { None };
    let channels=(0..2).map(|c|{let mut peak=0.0f64;let mut square=0.0;let mut full_scale=0usize;for frame in pcm.chunks_exact(2){let v=f64::from(frame[c]);peak=peak.max(v.abs());square+=v*v;if v.abs()>=1.0{full_scale+=1;}}
        json!({"channel":if c==0{"left"}else{"right"},"peak_dbfs":db(peak),"rms_dbfs":db((square/frames as f64).sqrt()),"sample_count_at_or_above_full_scale":full_scale})}).collect::<Vec<_>>();
    Ok(
        json!({"path":path,"requested_start_ms":start,"requested_duration_ms":duration,"decoded_frames":frames,"decoded_duration_ms":frames as f64/48.,"sample_rate":48000,"channels":channels,"measurement":"isolated selected source stream, timestamp-selected interval, stereo resampled PCM; not LUFS or timeline mix"}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    #[allow(clippy::unwrap_used)]
    fn staging_is_private_and_removed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = JobDir::new().unwrap();
        let path = dir.0.clone();
        assert_eq!(path.parent(), Some(std::env::temp_dir().as_path()));
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::write(path.join("fixture"), b"synthetic data").unwrap();
        drop(dir);
        assert!(!path.exists());
    }
    #[test]
    fn exact_timestamp_grid_roundtrips_ntsc_and_rejects_off_grid() {
        for (num, den) in [(24, 1), (30000, 1001), (25, 1)] {
            for i in 0..240 {
                let us = (i * 1_000_000u64 * u64::from(den) / u64::from(num)) as i64;
                assert_eq!(frame_index(us, num, den), Some(i as usize));
                assert_eq!(frame_index(us + 1, num, den), None);
            }
        }
    }
}
