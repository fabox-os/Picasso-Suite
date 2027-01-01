//! Optional, anonymous local speaker diarization using the official Sherpa-ONNX offline API:
//! https://k2-fsa.github.io/sherpa/onnx/speaker-diarization/python.html
//! No speaker recognition/identity matching, no account, cloud, installation or download at
//! runtime. The user explicitly chooses the Python runtime and two local ONNX models. All
//! samples stay in one bounded recording so clustering is consistent across the subtitle range.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use crate::{AsrError, Result};

const RATE: usize = 16000;
/// Fifteen minutes in one recording (about 58 MB mono f32); do not silently relabel chunks.
pub const MAX_DIARIZATION_SAMPLES: usize = 15 * 60 * RATE;
const MAX_MODEL_BYTES: u64 = 512 * 1024 * 1024;
const MAX_OUTPUT: u64 = 2 * 1024 * 1024;
const MAX_SPANS: usize = 32768;

// The worker calls the local public API, receives exactly bounded mono PCM and returns only
// anonymous intervals. CPU execution is explicit; no hosted inference or automatic models.
const WORKER: &str = r#"
import os, sys, json
os.environ['HF_HUB_OFFLINE'] = '1'
os.environ['TRANSFORMERS_OFFLINE'] = '1'
import numpy as np
import sherpa_onnx as sh
segmentation, embedding, speakers, max_samples = sys.argv[1:]
max_samples = int(max_samples)
raw = sys.stdin.buffer.read(4 * max_samples + 4)
if not raw or len(raw) % 4 or len(raw) > 4 * max_samples:
    raise ValueError('invalid PCM size')
pcm = np.frombuffer(raw, dtype='<f4').copy()
config = sh.OfflineSpeakerDiarizationConfig(
    segmentation=sh.OfflineSpeakerSegmentationModelConfig(
        pyannote=sh.OfflineSpeakerSegmentationPyannoteModelConfig(model=segmentation),
        num_threads=2, provider='cpu'),
    embedding=sh.SpeakerEmbeddingExtractorConfig(model=embedding, num_threads=2, provider='cpu'),
    clustering=sh.FastClusteringConfig(num_clusters=int(speakers), threshold=0.5),
    min_duration_on=0.25, min_duration_off=0.35)
if not config.validate():
    raise ValueError('incompatible local model configuration')
diarizer = sh.OfflineSpeakerDiarization(config)
if diarizer.sample_rate != 16000:
    raise ValueError('model requires unsupported sample rate')
segments = diarizer.process(pcm).sort_by_start_time()
if len(segments) > 32768:
    raise ValueError('too many speaker segments')
print(json.dumps([{'start':float(s.start),'end':float(s.end),'speaker':int(s.speaker)} for s in segments], allow_nan=False), flush=True)
"#;

/// An anonymous within-recording speaker cluster. The number is not a real-world identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeakerSpan {
    pub start: f64,
    pub end: f64,
    pub speaker: u16,
}

#[derive(serde::Deserialize)]
struct RawSpan {
    start: f64,
    end: f64,
    speaker: u16,
}

/// Validate explicit local files, allowing safely resolved Hugging Face model symlinks.
pub fn validate_models(segmentation: &Path, embedding: &Path) -> Result<(PathBuf, PathBuf)> {
    let checked = |path: &Path, name: &str| -> Result<PathBuf> {
        if path.extension().and_then(|s| s.to_str()).is_none_or(|s| !s.eq_ignore_ascii_case("onnx")) {
            return Err(AsrError::msg(format!("Choose an ONNX {name} file")));
        }
        let path = path.canonicalize().map_err(|e| AsrError::msg(format!("Cannot open {name}: {e}")))?;
        let meta = path.metadata()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_MODEL_BYTES {
            return Err(AsrError::msg(format!("Invalid or oversized {name} model")));
        }
        Ok(path)
    };
    let segmentation = checked(segmentation, "segmentation")?;
    let embedding = checked(embedding, "speaker embedding")?;
    if segmentation == embedding {
        return Err(AsrError::msg("Choose separate segmentation and speaker embedding models"));
    }
    Ok((segmentation, embedding))
}

/// Check that the selected Python exposes actual offline speaker diarization, not merely ASR.
pub fn probe_runtime(python: &Path) -> Result<()> {
    let mut child = Command::new(python)
        .args(["-I", "-c", "import numpy,sherpa_onnx as s; assert callable(s.OfflineSpeakerDiarization) and callable(s.OfflineSpeakerDiarizationConfig) and callable(s.SpeakerEmbeddingExtractorConfig)"])
        .env("HF_HUB_OFFLINE", "1")
        .env("TRANSFORMERS_OFFLINE", "1")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map_err(|e| AsrError::msg(format!("Cannot start local Python: {e}")))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return if status.success() {
                Ok(())
            } else {
                Err(AsrError::msg("Python does not provide usable numpy and Sherpa-ONNX offline speaker diarization"))
            },
            Ok(None) if start.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AsrError::msg("Local diarization runtime check timed out or failed"));
            }
        }
    }
}

