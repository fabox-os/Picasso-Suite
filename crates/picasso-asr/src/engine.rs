//! The model and the loop that reads a whole sound with it: the sound is taken in windows of 30
//! seconds; for each the model is shown its spectrogram and says what it hears, with times (the
//! rules of [`crate::rules`] keep those in order); the next window starts where the last thing
//! said ended. The language is the one asked for, or what the model hears in the first speech.

use std::io::Read;
use std::path::Path;

use candle_core::{Device, IndexOp, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::whisper as m;

use crate::cues::{self, Segment, Window, WINDOW_SECONDS};
use crate::mel::{self, FRAMES_PER_SECOND, SAMPLE_RATE, WINDOW_FRAMES};
use crate::rules::Rules;
use crate::tokens::Tokens;
use crate::{AsrError, Result};

/// The most tokens one window may say.
const MAX_TOKENS: usize = 224;
/// A tail of the sound shorter than this many columns (1.5 seconds) is not read on its own.
const TAIL_FRAMES: usize = 150;
/// A window quieter than this (RMS) is not read: the model makes up words for silence.
const SILENCE: f32 = 0.002;

const MAX_CONFIG_BYTES: u64 = 1_048_576;
const MAX_TOKENIZER_BYTES: u64 = 16_777_216;
const MAX_MODEL_BYTES: u64 = 7_000_000_000;
const MAX_HEADER_BYTES: u64 = 16_777_216;

fn model_file(dir: &Path, name: &str, limit: u64) -> Result<std::fs::File> {
    let path = dir.join(name);
    let meta = std::fs::symlink_metadata(&path)?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() == 0 || meta.len() > limit {
        return Err(AsrError::msg(format!(
            "{name}: expected a regular local file within the size limit (no symlinks)"
        )));
    }
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() != meta.len() {
        return Err(AsrError::msg("model file changed while opening"));
    }
    Ok(file)
}

fn model_text(dir: &Path, name: &str, limit: u64) -> Result<String> {
    let mut text = String::new();
    model_file(dir, name, limit)?
        .take(limit + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > limit {
        return Err(AsrError::msg("model text file exceeds its limit"));
    }
    Ok(text)
}

fn validate_config(config: &m::Config) -> Result<()> {
    // Official tiny/base/small/medium/large/turbo architectures only; prevent malformed
    // configurations from allocating unbounded attention matrices or unsupported mel shapes.
    let valid_heads =
        |heads: usize| heads > 0 && heads <= 20 && config.d_model.is_multiple_of(heads);
    if !matches!(config.num_mel_bins, 80 | 128)
        || config.max_source_positions != 1500
        || !(256..=1280).contains(&config.d_model)
        || !valid_heads(config.encoder_attention_heads)
        || !valid_heads(config.decoder_attention_heads)
        || !(1..=32).contains(&config.encoder_layers)
        || !(1..=32).contains(&config.decoder_layers)
        || !(51864..=52000).contains(&config.vocab_size)
        || !(128..=448).contains(&config.max_target_positions)
        || config
            .suppress_tokens
            .iter()
            .any(|v| *v as usize >= config.vocab_size)
    {
        return Err(AsrError::msg(
            "unsupported or unsafe Whisper model configuration",
        ));
    }
    Ok(())
}

/// Read and validate a safetensors header before allocating the model's weight buffer.
fn check_weights(file: &mut std::fs::File) -> Result<u64> {
    let len = file.metadata()?.len();
    let mut size = [0u8; 8];
    file.read_exact(&mut size)?;
    let header_len = u64::from_le_bytes(size);
    if header_len == 0 || header_len > MAX_HEADER_BYTES || header_len + 8 > len {
        return Err(AsrError::msg("invalid model safetensors header"));
    }
    let mut header = vec![0u8; header_len as usize];
    file.read_exact(&mut header)?;
    let json: serde_json::Value = serde_json::from_slice(&header)?;
    let tensors = json
        .as_object()
        .ok_or_else(|| AsrError::msg("weight header has no tensors"))?;
    if tensors.len() > 10_000 {
        return Err(AsrError::msg("too many model tensors"));
    }
    let mut values = 0u64;
    let payload = len - 8 - header_len;
    for (name, tensor) in tensors {
        if name == "__metadata__" {
            continue;
        }
        let dtype = tensor["dtype"]
            .as_str()
            .ok_or_else(|| AsrError::msg("model tensor type missing"))?;
        let width = match dtype {
            "F32" => 4,
            "F16" | "BF16" => 2,
            _ => return Err(AsrError::msg("unsupported Whisper tensor type")),
        };
        let shape = tensor["shape"]
            .as_array()
            .ok_or_else(|| AsrError::msg("missing tensor shape"))?;
        if shape.len() > 5 {
            return Err(AsrError::msg("invalid model tensor rank"));
        }
        let elements = shape
            .iter()
            .try_fold(1u64, |acc, d| acc.checked_mul(d.as_u64()?))
            .ok_or_else(|| AsrError::msg("invalid model tensor dimensions"))?;
        let offsets = tensor["data_offsets"]
            .as_array()
            .ok_or_else(|| AsrError::msg("missing model tensor offsets"))?;
        if offsets.len() != 2 {
            return Err(AsrError::msg("invalid model tensor offsets"));
        }
        let a = offsets[0]
            .as_u64()
            .ok_or_else(|| AsrError::msg("invalid tensor offset"))?;
        let b = offsets[1]
            .as_u64()
            .ok_or_else(|| AsrError::msg("invalid tensor offset"))?;
        if b > payload
            || elements.checked_mul(width).is_none()
            || b.checked_sub(a) != elements.checked_mul(width)
        {
            return Err(AsrError::msg("model tensor exceeds weight file"));
        }
        values = values
            .checked_add(elements)
            .ok_or_else(|| AsrError::msg("model is too large"))?;
        if values > 1_700_000_000 {
            return Err(AsrError::msg("model parameter count exceeds Whisper Large"));
        }
    }
    if values == 0 {
        return Err(AsrError::msg("no model tensors"));
    }
    // Candle runs these models as f32. Keep enough RAM for source weights, converted model,
    // and inference workspace; avoid starting a giant CPU model that the host cannot hold.
    #[cfg(target_os = "linux")]
    if let Ok(info) = std::fs::read_to_string("/proc/meminfo") {
        let available = info
            .lines()
            .find(|line| line.starts_with("MemAvailable:"))
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u64>().ok())
            .map(|kb| kb.saturating_mul(1024));
        let needed = len
            .saturating_add(values.saturating_mul(4))
            .saturating_add(384 * 1024 * 1024);
        if available.is_some_and(|ram| needed > ram) {
            return Err(AsrError::msg(
                "not enough available memory for this Whisper model; use a smaller one",
            ));
        }
    }
    Ok(len)
}

#[derive(Clone, Debug)]
struct Decode {
    tokens: Vec<u32>,
    average_logprob: f32,
    stuck: bool,
    ended: bool,
}
impl Decode {
    fn retry(&self) -> bool {
        self.stuck || !self.ended || self.average_logprob < -1.0
    }
    fn score(&self) -> f32 {
        self.average_logprob
            - if self.stuck {
                3.0
            } else if !self.ended {
                1.0
            } else {
                0.0
            }
    }
}

/// Pick from real model logits. Temperature zero chooses the most likely token. A nonzero
/// temperature samples from the constrained distribution with a per-window deterministic seed.
/// Confidence is always evaluated under the original (untempered) logits.
fn pick(logits: &[f32], temperature: f32, rng: &mut u64) -> Option<(u32, f32)> {
    let (best, max) = logits
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, l)| l.is_finite())
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let normal = logits
        .iter()
        .filter(|v| v.is_finite())
        .map(|v| (*v - max).exp())
        .sum::<f32>();
    let chosen = if temperature <= 0.0 {
        best
    } else {
        *rng ^= *rng << 13;
        *rng ^= *rng >> 7;
        *rng ^= *rng << 17;
        let unit = (*rng >> 40) as f32 / (1u32 << 24) as f32;
        let total = logits
            .iter()
            .filter(|v| v.is_finite())
            .map(|v| ((*v - max) / temperature).exp())
            .sum::<f32>();
        let mut target = unit * total;
        let mut selected = best;
        for (i, &v) in logits.iter().enumerate().filter(|(_, v)| v.is_finite()) {
            target -= ((v - max) / temperature).exp();
            if target <= 0.0 {
                selected = i;
                break;
            }
        }
        selected
    };
    Some((chosen as u32, logits[chosen] - max - normal.ln()))
}

