//! Optional local Sherpa-ONNX Parakeet TDT backend. No installation or network requests.
//! Python and the model are user-supplied; the fixed worker receives only bounded PCM on stdin.
use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use crate::{cues::Segment, AsrError, Result, Transcript};

const RATE: usize = 16000;
const WORKER: &str = r#"
import sys, json, os
os.environ['HF_HUB_OFFLINE'] = '1'
os.environ['TRANSFORMERS_OFFLINE'] = '1'
import numpy as np
import sherpa_onnx
p = sys.argv[1:]
pcm = np.frombuffer(sys.stdin.buffer.read(4 * 30 * 16000 + 4), dtype='<f4').copy()
if len(pcm) > 30 * 16000:
    raise ValueError('oversized audio input')
r = sherpa_onnx.OfflineRecognizer.from_transducer(*p, model_type='nemo_transducer', num_threads=2, provider='cpu')
s = r.create_stream()
s.accept_waveform(16000, pcm)
r.decode_stream(s)
v = s.result
print(json.dumps({'text': v.text, 'tokens': v.tokens, 'timestamps':v.timestamps, 'durations':v.durations}), flush=True)
"#;

const FILES: [(&str, u64); 4] = [
    ("encoder.int8.onnx", 2_000_000_000),
    ("decoder.int8.onnx", 500_000_000),
    ("joiner.int8.onnx", 500_000_000),
    ("tokens.txt", 8_000_000),
];

pub fn is_model_folder(dir: &Path) -> bool {
    FILES.iter().all(|(name, _)| dir.join(name).is_file())
}

fn model_files(dir: &Path) -> Result<Vec<std::path::PathBuf>> {
    FILES
        .iter()
        .map(|(name, max)| {
            let path = dir.join(name).canonicalize()?;
            let meta = path.metadata()?;
            // Canonical regular files also support explicitly chosen Hugging Face snapshot symlinks.
            if !meta.is_file() || meta.len() == 0 || meta.len() > *max {
                return Err(AsrError::msg(format!("Invalid local model file: {name}")));
            }
            Ok(path)
        })
        .collect()
}

#[derive(serde::Deserialize)]
struct Timings {
    text: String,
    tokens: Vec<String>,
    timestamps: Vec<f64>,
    durations: Vec<f64>,
}

/// Build word intervals from TDT's actual token starts and durations, not interpolated text.
fn timed_words(v: Timings, seconds: f64) -> Result<Vec<Segment>> {
    if v.tokens.len() != v.timestamps.len()
        || v.tokens.len() != v.durations.len()
        || v.tokens.len() > 10000
    {
        return Err(AsrError::msg(
            "The local model did not return valid token timestamps",
        ));
    }
    let mut result: Vec<Segment> = Vec::new();
    for ((token, start), duration) in v.tokens.into_iter().zip(v.timestamps).zip(v.durations) {
        if !start.is_finite()
            || !duration.is_finite()
            || start < 0.0
            || duration < 0.0
            || start > seconds + 0.2
        {
            return Err(AsrError::msg("Invalid model token time"));
        }
        let end = (start + duration).min(seconds);
        let first = token.starts_with(char::is_whitespace) || token.starts_with('▁');
        let token = token.trim_start().trim_start_matches('▁');
        if token.is_empty() {
            continue;
        }
        if let Some(last) = result.last_mut().filter(|_| !first) {
            last.text.push_str(token);
            last.end = last.end.max(end);
        } else if start < seconds {
            result.push(Segment {
                start,
                end,
                text: token.to_string(),
            });
        }
    }
    result.retain(|w| w.end > w.start);
    if !v.text.trim().is_empty() && result.is_empty() {
        return Err(AsrError::msg(
            "The local model returned text without usable token times",
        ));
    }
    Ok(result)
}

/// Explicit per-machine selection wins; an environment override or system Python is fallback.
pub fn runtime_path(selected: Option<&Path>) -> std::path::PathBuf {
    selected
        .map(Path::to_path_buf)
        .or_else(|| {
            std::env::var_os("PICASSO_SHERPA_PYTHON")
                .filter(|p| !p.is_empty())
                .map(Into::into)
        })
        .unwrap_or_else(|| "python3".into())
}

/// Check the chosen interpreter without loading audio or a model. Bounded and no shell.
pub fn probe_runtime(python: &Path) -> Result<()> {
    let mut child = Command::new(python)
        .args(["-I", "-c", "import numpy, sherpa_onnx; assert callable(sherpa_onnx.OfflineRecognizer.from_transducer)"])
        .env("HF_HUB_OFFLINE", "1").env("TRANSFORMERS_OFFLINE", "1")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map_err(|e| AsrError::msg(format!("Cannot start Python: {e}")))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(())
                } else {
                    Err(AsrError::msg(
                        "Python does not provide usable sherpa_onnx and numpy",
                    ))
                }
            }
            Ok(None) if start.elapsed() < Duration::from_secs(10) => {
                std::thread::sleep(Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AsrError::msg("Python runtime check timed out or failed"));
            }
        }
    }
}

