//! Optional, explicit launch-time local speech recognition for scoped timeline audio.
//! No request can choose a model, executable or command; all model work runs in a new
//! Linux mount/network namespace. An unavailable sandbox is an error, never a fallback.
use super::Result;
#[cfg(target_os = "linux")]
use super::audio_tools;
use picasso_core::Project;
use serde_json::{Value, json};
use std::path::PathBuf;

#[cfg(target_os = "linux")]
mod isolated {
    use super::*;
    use std::{
        ffi::OsStr,
        io::{Error, Read},
        path::{Component, Path},
        process::Command,
    };

    const BWRAP: &str = "/usr/bin/bwrap";
    const LIMIT: &str = "/usr/bin/prlimit";
    const REQUIRED: [(&str, u64); 4] = [
        ("config.json", 16_000_000),
        ("tokenizer.json", 64_000_000),
        ("preprocessor_config.json", 16_000_000),
        ("model.bin", 5_000_000_000),
    ];

    pub(super) struct Runtime {
        pub python: PathBuf,
        pub model: PathBuf,
        pub label: String,
        venv: PathBuf,
        base: PathBuf,
        base_alias: PathBuf,
        files: Vec<(PathBuf, PathBuf)>,
    }
    fn absolute_path(p: PathBuf, label: &str) -> Result<PathBuf> {
        if !p.is_absolute()
            || p.components()
                .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        {
            return Err(format!(
                "{label} must be an absolute operator-configured path"
            ));
        }
        Ok(p)
    }
    fn checked_dir(p: &Path, label: &str) -> Result<PathBuf> {
        let real = p
            .canonicalize()
            .map_err(|_| format!("{label} is unavailable"))?;
        if !real.is_dir() || real.parent().is_none() {
            return Err(format!("{label} must be a dedicated directory"));
        }
        Ok(real)
    }
    fn config_text(path: &Path) -> Result<String> {
        let meta = path
            .symlink_metadata()
            .map_err(|_| "Missing Python pyvenv.cfg")?;
        if !meta.is_file() || meta.len() > 16 * 1024 || meta.len() == 0 {
            return Err("Invalid Python virtual environment config".into());
        }
        let mut text = String::new();
        std::fs::File::open(path)
            .map_err(|_| "Cannot read Python virtual environment config")?
            .take(16 * 1024 + 1)
            .read_to_string(&mut text)
            .map_err(|_| "Invalid Python virtual environment config")?;
        if text.len() > 16 * 1024 {
            return Err("Invalid Python virtual environment config".into());
        }
        Ok(text)
    }
    fn cache_blobs(repo: &Path) -> Option<PathBuf> {
        let candidate = repo.join("blobs");
        let meta = candidate.symlink_metadata().ok()?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return None;
        }
        let real = candidate.canonicalize().ok()?;
        (real == candidate).then_some(real)
    }
    #[cfg(test)]
    #[test]
    #[allow(clippy::unwrap_used)]
    fn cached_model_assets_never_follow_a_redirected_blobs_root() {
        let root = std::env::temp_dir().join(format!("picasso-model-scope-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let outside = root.join("private");
        let repo = root.join("models--fixture");
        let model = repo.join("snapshots/selected");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&model).unwrap();
        std::fs::write(outside.join("asset"), b"fixture not real private data").unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("blobs")).unwrap();
        std::os::unix::fs::symlink(repo.join("blobs/asset"), model.join("model.bin")).unwrap();
        assert!(cache_blobs(&repo).is_none());
        assert!(model_file(&model, cache_blobs(&repo).as_deref(), "model.bin", 1024).is_err());
        std::fs::remove_file(repo.join("blobs")).unwrap();
        std::fs::create_dir(repo.join("blobs")).unwrap();
        std::fs::write(repo.join("blobs/asset"), b"approved fixture").unwrap();
        assert!(model_file(&model, cache_blobs(&repo).as_deref(), "model.bin", 1024).is_ok());
        std::fs::remove_dir_all(root).unwrap();
    }
    fn model_file(
        root: &Path,
        blobs: Option<&Path>,
        name: &str,
        max: u64,
    ) -> Result<(PathBuf, PathBuf)> {
        let path = root.join(name);
        let canonical = path
            .canonicalize()
            .map_err(|_| format!("Missing local model asset: {name}"))?;
        // Hugging Face's ordinary cached snapshots use relative symlinks into the same
        // repository's blobs folder; arbitrary external symlinks are refused.
        if !canonical.starts_with(root) && !blobs.is_some_and(|b| canonical.starts_with(b)) {
            return Err("Local model asset resolves outside the selected model repository".into());
        }
        let meta = canonical
            .metadata()
            .map_err(|_| "Cannot inspect local model asset")?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > max {
            return Err(format!("Invalid or oversized local model asset: {name}"));
        }
        Ok((canonical, path))
    }
    impl Runtime {
        pub(super) fn from_env() -> Result<Self> {
            if !Path::new(BWRAP).is_file() || !Path::new(LIMIT).is_file() {
                return Err(
                    "Linux bubblewrap and prlimit are required for MCP speech isolation".into(),
                );
            }
            let supplied = absolute_path(
                std::env::var_os("PICASSO_MCP_ASR_PYTHON")
                    .map(PathBuf::from)
                    .ok_or("Local MCP speech recognition is not enabled at server launch")?,
                "Python runtime",
            )?;
            let configured_model = absolute_path(
                std::env::var_os("PICASSO_MCP_ASR_MODEL")
                    .map(PathBuf::from)
                    .ok_or("Local MCP speech model was not enabled at server launch")?,
                "Speech model",
            )?;
            if supplied.file_name() != Some(OsStr::new("python"))
                || supplied.parent().and_then(Path::file_name) != Some(OsStr::new("bin"))
            {
                return Err(
                    "Configure a dedicated virtual environment's bin/python at launch".into(),
                );
            }
            let venv = checked_dir(
                supplied
                    .parent()
                    .and_then(Path::parent)
                    .ok_or("Invalid Python runtime")?,
                "Python virtual environment",
            )?;
            let python = venv.join("bin/python");
            let cfg = config_text(&venv.join("pyvenv.cfg"))?;
            let get = |key: &str| {
                cfg.lines()
                    .filter_map(|line| line.split_once('='))
                    .find(|(k, _)| k.trim() == key)
                    .map(|(_, v)| v.trim())
            };
            if !get("include-system-site-packages").is_some_and(|s| s.eq_ignore_ascii_case("false"))
            {
                return Err(
                    "Python must use a dedicated virtual environment without system site packages"
                        .into(),
                );
            }
            let home = absolute_path(
                PathBuf::from(get("home").ok_or("Virtual environment has no base Python home")?),
                "Base Python",
            )?;
            if home.file_name() != Some(OsStr::new("bin")) {
                return Err("Base Python home must be its bin directory".into());
            }
            let base_alias = home
                .parent()
                .ok_or("Invalid base Python directory")?
                .to_owned();
            let base = checked_dir(&base_alias, "Base Python installation")?;
            // Prevent the runtime mount from broadening to a home or arbitrary parent tree.
            if base != Path::new("/usr")
                && (!base
                    .file_name()
                    .and_then(OsStr::to_str)
                    .is_some_and(|s| s.to_ascii_lowercase().contains("python"))
                    || !base.join("lib").is_dir()
                    || !base.join("bin").is_dir())
            {
                return Err(
                    "Base runtime must be a dedicated Python installation or system /usr".into(),
                );
            }
            let exe = python
                .canonicalize()
                .map_err(|_| "Python runtime executable is unavailable")?;
            if !exe.is_file() || !exe.starts_with(&base) {
                return Err("Virtual-environment Python does not resolve inside its declared base installation".into());
            }
            let model = checked_dir(&configured_model, "Local speech model")?;
            if model.starts_with(&venv)
                || venv.starts_with(&model)
                || model.starts_with(&base)
                || base.starts_with(&model)
            {
                return Err(
                    "Speech model and trusted Python runtime must be distinct directories".into(),
                );
            }
            if !picasso_asr::faster::is_model_folder(&model) {
                return Err(
                    "Choose a complete local CTranslate2 Whisper model at server launch".into(),
                );
            }
            let cached_repo = model
                .parent()
                .filter(|p| p.file_name() == Some(OsStr::new("snapshots")))
                .and_then(Path::parent)
                .filter(|p| {
                    p.file_name()
                        .and_then(OsStr::to_str)
                        .is_some_and(|s| s.starts_with("models--"))
                });
            // Only the same repository's real blobs directory, never a symlinked
            // blobs root that broadens the permitted model asset scope.
            let blobs = cached_repo.and_then(cache_blobs);
            let mut files = Vec::new();
            for (name, max) in REQUIRED {
                files.push(model_file(&model, blobs.as_deref(), name, max)?);
            }
            for name in ["vocabulary.json", "vocabulary.txt"] {
                if model.join(name).exists() {
                    files.push(model_file(&model, blobs.as_deref(), name, 64_000_000)?);
                }
            }
            let label = cached_repo
                .and_then(Path::file_name)
                .and_then(OsStr::to_str)
                .map(|s| s.trim_start_matches("models--").replace("--", "/"))
                .or_else(|| model.file_name().and_then(OsStr::to_str).map(str::to_owned))
                .unwrap_or_else(|| "Configured local CT2 model".into());
            Ok(Self {
                python,
                model,
                label,
                venv,
                base,
                base_alias,
                files,
            })
        }

        /// Construct the only allowable launch: embedded worker's exact argument set,
        /// read-only runtime and individually validated model assets, no workspace or network.
        pub(super) fn launch(&self, python: &Path, args: &[&OsStr]) -> std::io::Result<Command> {
            if python != self.python
                || args.len() != 5
                || args[0] != OsStr::new("-I")
                || args[1] != OsStr::new("-c")
                || args[3] != self.model.as_os_str()
            {
                return Err(Error::other("Unexpected local speech worker invocation"));
            }
            let mut cmd = Command::new(BWRAP);
            cmd.args([
                "--unshare-all",
                "--die-with-parent",
                "--new-session",
                "--cap-drop",
                "ALL",
            ]);
            for lib in ["/usr/lib", "/usr/lib64", "/lib", "/lib64"] {
                if Path::new(lib).is_dir() {
                    cmd.args(["--ro-bind", lib, lib]);
                }
            }
            cmd.args(["--ro-bind", LIMIT, LIMIT]);
            cmd.arg("--ro-bind").arg(&self.venv).arg(&self.venv);
            cmd.arg("--ro-bind").arg(&self.base).arg(&self.base_alias);
            if self.base != self.base_alias {
                cmd.arg("--ro-bind").arg(&self.base).arg(&self.base);
            }
            for (source, target) in &self.files {
                cmd.arg("--ro-bind").arg(source).arg(target);
            }
            cmd.args([
                "--dev",
                "/dev",
                "--proc",
                "/proc",
                "--tmpfs",
                "/tmp",
                "--chdir",
                "/tmp",
                "--clearenv",
                "--setenv",
                "HOME",
                "/tmp",
                "--setenv",
                "PATH",
                "/usr/bin",
                "--setenv",
                "HF_HUB_OFFLINE",
                "1",
                "--setenv",
                "TRANSFORMERS_OFFLINE",
                "1",
                "--setenv",
                "OMP_NUM_THREADS",
                "4",
                "--setenv",
                "OPENBLAS_NUM_THREADS",
                "1",
                LIMIT,
                "--as=8589934592",
                "--cpu=180",
                "--nofile=256",
                "--fsize=16777216",
                "--",
            ])
            .arg(python)
            .args(args);
            Ok(cmd)
        }
    }
}