/// What was heard.
#[derive(Clone, Debug, PartialEq)]
pub struct Transcript {
    /// The language the model read the sound in (its code), when it has more than one.
    pub language: Option<String>,
    /// In order, in seconds from the start of the sound.
    pub segments: Vec<Segment>,
}

/// Bounded streaming with two seconds of overlap on each side of a two-minute ownership
/// window. Each output segment is owned by the window containing its midpoint; overlap
/// provides the model context without duplicating whole segments.
type DecodeWindow<'a> =
    dyn FnMut(&[f32], Option<&str>, &mut dyn FnMut(f32, &str) -> bool) -> Result<Transcript> + 'a;

pub(crate) fn stream_windows(
    total: usize,
    block: usize,
    overlap: usize,
    language: Option<&str>,
    read_next: &mut dyn FnMut(usize) -> Result<Vec<f32>>,
    transcribe: &mut DecodeWindow<'_>,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Transcript> {
    if total == 0 {
        return Ok(Transcript {
            language: language.map(str::to_owned),
            segments: Vec::new(),
        });
    }
    let mut language = language.map(str::to_owned);
    let mut segments = Vec::new();
    let mut buffer = Vec::with_capacity(block.saturating_add(overlap.saturating_mul(2)));
    let (mut owner_start, mut buffer_start, mut cursor) = (0usize, 0usize, 0usize);
    while owner_start < total {
        let owner_end = owner_start.saturating_add(block).min(total);
        let read_end = owner_end.saturating_add(overlap).min(total);
        let base = owner_start as f32 / total as f32;
        while cursor < read_end {
            if !progress(base, "Reading bounded audio block") {
                return Err(AsrError::msg("cancelled"));
            }
            let count = (read_end - cursor).min(SAMPLE_RATE * 10);
            let audio = read_next(count)?;
            if audio.len() != count {
                return Err(AsrError::msg("audio reader returned a short block"));
            }
            buffer.extend(audio);
            cursor += count;
        }
        let from = buffer_start as f64 / SAMPLE_RATE as f64;
        let to = cursor as f64 / SAMPLE_RATE as f64;
        let first = owner_start as f64 / SAMPLE_RATE as f64;
        let end = owner_end as f64 / SAMPLE_RATE as f64;
        let exact_end = total as f64 / SAMPLE_RATE as f64;
        let share = (owner_end - owner_start) as f32 / total as f32;
        let heard = transcribe(&buffer, language.as_deref(), &mut |p, what| {
            progress(base + share * p.clamp(0.0, 1.0), what)
        })?;
        if language.is_none() {
            language = heard.language;
        }
        for s in heard.segments {
            if !s.start.is_finite() || !s.end.is_finite() || s.text.trim().is_empty() {
                continue;
            }
            let a = (from + s.start).clamp(from, to);
            let b = (from + s.end).clamp(a, to);
            let center = (a + b) * 0.5;
            if center >= first && (center < end || (owner_end == total && center <= end)) && b > a {
                segments.push(Segment {
                    start: a.clamp(0.0, exact_end),
                    end: b.clamp(0.0, exact_end),
                    text: s.text,
                });
            }
        }
        owner_start = owner_end;
        let next_start = owner_start.saturating_sub(overlap);
        let drop = next_start.saturating_sub(buffer_start).min(buffer.len());
        buffer.drain(..drop);
        buffer_start = next_start;
    }
    segments.sort_by(|a, b| a.start.total_cmp(&b.start));
    // Two neighboring blocks can disagree about a phrase at the overlapping boundary.
    // Avoid exact duplicate overlapping text without inventing word times.
    let mut cleaned: Vec<Segment> = Vec::new();
    for s in segments {
        if let Some(last) = cleaned.last_mut() {
            if last.end > s.start && last.text.trim().eq_ignore_ascii_case(s.text.trim()) {
                last.end = last.end.max(s.end);
                continue;
            }
        }
        cleaned.push(s);
    }
    progress(1.0, "Done");
    Ok(Transcript {
        language,
        segments: cleaned,
    })
}

