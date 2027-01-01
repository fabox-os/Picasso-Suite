//! Timeline > Create Subtitles from Audio: Whisper (`picasso_asr`) listens to the sound of the clip
//! being worked on, on this computer, and what is said is put on a new subtitle track. The model
//! is downloaded the first time it is wanted. The work runs on a thread of its own and the
//! window shows how far it is, with a button to stop.

// The browser build has no sound files to read and no speech model.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use egui::{Context, RichText};
use picasso_core::ClipId;

use crate::app::StudioApp;
use crate::subtitles::Cue as FrameCue;

/// Maximum job length: two hours, streamed in bounded blocks rather than one PCM allocation.
pub(crate) const MAX_SECONDS: f64 = 7200.0;
/// The longest a subtitle stays, in seconds.
const MAX_CUE_SECONDS: f64 = 5.0;

/// One thing heard: when it starts and ends (milliseconds into the sound read) and the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Heard {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// What a running job reports.
#[derive(Clone, Debug, Default)]
pub(crate) struct JobState {
    pub what: String,
    pub share: f32,
    /// Set when the job has ended: the cues, or what went wrong in words.
    pub result: Option<Result<Vec<Heard>, String>>,
    pub downloading: bool,
}

/// A job on its own thread.
pub(crate) struct Job {
    state: Arc<Mutex<JobState>>,
    stop: Arc<AtomicBool>,
    stamp: Option<(u64, u64)>,
    placement: Option<Placement>,
    cloud: bool,
}
#[derive(Clone, Copy)]
struct Placement {
    start: u64,
    duration: u64,
    seconds_per_frame: f64,
    speed: f64,
    timeline: bool,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Job {
    fn snapshot(&self) -> JobState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

#[cfg(not(target_arch = "wasm32"))]
type RuntimeProbe = Arc<Mutex<Option<Result<(), String>>>>;

/// Optional local anonymous-speaker pass. Model/runtime paths are explicitly selected for this
/// job, rather than loaded from a project or sent to a provider.
#[cfg(not(target_arch="wasm32"))]
#[derive(Clone,Debug,Default)]
struct SpeakerOptions {enabled:bool,segmentation:Option<PathBuf>,embedding:Option<PathBuf>,python:Option<PathBuf>,expected:u16}
#[cfg(not(target_arch="wasm32"))]
#[derive(Clone)]
struct SpeakerJob {segmentation:PathBuf,embedding:PathBuf,python:PathBuf,expected:Option<u16>}
#[cfg(not(target_arch="wasm32"))]
impl SpeakerOptions {
    fn job(&self)->Result<Option<SpeakerJob>,String>{
        if !self.enabled{return Ok(None);}
        let segmentation=self.segmentation.clone().filter(|p|p.is_file()).ok_or("Choose the local speaker segmentation model first")?;
        let embedding=self.embedding.clone().filter(|p|p.is_file()).ok_or("Choose the local speaker embedding model first")?;
        let python=picasso_asr::sherpa::runtime_path(self.python.as_deref());
        Ok(Some(SpeakerJob{segmentation,embedding,python,expected:(self.expected>0).then_some(self.expected)}))
    }
}
#[cfg(not(target_arch="wasm32"))]
impl SpeakerJob {
    fn annotate(&self,heard:&mut [Heard],count:usize,read:&mut dyn FnMut(usize)->picasso_asr::Result<Vec<f32>>,progress:&mut dyn FnMut(f32,&str)->bool)->Result<(),String>{
        let spans=picasso_asr::diarization::diarize_stream(&self.segmentation,&self.embedding,&self.python,count,self.expected,read,progress).map_err(|e|e.to_string())?;
        for cue in heard {if let Some(n)=picasso_asr::diarization::speaker_for_interval(&spans,cue.start_ms as f64/1000.,cue.end_ms as f64/1000.){cue.text=format!("Speaker {n}: {}",cue.text);}}
        Ok(())
    }
}

#[cfg(not(target_arch="wasm32"))]
#[derive(Clone,Copy,PartialEq,Eq)]
enum SubtitleProvider {Cloud,Local}
#[cfg(not(target_arch="wasm32"))]
#[derive(Clone,Copy,PartialEq,Eq)]
struct CloudScope {epoch:u64,revision:u64,clip:Option<ClipId>,whole_timeline:bool,use_marks:bool}

/// The window's state.
pub(crate) struct AutoSubtitles {
    #[cfg(not(target_arch="wasm32"))]
    provider:SubtitleProvider,
    #[cfg(not(target_arch="wasm32"))]
    cloud_key:String,
    #[cfg(not(target_arch="wasm32"))]
    cloud_consent:bool,
    #[cfg(not(target_arch="wasm32"))]
    cloud_scope:Option<CloudScope>,
    pub clip: Option<ClipId>,
    pub whole_timeline: bool,
    pub use_marks: bool,
    pub local_model: Option<PathBuf>,
    #[cfg(not(target_arch="wasm32"))]
    speakers: SpeakerOptions,
    #[cfg(not(target_arch = "wasm32"))]
    runtime_probe: Option<RuntimeProbe>,
    /// Retain the model's segment intervals instead of estimating shorter word-based cuts.
    pub model_segments: bool,
    /// Which of `picasso_asr::models::MODELS`.
    pub model: usize,
    /// `None`: let the model hear the language.
    pub language: Option<String>,
    pub max_words: usize,
    pub job: Option<Job>,
    pub problem: Option<String>,
}

/// Where the models are kept: `PICASSO_MODELS_DIR` when it is set, else in the user's data folder.
pub(crate) fn models_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("PICASSO_MODELS_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    crate::project_manager::data_dir().map(|d| d.join("models"))
}

/// The name people know a language by, for the codes of the common ones; the code for the rest.
pub(crate) fn language_name(code: &str) -> String {
    let name = match code {
        "en" => "English",
        "zh" => "Chinese",
        "de" => "German",
        "es" => "Spanish",
        "ru" => "Russian",
        "ko" => "Korean",
        "fr" => "French",
        "ja" => "Japanese",
        "pt" => "Portuguese",
        "tr" => "Turkish",
        "pl" => "Polish",
        "ca" => "Catalan",
        "nl" => "Dutch",
        "ar" => "Arabic",
        "sv" => "Swedish",
        "it" => "Italian",
        "id" => "Indonesian",
        "hi" => "Hindi",
        "fi" => "Finnish",
        "vi" => "Vietnamese",
        "he" => "Hebrew",
        "uk" => "Ukrainian",
        "el" => "Greek",
        "ms" => "Malay",
        "cs" => "Czech",
        "ro" => "Romanian",
        "da" => "Danish",
        "hu" => "Hungarian",
        "ta" => "Tamil",
        "no" => "Norwegian",
        "th" => "Thai",
        "ur" => "Urdu",
        "hr" => "Croatian",
        "bg" => "Bulgarian",
        "lt" => "Lithuanian",
        "sk" => "Slovak",
        "bn" => "Bengali",
        "si" => "Sinhala",
        "tl" => "Tagalog",
        "sr" => "Serbian",
        "sl" => "Slovenian",
        _ => return code.to_string(),
    };
    format!("{name} ({code})")
}

/// The cues of what was heard as subtitles of the timeline: a clip that starts at timeline frame
/// `start`, `duration` frames long, shows its file at `speed` times the speed (the times of the
/// file are scaled to the timeline), `seconds_per_frame` is the project's. Cues past the end of the
/// clip are dropped and the last is cut to it.
pub(crate) fn frame_cues(
    heard: &[Heard],
    (start, duration): (u64, u64),
    seconds_per_frame: f64,
    speed: f64,
) -> Vec<FrameCue> {
    let frame_of = |ms: u64| {
        start.saturating_add(
            (ms as f64 / 1000.0 / speed.max(0.01) / seconds_per_frame.max(0.00001)).round() as u64,
        )
    };
    let end = start.saturating_add(duration);
    let mut ordered = heard.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|cue| cue.start_ms);
    let mut out: Vec<FrameCue> = Vec::new();
    for cue in ordered {
        let (a, b) = (frame_of(cue.start_ms), frame_of(cue.end_ms));
        if a >= end || cue.text.trim().is_empty() {
            continue;
        }
        let b = b.max(a.saturating_add(1)).min(end);
        if let Some(last) = out.last_mut() {
            // Two tiny model intervals can quantize to the same video frame. Merge their
            // text instead of creating two overlapping one-frame subtitle regions.
            if last.start == a {
                if last.text.trim() != cue.text.trim() {
                    last.text.push(' ');
                    last.text.push_str(&cue.text);
                }
                last.end = last.end.max(b);
                continue;
            }
            if last.end > a {
                last.end = a;
            }
        }
        out.push(FrameCue {
            start: a,
            end: b,
            text: cue.text.clone(),
        });
    }
    out.retain(|c| c.end > c.start && !c.text.trim().is_empty());
    out
}

/// Sequential local file audio, converted to mono 16 kHz without retaining a whole edit.
#[cfg(not(target_arch = "wasm32"))]
struct FileAudio {
    decoder: picasso_decode::audio::AudioDecoder,
    next: u64,
}
#[cfg(not(target_arch = "wasm32"))]
impl FileAudio {
    fn open(path: &str, from: f64) -> Result<Self, String> {
        use picasso_decode::audio::{AudioDecoder, SAMPLE_RATE};
        let decoder = AudioDecoder::open(Path::new(path))
            .map_err(|e| format!("{path}: {e}"))?
            .ok_or_else(|| format!("{path} has no sound"))?;
        Ok(Self {
            decoder,
            next: (from.max(0.0) * f64::from(SAMPLE_RATE)).round() as u64,
        })
    }
    fn read(&mut self, count: usize) -> Result<Vec<f32>, String> {
        use picasso_decode::audio::SAMPLE_RATE;
        let ratio = (SAMPLE_RATE / 16_000) as usize;
        let samples = count
            .checked_mul(ratio)
            .ok_or("audio block exceeds its limit")?;
        let stereo = self
            .decoder
            .read_at(self.next, samples)
            .map_err(|e| e.to_string())?;
        self.next += samples as u64;
        Ok(stereo
            .chunks(ratio * 2)
            .map(|c| c.iter().sum::<f32>() / c.len() as f32)
            .collect())
    }
}

/// Render the audible timeline mix including track effects, with the same offline mixer as Deliver.
#[cfg(not(target_arch = "wasm32"))]
struct Strict<'a>(&'a picasso_audio::AudioPool, std::cell::Cell<bool>);
#[cfg(not(target_arch = "wasm32"))]
impl picasso_audio::SampleSource for Strict<'_> {
    fn add_samples(
        &self,
        media: picasso_core::MediaId,
        path: &str,
        from: u64,
        gain: f32,
        out: &mut [f32],
    ) -> bool {
        let ok = self.0.read_exact(media, path, from, gain, out);
        if !ok {
            self.1.set(false);
        }
        ok
    }
}
#[cfg(not(target_arch = "wasm32"))]
struct TimelineAudio {
    plan: picasso_audio::AudioPlan,
    pool: picasso_audio::AudioPool,
    mixer: picasso_audio::Mixer,
    next: u64,
    remaining: u64,
}
#[cfg(not(target_arch = "wasm32"))]
impl TimelineAudio {
    fn new(
        mut plan: picasso_audio::AudioPlan,
        first: u64,
        total: u64,
        progress: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Self, String> {
        use picasso_audio::{AudioPool, Mixer, SAMPLE_RATE};
        use picasso_decode::audio::AudioDecoder;
        if total == 0 || total > (MAX_SECONDS * f64::from(SAMPLE_RATE)) as u64 {
            return Err(
                "Transcription supports up to two hours per job; mark a shorter In/Out range"
                    .into(),
            );
        }
        let warm_seconds = plan
            .tracks
            .iter()
            .map(|fx| fx.natural_tail_seconds().max(0.5))
            .fold(0.0f64, f64::max);
        let warm =
            first.saturating_sub((warm_seconds * f64::from(SAMPLE_RATE)).ceil() as u64 + 4800);
        let end = first.saturating_add(total);
        // Missing files outside the requested range/warmup cannot block this job.
        plan.clips
            .retain(|c| c.start < end && c.start.saturating_add(c.len) > warm);
        let mut have_sound = std::collections::HashMap::new();
        for clip in &plan.clips {
            if !progress(0.0) {
                return Err("cancelled".into());
            }
            if !have_sound.contains_key(&clip.path) {
                let audio = AudioDecoder::open(Path::new(&clip.path))
                    .map_err(|e| format!("{}: {e}", clip.path))?;
                have_sound.insert(clip.path.clone(), audio.is_some());
            }
        }
        plan.clips
            .retain(|c| have_sound.get(&c.path) == Some(&true));
        if plan.clips.is_empty() {
            return Err("There is no audible media in the selected range".into());
        }
        let pool = AudioPool::new(|| {});
        let mut mixer = Mixer::new();
        let source = Strict(&pool, std::cell::Cell::new(true));
        if !mixer.warm_up(&plan, &source, first, || progress(0.0)) {
            return Err("cancelled".into());
        }
        if !source.1.get() {
            return Err("Timeline audio could not be decoded during range pre-roll".into());
        }
        Ok(Self {
            plan,
            pool,
            mixer,
            next: first,
            remaining: total,
        })
    }
    fn read(&mut self, count: usize) -> Result<Vec<f32>, String> {
        use picasso_audio::SAMPLE_RATE;
        let ratio = (SAMPLE_RATE / 16_000) as usize;
        let wanted = (count as u64)
            .saturating_mul(ratio as u64)
            .min(self.remaining);
        let mut out = Vec::with_capacity(count);
        let mut remaining = wanted;
        let source = Strict(&self.pool, std::cell::Cell::new(true));
        let mut stereo = vec![0.0; SAMPLE_RATE as usize * 2];
        while remaining > 0 {
            let n = remaining.min(u64::from(SAMPLE_RATE)) as usize;
            let buf = &mut stereo[..n * 2];
            if !self.mixer.mix(&self.plan, &source, self.next, buf) {
                return Err("Timeline audio could not be decoded completely".into());
            }
            out.extend(
                buf.chunks(ratio * 2)
                    .map(|c| c.iter().sum::<f32>() / c.len() as f32),
            );
            self.next += n as u64;
            remaining -= n as u64;
            self.remaining -= n as u64;
        }
        Ok(out)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
fn timeline_sound_16k(
    plan: picasso_audio::AudioPlan,
    total: u64,
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<Vec<f32>, String> {
    let mut reader = TimelineAudio::new(plan, 0, total, progress)?;
    let count = total.div_ceil(u64::from(picasso_audio::SAMPLE_RATE / 16_000)) as usize;
    let mut output = Vec::new();
    while output.len() < count {
        if !progress(output.len() as f32 / count.max(1) as f32) {
            return Err("cancelled".into());
        }
        output.extend(reader.read((count - output.len()).min(16_000))?);
    }
    Ok(output)
}

#[cfg(not(target_arch = "wasm32"))]
fn heard_cues(
    transcript: picasso_asr::Transcript,
    max_words: usize,
    model_segments: bool,
) -> Vec<Heard> {
    let cues = if model_segments {
        picasso_asr::cues::pack_model_segments(&transcript.segments)
    } else {
        picasso_asr::cues::pack(&transcript.segments, max_words, MAX_CUE_SECONDS)
    };
    cues.into_iter()
        .map(|c| Heard {
            start_ms: c.start_ms,
            end_ms: c.end_ms,
            text: c.text,
        })
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)] // shared file worker uses the same explicit model and timing options as timeline
fn transcribe_file_local(
    model_dir: &Path,
    python: &Path,
    path: &str,
    (from, seconds): (f64, f64),
    language: Option<&str>,
    max_words: usize,
    model_segments: bool,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Vec<Heard>, String> {
    if !seconds.is_finite() || seconds <= 0.0 || seconds > MAX_SECONDS {
        return Err("Select no more than two hours of source audio per job".into());
    }
    if !progress(0.0, "Opening audio") {
        return Err("cancelled".into());
    }
    let mut reader = FileAudio::open(path, from)?;
    if !progress(0.0, "Loading the local model") {
        return Err("cancelled".into());
    }
    let count = (seconds * 16_000.0).round() as usize;
    if picasso_asr::sherpa::is_model_folder(model_dir) {
        let transcript = picasso_asr::sherpa::transcribe_stream(
            model_dir,
            python,
            count,
            max_words,
            &mut |n| reader.read(n).map_err(|e| std::io::Error::other(e).into()),
            progress,
        )
        .map_err(|e| e.to_string())?;
        return Ok(heard_cues(transcript, max_words, true));
    }
    if picasso_asr::faster::is_model_folder(model_dir) {
        let transcript = picasso_asr::faster::transcribe_stream(
            model_dir, python, count, language, max_words,
            &mut |n| reader.read(n).map_err(|e| std::io::Error::other(e).into()), progress,
        ).map_err(|e| e.to_string())?;
        return Ok(heard_cues(transcript, max_words, true));
    }
    let mut whisper = picasso_asr::Whisper::load(model_dir).map_err(|e| e.to_string())?;
    let transcript = whisper
        .transcribe_stream(
            count,
            language,
            &mut |n| reader.read(n).map_err(|e| std::io::Error::other(e).into()),
            progress,
        )
        .map_err(|e| e.to_string())?;
    Ok(heard_cues(transcript, max_words, model_segments))
}

/// Compatibility entry point used by the local real-model test.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn transcribe_file(
    models: &Path,
    model: &picasso_asr::Model,
    path: &str,
    range: (f64, f64),
    language: Option<&str>,
    max_words: usize,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Vec<Heard>, String> {
    transcribe_file_local(
        &picasso_asr::models::dir_of(models, model),
        &picasso_asr::sherpa::runtime_path(None),
        path,
        range,
        language,
        max_words,
        false,
        progress,
    )
}

fn timeline_range(project: &picasso_core::Project, use_marks: bool) -> Option<(u64, u64)> {
    let end = project.duration();
    let a = if use_marks {
        project.mark_in.unwrap_or(0).min(end)
    } else {
        0
    };
    let b = if use_marks {
        project.mark_out.unwrap_or(end).min(end)
    } else {
        end
    };
    (b > a).then_some((a, b - a))
}

impl StudioApp {
    /// Whether there is a clip with a file whose sound can be read.
    pub(crate) fn can_auto_subtitle(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.project().tracks.iter().any(|t| {
                t.clips.iter().any(|c| {
                    crate::waveform_align::sound_path(self.project(), c.id).is_some()
                        || self.project().media(c.media).is_some_and(|m| {
                            matches!(m.source, picasso_core::MediaSource::Compound { .. })
                        })
                })
            })
        }
    }

    /// Timeline > Create Subtitles from Audio.
    pub(crate) fn open_auto_subtitles(&mut self) {
        let clip = self
            .target_clip()
            .filter(|id| crate::waveform_align::sound_path(self.project(), *id).is_some());
        if !self.can_auto_subtitle() {
            self.fail("Add media with sound to the timeline first");
            return;
        }
        // Start with the lightweight cloud choice; no local model is scanned or loaded.
        #[cfg(not(target_arch="wasm32"))]
        let model=picasso_asr::models::MODELS.iter().position(|m|m.multilingual).unwrap_or(0);
        #[cfg(target_arch="wasm32")]
        let model=0;
        self.extra.auto_subtitles = Some(AutoSubtitles {
            #[cfg(not(target_arch="wasm32"))]
            provider:SubtitleProvider::Cloud,
            #[cfg(not(target_arch="wasm32"))]
            cloud_key:String::new(),
            #[cfg(not(target_arch="wasm32"))]
            cloud_consent:false,
            #[cfg(not(target_arch="wasm32"))]
            cloud_scope:None,
            clip,
            whole_timeline: clip.is_none()
                || self.project().mark_in.is_some()
                || self.project().mark_out.is_some(),
            use_marks: self.project().mark_in.is_some() || self.project().mark_out.is_some(),
            local_model: None,
            #[cfg(not(target_arch="wasm32"))]
            speakers: SpeakerOptions::default(),
            #[cfg(not(target_arch = "wasm32"))]
            runtime_probe: None,
            model_segments: false,
            model,
            language: None,
            max_words: 7,
            job: None,
            problem: None,
        });
    }

    /// Compatibility entry for the real-model integration test.
    #[cfg(test)]
    pub(crate) fn place_heard_subtitles(&mut self, clip: ClipId, heard: &[Heard]) -> usize {
        let project = self.project();
        let Some((_, c)) = project.clip(clip) else {
            return 0;
        };
        let seconds_per_frame = f64::from(project.fps.den) / f64::from(project.fps.num.max(1));
        let cues = frame_cues(
            heard,
            (c.start, c.duration),
            seconds_per_frame,
            f64::from(c.speed),
        );
        let count = cues.len();
        if count == 0 {
            return 0;
        }
        self.place_subtitles("the sound", cues);
        count
    }

    /// Draws the window while it is open, and takes the result of a job that has ended.
    pub(crate) fn auto_subtitles_window(&mut self, ctx: &Context) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(mut st) = self.extra.auto_subtitles.take() else {
                return;
            };
            // A job that has ended: its result is taken (a download goes on to the next step by hand).
            let mut finished = None;
            if let Some(job) = &st.job {
                if job.cloud && job.stamp.is_some_and(|stamp|stamp!=(self.epoch,self.session.revision())){
                    job.stop.store(true,Ordering::Relaxed);
                }
                let snap = job.snapshot();
                if let Some(result) = snap.result {
                    let result = if job.stop.load(Ordering::Relaxed) {
                        Err("cancelled".into())
                    } else if job
                        .stamp
                        .is_some_and(|stamp| stamp != (self.epoch, self.session.revision()))
                    {
                        Err("The project changed while transcription was running. Start the job again to align subtitles correctly.".into())
                    } else {
                        result
                    };
                    finished = Some((result, snap.downloading, job.placement));
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(150));
                }
            }
            if let Some((result, was_download, placement)) = finished {
                st.job = None;
                match result {
                    Err(e) if e == "cancelled" => st.problem = None,
                    Err(e) => st.problem = Some(e),
                    Ok(_) if was_download => st.problem = None,
                    Ok(heard) => {
                        let count = placement.map_or(0, |p| {
                            let cues = frame_cues(
                                &heard,
                                (p.start, p.duration),
                                p.seconds_per_frame,
                                p.speed,
                            );
                            let count = cues.len();
                            if count > 0 {
                                self.place_subtitles(
                                    if p.timeline {
                                        "Timeline audio"
                                    } else {
                                        "the sound"
                                    },
                                    cues,
                                );
                            }
                            count
                        });
                        if count == 0 {
                            st.problem = Some("no speech was heard in the selected audio".into());
                        } else {
                            self.info(format!("Created {count} subtitles from the sound"));
                            return;
                        }
                    }
                }
            }
            let models = (st.provider==SubtitleProvider::Local).then(models_dir).flatten();
            let model =
                picasso_asr::models::MODELS[st.model.min(picasso_asr::models::MODELS.len() - 1)];
            let installed = st.provider==SubtitleProvider::Local && (st.local_model.is_some()
                || models
                    .as_ref()
                    .is_some_and(|dir| picasso_asr::models::is_installed(dir, &model)));
            let parakeet = st.provider==SubtitleProvider::Local && st
                .local_model
                .as_ref()
                .is_some_and(|p| picasso_asr::sherpa::is_model_folder(p));
            let faster = st.provider==SubtitleProvider::Local && st.local_model.as_ref().is_some_and(|p| picasso_asr::faster::is_model_folder(p));
            let mut choose_python = false;
            let mut reset_python = false;
            let mut probe_python = false;
            let mut open = true;
            let mut start_download = false;
            let mut start_transcribe = false;
            let mut start_cloud=false;
            let mut stop = false;
            let clip_name = st
                .clip
                .and_then(|id| self.project().clip(id))
                .map(|(_, c)| c.name.clone())
                .unwrap_or_default();
            let tr=crate::i18n::tr_ui;
            egui::Window::new(tr("Create Subtitles from Audio"))
                .id(egui::Id::new("auto_subtitles_window"))
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_width(450.0)
                .default_pos(ctx.content_rect().center()-egui::vec2(225.0,240.0))
                .default_height(530.0_f32.min((ctx.content_rect().height()-56.0).max(240.0)))
                .max_width((ctx.content_rect().width()-36.0).clamp(280.0,600.0))
                .max_height((ctx.content_rect().height()-56.0).clamp(240.0,650.0)).vscroll(true)
                .show(ctx, |ui| {
                    ui.label(tr("Creates editable subtitles from audio. Cloud recognition is lightweight; local models are optional. No audio is uploaded until you deliberately approve a cloud job."));
                    ui.add_space(6.0);
                    let busy = st.job.is_some();
                    ui.add_enabled_ui(!busy, |ui| {
                        ui.label(tr("Audio source"));
                        ui.radio_value(&mut st.whole_timeline,true,"Timeline mix");
                        ui.add_enabled_ui(st.whole_timeline&&(self.project().mark_in.is_some()||self.project().mark_out.is_some()),|ui|{
                            ui.checkbox(&mut st.use_marks,"Only marked In/Out range");
                            if let Some((start,duration))=timeline_range(self.project(),st.use_marks){ui.small(format!("{} to {}",self.project().fps.timecode(start),self.project().fps.timecode(start+duration)));}
                        });
                        ui.add_enabled_ui(st.clip.is_some(), |ui| {
                            ui.radio_value(&mut st.whole_timeline, false, format!("Selected clip: {clip_name}"));
                        });
                        ui.separator();
                        ui.label(tr("Speech recognition"));
                        ui.radio_value(&mut st.provider,SubtitleProvider::Cloud,tr("Deepgram Nova-3 (cloud, multilingual)"));
                        ui.radio_value(&mut st.provider,SubtitleProvider::Local,tr("Local models (optional, offline inference)"));
                        if st.provider==SubtitleProvider::Cloud {
                            let scope=self.cloud_scope(&st);
                            if st.cloud_scope!=Some(scope){st.cloud_scope=Some(scope);st.cloud_consent=false;}
                            ui.small(tr("Automatic multilingual speech recognition with provider word timestamps. No model download."));
                            ui.label(tr("Deepgram API key (this job only)"));
                            let mut key_edit=egui::TextEdit::singleline(&mut st.cloud_key).password(true).char_limit(512).hint_text(tr("Enter API key")).show(ui);
                            if key_edit.response.changed(){st.cloud_consent=false;}
                            // Password masking alone leaves plaintext in egui's in-memory Undo history.
                            // Purge it on every frame, including before starting or closing this job.
                            key_edit.state.clear_undoer();
                            key_edit.state.store(ui.ctx(),key_edit.response.id);
                            if ui.button(tr("Use DEEPGRAM_API_KEY from environment")).clicked(){
                                if let Ok(key)=std::env::var("DEEPGRAM_API_KEY"){
                                    if picasso_asr::cloud::valid_key(&key){st.cloud_key=key;st.problem=None;}else{st.problem=Some("The environment API key is invalid".into());}
                                }else{st.problem=Some("DEEPGRAM_API_KEY is not configured in the environment".into());}
                                st.cloud_consent=false;
                            }
                            ui.weak(tr("The API key is not saved in preferences or the project, and is cleared from this dialog when a job starts."));
                            ui.add(egui::Slider::new(&mut st.max_words,3..=14).text("Words in subtitle"));
                            let seconds=self.cloud_seconds(&st);
                            if let Some(seconds)=seconds {
                                ui.label(format!("{}: {:.1} s · mono 16 kHz WAV",tr("Selected audio to send"),seconds));
                            }
                            ui.weak(if st.whole_timeline{tr("Sends the audible selected timeline mix, including effects.")}else{tr("Sends only the selected clip's source interval, before timeline effects.")});
                            ui.weak("Maximum five minutes per request. Audio is sent directly to api.deepgram.com. Provider terms and retention apply. Model-improvement opt-out is requested and may affect pricing. Provider charges may apply, even if stopped after sending.");
                            ui.checkbox(&mut st.cloud_consent,tr("I authorize sending this selected audio to Deepgram for this job."));
                        }else{
                            st.cloud_consent=false;st.cloud_scope=None;st.cloud_key=String::new();
                        ui.horizontal(|ui|{
                            if ui.button("Choose local model folder…").clicked(){
                                if let Some(folder)=rfd::FileDialog::new().set_title("Choose a local Whisper, CTranslate2 or Parakeet model folder").pick_folder(){st.local_model=Some(folder);st.runtime_probe=None;}
                            }
                            if st.local_model.is_some() && ui.button("Use downloadable model catalog").clicked(){st.local_model=None;st.runtime_probe=None;}
                        });
                        if let Some(path)=&st.local_model {
                            ui.label(path.display().to_string());
                            if parakeet || faster {
                                if parakeet { ui.small("Local Parakeet TDT int8: automatic language and real token timing. No downloads."); }
                                else { ui.small("Local Faster-Whisper CTranslate2: CPU int8 and model attention-aligned word timestamps. No downloads."); }
                                let python=picasso_asr::sherpa::runtime_path(self.extra.prefs.subtitle_python.as_deref().map(Path::new));
                                ui.label(format!("Python: {}",python.display()));
                                ui.horizontal(|ui|{
                                    choose_python = ui.button("Choose Python…").clicked();
                                    reset_python = ui.add_enabled(self.extra.prefs.subtitle_python.is_some(),egui::Button::new("Use default")).clicked();
                                    let checking = st.runtime_probe.as_ref().is_some_and(|p| p.lock().is_ok_and(|v| v.is_none()));
                                    probe_python = ui.add_enabled(!checking, egui::Button::new("Check runtime")).clicked();
                                });
                                if let Some(probe)=&st.runtime_probe {
                                    let status=probe.lock().ok().and_then(|v| v.clone());
                                    match status {
                                        Some(Ok(()))=>{ui.colored_label(egui::Color32::LIGHT_GREEN,"Runtime available");}
                                        Some(Err(e))=>{ui.colored_label(egui::Color32::LIGHT_RED,e);}
                                        None=>{ui.spinner(); ui.small("Checking…"); ctx.request_repaint_after(std::time::Duration::from_millis(100));}
                                    }
                                } else { ui.small(if faster {"Requires installed Python with faster_whisper, ctranslate2 and numpy. Runtime not yet checked."} else {"Requires installed Python with sherpa_onnx and numpy. Runtime not yet checked."}); }
                            } else { ui.small("Local CPU Whisper (Tiny through Large/Turbo): config.json, tokenizer.json and one model.safetensors, with sufficient RAM. No network download."); }
                        }
                        ui.add_enabled_ui(st.local_model.is_none(),|ui|{
                        egui::ComboBox::from_label("Model")
                            .selected_text(model.label)
                            .show_ui(ui, |ui| {
                                for (i, m) in picasso_asr::models::MODELS.iter().enumerate() {
                                    let here = models
                                        .as_ref()
                                        .is_some_and(|d| picasso_asr::models::is_installed(d, m));
                                    let tag = if here { "installed".to_string() } else { format!("{} MB", m.bytes() / 1_000_000) };
                                    ui.selectable_value(&mut st.model, i, format!("{} - {} ({tag})", m.label, m.note));
                                }
                            });
                        });
                        if parakeet { ui.label("Language: automatic (Parakeet)"); } else if st.local_model.is_some()||model.multilingual {
                            let shown = st
                                .language
                                .as_deref()
                                .map_or("Detect the language".to_string(), language_name);
                            egui::ComboBox::from_label("Language")
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut st.language, None, "Detect the language");
                                    for code in picasso_asr::languages() {
                                        ui.selectable_value(&mut st.language, Some(code.clone()), language_name(&code));
                                    }
                                });
                        } else {
                            ui.label("Language: English");
                        }
                        if parakeet || faster { ui.add(egui::Slider::new(&mut st.max_words,3..=14).text("Words in subtitle")); ui.small(if faster {"Uses model-aligned word timings; cue boundaries follow the first and last word."} else {"Uses model-supplied token timing; cue boundaries follow the first and last word."}); } else { ui.checkbox(&mut st.model_segments,"Keep model segment timestamps");
                        ui.add_enabled(!st.model_segments,egui::Slider::new(&mut st.max_words,3..=14).text("Words in a subtitle (estimated cuts)"));
                        ui.small(if st.model_segments{"Keeps model segment times; multi-word segments remain together. Word alignment is not available."}else{"Shorter cues use estimated word split times, not exact word timestamps."}); }
                        ui.separator();
                        ui.checkbox(&mut st.speakers.enabled,"Label anonymous speakers (local AI)");
                        if st.speakers.enabled {
                            ui.weak("Separates voices within this selection; no identity recognition. Overlapping or ambiguous cues stay unlabeled.");
                            ui.horizontal(|ui|{if ui.button("Choose segmentation model…").clicked(){if let Some(p)=rfd::FileDialog::new().add_filter("ONNX model",&["onnx"]).pick_file(){st.speakers.segmentation=Some(p);}}ui.label(st.speakers.segmentation.as_ref().and_then(|p|p.file_name()).map_or("Not selected".into(),|n|n.to_string_lossy()));});
                            ui.horizontal(|ui|{if ui.button("Choose speaker model…").clicked(){if let Some(p)=rfd::FileDialog::new().add_filter("ONNX model",&["onnx"]).pick_file(){st.speakers.embedding=Some(p);}}ui.label(st.speakers.embedding.as_ref().and_then(|p|p.file_name()).map_or("Not selected".into(),|n|n.to_string_lossy()));});
                            ui.horizontal(|ui|{if ui.button("Choose speaker Python…").clicked(){if let Some(p)=rfd::FileDialog::new().pick_file(){st.speakers.python=Some(p);}}ui.label(st.speakers.python.as_ref().map_or("Default Python".into(),|p|p.display().to_string()));});
                            ui.add(egui::Slider::new(&mut st.speakers.expected,0..=8).text("Speaker count (0 = automatic)"));
                            ui.small("Requires local compatible Sherpa-ONNX segmentation and speaker embedding models; up to 15 minutes, no downloads.");
                        }
                        }
                    });
                    ui.add_space(6.0);
                    if let Some(job) = &st.job {
                        let snap = job.snapshot();
                        ui.label(&snap.what);
                        ui.add(egui::ProgressBar::new(snap.share.clamp(0.0, 1.0)).show_percentage());
                        if ui.button("Stop").clicked() {
                            stop = true;
                        }
                    } else if st.provider==SubtitleProvider::Cloud {
                        let ready=st.cloud_consent&&picasso_asr::cloud::valid_key(&st.cloud_key)&&self.cloud_seconds(&st).is_some_and(|v|v>0.0&&v<=picasso_asr::cloud::MAX_SECONDS as f64);
                        if ui.add_enabled(ready,egui::Button::new(RichText::new(tr("Send audio & create subtitles")).strong())).clicked(){start_cloud=true;}
                    } else if installed {
                        if ui.button(RichText::new("Create Subtitles").strong()).clicked() {
                            start_transcribe = true;
                        }
                    } else {
                        ui.label(format!(
                            "The {} model is downloaded once ({} MB) and kept for next time.",
                            model.label,
                            model.bytes() / 1_000_000
                        ));
                        if ui.button(RichText::new("Download the model").strong()).clicked() {
                            start_download = true;
                        }
                    }
                    if let Some(problem) = &st.problem {
                        ui.add_space(4.0);
                        ui.colored_label(egui::Color32::from_rgb(230, 120, 100), problem);
                    }
                });
            if choose_python {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose an installed Python executable")
                    .pick_file()
                {
                    if let Some(value) = path
                        .to_str()
                        .filter(|v| crate::prefs::valid_subtitle_python(v) && path.is_file())
                    {
                        self.extra.prefs.subtitle_python = Some(value.to_owned());
                        #[cfg(not(test))]
                        self.extra.prefs.save();
                        st.runtime_probe = None;
                        probe_python = true;
                    } else {
                        st.problem = Some(
                            "Choose an absolute path to an installed Python executable.".into(),
                        );
                    }
                }
            }
            if reset_python {
                self.extra.prefs.subtitle_python = None;
                #[cfg(not(test))]
                self.extra.prefs.save();
                st.runtime_probe = None;
                probe_python = true;
            }
            if probe_python {
                let python = picasso_asr::sherpa::runtime_path(
                    self.extra.prefs.subtitle_python.as_deref().map(Path::new),
                );
                let shared = Arc::new(Mutex::new(None));
                st.runtime_probe = Some(shared.clone());
                let faster_model = st.local_model.as_ref().is_some_and(|p| picasso_asr::faster::is_model_folder(p));
                std::thread::spawn(move || {
                    let result = if faster_model { picasso_asr::faster::probe_runtime(&python) } else { picasso_asr::sherpa::probe_runtime(&python) }.map_err(|e| e.to_string());
                    if let Ok(mut slot) = shared.lock() {
                        *slot = Some(result);
                    }
                });
            }
            if stop {
                if let Some(job) = &st.job {
                    job.stop.store(true, Ordering::Relaxed);
                }
            }
            if start_cloud {
                st.problem=None;
                match self.start_cloud_job_with(&mut st,picasso_asr::cloud::transcribe){
                    Ok(job)=>st.job=Some(job),
                    Err(e)=>st.problem=Some(e),
                }
            }
            if start_download || start_transcribe {
                st.problem = None;
                match self.start_job(&st, model, start_download) {
                    Ok(job) => st.job = Some(job),
                    Err(e) => st.problem = Some(e),
                }
            }
            if open {
                self.extra.auto_subtitles = Some(st);
            } else if let Some(job) = &st.job {
                // Closing the window stops what it was doing.
                job.stop.store(true, Ordering::Relaxed);
            }
        }
    }

    #[cfg(not(target_arch="wasm32"))]
    fn cloud_scope(&self,st:&AutoSubtitles)->CloudScope{
        CloudScope{epoch:self.epoch,revision:self.session.revision(),clip:st.clip,whole_timeline:st.whole_timeline,use_marks:st.use_marks}
    }
    #[cfg(not(target_arch="wasm32"))]
    fn cloud_seconds(&self,st:&AutoSubtitles)->Option<f64>{
        let p=self.project();let spf=f64::from(p.fps.den)/f64::from(p.fps.num.max(1));
        if st.whole_timeline {timeline_range(p,st.use_marks).map(|(_,d)|d as f64*spf)}
        else {let (_,c)=p.clip(st.clip?)?;(!c.reverse&&!c.freeze).then_some(c.duration as f64*spf*f64::from(c.speed))}
    }
    /// Trusted desktop transport injection is used by offline tests; in normal operation
    /// the only implementation is the fixed official HTTPS transport in picasso_asr::cloud.
    #[cfg(not(target_arch="wasm32"))]
    fn start_cloud_job_with<T>(&mut self,st:&mut AutoSubtitles,send:T)->Result<Job,String>
    where T:FnOnce(&str,&[f32],usize,&mut dyn FnMut(f32,&str)->bool)->picasso_asr::Result<picasso_asr::Transcript>+Send+'static{
        if st.provider!=SubtitleProvider::Cloud||!st.cloud_consent||st.cloud_scope!=Some(self.cloud_scope(st)){
            return Err("Confirm sending this selected audio to Deepgram before starting".into());
        }
        if !picasso_asr::cloud::valid_key(&st.cloud_key){return Err("Enter a valid Deepgram API token".into());}
        enum Input{Timeline(picasso_audio::AudioPlan,u64,u64),Clip(String,f64)}
        let project=self.project();
        let spf=f64::from(project.fps.den)/f64::from(project.fps.num.max(1));
        let (input,count,placement)=if st.whole_timeline{
            let (start,duration)=timeline_range(project,st.use_marks).ok_or("The timeline or marked In/Out range is empty")?;
            let first=picasso_audio::frames_to_samples(project,start);
            let total=picasso_audio::frames_to_samples(project,start+duration).saturating_sub(first);
            if total==0||total>picasso_asr::cloud::MAX_SAMPLES as u64*3{return Err("Cloud speech supports up to five minutes; mark a shorter In/Out range".into());}
            (Input::Timeline(picasso_audio::plan(project),first,total),total.div_ceil(3) as usize,Placement{start,duration,seconds_per_frame:spf,speed:1.0,timeline:true})
        }else{
            let id=st.clip.ok_or("Select a clip first")?;
            let (_,clip)=project.clip(id).ok_or("The clip is gone")?;
            let path=crate::waveform_align::sound_path(project,id).ok_or("This clip has no file audio")?;
            if clip.reverse||clip.freeze{return Err("Reversed or frozen clips cannot use selected-source speech recognition; select the audible timeline mix".into());}
            let speed=f64::from(clip.speed).max(0.01);
            let from=clip.source_in as f64*spf;
            let seconds=clip.duration as f64*spf*speed;
            if !seconds.is_finite()||seconds<=0.||seconds>picasso_asr::cloud::MAX_SECONDS as f64{return Err("Cloud speech supports up to five minutes of source audio; mark a shorter timeline range".into());}
            (Input::Clip(path,from),(seconds*16000.0).round() as usize,Placement{start:clip.start,duration:clip.duration,seconds_per_frame:spf,speed,timeline:false})
        };
        if !(1..=picasso_asr::cloud::MAX_SAMPLES).contains(&count){return Err("Select nonempty cloud speech audio up to five minutes".into());}
        let key=std::mem::take(&mut st.cloud_key);
        st.cloud_consent=false;st.cloud_scope=None;
        let max_words=st.max_words.clamp(1,15);
        let state=Arc::new(Mutex::new(JobState{what:"Preparing selected cloud audio".into(),..Default::default()}));
        let stop=Arc::new(AtomicBool::new(false));
        let shared=state.clone();let flag=stop.clone();
        let report=move |share:f32,what:&str|->bool{
            if let Ok(mut state)=shared.lock(){state.share=share;state.what=what.to_owned();}
            !flag.load(Ordering::Relaxed)
        };
        let finished=state.clone();
        std::thread::spawn(move || {
            let result=(||->Result<Vec<Heard>,String>{
                let collect=|reader:&mut dyn FnMut(usize)->Result<Vec<f32>,String>|->Result<Vec<f32>,String>{
                    let mut samples=Vec::with_capacity(count);
                    while samples.len()<count{
                        if !report(0.18*samples.len() as f32/count as f32,"Reading only selected audio"){return Err("cancelled".into());}
                        let n=(count-samples.len()).min(16000);
                        let block=reader(n)?;
                        if block.len()!=n||block.iter().any(|s|!s.is_finite()){return Err("Selected audio could not be decoded completely".into());}
                        samples.extend(block);
                    }
                    Ok(samples)
                };
                let pcm=match input{
                    Input::Timeline(plan,first,total)=>{
                        let mut reader=TimelineAudio::new(plan,first,total,&mut |_|report(0.0,"Preparing selected timeline mix"))?;
                        collect(&mut |n|reader.read(n))?
                    }
                    Input::Clip(path,from)=>{
                        let mut reader=FileAudio::open(&path,from)?;
                        collect(&mut |n|reader.read(n))?
                    }
                };
                if !report(0.2,"Preparing explicitly authorized cloud request"){return Err("cancelled".into());}
                let transcript=send(&key,&pcm,max_words,&mut |p,w|report(0.2+0.8*p,w)).map_err(|e|e.to_string())?;
                Ok(heard_cues(transcript,max_words,true))
            })();
            if let Ok(mut slot)=finished.lock(){slot.result=Some(result);}
        });
        Ok(Job{state,stop,stamp:Some((self.epoch,self.session.revision())),placement:Some(placement),cloud:true})
    }

    /// Starts the download of `model`, or the reading of the clip's sound with it.
    #[cfg(not(target_arch = "wasm32"))]
    fn start_job(
        &mut self,
        st: &AutoSubtitles,
        model: picasso_asr::Model,
        download: bool,
    ) -> Result<Job, String> {
        let models = models_dir();
        let model_dir = st
            .local_model
            .clone()
            .or_else(|| {
                models
                    .as_ref()
                    .map(|base| picasso_asr::models::dir_of(base, &model))
            })
            .ok_or("there is no folder to keep the model in")?;
        let python = picasso_asr::sherpa::runtime_path(
            self.extra.prefs.subtitle_python.as_deref().map(Path::new),
        );
        let speaker_job=if download{None}else{st.speakers.job()?};
        let mut placement = None;
        let state = Arc::new(Mutex::new(JobState {
            what: if download {
                "Downloading the model".into()
            } else {
                "Starting".into()
            },
            downloading: download,
            ..JobState::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, flag) = (state.clone(), stop.clone());
        let report = move |share: f32, what: &str| -> bool {
            if let Ok(mut s) = shared.lock() {
                s.share = share;
                if !what.is_empty() {
                    s.what = what.to_string();
                }
            }
            !flag.load(Ordering::Relaxed)
        };
        let finish = {
            let shared = state.clone();
            move |result: Result<Vec<Heard>, String>| {
                if let Ok(mut s) = shared.lock() {
                    s.result = Some(result);
                }
            }
        };
        if download {
            if st.local_model.is_some() {
                return Err("Local models are never downloaded".into());
            }
            let models = models.ok_or("there is no folder to keep the model in")?;
            std::thread::spawn(move || {
                let report = report;
                let result = picasso_asr::models::download(&models, &model, &mut |done, total| {
                    let mb = |b: u64| b / 1_000_000;
                    report(
                        done as f32 / total.max(1) as f32,
                        &format!("Downloading the model: {} of {} MB", mb(done), mb(total)),
                    )
                })
                .map(|()| Vec::new())
                .map_err(|e| e.to_string());
                finish(result);
            });
        } else if st.whole_timeline {
            let project = self.project();
            let (start, duration) = timeline_range(project, st.use_marks)
                .ok_or("The timeline or marked In/Out range is empty")?;
            let first = picasso_audio::frames_to_samples(project, start);
            let total =
                picasso_audio::frames_to_samples(project, start + duration).saturating_sub(first);
            if total == 0 || total > (MAX_SECONDS * f64::from(picasso_audio::SAMPLE_RATE)) as u64 {
                return Err("Select no more than two hours using In/Out marks".into());
            }
            let plan = picasso_audio::plan(project);
            let count=total.div_ceil(u64::from(picasso_audio::SAMPLE_RATE/16000)) as usize;
            if speaker_job.is_some() && count>picasso_asr::diarization::MAX_DIARIZATION_SAMPLES{return Err("Select a shorter marked range for speaker labels".into());}
            let spf = f64::from(project.fps.den) / f64::from(project.fps.num.max(1));
            placement = Some(Placement {
                start,
                duration,
                seconds_per_frame: spf,
                speed: 1.0,
                timeline: true,
            });
            let (language, max_words, model_segments) =
                (st.language.clone(), st.max_words, st.model_segments);
            std::thread::spawn(move || {
                let result = (|| {
                    let alternative=if speaker_job.is_some(){Some(plan.clone())}else{None};
                    let mut reader = TimelineAudio::new(plan, first, total, &mut |_| {
                        report(0.0, "Preparing selected timeline mix")
                    })?;
                    if !report(0.0, "Loading the local model") {
                        return Err("cancelled".into());
                    }
                    let count = total.div_ceil(u64::from(picasso_audio::SAMPLE_RATE / 16000)) as usize;
                    let mut heard = (|| {
                    if picasso_asr::sherpa::is_model_folder(&model_dir) {
                        let transcript = picasso_asr::sherpa::transcribe_stream(
                            &model_dir,
                            &python,
                            count,
                            max_words,
                            &mut |n| reader.read(n).map_err(|e| std::io::Error::other(e).into()),
                            &mut |p, w| report(p, w),
                        )
                        .map_err(|e| e.to_string())?;
                        return Ok(heard_cues(transcript, max_words, true));
                    }
                    if picasso_asr::faster::is_model_folder(&model_dir) {
                        let transcript = picasso_asr::faster::transcribe_stream(
                            &model_dir, &python, count, language.as_deref(), max_words,
                            &mut |n| reader.read(n).map_err(|e| std::io::Error::other(e).into()),
                            &mut |p,w| report(p,w),
                        ).map_err(|e| e.to_string())?;
                        return Ok(heard_cues(transcript, max_words, true));
                    }
                    let mut whisper =
                        picasso_asr::Whisper::load(&model_dir).map_err(|e| e.to_string())?;
                    let transcript = whisper
                        .transcribe_stream(
                            count,
                            language.as_deref(),
                            &mut |n| reader.read(n).map_err(|e| std::io::Error::other(e).into()),
                            &mut |p, w| report(p, w),
                        )
                        .map_err(|e| e.to_string())?;
                    Ok::<Vec<Heard>,String>(heard_cues(transcript, max_words, model_segments))
                    })()?;
                    if let (Some(job),Some(plan))=(speaker_job,alternative){
                        let mut reader=TimelineAudio::new(plan,first,total,&mut |_|report(0.0,"Preparing speaker-label audio"))?;
                        job.annotate(&mut heard,count,&mut |n|reader.read(n).map_err(|e|std::io::Error::other(e).into()),&mut |p,w|report(p,w))?;
                    }
                    Ok(heard)
                })();
                finish(result);
            });
        } else {
            let project = self.project();
            let id = st.clip.ok_or("Select a clip first")?;
            let (_, clip) = project.clip(id).ok_or("the clip is gone")?;
            let path = crate::waveform_align::sound_path(project, id)
                .ok_or("this clip has no file to take the sound from")?;
            if clip.reverse || clip.freeze {
                return Err("a reversed or frozen clip has no speech to hear".into());
            }
            let spf = f64::from(project.fps.den) / f64::from(project.fps.num.max(1));
            let speed = f64::from(clip.speed).max(0.01);
            let from = clip.source_in as f64 * spf;
            let shown = clip.duration as f64 * spf * speed;
            if shown > MAX_SECONDS {
                return Err("This source exceeds two hours. Use the timeline mix with a marked In/Out range.".into());
            }
            let count=(shown*16000.0).round() as usize;
            if speaker_job.is_some()&&count>picasso_asr::diarization::MAX_DIARIZATION_SAMPLES{return Err("Select a shorter clip for speaker labels".into());}
            placement = Some(Placement {
                start: clip.start,
                duration: clip.duration,
                seconds_per_frame: spf,
                speed,
                timeline: false,
            });
            let (language, max_words, model_segments) =
                (st.language.clone(), st.max_words, st.model_segments);
            std::thread::spawn(move || {
                let mut report = report;
                let result=(||{let mut heard=transcribe_file_local(&model_dir,&python,&path,(from,shown),language.as_deref(),max_words,model_segments,&mut report)?;
                    if let Some(job)=speaker_job{let mut reader=FileAudio::open(&path,from)?;job.annotate(&mut heard,count,&mut |n|reader.read(n).map_err(|e|std::io::Error::other(e).into()),&mut report)?;}
                    Ok(heard)})();
                finish(result);
            });
        }
        Ok(Job {
            state,
            stop,
            stamp: (!download).then_some((self.epoch, self.session.revision())),
            placement,
            cloud:false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(spans: &[(u64, u64, &str)]) -> Vec<Heard> {
        spans
            .iter()
            .map(|&(a, b, t)| Heard {
                start_ms: a,
                end_ms: b,
                text: t.into(),
            })
            .collect()
    }

    #[test]
    fn what_was_heard_lands_on_the_timeline_frames_of_the_clip() {
        // A clip at frame 100, 250 frames long (10 seconds), 25 fps (0.04 s a frame), normal speed.
        let cues = frame_cues(
            &heard(&[
                (1000, 3000, "Hello"),
                (3000, 5000, "there"),
                (9000, 12_000, "late"),
                (11_000, 12_000, "past"),
            ]),
            (100, 250),
            0.04,
            1.0,
        );
        // The one that starts after the clip ends is dropped; the one that runs over is cut to it.
        assert_eq!(cues.len(), 3);
        assert_eq!((cues[0].start, cues[0].end), (125, 175));
        assert_eq!((cues[1].start, cues[1].end), (175, 225));
        assert_eq!((cues[2].start, cues[2].end), (325, 350));
        let beyond = frame_cues(&heard(&[(20_000, 21_000, "x")]), (100, 250), 0.04, 1.0);
        assert!(beyond.is_empty());
    }

    #[test]
    fn the_times_follow_the_speed_of_the_clip_and_never_overlap() {
        // At twice the speed the sound passes in half the time.
        let fast = frame_cues(&heard(&[(4000, 6000, "Quick")]), (0, 1000), 0.04, 2.0);
        assert_eq!((fast[0].start, fast[0].end), (50, 75));
        // Overlapping cues are cut where the next begins; a blank cue goes.
        let tangled = frame_cues(
            &heard(&[(0, 3000, "One"), (2000, 4000, "Two"), (4000, 5000, "  ")]),
            (0, 1000),
            0.04,
            1.0,
        );
        assert_eq!(tangled.len(), 2);
        assert_eq!(tangled[0].end, tangled[1].start);
        assert!(tangled.iter().all(|c| c.end > c.start));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn timeline_transcription_reads_the_real_mix_with_gaps_and_offsets() {
        use picasso_audio::{encode_wav, wav_header, AudioPlan, ClipSound, WavFormat, SAMPLE_RATE};
        let root =
            std::env::temp_dir().join(format!("picasso-subtitle-mix-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("tone.wav");
        let mut bytes = wav_header(WavFormat::Pcm16, SAMPLE_RATE, SAMPLE_RATE as u64 * 2).unwrap();
        let data = vec![0.2; SAMPLE_RATE as usize * 4];
        encode_wav(WavFormat::Pcm16, &data, &mut bytes);
        std::fs::write(&path, bytes).unwrap();
        let sr = u64::from(SAMPLE_RATE);
        let mut clip = ClipSound::plain(
            picasso_core::MediaId(1),
            &path.to_string_lossy(),
            sr,
            sr,
            sr / 2,
        );
        clip.gain = 0.5;
        let mut second = clip.clone();
        second.start = 2 * sr;
        second.gain = 1.0;
        let plan = AudioPlan {
            clips: vec![clip, second],
            ..AudioPlan::default()
        };
        let mono = timeline_sound_16k(plan.clone(), 4 * sr, &mut |_| true).unwrap();
        assert_eq!(mono.len(), 64000);
        assert!(mono[..15000].iter().all(|x| x.abs() < 0.00001));
        assert!((mono[20000] - 0.1).abs() < 0.005, "{}", mono[20000]);
        assert!((mono[36000] - 0.2).abs() < 0.005, "{}", mono[36000]);
        assert!(mono[49000..].iter().all(|x| x.abs() < 0.00001));
        assert!(timeline_sound_16k(plan.clone(), 4 * sr, &mut |_| false).is_err());
        std::fs::remove_file(&path).unwrap();
        assert!(timeline_sound_16k(plan, 4 * sr, &mut |_| true).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn marked_timeline_mix_starts_at_the_exact_sample_and_ignores_off_range_missing_media() {
        use picasso_audio::{encode_wav, wav_header, AudioPlan, ClipSound, WavFormat, SAMPLE_RATE};
        let folder =
            std::env::temp_dir().join(format!("picasso-subtitle-range-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("tone.wav");
        let sr = u64::from(SAMPLE_RATE);
        let mut bytes = wav_header(WavFormat::Pcm16, SAMPLE_RATE, sr * 3).unwrap();
        let mut data = vec![0.1; SAMPLE_RATE as usize * 2];
        data.extend(vec![0.3; SAMPLE_RATE as usize * 2]);
        data.extend(vec![0.5; SAMPLE_RATE as usize * 2]);
        encode_wav(WavFormat::Pcm16, &data, &mut bytes);
        std::fs::write(&path, bytes).unwrap();
        let good = ClipSound::plain(
            picasso_core::MediaId(1),
            &path.to_string_lossy(),
            0,
            sr * 3,
            0,
        );
        let missing = ClipSound::plain(
            picasso_core::MediaId(2),
            "/nonexistent/outside.wav",
            sr * 10,
            sr,
            0,
        );
        let plan = AudioPlan {
            clips: vec![good, missing],
            ..Default::default()
        };
        let mut reader = TimelineAudio::new(plan, sr, sr * 2, &mut |_| true).unwrap();
        let one = reader.read(16000).unwrap();
        let two = reader.read(16000).unwrap();
        assert_eq!(one.len(), 16000);
        assert_eq!(two.len(), 16000);
        assert!((one[100] - 0.3).abs() < 0.005);
        assert!((two[100] - 0.5).abs() < 0.005);
        let cues = frame_cues(&heard(&[(0, 1000, "range")]), (24, 48), 1.0 / 24.0, 1.0);
        assert_eq!((cues[0].start, cues[0].end), (24, 48));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn frame_quantization_merges_simultaneous_tiny_cues_without_overlap() {
        let cues = frame_cues(
            &heard(&[(0, 10, "a"), (10, 20, "b"), (50, 90, "c")]),
            (10, 10),
            1.0 / 24.0,
            1.0,
        );
        assert_eq!(cues.len(), 2);
        assert_eq!(&cues[0].text, "a b");
        assert!(cues[0].end <= cues[1].start);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires real installed Faster-Whisper runtime, local CT2 model and PCM fixture"]
    fn ct2_real_clip_and_timeline_create_undoable_subtitles() {real_subtitle_job(false);}

    #[cfg(not(target_arch="wasm32"))]
    #[test]
    #[ignore="requires explicit real ASR and diarization models, runtime and two-speaker fixture"]
    fn real_anonymous_speaker_subtitles_in_the_timeline(){real_subtitle_job(true);}

    #[cfg(not(target_arch="wasm32"))]
    fn real_subtitle_job(with_speakers:bool) {
        use picasso_core::{Command, MediaSource, Outcome, TrackKind};
        use picasso_audio::{encode_wav, wav_header, WavFormat};
        let dir = PathBuf::from(std::env::var_os("PICASSO_CT2_TEST_DIR").expect("model"));
        let python = PathBuf::from(std::env::var_os("PICASSO_CT2_TEST_PYTHON").expect("runtime"));
        let bytes = std::fs::read(std::env::var_os(if with_speakers{"PICASSO_DIARIZATION_TEST_PCM"}else{"PICASSO_CT2_TEST_PCM"}).expect("PCM")).unwrap();
        let mono: Vec<f32> = bytes.chunks_exact(4).map(|p|f32::from_le_bytes(p.try_into().unwrap())).collect();
        let duration = mono.len() as f64 / 16000.0;
        let stereo:Vec<f32>=mono.iter().flat_map(|x| [*x,*x]).collect();
        let path=std::env::temp_dir().join(format!("picasso-ct2-ui-{}.wav",std::process::id()));
        let mut wav=wav_header(WavFormat::Pcm16,16000,mono.len() as u64).unwrap();
        encode_wav(WavFormat::Pcm16,&stereo,&mut wav);std::fs::write(&path,wav).unwrap();
        for timeline in [false,true] {if with_speakers&&!timeline{continue;}
            let ctx=Context::default();let mut app=StudioApp::new(&ctx);
            let frames=(duration* f64::from(app.project().fps.num)/f64::from(app.project().fps.den)).floor() as u64;
            let Some(Outcome::Media(media))=app.run(Command::AddMedia{name:"Speech".into(),source:MediaSource::Audio{path:path.to_string_lossy().into()},length:Some(frames),default_duration:frames}) else {panic!("media")};
            let Some(Outcome::Track(track))=app.run(Command::AddTrack{kind:TrackKind::Audio}) else {panic!("track")};
            let Some(Outcome::Clip(clip))=app.run(Command::AddClip{track,media,start:12,duration:Some(frames),with_sound:false}) else {panic!("clip")};
            app.select_only(clip);if timeline {app.run(Command::SetMarks{mark_in:Some(12),mark_out:Some(12+frames)}); }app.open_auto_subtitles();app.extra.prefs.subtitle_python=Some(python.to_string_lossy().into());
            let mut state=app.extra.auto_subtitles.take().expect("actual subtitle dialog");state.local_model=Some(dir.clone());state.whole_timeline=timeline;state.use_marks=timeline;state.language=Some("en".into());state.max_words=3;
            if with_speakers{state.speakers=SpeakerOptions{enabled:true,segmentation:Some(PathBuf::from(std::env::var_os("PICASSO_DIARIZATION_TEST_SEGMENTATION").unwrap())),embedding:Some(PathBuf::from(std::env::var_os("PICASSO_DIARIZATION_TEST_EMBEDDING").unwrap())),python:Some(PathBuf::from(std::env::var_os("PICASSO_DIARIZATION_TEST_PYTHON").unwrap())),expected:2};}
            let model=picasso_asr::models::MODELS[state.model];let tracks=app.project().tracks.len();state.job=Some(app.start_job(&state,model,false).expect("start local model"));app.extra.auto_subtitles=Some(state);
            let start=std::time::Instant::now();loop{let mut frame=ctx.run_ui(egui::RawInput::default(),|ui|app.auto_subtitles_window(&ui.ctx().clone()));frame.textures_delta.clear();if app.extra.auto_subtitles.as_ref().is_none_or(|s|s.job.is_none()){break;}assert!(start.elapsed()<std::time::Duration::from_secs(180),"model timeout");std::thread::sleep(std::time::Duration::from_millis(50));}
            assert!(app.extra.auto_subtitles.as_ref().is_none_or(|s|s.problem.is_none()),"{}",app.extra.auto_subtitles.as_ref().and_then(|s|s.problem.as_deref()).unwrap_or_default());
            assert_eq!(app.project().tracks.len(),tracks+1);
            let cues=crate::subtitles::cues(app.project(),0,app.project().duration());let text=cues.iter().map(|c|c.text.to_lowercase()).collect::<Vec<_>>().join(" ");if with_speakers{assert!(text.contains("speaker 1:")&&text.contains("speaker 2:"),"{text}");}else{assert!(text.contains("video"),"{text}");}assert!(cues.len()>=2&&cues.windows(2).all(|w|w[0].end<=w[1].start));
            assert!(cues.first().unwrap().start>=12 && cues.last().unwrap().end<=12+frames,"placement stays inside the clip or selected marked range");app.session.undo();assert_eq!(app.project().tracks.len(),tracks);
        }
        let _=std::fs::remove_file(path);
    }

    #[cfg(not(target_arch="wasm32"))]
    #[test]
    fn cloud_fixture_job_requires_current_consent_and_creates_native_undoable_captions() {
        use picasso_core::{Command,MediaSource,Outcome,TrackKind};
        use picasso_audio::{encode_wav,wav_header,WavFormat};
        // Explicit fixture-only response in Deepgram's documented real shape.
        const FIXTURE:&[u8]=br#"{"results":{"channels":[{"alternatives":[{"transcript":"Fixture hello.","words":[{"word":"fixture","punctuated_word":"Fixture","start":0.1,"end":0.7,"confidence":0.95},{"word":"hello","punctuated_word":"hello.","start":0.8,"end":1.5,"confidence":0.91}]}]}]}}"#;
        let path=std::env::temp_dir().join(format!("picasso-cloud-fixture-{}.wav",std::process::id()));
        let mut wav=wav_header(WavFormat::Pcm16,48000,192000).unwrap();
        let samples:Vec<_>=(0..192000).flat_map(|i|[if (48000..144000).contains(&i){0.25}else{0.75};2]).collect();
        encode_wav(WavFormat::Pcm16,&samples,&mut wav);std::fs::write(&path,&wav).unwrap();
        for timeline in [false,true]{
            let ctx=Context::default();let mut app=StudioApp::new(&ctx);
            let frames=app.project().fps.nominal();let clip_start=frames*2;
            let Some(Outcome::Media(media))=app.run(Command::AddMedia{name:"Scoped synthetic speech fixture".into(),source:MediaSource::Audio{path:path.to_string_lossy().into()},length:Some(frames*4),default_duration:frames*2}) else{panic!("media")};
            let Some(Outcome::Track(track))=app.run(Command::AddTrack{kind:TrackKind::Audio})else{panic!("track")};
            let Some(Outcome::Clip(clip))=app.run(Command::AddClip{track,media,start:clip_start,duration:Some(frames*2),with_sound:false})else{panic!("clip")};
            app.run(Command::SlipClip{clip,source_in:frames}).expect("choose two-second source interval");
            app.select_only(clip);
            if timeline{app.run(Command::SetMarks{mark_in:Some(clip_start),mark_out:Some(clip_start+frames*2)});}
            app.open_auto_subtitles();
            let mut st=app.extra.auto_subtitles.take().expect("native subtitle dialog");
            assert!(st.provider==SubtitleProvider::Cloud);assert!(!st.cloud_consent);assert!(st.cloud_key.is_empty());
            st.whole_timeline=timeline;st.use_marks=timeline;st.max_words=1;
            st.cloud_key="fixture-only-not-a-real-key".into();
            assert!(app.start_cloud_job_with(&mut st,|_,_,_,_|panic!("unapproved upload")).is_err());
            st.cloud_consent=true;st.cloud_scope=Some(CloudScope{epoch:app.epoch.wrapping_add(1),..app.cloud_scope(&st)});
            assert!(app.start_cloud_job_with(&mut st,|_,_,_,_|panic!("stale approval upload")).is_err());
            st.cloud_scope=Some(app.cloud_scope(&st));
            // Real timeline revision invalidates prior consent, even when the previous marks are restored.
            app.run(Command::SetMarks{mark_in:Some(clip_start+1),mark_out:Some(clip_start+frames*2)}).unwrap();
            assert!(app.start_cloud_job_with(&mut st,|_,_,_,_|panic!("outdated revision upload")).is_err());
            app.run(Command::SetMarks{mark_in:Some(clip_start),mark_out:Some(clip_start+frames*2)}).unwrap();
            assert!(app.start_cloud_job_with(&mut st,|_,_,_,_|panic!("restored marks must still be reapproved")).is_err());
            st.cloud_scope=Some(app.cloud_scope(&st));
            // Stop after a fixture result is ready but before the GUI accepts it. No caption edits.
            let stopped=app.start_cloud_job_with(&mut st,|key,pcm,max_words,progress|picasso_asr::cloud::transcribe_with_transport(key,pcm,max_words,progress,&mut |_,_|Ok(FIXTURE.to_vec()))).unwrap();
            let start=std::time::Instant::now();
            while stopped.snapshot().result.is_none(){assert!(start.elapsed()<std::time::Duration::from_secs(10));std::thread::sleep(std::time::Duration::from_millis(10));}
            stopped.stop.store(true,Ordering::Relaxed);
            let tracks=app.project().tracks.len();
            st.job=Some(stopped);app.extra.auto_subtitles=Some(st);
            let mut frame=ctx.run_ui(egui::RawInput::default(),|ui|app.auto_subtitles_window(&ui.ctx().clone()));frame.textures_delta.clear();
            assert_eq!(app.project().tracks.len(),tracks);
            let mut st=app.extra.auto_subtitles.take().unwrap();
            assert!(st.job.is_none());assert!(st.cloud_key.is_empty());assert!(!st.cloud_consent);
            st.max_words=1;st.cloud_key="fixture-only-not-a-real-key".into();st.cloud_consent=true;st.cloud_scope=Some(app.cloud_scope(&st));
            let called=Arc::new(AtomicBool::new(false));let counted=called.clone();
            let job=app.start_cloud_job_with(&mut st,move |key,pcm,max_words,progress|{
                assert_eq!(key,"fixture-only-not-a-real-key");assert_eq!(pcm.len(),32000);
                // The independent source has 0.75 outside the exact selection. None of
                // those samples may reach the cloud transport. Native decoder/mix is real.
                assert!(pcm.iter().all(|v|(*v-0.25).abs()<0.005),"selected PCM outside expected source interval");
                picasso_asr::cloud::transcribe_with_transport(key,pcm,max_words,progress,&mut |request,_|{
                    counted.store(true,Ordering::Relaxed);
                    assert_eq!(request.endpoint(),picasso_asr::cloud::ENDPOINT);
                    assert_eq!(request.wav.len(),64044);Ok(FIXTURE.to_vec())
                })
            }).expect("approved fixture cloud job");
            assert!(st.cloud_key.is_empty());assert!(!st.cloud_consent);
            let tracks=app.project().tracks.len();
            st.job=Some(job);app.extra.auto_subtitles=Some(st);
            let start=std::time::Instant::now();
            loop{
                let mut frame=ctx.run_ui(egui::RawInput::default(),|ui|app.auto_subtitles_window(&ui.ctx().clone()));frame.textures_delta.clear();
                if app.extra.auto_subtitles.as_ref().is_none_or(|s|s.job.is_none()){break;}
                assert!(start.elapsed()<std::time::Duration::from_secs(10),"fixture job timeout");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(called.load(Ordering::Relaxed));
            assert_eq!(app.project().tracks.len(),tracks+1,"GUI consumed actual fixture result");
            let cues=crate::subtitles::cues(app.project(),0,app.project().duration());
            assert_eq!(cues.len(),2);assert_eq!(cues[0].text,"Fixture");assert_eq!(cues[1].text,"hello.");
            assert_eq!(cues[0].start,clip_start+(0.1*frames as f64).round() as u64);
            assert_eq!(cues[1].end,clip_start+(1.5*frames as f64).round() as u64);
            assert!(cues[0].end<=cues[1].start);
            app.session.undo();assert_eq!(app.project().tracks.len(),tracks);
            assert_eq!(std::fs::read(&path).unwrap(),wav);
        }
        let _=std::fs::remove_file(path);
    }

    #[test]
    fn language_names_are_for_people_and_fall_back_to_the_code() {
        assert_eq!(language_name("de"), "German (de)");
        assert_eq!(language_name("haw"), "haw");
    }
}
