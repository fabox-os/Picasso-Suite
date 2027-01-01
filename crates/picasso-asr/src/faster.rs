//! Optional offline Faster-Whisper/CTranslate2 backend, for explicitly selected local model
//! directories. The fixed isolated Python worker receives bounded PCM, never media filenames.
use crate::{cues::Segment, AsrError, Result, Transcript};
use std::{
    ffi::OsStr,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const RATE: usize = 16000;
const MAX_JSON: u64 = 1_048_576;
const WORKER: &str = r#"
import os, sys, json
os.environ['HF_HUB_OFFLINE']='1'
os.environ['TRANSFORMERS_OFFLINE']='1'
import numpy as np
from faster_whisper import WhisperModel
pcm=np.frombuffer(sys.stdin.buffer.read(4*30*16000+4), dtype='<f4').copy()
if len(pcm)>30*16000 or not np.isfinite(pcm).all():
    raise ValueError('invalid audio')
model=WhisperModel(sys.argv[1], device='cpu', compute_type='int8', cpu_threads=4, num_workers=1, local_files_only=True)
segments,info=model.transcribe(pcm, language=sys.argv[2] or None, beam_size=3, word_timestamps=True, condition_on_previous_text=False, vad_filter=False)
words=[]
for segment in segments:
    if segment.text.strip() and not segment.words:
        raise ValueError('model returned text without aligned words')
    for word in segment.words or []:
        words.append({'start':word.start,'end':word.end,'text':word.word})
        if len(words)>10000: raise ValueError('too many words')
print(json.dumps({'language':info.language,'words':words},ensure_ascii=False),flush=True)
"#;

const REQUIRED: [(&str, u64); 4] = [
    ("config.json", 16_000_000),
    ("tokenizer.json", 64_000_000),
    ("preprocessor_config.json", 16_000_000),
    ("model.bin", 5_000_000_000),
];

pub fn is_model_folder(dir: &Path) -> bool {
    REQUIRED.iter().all(|(name, _)| dir.join(name).is_file())
        && ["vocabulary.json", "vocabulary.txt"]
            .iter()
            .any(|name| dir.join(name).is_file())
}

fn verify_file(path: &Path, max: u64) -> Result<()> {
    let path = path.canonicalize()?;
    let meta = path.metadata()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > max {
        return Err(AsrError::msg("Invalid local CTranslate2 model file"));
    }
    Ok(())
}
fn verify_model(dir: &Path) -> Result<std::path::PathBuf> {
    let dir = dir.canonicalize()?;
    if !dir.is_dir() || !is_model_folder(&dir) {
        return Err(AsrError::msg(
            "Choose a complete local CTranslate2 Whisper model folder",
        ));
    }
    for (name, max) in REQUIRED {
        verify_file(&dir.join(name), max)?;
    }
    for name in ["vocabulary.json", "vocabulary.txt"] {
        let file = dir.join(name);
        if file.exists() {
            verify_file(&file, 64_000_000)?;
        }
    }
    Ok(dir)
}

/// Check a selected interpreter without loading audio or weights. No shell or network.
pub fn probe_runtime(python: &Path) -> Result<()> {
    let mut child=Command::new(python).args(["-I","-c","import numpy, ctranslate2; from faster_whisper import WhisperModel; assert callable(WhisperModel.transcribe)"])
        .env("HF_HUB_OFFLINE","1").env("TRANSFORMERS_OFFLINE","1")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e|AsrError::msg(format!("Cannot start Python: {e}")))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) => {
                return if s.success() {
                    Ok(())
                } else {
                    Err(AsrError::msg(
                        "Python requires faster_whisper, ctranslate2 and numpy",
                    ))
                }
            }
            Ok(None) if started.elapsed() < Duration::from_secs(10) => {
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

#[derive(serde::Deserialize)]
struct Words {
    language: String,
    words: Vec<Word>,
}
#[derive(serde::Deserialize)]
struct Word {
    start: f64,
    end: f64,
    text: String,
}
fn parsed(data: &[u8], seconds: f64) -> Result<Transcript> {
    let value: Words = serde_json::from_slice(data)?;
    if value.words.len() > 10000 || !crate::LANGUAGES.contains(&value.language.as_str()) {
        return Err(AsrError::msg("Invalid local Whisper alignment result"));
    }
    let mut words = Vec::new();
    for word in value.words {
        if !word.start.is_finite()
            || !word.end.is_finite()
            || word.start < 0.0
            || word.end < word.start
            || word.start > seconds + 0.2
            || word.end > seconds + 0.2
            || word.text.len() > 1024
        {
            return Err(AsrError::msg("Invalid aligned word time"));
        }
        let start = word.start.min(seconds);
        let end = word.end.min(seconds);
        let text = word.text.trim().to_owned();
        if end > start && !text.is_empty() {
            words.push(Segment { start, end, text });
        }
    }
    Ok(Transcript {
        language: Some(value.language),
        segments: words,
    })
}
/// Alignment can attach seconds of leading/trailing digital silence to a real word.
/// Use only strong evidence of a long near-silent margin in the local PCM to constrain
/// that interval; do not estimate individual word durations or reassign audible speech.
fn trim_long_silence(transcript:&mut Transcript, pcm:&[f32]) {
    const MIN_MARGIN:usize=RATE/5;
    const PAD:usize=RATE/25;
    for word in &mut transcript.segments {
        let start=(word.start*RATE as f64).round() as usize;
        let end=((word.end*RATE as f64).round() as usize).min(pcm.len());
        let Some(samples)=pcm.get(start..end) else{continue;};
        let peak=samples.iter().map(|x|x.abs()).fold(0.0f32,f32::max);
        if peak<0.0001 {continue;}
        // At least 50 dB below the strongest sample in the word; very quiet or noisy
        // material is left alone unless a genuinely long quiet edge is present.
        let threshold=(peak*0.003).max(0.0001);
        let Some(first)=samples.iter().position(|x|x.abs()>threshold) else{continue;};
        let Some(last)=samples.iter().rposition(|x|x.abs()>threshold) else{continue;};
        if first>=MIN_MARGIN {
            word.start=(start+first.saturating_sub(PAD)) as f64/RATE as f64;
        }
        if samples.len().saturating_sub(last+1)>=MIN_MARGIN {
            word.end=(start+(last+1+PAD).min(samples.len())) as f64/RATE as f64;
        }
    }
}

type WorkerLauncher<'a> = dyn FnMut(&Path, &[&OsStr]) -> std::io::Result<Command> + 'a;

fn decode(
    dir: &Path,
    python: &Path,
    pcm: &[f32],
    language: Option<&str>,
    progress: &mut dyn FnMut(f32, &str) -> bool,
    launch: &mut WorkerLauncher<'_>,
) -> Result<Transcript> {
    if pcm.len() > 30 * RATE || pcm.iter().any(|x| !x.is_finite()) {
        return Err(AsrError::msg("Invalid local audio block"));
    }
    if !progress(0.0, "Listening with local Faster-Whisper") {
        return Err(AsrError::msg("cancelled"));
    }
    if pcm.iter().all(|v| v.abs() < 0.0001) {
        return Ok(Transcript {
            language: language.map(str::to_owned),
            segments: Vec::new(),
        });
    }
    // The only worker instructions are the fixed embedded code, verified model path,
    // and validated language. A trusted host may wrap this exact invocation in isolation.
    let arguments = [OsStr::new("-I"), OsStr::new("-c"), OsStr::new(WORKER),
        dir.as_os_str(), OsStr::new(language.unwrap_or(""))];
    let mut child=launch(python,&arguments)?
        .env("HF_HUB_OFFLINE", "1")
        .env("TRANSFORMERS_OFFLINE", "1")
        .env_remove("HF_TOKEN")
        .env_remove("HUGGING_FACE_HUB_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| AsrError::msg(format!("Cannot start local Faster-Whisper worker: {e}")))?;
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AsrError::msg("Cannot open worker pipes"));
    };
    let bytes: Vec<u8> = pcm.iter().flat_map(|x| x.to_le_bytes()).collect();
    let writer = std::thread::spawn(move || input.write_all(&bytes));
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        output
            .take(MAX_JSON + 1)
            .read_to_end(&mut data)
            .map(|_| data)
    });
    let started = Instant::now();
    let status = loop {
        if !progress(0.0, "Listening with local Faster-Whisper")
            || started.elapsed() > Duration::from_secs(300)
        {
            let _ = child.kill();
            let _ = child.wait();
            break Err(AsrError::msg("Local Whisper worker cancelled or timed out"));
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
        return Err(AsrError::msg("Local Faster-Whisper failed: check Python dependencies and compatible local model files"));
    }
    written?;
    if data.len() as u64 > MAX_JSON {
        return Err(AsrError::msg("Local speech output too large"));
    }
    let mut transcript=parsed(&data, pcm.len() as f64 / RATE as f64)?;
    trim_long_silence(&mut transcript,pcm);
    Ok(transcript)
}