/// A loaded model.
pub struct Whisper {
    model: m::model::Whisper,
    config: m::Config,
    tokens: Tokens,
    filters: Vec<f32>,
    rules: Rules,
    device: Device,
}

impl Whisper {
    /// Loads the model that is in `dir` (`config.json`, `tokenizer.json`, `model.safetensors`).
    pub fn load(dir: &Path) -> Result<Self> {
        let config: m::Config =
            serde_json::from_str(&model_text(dir, "config.json", MAX_CONFIG_BYTES)?)?;
        validate_config(&config)?;
        let tokens = Tokens::from_json(&model_text(dir, "tokenizer.json", MAX_TOKENIZER_BYTES)?)?;
        if tokens.timestamp_begin as usize + 1500 >= config.vocab_size
            || tokens.sot as usize >= config.vocab_size
            || tokens.eot as usize >= config.vocab_size
        {
            return Err(AsrError::msg(
                "tokenizer does not match the model vocabulary",
            ));
        }
        let device = Device::Cpu;
        let mut file = model_file(dir, "model.safetensors", MAX_MODEL_BYTES)?;
        let size = check_weights(&mut file)?;
        // Read whole rather than mapped: a user can replace model files while a model is loaded.
        use std::io::{Seek, SeekFrom};
        file.seek(SeekFrom::Start(0))?;
        let mut weights = Vec::new();
        weights
            .try_reserve_exact(
                usize::try_from(size)
                    .map_err(|_| AsrError::msg("model exceeds this system's address space"))?,
            )
            .map_err(|_| AsrError::msg("not enough memory to load this model"))?;
        file.take(size + 1).read_to_end(&mut weights)?;
        if weights.len() as u64 != size {
            return Err(AsrError::msg("model weight file changed while loading"));
        }
        let vb = VarBuilder::from_buffered_safetensors(weights, m::DTYPE, &device)?;
        let model = m::model::Whisper::load(&vb, config.clone())?;
        let filters = mel::mel_filters(config.num_mel_bins);
        // Never said: what the model's settings list, the start, and the language and task tokens.
        let mut suppress = config.suppress_tokens.clone();
        suppress.push(tokens.sot);
        suppress.extend(tokens.transcribe);
        suppress.extend(tokens.languages.iter().map(|(_, id)| *id));
        let rules = Rules {
            eot: tokens.eot,
            no_timestamps: tokens.no_timestamps,
            timestamp_begin: tokens.timestamp_begin,
            suppress,
            max_initial_step: 50,
        };
        Ok(Self {
            model,
            config,
            tokens,
            filters,
            rules,
            device,
        })
    }