fn decode(
    python: &Path,
    files: &[std::path::PathBuf],
    pcm: &[f32],
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Transcript> {
    let seconds = pcm.len() as f64 / RATE as f64;
    if pcm.len() > 30 * RATE {
        return Err(AsrError::msg("Audio block too large"));
    }
    if !progress(0.0, "Listening with local Parakeet") {
        return Err(AsrError::msg("cancelled"));
    }
    if pcm.iter().all(|v| v.abs() < 0.0001) {
        return Ok(Transcript {
            language: None,
            segments: Vec::new(),
        });
    }
    let mut child = Command::new(python)
        .args(["-I", "-c", WORKER])
        .args(files)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            AsrError::msg(format!(
                "Cannot start optional local Python/Sherpa-ONNX runtime: {e}"
            ))
        })?;
    let Some(mut input) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AsrError::msg("Cannot open worker input"));
    };
    let Some(output) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AsrError::msg("Cannot open worker output"));
    };
    let bytes: Vec<u8> = pcm.iter().flat_map(|x| x.to_le_bytes()).collect();
    let writer = std::thread::spawn(move || input.write_all(&bytes));
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        output.take(1_048_577).read_to_end(&mut data).map(|_| data)
    });
    let started = Instant::now();
    let status = loop {
        if !progress(0.0, "Listening with local Parakeet")
            || started.elapsed() > Duration::from_secs(180)
        {
            let _ = child.kill();
            let _ = child.wait();
            break Err(AsrError::msg("Local speech worker cancelled or timed out"));
        }
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(e.into());
            }
        }
    };
    let written = writer
        .join()
        .map_err(|_| AsrError::msg("Local speech input failed"))?;
    let data = reader
        .join()
        .map_err(|_| AsrError::msg("Local speech output failed"))??;
    if !status?.success() {
        return Err(AsrError::msg(
            "Local Parakeet worker failed: check Python with sherpa_onnx and numpy, and compatible int8 model files",
        ));
    }
    written?;
    if data.len() > 1_048_576 {
        return Err(AsrError::msg("Local speech output too large"));
    }
    let timing = serde_json::from_slice::<Timings>(&data)?;
    Ok(Transcript {
        language: None,
        segments: timed_words(timing, seconds)?,
    })
}

/// Transcribe bounded overlapping blocks. Word grouping preserves the model's outer times.
pub fn transcribe_stream(
    dir: &Path,
    python: &Path,
    total: usize,
    max_words: usize,
    read_next: &mut dyn FnMut(usize) -> Result<Vec<f32>>,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Transcript> {
    let files = model_files(dir)?;
    let mut transcript = crate::engine::stream_windows(
        total,
        26 * RATE,
        2 * RATE,
        None,
        read_next,
        &mut |pcm, _, progress| decode(python, &files, pcm, progress),
        progress,
    )?;
    let mut grouped: Vec<Segment> = Vec::new();
    let mut words = 0;
    for word in transcript.segments {
        if let Some(last) = grouped.last_mut().filter(|last| {
            words < max_words.max(1) && word.end - last.start <= 5.0 && word.start - last.end <= 0.8
        }) {
            last.text.push(' ');
            last.text.push_str(&word.text);
            last.end = last.end.max(word.end);
            words += 1;
        } else {
            grouped.push(word);
            words = 1;
        }
    }
    transcript.segments = grouped;
    Ok(transcript)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn word_times_are_model_token_intervals() -> Result<()> {
        let t = Timings {
            text: "Hello world!".into(),
            tokens: vec![" Hel".into(), "lo".into(), " world".into(), "!".into()],
            timestamps: vec![0.1, 0.2, 0.8, 1.1],
            durations: vec![0.1, 0.1, 0.3, 0.1],
        };
        let w = timed_words(t, 2.0)?;
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].text, "Hello");
        assert!((w[0].end - 0.3).abs() < 1e-8);
        assert_eq!(w[1].text, "world!");
        assert!((w[1].start - 0.8).abs() < 1e-8);
        assert!((w[1].end - 1.2).abs() < 1e-8);
        Ok(())
    }
    #[test]
    fn refuses_text_without_model_timestamps() {
        assert!(timed_words(
            Timings {
                text: "word".into(),
                tokens: vec!["word".into()],
                timestamps: vec![],
                durations: vec![]
            },
            1.0
        )
        .is_err());
    }
    #[test]
    fn missing_runtime_is_reported() {
        let missing = std::env::temp_dir().join("picasso-impossible-python-runtime");
        assert_eq!(runtime_path(Some(&missing)), missing);
        assert!(probe_runtime(&missing).is_err());
    }
    /// Real local model test. The developer supplies model directory and 16 kHz f32 PCM.
    #[test]
    #[ignore = "requires installed optional runtime and actual Parakeet TDT model"]
    fn real_local_model_has_timed_words() -> Result<()> {
        let dir = std::env::var_os("PICASSO_PARAKEET_TEST_DIR")
            .ok_or_else(|| AsrError::msg("Missing local model folder"))?;
        let audio = std::env::var_os("PICASSO_PARAKEET_TEST_PCM")
            .ok_or_else(|| AsrError::msg("Missing test PCM"))?;
        let bytes = std::fs::read(audio)?;
        let pcm: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|p| f32::from_le_bytes([p[0], p[1], p[2], p[3]]))
            .collect();
        let python = std::env::var_os("PICASSO_SHERPA_PYTHON")
            .map(std::path::PathBuf::from)
            .ok_or_else(|| AsrError::msg("Missing explicit test Python path"))?;
        let selected = runtime_path(Some(&python));
        assert_eq!(selected, python);
        probe_runtime(&selected)?;
        let mut at = 0;
        let output = transcribe_stream(
            Path::new(&dir),
            &selected,
            pcm.len(),
            6,
            &mut |n| {
                let b = at + n;
                let block = pcm[at..b].to_vec();
                at = b;
                Ok(block)
            },
            &mut |_, _| true,
        )?;
        assert!(output.segments.len() >= 2);
        let text = output
            .segments
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(text.to_lowercase().contains("country"), "{text}");
        assert!(output
            .segments
            .iter()
            .all(|s| s.start >= 0.0 && s.end > s.start && s.end <= pcm.len() as f64 / 16000.0));
        Ok(())
    }
}