/// Group actual attention-aligned word intervals; never estimate word times from character count.
pub fn transcribe_stream(
    dir: &Path,
    python: &Path,
    total: usize,
    language: Option<&str>,
    max_words: usize,
    read_next: &mut dyn FnMut(usize) -> Result<Vec<f32>>,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Transcript> {
    transcribe_stream_with_launcher(dir,python,total,language,max_words,read_next,progress,
        &mut |python,args| {let mut command=Command::new(python);command.args(args);Ok(command)})
}

/// Trusted host integration for a fixed process isolation wrapper. Request arguments must
/// not choose the launcher or interpreter. There is no unconfined fallback on failure.
/// The host receives only the exact existing worker invocation, not arbitrary user code.
#[allow(clippy::too_many_arguments)]
pub fn transcribe_stream_with_launcher(
    dir:&Path, python:&Path, total:usize, language:Option<&str>, max_words:usize,
    read_next:&mut dyn FnMut(usize)->Result<Vec<f32>>,
    progress:&mut dyn FnMut(f32,&str)->bool,
    launch:&mut WorkerLauncher<'_>,
)->Result<Transcript>{
    if language.is_some_and(|l| !crate::LANGUAGES.contains(&l)) {
        return Err(AsrError::msg("Unsupported Whisper language"));
    }
    let dir = verify_model(dir)?;
    let mut output = crate::engine::stream_windows(
        total,
        26 * RATE,
        2 * RATE,
        language,
        read_next,
        &mut |pcm, language, progress| decode(&dir, python, pcm, language, progress, launch),
        progress,
    )?;
    let mut grouped: Vec<Segment> = Vec::new();
    let mut count = 0;
    for word in output.segments {
        if let Some(last) = grouped.last_mut().filter(|last| {
            count < max_words.max(1) && word.end - last.start <= 5.0 && word.start - last.end <= 0.8
        }) {
            last.text.push(' ');
            last.text.push_str(&word.text);
            last.end = last.end.max(word.end);
            count += 1;
        } else {
            grouped.push(word);
            count = 1;
        }
    }
    output.segments = grouped;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_long_local_silence_is_removed_from_model_word_intervals() {
        let mut pcm=vec![0.0;RATE*5];
        pcm[RATE*2..RATE*3].fill(0.4);
        pcm[RATE*4..RATE*4+RATE/2].fill(0.006);
        let mut transcript=Transcript{language:Some("en".into()),segments:vec![
            Segment{start:0.0,end:3.5,text:"spoken".into()},
            Segment{start:3.9,end:4.6,text:"quiet".into()},
            Segment{start:3.5,end:3.8,text:"uncertain".into()},
        ]};
        trim_long_silence(&mut transcript,&pcm);
        assert_eq!((transcript.segments[0].start,transcript.segments[0].end),(1.96,3.04));
        assert_eq!((transcript.segments[1].start,transcript.segments[1].end),(3.9,4.6));
        assert_eq!((transcript.segments[2].start,transcript.segments[2].end),(3.5,3.8));
    }

    #[test]
    fn strict_alignment_times() {
        let t=parsed(br#"{"language":"en","words":[{"start":0.24,"end":0.51,"text":" Hello"},{"start":1.0,"end":1.6,"text":" world"}]}"#,2.0).unwrap();
        assert_eq!(t.segments[0].start, 0.24);
        assert_eq!(t.segments[1].end, 1.6);
        assert_eq!(t.segments[1].text, "world");
        assert!(parsed(
            br#"{"language":"en","words":[{"start":0.5,"end":7,"text":"bad"}]}"#,
            2.0
        )
        .is_err());
    }
    #[test]
    fn missing_runtime_and_weights_refused() {
        let missing = std::env::temp_dir().join("picasso-nonexistent-ct2-model");
        assert!(!is_model_folder(&missing));
        assert!(verify_model(&missing).is_err());
        assert!(probe_runtime(&missing).is_err());
    }
    #[test]
    #[ignore = "requires an explicitly selected local CT2 model, runtime and independent synthetic word clock"]
    fn real_local_ct2_alignment_against_sample_boundaries() -> Result<()> {
        let path = |name: &str| std::env::var_os(name).ok_or_else(|| AsrError::msg(format!("Missing {name}")));
        let dir = path("PICASSO_CT2_TEST_DIR")?;
        let python = path("PICASSO_CT2_TEST_PYTHON")?;
        let audio = std::fs::read(path("PICASSO_CT2_CLOCK_PCM")?)?;
        let truth_data = std::fs::read(path("PICASSO_CT2_CLOCK_JSON")?)?;
        let truth: Vec<Word> = serde_json::from_slice(&truth_data)?;
        let pcm: Vec<f32> = audio.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        assert!(pcm.len()>26*RATE, "fixture crosses the 26-second ownership boundary");
        let mut pos=0;
        probe_runtime(Path::new(&python))?;
        let output=transcribe_stream(Path::new(&dir),Path::new(&python),pcm.len(),Some("en"),1,
            &mut |n|{let v=pcm[pos..pos+n].to_vec();pos+=n;Ok(v)},&mut |_,_|true)?;
        assert_eq!(pos,pcm.len());
        let normalize=|s:&str| s.chars().filter(|c|c.is_alphabetic()).flat_map(char::to_lowercase).collect::<String>();
        eprintln!("Actual: {:?}",output.segments);
        let mut matched=0;
        let mut total_error=0.0f64;
        let mut maximum=0.0f64;
        for expected in &truth {
            let matching:Vec<_>=output.segments.iter().filter(|word|normalize(&word.text)==normalize(&expected.text)).collect();
            if matching.len()!=1 {
                eprintln!("{}: {} matches",expected.text,matching.len());
                continue;
            }
            let actual=matching[0];
            let ds=(actual.start-expected.start).abs();
            let de=(actual.end-expected.end).abs();
            eprintln!("{}: start error {ds:.3}s, end error {de:.3}s",expected.text);
            matched+=1;
            total_error+=ds+de;
            maximum=maximum.max(ds).max(de);
        }
        let mean=total_error/(2*matched).max(1) as f64;
        eprintln!("{matched}/{} words matched, mean boundary error {mean:.3}s, max {maximum:.3}s",truth.len());
        // Timestamp estimations are not phonetic truth; the tolerance is deliberately
        // in seconds, and all words must remain present across the overlap ownership seam.
        assert_eq!(matched,truth.len());
        assert!(mean<0.35 && maximum<1.0,"mean {mean:.3}, maximum {maximum:.3}");
        let cues=crate::cues::pack_model_segments(&output.segments);
        assert!(cues.windows(2).all(|p|p[0].end_ms<=p[1].start_ms));
        assert_eq!(cues.len(),truth.len());
        Ok(())
    }

    #[test]
    #[ignore = "requires explicit real local CT2 model, runtime and 16kHz mono f32 fixture"]
    fn real_local_ct2_word_alignment() -> Result<()> {
        let dir = std::env::var_os("PICASSO_CT2_TEST_DIR")
            .ok_or_else(|| AsrError::msg("Missing model path"))?;
        let python = std::env::var_os("PICASSO_CT2_TEST_PYTHON")
            .ok_or_else(|| AsrError::msg("Missing Python path"))?;
        let audio = std::env::var_os("PICASSO_CT2_TEST_PCM")
            .ok_or_else(|| AsrError::msg("Missing audio path"))?;
        let data = std::fs::read(audio)?;
        let mut pos = 0;
        let pcm: Vec<f32> = data
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        probe_runtime(Path::new(&python))?;
        let result = transcribe_stream(
            Path::new(&dir),
            Path::new(&python),
            pcm.len(),
            Some("en"),
            3,
            &mut |n| {
                let v = pcm[pos..pos + n].to_vec();
                pos += n;
                Ok(v)
            },
            &mut |_, _| true,
        )?;
        let text = result
            .segments
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        eprintln!("{text}");
        assert!(text.to_lowercase().contains("video"), "{text}");
        assert!(result.segments.len() >= 2);
        assert!(result
            .segments
            .iter()
            .all(|s| s.start >= 0.0 && s.end > s.start && s.end <= pcm.len() as f64 / RATE as f64));
        Ok(())
    }
}