fn normalize_spans(mut spans: Vec<RawSpan>, seconds: f64) -> Result<Vec<SpeakerSpan>> {
    if spans.len() > MAX_SPANS {
        return Err(AsrError::msg("Too many diarization segments"));
    }
    for span in &mut spans {
        if !span.start.is_finite() || !span.end.is_finite() || span.start < 0.0
            || span.end <= span.start || span.end > seconds + 0.15 || span.speaker > 255 {
            return Err(AsrError::msg("Invalid local diarization segment"));
        }
        span.end = span.end.min(seconds);
    }
    spans.retain(|span| span.end > span.start);
    spans.sort_by(|a,b| a.start.total_cmp(&b.start).then_with(|| a.end.total_cmp(&b.end)).then(a.speaker.cmp(&b.speaker)));
    let mut labels = std::collections::BTreeMap::new();
    let mut result = Vec::with_capacity(spans.len());
    for span in spans {
        let next = labels.len() as u16 + 1;
        let speaker = *labels.entry(span.speaker).or_insert(next);
        result.push(SpeakerSpan {start:span.start,end:span.end,speaker});
    }
    Ok(result)
}

/// Attribute a cue only if one anonymous speaker clearly dominates its interval. Overlap or no
/// coverage is left unlabelled, rather than inventing a speaker. Repeated overlapping segments
/// for the same cluster count only once.
pub fn speaker_for_interval(spans: &[SpeakerSpan], start: f64, end: f64) -> Option<u16> {
    if !start.is_finite() || !end.is_finite() || end <= start { return None; }
    let duration = end - start;
    let mut intervals: std::collections::BTreeMap<u16, Vec<(f64,f64)>> = std::collections::BTreeMap::new();
    for span in spans.iter().filter(|s| s.speaker>0 && s.start.is_finite() && s.end.is_finite()) {
        let a = span.start.max(start);
        let b = span.end.min(end);
        if b>a { intervals.entry(span.speaker).or_default().push((a,b)); }
    }
    let mut coverage = Vec::new();
    for (speaker, mut pieces) in intervals {
        pieces.sort_by(|a,b| a.0.total_cmp(&b.0));
        let mut covered = 0.0;
        let mut last = start;
        for (a,b) in pieces {
            covered += (b-a.max(last)).max(0.0);
            last = last.max(b);
        }
        coverage.push((speaker,covered));
    }
    coverage.sort_by(|a,b| b.1.total_cmp(&a.1));
    let &(speaker,best) = coverage.first()?;
    let second = coverage.get(1).map_or(0.0, |v| v.1);
    (best >= duration*0.5 && second <= duration*0.20 && best-second >= duration*0.15).then_some(speaker)
}