    /// Whether the model knows more than English: the multilingual ones have one more token (the
    /// language tokens are in every model's word list, but only these use them).
    pub fn multilingual(&self) -> bool {
        self.config.vocab_size >= 51_865
    }

    /// The codes of the languages the model knows (none for an English-only model).
    pub fn languages(&self) -> Vec<String> {
        if !self.multilingual() {
            return Vec::new();
        }
        self.tokens
            .languages
            .iter()
            .map(|(code, _)| code.clone())
            .collect()
    }

    /// Which language the model hears in this window: the likeliest of its languages.
    fn detect_language(&mut self, features: &Tensor) -> Result<u32> {
        let start = Tensor::new(&[self.tokens.sot][..], &self.device)?.unsqueeze(0)?;
        let ys = self.model.decoder.forward(&start, features, true)?;
        let (_, seq, _) = ys.dims3()?;
        let logits = self
            .model
            .decoder
            .final_linear(&ys.i((..1, seq - 1..))?)?
            .i(0)?
            .i(0)?;
        let logits: Vec<f32> = logits.to_vec1()?;
        self.tokens
            .languages
            .iter()
            .max_by(|a, b| {
                let (x, y) = (
                    logits
                        .get(a.1 as usize)
                        .copied()
                        .unwrap_or(f32::NEG_INFINITY),
                    logits
                        .get(b.1 as usize)
                        .copied()
                        .unwrap_or(f32::NEG_INFINITY),
                );
                x.total_cmp(&y)
            })
            .map(|(_, id)| *id)
            .ok_or_else(|| AsrError::msg("the model has no languages"))
    }