pub(super) fn status() -> Value {
    #[cfg(target_os = "linux")]
    {
        match isolated::Runtime::from_env() {
            Ok(rt) => {
                json!({"configured":true,"backend":"Faster-Whisper/CTranslate2 CPU","model":rt.label,
                "network_isolation_required":true,"max_range_seconds":15,"max_start_seconds":60,
                "input":"Scoped native PCM16/24 stereo 48 kHz WAV timeline mix; explicit scoped_av_mix also supports verified short embedded MP4/MOV audio",
                "note":"Launch configuration and model files checked. Actual worker isolation and inference are checked on each transcription; no model is downloaded."})
            }
            Err(reason) => {
                json!({"configured":false,"reason":reason,"network_isolation_required":true,
                "note":"Enable a trusted local virtual environment and CT2 model at server launch; no request can select executable or model paths."})
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        json!({"configured":false,"reason":"This local MCP speech worker requires Linux bubblewrap isolation"})
    }
}

#[cfg(target_os = "linux")]
fn mono_16k(wav: &[u8]) -> Result<Vec<f32>> {
    // This is the internally generated, fixed 44-byte PCM24 header from native render_mix_wav,
    // never a general media parser. Validate exact layout and data length before downmixing.
    if wav.len() < 44
        || &wav[..4] != b"RIFF"
        || &wav[8..16] != b"WAVEfmt "
        || &wav[16..20] != 16u32.to_le_bytes().as_slice()
        || &wav[20..22] != 1u16.to_le_bytes().as_slice()
        || &wav[22..24] != 2u16.to_le_bytes().as_slice()
        || &wav[24..28] != 48000u32.to_le_bytes().as_slice()
        || &wav[34..36] != 24u16.to_le_bytes().as_slice()
        || &wav[36..40] != b"data"
    {
        return Err("Unexpected native PCM24 timeline mix".into());
    }
    let bytes =
        u32::from_le_bytes(wav[40..44].try_into().map_err(|_| "Invalid WAV length")?) as usize;
    let data = &wav[44..];
    if bytes != data.len() || !bytes.is_multiple_of(6) || bytes > 15 * 48000 * 6 || bytes == 0 {
        return Err("Invalid or oversized native speech PCM range".into());
    }
    // Same 3:1 stereo averaging used in the existing desktop subtitle timeline reader.
    Ok(data
        .chunks(18)
        .map(|triplet| {
            let mut sum = 0.0f32;
            for s in triplet.chunks_exact(3) {
                sum += i32::from_le_bytes([0, s[0], s[1], s[2]]) as f32 / 2147483648.0;
            }
            sum / (triplet.len() / 3) as f32
        })
        .collect())
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug)]
struct Caption {
    start: u64,
    end: u64,
    text: String,
}
#[cfg(target_os = "linux")]
fn frame_cues(
    transcript: &picasso_asr::Transcript,
    project: &Project,
    start: u64,
    end: u64,
) -> Result<Vec<Caption>> {
    let fps = project.fps.as_f64();
    let mut cues: Vec<Caption> = Vec::new();
    for cue in picasso_asr::cues::pack_model_segments(&transcript.segments) {
        let first = start
            .saturating_add((cue.start_ms as f64 * fps / 1000.0).floor() as u64)
            .min(end);
        let last = start
            .saturating_add((cue.end_ms as f64 * fps / 1000.0).ceil() as u64)
            .min(end);
        let text = cue
            .text
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .collect::<String>()
            .trim()
            .to_owned();
        if first >= last || text.is_empty() {
            continue;
        }
        if text.len() > 2000 {
            return Err("Model returned an oversized caption".into());
        }
        if let Some(previous) = cues.last_mut() {
            if first <= previous.start {
                if previous.text.len() + text.len() + 1 > 2000 {
                    return Err("Model caption exceeds frame grouping limit".into());
                }
                previous.text.push(' ');
                previous.text.push_str(&text);
                previous.end = previous.end.max(last);
                continue;
            }
            previous.end = previous.end.min(first);
        }
        cues.push(Caption {
            start: first,
            end: last,
            text,
        });
        if cues.len() > 128 {
            return Err("Speech model returned too many caption cues".into());
        }
    }
    Ok(cues)
}

pub(super) fn transcribe_timeline(
    project: &Project,
    start: u64,
    end: u64,
    language: Option<&str>,
    max_words: usize,
    resolve: &mut dyn FnMut(&str) -> Result<std::fs::File>,
) -> Result<Value> {
    transcribe_timeline_inner(project, start, end, language, max_words, resolve, false)
}

/// Explicit alternate speech source mode. All source reads take the same checked private
/// snapshots used for exact delivery; only the approved MP4/MOV audio decoder sees containers.
/// The native mixer receives verified PCM WAV, never an arbitrary media decoder.
pub(super) fn transcribe_timeline_av(
    w: &super::Workspace,
    project: &Project,
    start: u64,
    end: u64,
    language: Option<&str>,
    max_words: usize,
) -> Result<Value> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (w, project, start, end, language, max_words);
        Err("Embedded MCP speech recognition requires Linux isolation".into())
    }
    #[cfg(target_os = "linux")]
    {
        use super::{delivery, video};
        use std::{collections::BTreeMap, path::Path};
        const MAX_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;
        const MAX_EMBEDDED: usize = 4;
        if !video::available() {
            return Err(
                "Embedded MCP speech requires system bubblewrap, ffmpeg, ffprobe and prlimit"
                    .into(),
            );
        }
        let dir = delivery::JobDir::new()?;
        let mut total = 0u64;
        let mut embedded_count = 0usize;
        let mut snapshots: BTreeMap<String, PathBuf> = BTreeMap::new();
        let mut resolve = |path: &str| -> Result<std::fs::File> {
            if let Some(copy) = snapshots.get(path) {
                return std::fs::File::open(copy).map_err(|e| e.to_string());
            }
            if snapshots.len() >= 16 {
                return Err("Embedded speech exceeds the 16-source snapshot bound".into());
            }
            let ext = Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .ok_or("Missing source extension")?;
            let n = snapshots.len();
            let copy = dir.0.join(format!("speech-pcm-{n}.wav"));
            if ext.eq_ignore_ascii_case("wav") {
                let full = delivery::scoped(w, path, &["wav"])?;
                total += delivery::snapshot(
                    w,
                    &full,
                    &copy,
                    MAX_SNAPSHOT_BYTES.saturating_sub(total),
                )?;
            } else if ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("mov") {
                // Only an actual video source used by the project may enter the embedded
                // decoder; an arbitrary audio path or filename supplied by an MCP request cannot.
                if !project.media_used().iter().any(|id|project.media(*id).is_some_and(|item|
                    matches!(&item.source,picasso_core::MediaSource::Video{path:source} if source==path))){
                    return Err("No approved embedded audio source in the used video media pool".into());
                }
                if embedded_count >= MAX_EMBEDDED {
                    return Err("Embedded speech supports up to four video sources".into());
                }
                let full = delivery::scoped(w, path, &["mp4", "mov"])?;
                let saved = dir.0.join(format!("speech-source-{n}.mov"));
                total += delivery::snapshot(
                    w,
                    &full,
                    &saved,
                    MAX_SNAPSHOT_BYTES.saturating_sub(total),
                )?;
                let pcm = video::embedded_pcm(&saved)?;
                let format = picasso_audio::WavFormat::Pcm24;
                let mut wav = picasso_audio::wav_header(format, 48000, (pcm.len() / 2) as u64)
                    .ok_or("Cannot represent verified embedded audio samples")?;
                picasso_audio::encode_wav(format, &pcm, &mut wav);
                total = total
                    .checked_add(wav.len() as u64)
                    .filter(|n| *n <= MAX_SNAPSHOT_BYTES)
                    .ok_or("Embedded speech exceeds its aggregate snapshot budget")?;
                super::write_new(&copy, &wav)?;
                embedded_count += 1;
            } else {
                return Err("Embedded speech supports scoped PCM WAV or verified embedded MP4/MOV audio only".into());
            }
            snapshots.insert(path.to_owned(), copy.clone());
            std::fs::File::open(copy).map_err(|e|e.to_string())
        };
        let mut output = transcribe_timeline_inner(
            project,
            start,
            end,
            language,
            max_words,
            &mut resolve,
            true,
        )?;
        output["embedded_source_count"] = json!(embedded_count);
        output["snapshot_source_count"] = json!(snapshots.len());
        Ok(output)
    }
}