/// Runs a single bounded local recording, keeping cluster numbers consistent across it.
/// The audio decoder must supply exactly the requested mono 16 kHz samples. The callback
/// can cancel while buffering or while the child is processing; the child is always reaped.
pub fn diarize_stream(
    segmentation: &Path,
    embedding: &Path,
    python: &Path,
    total: usize,
    expected_speakers: Option<u16>,
    read_next: &mut dyn FnMut(usize) -> Result<Vec<f32>>,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Vec<SpeakerSpan>> {
    if total == 0 || total > MAX_DIARIZATION_SAMPLES {
        return Err(AsrError::msg("Local speaker diarization is limited to 15 minutes per subtitle range"));
    }
    if expected_speakers.is_some_and(|n| !(1..=16).contains(&n)) {
        return Err(AsrError::msg("Choose automatic or 1–16 anonymous speakers"));
    }
    let (segmentation, embedding) = validate_models(segmentation, embedding)?;
    probe_runtime(python)?;
    let mut bytes = Vec::with_capacity(total*4);
    let mut read = 0;
    let mut audible = false;
    while read < total {
        if !progress(0.25 * read as f32 / total as f32, "Reading local audio for speaker changes") {
            return Err(AsrError::msg("cancelled"));
        }
        let n = (total-read).min(10*RATE);
        let block = read_next(n)?;
        if block.len()!=n { return Err(AsrError::msg("Incomplete audio for speaker diarization")); }
        for sample in block {
            let sample = if sample.is_finite() { sample.clamp(-1.0,1.0) } else {0.0};
            audible |= sample.abs()>0.0001;
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        read+=n;
    }
    if !audible {return Ok(Vec::new());}
    if !progress(0.25,"Detecting speaker changes locally") {return Err(AsrError::msg("cancelled"));}
    let mut child=Command::new(python)
        .args(["-I","-c",WORKER])
        .arg(segmentation).arg(embedding)
        .arg(expected_speakers.map_or(-1i32, i32::from).to_string())
        .arg(MAX_DIARIZATION_SAMPLES.to_string())
        .env("HF_HUB_OFFLINE","1").env("TRANSFORMERS_OFFLINE","1")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|e|AsrError::msg(format!("Cannot start local diarization: {e}")))?;
    let Some(mut input)=child.stdin.take() else {
        let _=child.kill();let _=child.wait();
        return Err(AsrError::msg("Cannot open local diarization input"));
    };
    let Some(output)=child.stdout.take() else {
        let _=child.kill();let _=child.wait();
        return Err(AsrError::msg("Cannot open local diarization output"));
    };
    let writer=std::thread::spawn(move || input.write_all(&bytes));
    let reader=std::thread::spawn(move || {
        let mut data=Vec::new();
        output.take(MAX_OUTPUT+1).read_to_end(&mut data).map(|_|data)
    });
    let started=Instant::now();
    let status=loop {
        if !progress(0.25,"Detecting speaker changes locally (CPU)") || started.elapsed()>Duration::from_secs(600) {
            let _=child.kill();let _=child.wait();
            break Err(AsrError::msg("Local diarization cancelled or timed out"));
        }
        match child.try_wait() {
            Ok(Some(s))=>break Ok(s),
            Ok(None)=>std::thread::sleep(Duration::from_millis(50)),
            Err(e)=>{let _=child.kill();let _=child.wait();break Err(e.into());}
        }
    };
    let written=writer.join().map_err(|_|AsrError::msg("Local diarization input failed"))?;
    let data=reader.join().map_err(|_|AsrError::msg("Local diarization output failed"))??;
    if !status?.success(){return Err(AsrError::msg("Local diarization failed; verify the Sherpa-ONNX segmentation and speaker embedding models"));}
    written?;
    if data.len() as u64>MAX_OUTPUT{return Err(AsrError::msg("Local diarization output too large"));}
    let spans=normalize_spans(serde_json::from_slice(&data)?,total as f64/RATE as f64)?;
    if !progress(1.0,"Local speaker changes detected"){return Err(AsrError::msg("cancelled"));}
    Ok(spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anonymous_labels_are_normalized_and_ambiguity_is_unlabelled() -> Result<()> {
        let s=normalize_spans(vec![
            RawSpan{start:2.0,end:3.0,speaker:9},
            RawSpan{start:0.0,end:1.0,speaker:4},
            RawSpan{start:0.6,end:1.5,speaker:4},
            RawSpan{start:3.0,end:4.03,speaker:4},
        ],4.0)?;
        assert_eq!(s[0].speaker,1);
        assert_eq!(s[2].speaker,2);
        assert_eq!(s[3].end,4.0);
        assert_eq!(speaker_for_interval(&s,0.0,1.5),Some(1));
        assert_eq!(speaker_for_interval(&s,2.0,3.0),Some(2));
        assert_eq!(speaker_for_interval(&s,1.5,2.0),None);
        assert_eq!(speaker_for_interval(&s,2.0,4.0),None);
        assert!(normalize_spans(vec![RawSpan{start:1.0,end:0.0,speaker:1}],2.0).is_err());
        Ok(())
    }

    #[test]
    fn missing_models_and_runtime_fail_explicitly() {
        let path=std::env::temp_dir().join("picasso-impossible-diarization-test-model.onnx");
        assert!(validate_models(&path,&path).is_err());
        assert!(probe_runtime(&path).is_err());
        assert!(diarize_stream(&path,&path,&path,MAX_DIARIZATION_SAMPLES+1,None,&mut |_|Ok(Vec::new()),&mut |_,_|true).is_err());
    }

    /// Use explicitly installed official model assets and generated two-voice test PCM.
    #[test]
    #[ignore="requires explicit local Sherpa-ONNX diarization runtime and model fixtures"]
    fn real_local_two_voice_audio_is_diarized() -> Result<()> {
        let env=|name|std::env::var_os(name).map(PathBuf::from).ok_or_else(||AsrError::msg(format!("Missing {name}")));
        let segmentation=env("PICASSO_DIARIZATION_TEST_SEGMENTATION")?;
        let embedding=env("PICASSO_DIARIZATION_TEST_EMBEDDING")?;
        let python=env("PICASSO_DIARIZATION_TEST_PYTHON")?;
        let audio=std::fs::read(env("PICASSO_DIARIZATION_TEST_PCM")?)?;
        let pcm:Vec<f32>=audio.chunks_exact(4).map(|v|f32::from_le_bytes([v[0],v[1],v[2],v[3]])).collect();
        for expected in [None, Some(2)] {
            let mut at=0;
            let spans=diarize_stream(&segmentation,&embedding,&python,pcm.len(),expected,&mut |n| {
                let block=pcm[at..at+n].to_vec();at+=n;Ok(block)
            },&mut |_,_|true)?;
            eprintln!("Actual speaker spans ({expected:?}): {spans:?}");
            // Fixture is A 0–5, B 6–11, A 12–17, B 18–23 seconds. Labels only
            // need to be consistent within this recording, not identify people.
            let a=speaker_for_interval(&spans,0.5,4.5);
            let b=speaker_for_interval(&spans,6.5,10.5);
            assert!(a.is_some() && b.is_some() && a!=b,"{spans:?}");
            assert_eq!(speaker_for_interval(&spans,12.5,16.5),a);
            assert_eq!(speaker_for_interval(&spans,18.5,22.5),b);
        }
        Ok(())
    }
}