    /// What the model says for one window: `prompt` first, then the tokens it picks, one at a time
    /// (the likeliest each time) until it says it is done.
    fn say(
        &mut self,
        features: &Tensor,
        prompt: &[u32],
        temperature: f32,
        mut seed: u64,
        cancel: &mut dyn FnMut() -> bool,
    ) -> Result<Decode> {
        let mut tokens = prompt.to_vec();
        let mut said = Vec::new();
        let mut sum = 0.0;
        let mut lexical = 0usize;
        let mut stuck = false;
        for step in 0..MAX_TOKENS.min(self.config.max_target_positions / 2) {
            if step % 8 == 0 && !cancel() {
                return Err(AsrError::msg("cancelled"));
            }
            let input = Tensor::new(tokens.as_slice(), &self.device)?.unsqueeze(0)?;
            let ys = self.model.decoder.forward(&input, features, step == 0)?;
            let (_, seq, _) = ys.dims3()?;
            let logits = self
                .model
                .decoder
                .final_linear(&ys.i((..1, seq - 1..))?)?
                .i(0)?
                .i(0)?;
            let mut logits: Vec<f32> = logits.to_vec1()?;
            self.rules.apply(&mut logits, &said);
            let (next, logprob) =
                pick(&logits, temperature, &mut seed).unwrap_or((self.tokens.eot, 0.0));
            if next < self.tokens.eot {
                sum += logprob;
                lexical += 1;
            }
            said.push(next);
            tokens.push(next);
            if next == self.tokens.eot {
                break;
            }
            if said.len() >= 8 && said[said.len() - 8..].iter().all(|t| *t == next) {
                stuck = true;
                break;
            }
        }
        let ended = said.last() == Some(&self.tokens.eot);
        Ok(Decode {
            tokens: said,
            average_logprob: if lexical == 0 {
                0.0
            } else {
                sum / lexical as f32
            },
            stuck,
            ended,
        })
    }

    /// Transcribe a sequential mono reader without retaining a whole long edit in memory.
    pub fn transcribe_stream(
        &mut self,
        total: usize,
        language: Option<&str>,
        read_next: &mut dyn FnMut(usize) -> Result<Vec<f32>>,
        progress: &mut dyn FnMut(f32, &str) -> bool,
    ) -> Result<Transcript> {
        stream_windows(
            total,
            120 * SAMPLE_RATE,
            2 * SAMPLE_RATE,
            language,
            read_next,
            &mut |pcm, language, progress| self.transcribe(pcm, language, progress),
            progress,
        )
        .map(|mut transcript| {
            transcript.segments = cues::drop_repeats(transcript.segments);
            transcript
        })
    }