fn transcribe_timeline_inner(
    project: &Project,
    start: u64,
    end: u64,
    language: Option<&str>,
    max_words: usize,
    resolve: &mut dyn FnMut(&str) -> Result<std::fs::File>,
    converted: bool,
) -> Result<Value> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (project, start, end, language, max_words, resolve, converted);
        Err("This local MCP speech worker requires Linux bubblewrap isolation".into())
    }
    #[cfg(target_os = "linux")]
    {
        use std::time::{Duration, Instant};
        if !(1..=15).contains(&max_words)
            || language.is_some_and(|l| !picasso_asr::languages().iter().any(|v| v == l))
        {
            return Err("Choose 1–15 words per caption and a supported language code, or automatic language detection".into());
        }
        let runtime = isolated::Runtime::from_env()?;
        let wav = if converted {
            audio_tools::render_mix_wav_converted(project, start, end, resolve)?
        } else {
            audio_tools::render_mix_wav(project, start, end, resolve)?
        };
        let pcm = mono_16k(&wav)?;
        let mut position = 0usize;
        let now = Instant::now();
        let transcript = picasso_asr::faster::transcribe_stream_with_launcher(
            &runtime.model,
            &runtime.python,
            pcm.len(),
            language,
            max_words,
            &mut |count| {
                // The validated native reader is exact; use the standard I/O error adapter on invalid requests.
                let next = position
                    .checked_add(count)
                    .and_then(|n| pcm.get(position..n))
                    .ok_or_else(|| std::io::Error::other("Invalid local speech PCM window"))?;
                position += count;
                Ok(next.to_vec())
            },
            &mut |_, _| now.elapsed() < Duration::from_secs(90),
            &mut |python, args| runtime.launch(python, args),
        )
        .map_err(|e| {
            format!("Isolated local speech recognition failed: {e}; no unconfined fallback used")
        })?;
        if position != pcm.len() {
            return Err("Speech engine did not read the complete selected audio".into());
        }
        let cues = frame_cues(&transcript, project, start, end)?;
        Ok(
            json!({"backend":"Faster-Whisper/CTranslate2 CPU","model":runtime.label,
            "language":transcript.language,"start":start,"end":end,
            "audio_mode":if converted{"scoped_av_mix"}else{"scoped_pcm_mix"},
            "cues":cues.iter().map(|c|json!({"start":c.start,"end":c.end,"text":c.text})).collect::<Vec<_>>(),
            "caption_count":cues.len(),
            "note":"Actual local model-aligned word timestamps, rounded to timeline frames. Accuracy is estimated, not phonetic truth; review text and timings before passing cues to create_caption_track. No project edits or network requests."}),
        )
    }
}

#[cfg(all(test, target_os = "linux"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use picasso_asr::{Transcript, cues::Segment};
    #[test]
    fn exact_timeline_frame_cues_are_bounded_and_nonoverlapping() {
        let p = Project::start("Speech cue clock");
        let s = 40;
        let e = 140;
        let transcript = Transcript {
            language: Some("en".into()),
            segments: vec![
                Segment {
                    start: 0.01,
                    end: 0.03,
                    text: "first".into(),
                },
                Segment {
                    start: 0.031,
                    end: 0.09,
                    text: "second".into(),
                },
                Segment {
                    start: 1.0,
                    end: 1.4,
                    text: "third".into(),
                },
            ],
        };
        let cues = frame_cues(&transcript, &p, s, e).unwrap();
        assert_eq!(cues[0].start, s);
        assert!(cues[0].text.contains("first"));
        assert!(cues.windows(2).all(|c| c[0].end <= c[1].start));
        assert!(
            cues.iter()
                .all(|c| c.start >= s && c.end <= e && c.start < c.end)
        );
        let mut wav = picasso_audio::wav_header(picasso_audio::WavFormat::Pcm24, 48000, 4).unwrap();
        picasso_audio::encode_wav(
            picasso_audio::WavFormat::Pcm24,
            &[0.5, 0.5, 0.5, 0.5, 0.5, 0.5, -0.5, -0.5],
            &mut wav,
        );
        let mono = mono_16k(&wav).unwrap();
        assert_eq!(mono.len(), 2);
        assert!((mono[0] - 0.5).abs() < 2e-6 && (mono[1] + 0.5).abs() < 2e-6);
        wav.pop();
        assert!(mono_16k(&wav).is_err());
    }
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires explicit trusted local CT2 runtime/model and independent 16 kHz PCM fixture"]
    fn real_isolated_whisper_captions_from_native_timeline() {
        use picasso_core::{Command, MediaSource, Outcome, TrackKind};
        let path = std::env::var_os("PICASSO_MCP_ASR_TEST_PCM").expect("local fixture");
        let data = std::fs::read(path).unwrap();
        let mono: Vec<_> = data
            .chunks_exact(4)
            .take(6 * 16000)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        assert_eq!(mono.len(), 96000);
        let stereo: Vec<_> = mono.iter().flat_map(|x| [*x; 6]).collect();
        let mut wav =
            picasso_audio::wav_header(picasso_audio::WavFormat::Pcm16, 48000, 288000).unwrap();
        picasso_audio::encode_wav(picasso_audio::WavFormat::Pcm16, &stereo, &mut wav);
        let dir =
            std::env::temp_dir().join(format!("picasso-mcp-local-speech-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let input = dir.join("speech.wav");
        std::fs::write(&input, wav).unwrap();
        let mut p = Project::start("Real local captions");
        let frame = p.fps.nominal();
        let a = p
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .id;
        let Outcome::Media(media) = Command::AddMedia {
            name: "Independent generated dialogue".into(),
            source: MediaSource::Audio {
                path: input.to_string_lossy().into_owned(),
            },
            length: Some(frame * 6),
            default_duration: frame * 6,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!("media")
        };
        Command::AddClip {
            track: a,
            media,
            start: frame,
            duration: Some(frame * 6),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap();
        let before = p.to_json().unwrap();
        let result = transcribe_timeline(&p, frame, frame * 7, Some("en"), 2, &mut |path| {
            assert_eq!(path, input.to_str().unwrap());
            std::fs::File::open(&input).map_err(|e|e.to_string())
        })
        .unwrap();
        eprintln!("{result}");
        let cues = result["cues"].as_array().unwrap();
        assert!(cues.len() >= 2);
        let text = cues
            .iter()
            .map(|c| c["text"].as_str().unwrap())
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        assert!(
            text.contains("video") && text.contains("editing") && text.contains("timing"),
            "{text}"
        );
        let first = cues[0]["start"].as_u64().unwrap();
        assert!((first as i64 - (frame * 3) as i64).abs() <= i64::try_from(frame / 2).unwrap());
        assert!(
            cues.windows(2)
                .all(|w| w[0]["end"].as_u64().unwrap() <= w[1]["start"].as_u64().unwrap())
        );
        assert!(
            cues.iter().all(|c| c["start"].as_u64().unwrap() >= frame
                && c["end"].as_u64().unwrap() <= frame * 7)
        );
        assert_eq!(p.to_json().unwrap(), before);
        std::fs::remove_file(input).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