    /// Reads `pcm` (mono, 16 kHz). `language` is a code ("en", "de"...) or `None` to let the model
    /// hear it. `progress(share, what)` (0 to 1) gives `false` to stop.
    pub fn transcribe(
        &mut self,
        pcm: &[f32],
        language: Option<&str>,
        progress: &mut dyn FnMut(f32, &str) -> bool,
    ) -> Result<Transcript> {
        if pcm.is_empty() {
            return Ok(Transcript {
                language: None,
                segments: Vec::new(),
            });
        }
        if !progress(0.0, "Preparing the sound") {
            return Err(AsrError::msg("cancelled"));
        }
        let (spectrogram, frames) = mel::log_mel(&self.config, pcm, &self.filters);
        let mel = Tensor::from_vec(
            spectrogram,
            (1, self.config.num_mel_bins, frames),
            &self.device,
        )?;
        let content_frames = pcm.len() / (SAMPLE_RATE / FRAMES_PER_SECOND);
        let multilingual = self.multilingual();
        let mut language_token = match (multilingual, language) {
            (true, Some(code)) => Some(self.tokens.language(code).ok_or_else(|| {
                AsrError::msg(format!("the model does not know the language {code}"))
            })?),
            _ => None,
        };
        let mut segments: Vec<Segment> = Vec::new();
        let mut seek = 0usize;
        while seek < content_frames {
            let share = seek as f32 / content_frames as f32;
            if !progress(share, "Listening") {
                return Err(AsrError::msg("cancelled"));
            }
            // The sound this window covers, to see whether there is anything to hear.
            let from = seek * (SAMPLE_RATE / FRAMES_PER_SECOND);
            let to = (from + WINDOW_FRAMES * (SAMPLE_RATE / FRAMES_PER_SECOND)).min(pcm.len());
            let heard = &pcm[from.min(pcm.len())..to];
            let rms = (heard.iter().map(|s| s * s).sum::<f32>() / heard.len().max(1) as f32).sqrt();
            if rms < SILENCE {
                seek += WINDOW_FRAMES;
                continue;
            }
            let window = mel.narrow(2, seek, WINDOW_FRAMES)?;
            let features = self.model.encoder.forward(&window, true)?;
            if multilingual && language_token.is_none() {
                language_token = Some(self.detect_language(&features)?);
            }
            let mut prompt = vec![self.tokens.sot];
            if multilingual {
                prompt.extend(language_token);
                prompt.extend(self.tokens.transcribe);
            }
            let seed = seek as u64 + 1;
            let mut decode = self.say(&features, &prompt, 0.0, seed, &mut || {
                progress(share, "Listening")
            })?;
            if decode.retry() {
                for temperature in [0.4, 0.8] {
                    let candidate = self.say(
                        &features,
                        &prompt,
                        temperature,
                        seed ^ 0x9E3779B97F4A7C15,
                        &mut || progress(share, "Retrying a low-confidence window"),
                    )?;
                    if candidate.score() > decode.score() {
                        decode = candidate;
                    }
                    if !decode.retry() {
                        break;
                    }
                }
            }
            let said = decode.tokens;
            let tokens = &self.tokens;
            let Window {
                segments: found,
                advance,
            } = cues::parse_window(&said, tokens.timestamp_begin, tokens.eot, &|ids| {
                tokens.decode(ids)
            });
            let offset = seek as f64 / FRAMES_PER_SECOND as f64;
            segments.extend(found.into_iter().map(|s| Segment {
                start: s.start + offset,
                end: s.end + offset,
                text: s.text,
            }));
            let step =
                ((advance.clamp(1.0, WINDOW_SECONDS) * FRAMES_PER_SECOND as f64) as usize).max(1);
            // A tiny tail on its own often produces hallucinations. Keep the model's existing
            // timestamp rather than extending a real segment into the untranscribed tail.
            if content_frames.saturating_sub(seek + step) < TAIL_FRAMES {
                break;
            }
            seek += step;
        }
        let end = pcm.len() as f64 / SAMPLE_RATE as f64;
        for s in &mut segments {
            s.start = s.start.clamp(0.0, end);
            s.end = s.end.clamp(s.start, end);
        }
        segments.retain(|s| s.end > s.start);
        progress(1.0, "Done");
        let code = language_token.and_then(|id| {
            self.tokens
                .languages
                .iter()
                .find(|(_, l)| *l == id)
                .map(|(code, _)| code.clone())
        });
        Ok(Transcript {
            language: code,
            segments: cues::drop_repeats(segments),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_windows_keep_context_without_duplicating_timed_segments() {
        let sr = SAMPLE_RATE;
        let total = sr * 10;
        let block = sr * 4;
        let overlap = sr;
        let mut read = 0usize;
        let mut largest = 0usize;
        let mut detected = false;
        let mut reader = |count: usize| {
            let from = read;
            read += count;
            Ok((from..read)
                .map(|i| i as f32 / sr as f32)
                .collect::<Vec<_>>())
        };
        let mut fake =
            |pcm: &[f32], language: Option<&str>, _progress: &mut dyn FnMut(f32, &str) -> bool| {
                largest = largest.max(pcm.len());
                if detected {
                    assert_eq!(language, Some("pt"));
                }
                detected = true;
                let from = f64::from(pcm[0]);
                let until = from + pcm.len() as f64 / sr as f64;
                let segments = [
                    (1.0, 1.5, "first"),
                    (3.8, 4.2, "boundary"),
                    (6.0, 6.6, "second"),
                    (8.8, 9.3, "last"),
                ]
                .into_iter()
                .filter(|(a, b, _)| *a >= from && *b <= until)
                .map(|(a, b, text)| Segment {
                    start: a - from,
                    end: b - from,
                    text: text.into(),
                })
                .collect();
                Ok(Transcript {
                    language: Some("pt".into()),
                    segments,
                })
            };
        let result = stream_windows(
            total,
            block,
            overlap,
            None,
            &mut reader,
            &mut fake,
            &mut |_, _| true,
        )
        .unwrap();
        assert_eq!(read, total);
        assert!(largest <= block + 2 * overlap);
        assert_eq!(
            result
                .segments
                .iter()
                .map(|s| s.text.as_str())
                .collect::<Vec<_>>(),
            ["first", "boundary", "second", "last"]
        );
        assert!((result.segments[1].start - 3.8).abs() < 0.001);
        assert_eq!(result.language.as_deref(), Some("pt"));
    }

    #[test]
    fn retry_sampling_obeys_logits_and_reports_real_confidence() {
        let logits = [f32::NEG_INFINITY, 1.0, 0.9, 0.0];
        let mut rng = 7;
        let (token, lp) = pick(&logits, 0.0, &mut rng).unwrap();
        assert_eq!(token, 1);
        assert!(lp < 0.0 && lp.is_finite());
        let seq = (0..100)
            .map(|_| pick(&logits, 0.8, &mut rng).unwrap().0)
            .collect::<Vec<_>>();
        assert!(!seq.contains(&0));
        assert!(seq.contains(&1) && seq.contains(&2));
        let bad = Decode {
            tokens: vec![1],
            average_logprob: -2.0,
            stuck: false,
            ended: true,
        };
        let good = Decode {
            tokens: vec![1],
            average_logprob: -0.5,
            stuck: false,
            ended: true,
        };
        assert!(bad.retry() && !good.retry() && good.score() > bad.score());
    }

    #[test]
    fn local_config_and_safetensors_header_are_bounded() {
        let mut c: m::Config = serde_json::from_value(serde_json::json!({
            "num_mel_bins":128,"max_source_positions":1500,"d_model":1280,
            "encoder_attention_heads":20,"encoder_layers":32,"vocab_size":51866,
            "max_target_positions":448,"decoder_attention_heads":20,"decoder_layers":4
        }))
        .unwrap();
        assert!(validate_config(&c).is_ok(), "large/turbo shape");
        c.d_model = 100_000;
        assert!(validate_config(&c).is_err());
        let folder =
            std::env::temp_dir().join(format!("picasso-model-header-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("model.safetensors");
        for (offset, good) in [(4, true), (400, false)] {
            let header=serde_json::to_vec(&serde_json::json!({"weight":{"dtype":"F32","shape":[1],"data_offsets":[0,offset]}})).unwrap();
            let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
            bytes.extend(header);
            bytes.extend([0u8; 4]);
            std::fs::write(&path, bytes).unwrap();
            let mut file = model_file(&folder, "model.safetensors", MAX_MODEL_BYTES).unwrap();
            assert_eq!(check_weights(&mut file).is_ok(), good);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_folder_without_a_model_is_refused_in_words() {
        let e = Whisper::load(Path::new("/nonexistent/picasso/model")).err();
        assert!(e.is_some());
    }
}
