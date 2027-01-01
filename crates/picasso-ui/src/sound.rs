//! The sound of the project: plays the mix while the timeline plays, measures the level for the
//! meter and gives the waveforms the timeline draws. The browser build has no sound yet.

use std::sync::Arc;

use picasso_core::{MediaId, Project};

/// How much sound one scrub plays: a tenth of a second. While the playhead moves a new piece
/// starts at each new place, and the piece it is on is left to finish once the drag pauses.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the browser build has no sound yet
const SCRUB: u64 = picasso_audio::SAMPLE_RATE as u64 / 10;
/// Loop Jog auditions 80 milliseconds immediately before the playhead.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
const JOG: u64 = picasso_audio::SAMPLE_RATE as u64 * 80 / 1000;

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn jog_range(at: u64) -> (u64, u64) {
    (at.saturating_sub(JOG), at.max(1))
}

/// What a scrub does this frame.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScrubStep {
    /// Start a piece at this sample.
    Start(u64),
    /// Move the piece being played to this sample.
    Move(u64),
    /// The piece being played has reached its end: let it fall silent.
    Stop,
    /// The piece being played is still going.
    Keep,
}

/// What the scrub does at `at`, where `playing` is the piece being played (the sample it started
/// at and the sample it stops at) and `position` is where the sound card has got to.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn scrub_step(playing: Option<(u64, u64)>, at: u64, position: u64) -> ScrubStep {
    match playing {
        None => ScrubStep::Start(at),
        Some((was, _)) if was != at => ScrubStep::Move(at),
        Some((_, end)) if position >= end => ScrubStep::Stop,
        Some(_) => ScrubStep::Keep,
    }
}

/// Independent audition timeline in bin order. Build only on order/project changes; never
/// modify the working project. Still/generator intervals remain silent, as do video files
/// without an audio stream. Compound items use the real project audio planner.
#[cfg(not(target_arch="wasm32"))]
pub(crate) fn source_tape_plan(project:&Project,items:&[(MediaId,u64)])->picasso_audio::AudioPlan {
    use picasso_core::{Command,Outcome,TrackKind,Timeline};
    let mut tape=project.clone();
    tape.timelines.push(Timeline{id:project.timeline_id,name:project.timeline_name.clone(),
        tracks:project.tracks.clone(),markers:project.markers.clone(),mark_in:project.mark_in,
        mark_out:project.mark_out,compound:false});
    tape.timeline_id=u64::MAX;
    tape.tracks.clear();
    let Ok(Outcome::Track(video))=(Command::AddTrack{kind:TrackKind::Video}).apply(&mut tape) else {return Default::default();};
    let Ok(Outcome::Track(audio))=(Command::AddTrack{kind:TrackKind::Audio}).apply(&mut tape) else {return Default::default();};
    let mut start=0u64;
    for &(id,duration) in items {
        if let Some(media)=tape.media(id) {
            let track=if media.source.track_kind()==TrackKind::Audio{audio}else{video};
            let _=(Command::AddClip{track,media:id,start,duration:Some(duration),with_sound:false}).apply(&mut tape);
        }
        start=start.saturating_add(duration);
    }
    picasso_audio::plan(&tape)
}

/// Plays the project's sound, in step with the playhead.
pub(crate) struct Sound {
    #[cfg(not(target_arch = "wasm32"))]
    engine: native::Engine,
}

impl Sound {
    /// `ctx` is asked to repaint when a waveform has been measured.
    pub(crate) fn new(ctx: &egui::Context) -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            Self {}
        }
        #[cfg(not(target_arch = "wasm32"))]
        Self {
            engine: native::Engine::new(ctx.clone()),
        }
    }

    /// Called every frame. `play_edit_key` changes when the project was edited; `playing` is true
    /// while the timeline plays forward at normal speed (the only time sound is played on its
    /// own), and `scrubbing` while the playhead is dragged, when short pieces of the mix are
    /// played as it moves (Audio Scrubbing).
    pub(crate) fn sync(
        &mut self,
        project: &Project,
        edit_key: (u64, u64),
        playhead: u64,
        playing: bool,
        scrubbing: bool,
        loop_jog: bool,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        self.engine
            .sync(project, edit_key, playhead, playing, scrubbing, loop_jog);
        #[cfg(target_arch = "wasm32")]
        let _ = (project, edit_key, playhead, playing, scrubbing, loop_jog);
    }

    pub(crate) fn sync_tape(&mut self,project:&Project,key:(u64,u64),items:&[(MediaId,u64)],at:u64,playing:bool) {
        #[cfg(not(target_arch="wasm32"))]
        self.engine.sync_tape(project,key,items,at,playing);
        #[cfg(target_arch="wasm32")]
        let _=(project,key,items,at,playing);
    }

    pub(crate) fn tape_position(&self,project:&Project,key:(u64,u64),items:&[(MediaId,u64)])->Option<u64> {
        #[cfg(not(target_arch="wasm32"))]
        return self.engine.tape_position(project,key,items);
        #[cfg(target_arch="wasm32")]
        {let _=(project,key,items);None}
    }

    pub(crate) fn end_tape(&mut self) {
        #[cfg(not(target_arch="wasm32"))]
        self.engine.end_tape();
    }

    pub(crate) fn tape_audio_unavailable(&self)->bool {
        #[cfg(not(target_arch="wasm32"))]
        return self.engine.unavailable;
        #[cfg(target_arch="wasm32")]
        true
    }

    pub(crate) fn cache_audio_effects(
        &mut self,
        frames: u64,
        key: (u64, u64),
    ) -> Result<String, String> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.engine.cache_audio_effects(frames, key);
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (frames, key);
            Err("Audio FX caching requires the desktop app".into())
        }
    }

    pub(crate) fn cache_message(&mut self) -> Option<Result<String, String>> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.engine.cache_message.take();
        #[cfg(target_arch = "wasm32")]
        None
    }

    pub(crate) fn cache_active(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.engine.cache_active();
        #[cfg(target_arch = "wasm32")]
        false
    }

    /// The level of the left and right channels since the last call, 0.0 to 1.0 and beyond.
    pub(crate) fn meter(&mut self) -> (f32, f32) {
        #[cfg(not(target_arch = "wasm32"))]
        return self.engine.meter();
        #[cfg(target_arch = "wasm32")]
        (0.0, 0.0)
    }

    /// The loudness blocks played since the last call, and the highest true peak among them.
    pub(crate) fn loudness(&mut self) -> (Vec<f64>, f32) {
        #[cfg(not(target_arch = "wasm32"))]
        return self.engine.loudness();
        #[cfg(target_arch = "wasm32")]
        (Vec::new(), 0.0)
    }

    /// The level of each track's sound (left, right) since the last call, in the order of the
    /// project's tracks.
    pub(crate) fn track_meters(&mut self) -> Vec<(f32, f32)> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.engine.track_meters();
        #[cfg(target_arch = "wasm32")]
        Vec::new()
    }

    /// The waveform of a video's sound: one byte per fiftieth of a second. `None` while it is
    /// being measured, or when the file has no sound.
    pub(crate) fn peaks(&self, media: MediaId, path: &str) -> Option<Arc<Vec<u8>>> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.engine.peaks(media, path);
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (media, path);
            None
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::sync::Arc;

    use picasso_audio::{
        plan, AudioFxCache, AudioOutput, AudioPlan, AudioPool, Peaks, SAMPLE_RATE,
    };
    use picasso_core::{MediaId, Project};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, TryRecvError};

    use super::{jog_range, scrub_step, ScrubStep, SCRUB};

    /// The playhead and the sound may be this far apart (in samples) before the sound jumps.
    const CLOCK_SLACK: i64 = SAMPLE_RATE as i64 / 15;
    /// How far ahead of the play position sound is decoded, in seconds.
    const AHEAD: u64 = 4;

    type CacheResult = Result<AudioFxCache, String>;

    struct CacheJob {
        receiver: Receiver<CacheResult>,
        cancelled: Arc<AtomicBool>,
    }
    impl Drop for CacheJob {
        fn drop(&mut self) {
            self.cancelled.store(true, Ordering::Relaxed);
        }
    }

    struct TapePlayback {
        key:(u64,u64),
        items:Vec<(MediaId,u64)>,
        plan:AudioPlan,
        active:bool,
        warmed:Option<u64>,
    }

    pub(super) struct Engine {
        ctx: egui::Context,
        pool: Arc<AudioPool>,
        output: Option<AudioOutput>,
        /// Opening the sound device failed; do not try again every frame.
        pub(super) unavailable: bool,
        tape:Option<TapePlayback>,
        plan: AudioPlan,
        key: Option<(u64, u64)>,
        cache_job: Option<CacheJob>,
        cached: Option<Arc<AudioFxCache>>,
        pub(super) cache_message: Option<Result<String, String>>,
        active: bool,
        /// The sample the pool was last asked to decode from.
        warmed: Option<u64>,
        /// Where the scrub is playing, and the sample it stops at: `None` when not scrubbing.
        scrub: Option<(u64, u64)>,
        jogging: bool,
        /// The sound being played is a scrub, not the timeline running: it is not measured for
        /// loudness.
        scrubbing: bool,
        meter: (f32, f32),
        /// The loudness blocks already read from the output.
        loudness_seen: u64,
        track_meters: Vec<(f32, f32)>,
    }

    impl Engine {
        pub(super) fn new(ctx: egui::Context) -> Self {
            let repaint = ctx.clone();
            Self {
                pool: Arc::new(AudioPool::new(move || repaint.request_repaint())),
                ctx,
                output: None,
                unavailable: false,
                tape:None,
                plan: AudioPlan::default(),
                key: None,
                cache_job: None,
                cached: None,
                cache_message: None,
                active: false,
                warmed: None,
                scrub: None,
                jogging: false,
                scrubbing: false,
                meter: (0.0, 0.0),
                track_meters: Vec::new(),
                loudness_seen: 0,
            }
        }

        pub(super) fn cache_active(&self) -> bool {
            self.cache_job.is_some() || self.cached.is_some()
        }

        fn clear_cache(&mut self) {
            // Keep the worker until it actually returns; repeated cancel/start clicks must not
            // create an unbounded number of background renders.
            if let Some(job) = &self.cache_job {
                job.cancelled.store(true, Ordering::Relaxed);
            }
            self.cached = None;
            if let Some(out) = &self.output {
                out.set_fx_cache(None);
            }
        }

        pub(super) fn cache_audio_effects(
            &mut self,
            frames: u64,
            key: (u64, u64),
        ) -> Result<String, String> {
            if self.cache_active() {
                self.clear_cache();
                return Ok("Audio FX cache cleared".into());
            }
            if self.key != Some(key) {
                return Err("The audio mix has just changed; try caching again".into());
            }
            let plan = self.plan.clone();
            let ctx = self.ctx.clone();
            let cancelled = Arc::new(AtomicBool::new(false));
            let token = cancelled.clone();
            let (send, receiver) = mpsc::channel();
            std::thread::spawn(move || {
                let result = AudioFxCache::render(&plan, frames, &token);
                let _ = send.send(result);
                ctx.request_repaint();
            });
            self.cache_job = Some(CacheJob {
                receiver,
                cancelled,
            });
            Ok("Rendering audio effects cache… choose Cache Audio Effects again to cancel".into())
        }

        fn poll_cache(&mut self) {
            let Some(job) = &self.cache_job else {
                return;
            };
            let result = match job.receiver.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => Err("audio FX caching worker stopped".into()),
                Err(TryRecvError::Empty) => return,
            };
            let cancelled = job.cancelled.load(Ordering::Relaxed);
            self.cache_job = None;
            if cancelled {
                return;
            }
            self.cache_message = Some(match result {
                Ok(cache) => {
                    let n = cache.track_count();
                    let cache = Arc::new(cache);
                    if let Some(out) = &self.output {
                        if !out.set_fx_cache(Some(cache.clone())) {
                            self.cached = None;
                            self.cache_message =
                                Some(Err("audio mix changed before cache completed".into()));
                            return;
                        }
                    }
                    self.cached = Some(cache);
                    Ok(format!("Cached audio effects on {n} track(s). Bus effects remain live; edits clear the cache."))
                }
                Err(error) => Err(error),
            });
        }

        pub(super) fn end_tape(&mut self) {
            if self.tape.take().is_none(){return;}
            if let Some(out)=&self.output {
                out.pause();
                out.set_plan(self.plan.clone());
                if let Some(cache)=&self.cached{out.set_fx_cache(Some(cache.clone()));}
            }
            self.drop_loudness();
            self.active=false;
            self.scrubbing=false;
            self.warmed=None;
        }

        #[cfg(test)]
        pub(super) fn tape_levels(&self)->(f32,f32){
            self.output.as_ref().map_or((0.0,0.0),|out|out.take_levels())
        }

        pub(super) fn tape_position(&self,project:&Project,key:(u64,u64),items:&[(MediaId,u64)])->Option<u64>{
            let tape=self.tape.as_ref()?;
            if !tape.active || tape.key!=key || tape.items!=items{return None;}
            let n=(u128::from(self.output.as_ref()?.position())+1)*u128::from(project.fps.num)-1;
            let d=u128::from(SAMPLE_RATE)*u128::from(project.fps.den.max(1));
            Some((n/d).min(u128::from(u64::MAX)) as u64)
        }

        pub(super) fn sync_tape(&mut self,project:&Project,key:(u64,u64),items:&[(MediaId,u64)],at:u64,playing:bool){
            let changed=self.tape.as_ref().is_none_or(|t|t.key!=key||t.items!=items);
            if changed {
                self.end_tape();
                self.end_scrub();
                if let Some(out)=&self.output{out.pause();}
                self.active=false;
                self.tape=Some(TapePlayback{key,items:items.to_vec(),plan:super::source_tape_plan(project,items),active:false,warmed:None});
            }
            let sample=picasso_audio::frames_to_samples(project,at);
            if playing{self.open();}
            let Some(tape)=&mut self.tape else{return;};
            if !playing{
                if tape.active{
                    if let Some(out)=&self.output{out.pause();}
                    tape.active=false;
                }
                if tape.warmed!=Some(sample){self.pool.prefetch(&tape.plan,sample,AHEAD);tape.warmed=Some(sample);}
                self.active=false;
                return;
            }
            let Some(out)=&self.output else{return;};
            if !tape.active {
                out.set_plan(tape.plan.clone());
                self.pool.prefetch(&tape.plan,sample,AHEAD);
                out.play(sample);
                tape.active=true;
                tape.warmed=Some(sample);
            } else {
                let position=out.position();
                if tape.warmed.is_none_or(|w|position.abs_diff(w)>=u64::from(SAMPLE_RATE)/2){
                    self.pool.prefetch(&tape.plan,position,AHEAD);
                    tape.warmed=Some(position);
                }
            }
            // Source audition has its own clock, and must never affect timeline loudness
            // measurements. It uses the same already-open output, not a competing stream.
            self.active=false;
            self.drop_loudness();
            self.ctx.request_repaint();
        }

        pub(super) fn sync(
            &mut self,
            project: &Project,
            key: (u64, u64),
            playhead: u64,
            playing: bool,
            scrubbing: bool,
            loop_jog: bool,
        ) {
            if self.tape.is_some() {
                if playing || scrubbing || self.key.is_some_and(|old|old.0!=key.0) { self.end_tape(); }
                else {
                    if self.tape.as_ref().is_some_and(|t|t.active) {
                        if let Some(out)=&self.output {
                            let (l,r)=out.take_levels();
                            self.meter=(l.max(self.meter.0*0.85),r.max(self.meter.1*0.85));
                            // Source audition meters must not be assigned to timeline tracks.
                            let _=out.take_track_levels();
                        }
                    }
                    self.drop_loudness();
                    return;
                }
            }
            if self.key != Some(key) {
                if self.cache_active() {
                    self.clear_cache();
                    self.cache_message =
                        Some(Ok("Audio FX cache cleared because the mix changed".into()));
                }
                // A different project (or an edit): new pool for a new project, new plan always.
                if self.key.is_some_and(|k| k.0 != key.0) {
                    let repaint = self.ctx.clone();
                    self.pool = Arc::new(AudioPool::new(move || repaint.request_repaint()));
                    self.output = None;
                    self.active = false;
                    self.scrub = None;
                }
                self.key = Some(key);
                self.plan = plan(project);
                if let Some(out) = &self.output {
                    out.set_plan(self.plan.clone());
                }
                self.warmed = None;
            }
            self.poll_cache();
            let fps = project.fps;
            let at = u64::try_from(
                u128::from(playhead) * u128::from(SAMPLE_RATE) * u128::from(fps.den)
                    / u128::from(fps.num.max(1)),
            )
            .unwrap_or(0);
            if playing {
                self.end_scrub();
                self.open();
                let Some(out) = &self.output else { return };
                if !self.active {
                    out.play(at);
                    self.active = true;
                } else if (out.position() as i64 - at as i64).abs() > CLOCK_SLACK {
                    out.seek(at);
                }
                // Keep decoding ahead of the play position, once a second.
                let position = out.position();
                if self.warmed.is_none_or(|w| {
                    position.saturating_sub(w) >= u64::from(SAMPLE_RATE) / 2 || position < w
                }) {
                    self.pool.prefetch(&self.plan, position, AHEAD);
                    self.warmed = Some(position);
                }
                self.read_levels();
                return;
            }
            if scrubbing {
                self.open();
                if self.output.is_some() {
                    if loop_jog {
                        self.jog_snippet(at);
                    } else {
                        if self.jogging {
                            self.end_scrub();
                        }
                        self.scrub_snippet(at);
                    }
                    return;
                }
            }
            if self.active {
                if let Some(out) = &self.output {
                    out.pause();
                }
                self.active = false;
            }
            self.end_scrub();
            // Decode what the next play will need, so it starts at once.
            if self.warmed != Some(at) && !self.plan.clips.is_empty() {
                self.pool.prefetch(&self.plan, at, AHEAD);
                self.warmed = Some(at);
            }
        }

        /// While the Decibel playhead is held, loop exactly the preceding 80 ms. The callback
        /// wraps at sample boundaries without requiring UI timer accuracy.
        fn jog_snippet(&mut self, at: u64) {
            let Some(out) = &self.output else { return };
            if at == 0 {
                out.pause();
                self.active = false;
                self.scrub = None;
                self.jogging = true;
                self.scrubbing = true;
                return;
            }
            let range = jog_range(at);
            if !self.jogging || self.scrub != Some(range) {
                out.play_loop(range.0, range.1);
                self.active = true;
                self.scrub = Some(range);
                self.pool.prefetch(&self.plan, range.0, 1);
                self.warmed = Some(range.0);
            }
            self.jogging = true;
            self.scrubbing = true;
            self.drop_loudness();
            self.read_levels();
            self.ctx
                .request_repaint_after(std::time::Duration::from_millis(40));
        }

        /// Plays a tenth of a second of the mix at `at`, as a dragged playhead does. A new place
        /// starts a new piece; the piece already playing is left to finish when the drag pauses.
        fn scrub_snippet(&mut self, at: u64) {
            let Some(out) = &self.output else { return };
            match scrub_step(self.scrub, at, out.position()) {
                ScrubStep::Start(at) => {
                    out.play(at);
                    self.active = true;
                    self.scrub = Some((at, at.saturating_add(SCRUB)));
                }
                ScrubStep::Move(at) => {
                    if self.active {
                        out.seek(at);
                    } else {
                        out.play(at);
                        self.active = true;
                    }
                    self.scrub = Some((at, at.saturating_add(SCRUB)));
                }
                ScrubStep::Stop => {
                    // The drag stopped: the piece it was on falls silent, and it is not started
                    // again while the playhead stays there (the step keeps saying Stop).
                    out.pause();
                    self.active = false;
                }
                ScrubStep::Keep => {}
            }
            // Decode a second around the playhead as it moves, a quarter of a second apart: a
            // drag asks for no more than that, however many frames it takes.
            if self
                .warmed
                .is_none_or(|w| w.abs_diff(at) >= u64::from(SAMPLE_RATE) / 4)
            {
                self.pool.prefetch(&self.plan, at, 1);
                self.warmed = Some(at);
            }
            self.scrubbing = true;
            self.drop_loudness();
            // A piece must be stopped even when the pointer stops moving and egui goes idle: ask
            // for a frame just after the piece is due to end.
            if self.active {
                self.ctx
                    .request_repaint_after(std::time::Duration::from_millis(
                        SCRUB * 1_000 / u64::from(SAMPLE_RATE) + 5,
                    ));
            }
            self.read_levels();
        }

        /// Leaves a scrub, if one was going: what the sound card measured of it is dropped.
        fn end_scrub(&mut self) {
            if self.scrubbing {
                self.drop_loudness();
            }
            if self.jogging {
                if let Some(out) = &self.output {
                    out.pause();
                }
                self.active = false;
            }
            self.scrub = None;
            self.jogging = false;
            self.scrubbing = false;
        }

        /// Drops the loudness blocks and the peak the sound card measured since they were last
        /// read. A scrub is heard but not counted: what it played would otherwise be counted the
        /// next time the timeline plays, since the blocks wait until they are read.
        fn drop_loudness(&mut self) {
            if let Some(out) = &self.output {
                let _ = out.take_loudness(&mut self.loudness_seen);
                let _ = out.take_true_peak();
            }
        }

        /// Opens the sound device the first time it is needed; one failure is enough.
        fn open(&mut self) {
            if self.output.is_some() || self.unavailable {
                return;
            }
            match AudioOutput::new(self.pool.clone()) {
                Ok(out) => {
                    out.set_plan(self.plan.clone());
                    if let Some(cache) = &self.cached {
                        out.set_fx_cache(Some(cache.clone()));
                    }
                    self.output = Some(out);
                }
                Err(e) => {
                    tracing::warn!("no sound: {e}");
                    self.unavailable = true;
                }
            }
        }

        /// The meter falls back smoothly as the levels are read.
        fn read_levels(&mut self) {
            let Some(out) = &self.output else { return };
            let (l, r) = out.take_levels();
            self.meter = (l.max(self.meter.0 * 0.85), r.max(self.meter.1 * 0.85));
            let tracks = out.take_track_levels();
            self.track_meters.resize(tracks.len(), (0.0, 0.0));
            for (shown, (l, r)) in self.track_meters.iter_mut().zip(tracks) {
                *shown = (l.max(shown.0 * 0.85), r.max(shown.1 * 0.85));
            }
        }

        pub(super) fn loudness(&mut self) -> (Vec<f64>, f32) {
            match &self.output {
                // A scrub is not playback: it is heard, but it does not count towards loudness
                // (what it played is dropped as it goes, see `drop_loudness`).
                Some(out) if self.active && !self.scrubbing => (
                    out.take_loudness(&mut self.loudness_seen),
                    out.take_true_peak(),
                ),
                _ => (Vec::new(), 0.0),
            }
        }

        pub(super) fn meter(&mut self) -> (f32, f32) {
            if !self.active && !self.tape.as_ref().is_some_and(|t|t.active) {
                self.meter = (self.meter.0 * 0.8, self.meter.1 * 0.8);
                if self.meter.0 < 0.001 && self.meter.1 < 0.001 {
                    self.meter = (0.0, 0.0);
                }
            }
            self.meter
        }

        pub(super) fn track_meters(&mut self) -> Vec<(f32, f32)> {
            if !self.active {
                for m in &mut self.track_meters {
                    *m = (m.0 * 0.8, m.1 * 0.8);
                    if m.0 < 0.001 && m.1 < 0.001 {
                        *m = (0.0, 0.0);
                    }
                }
            }
            self.track_meters.clone()
        }

        pub(super) fn peaks(&self, media: MediaId, path: &str) -> Option<Arc<Vec<u8>>> {
            match self.pool.peaks(media, path) {
                Peaks::Ready(p) => Some(p),
                Peaks::Pending | Peaks::None => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn fx_cache_real_media_completes_and_project_edit_invalidates_it() {
        use picasso_core::{Command, MediaSource, Outcome, TrackKind};
        let path =
            std::env::temp_dir().join(format!("picasso-fx-cache-{}.wav", std::process::id()));
        let samples: Vec<f32> = (0..96_000).map(|i| (i as f32 * 0.02).sin() * 0.2).collect();
        std::fs::write(
            &path,
            picasso_audio::recorder::wav_file(&samples, 48_000).unwrap(),
        )
        .unwrap();
        let mut session = picasso_core::Session::new(Project::start("Cache test"));
        let track = session
            .project()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .id;
        let frames = session.project().fps.nominal();
        let Outcome::Media(media) = session
            .dispatch(Command::AddMedia {
                name: "sound".into(),
                source: MediaSource::Audio {
                    path: path.to_string_lossy().into_owned(),
                },
                length: Some(frames),
                default_duration: frames,
            })
            .unwrap()
        else {
            panic!("media")
        };
        session
            .dispatch(Command::AddClip {
                track,
                media,
                start: 0,
                duration: Some(frames),
                with_sound: false,
            })
            .unwrap();
        let mut fx = picasso_core::TrackFx::default();
        fx.eq.enabled = true;
        fx.eq.mid_gain = 6.0;
        session.dispatch(Command::SetTrackFx { track, fx }).unwrap();
        let mut sound = Sound::new(&egui::Context::default());
        let key = (1, session.revision());
        sound.sync(session.project(), key, 0, false, false, false);
        assert!(sound
            .cache_audio_effects(
                picasso_audio::frames_to_samples(session.project(), frames),
                key
            )
            .is_ok());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            sound.sync(session.project(), key, 0, false, false, false);
            if let Some(result) = sound.cache_message() {
                assert!(result.unwrap().contains("1 track"));
                break;
            }
            assert!(std::time::Instant::now() < deadline, "cache timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(sound.cache_active());
        session
            .dispatch(Command::SetTrackFx {
                track,
                fx: Default::default(),
            })
            .unwrap();
        sound.sync(
            session.project(),
            (1, session.revision()),
            0,
            false,
            false,
            false,
        );
        assert!(!sound.cache_active());
        assert!(sound
            .cache_message()
            .unwrap()
            .unwrap()
            .contains("mix changed"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_scrub_starts_at_the_playhead_and_stops_once_its_piece_has_played() {
        let end = 1_000 + SCRUB;
        // Nothing playing: a piece starts at the playhead.
        assert_eq!(scrub_step(None, 1_000, 0), ScrubStep::Start(1_000));
        // The playhead has not moved: the piece plays on, wherever the sound card is.
        assert_eq!(
            scrub_step(Some((1_000, end)), 1_000, 1_000),
            ScrubStep::Keep
        );
        assert_eq!(
            scrub_step(Some((1_000, end)), 1_000, end - 1),
            ScrubStep::Keep
        );
        // It has run out: the sound stops, though the playhead is still there.
        assert_eq!(scrub_step(Some((1_000, end)), 1_000, end), ScrubStep::Stop);
        // The playhead is still there after its piece has played: it is not played again.
        assert_eq!(
            scrub_step(Some((1_000, end)), 1_000, end + 500),
            ScrubStep::Stop
        );
        // A new place starts a new piece, wherever the old one had got to.
        assert_eq!(
            scrub_step(Some((1_000, end)), 2_000, 1_200),
            ScrubStep::Move(2_000)
        );
        // And after a piece has finished, a new place is a new piece too.
        assert_eq!(
            scrub_step(Some((1_000, end)), 3_000, end),
            ScrubStep::Move(3_000)
        );
        // A tenth of a second of sound per piece, at 48 kHz.
        assert_eq!(SCRUB, 4_800);
    }
}

#[cfg(all(test,not(target_arch="wasm32")))]
mod source_tape_audio_tests {
    use super::*;
    use picasso_core::{Command,MediaSource,Outcome,Fps};

    #[test]
    #[ignore="requires explicit dedicated virtual playback device, never use a real user's speakers"]
    fn source_tape_virtual_device_plays_two_sources_and_releases_transport() {
        assert_eq!(std::env::var("PICASSO_TEST_TAPE_OUTPUT").as_deref(),Ok("virtual"));
        let dir=std::env::temp_dir().join(format!("picasso-tape-device-{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p=Project::start("Tape output");
        let frames=p.fps.nominal();
        let mut items=Vec::new();
        for (i,value) in [0.2f32,0.6f32].into_iter().enumerate(){
            let path=dir.join(format!("{i}.wav"));
            std::fs::write(&path,picasso_audio::recorder::wav_file(&vec![value;96000],48000).unwrap()).unwrap();
            let Outcome::Media(id)=Command::AddMedia{name:format!("source{i}"),source:MediaSource::Audio{path:path.to_string_lossy().into_owned()},length:Some(frames),default_duration:frames}.apply(&mut p).unwrap() else{panic!("media")};
            items.push((id,frames));
        }
        let mut sound=Sound::new(&egui::Context::default());
        let key=(100,1);
        sound.sync(&p,key,0,false,false,false);
        sound.sync_tape(&p,key,&items,0,false); // warm both real source files.
        std::thread::sleep(std::time::Duration::from_millis(350));
        sound.sync_tape(&p,key,&items,0,true);
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(3);
        let mut position=0;
        let mut peak=0.0f32;
        while std::time::Instant::now()<deadline {
            position=sound.tape_position(&p,key,&items).expect("virtual output clock");
            let (l,r)=sound.engine.tape_levels();
            peak=peak.max(l).max(r);
            if position>=frames && peak>0.5{break;}
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        assert!(position>=frames,"device did not cross source boundary");
        assert!(peak>0.5,"actual second-source PCM never reached output: {peak}");
        sound.end_tape();
        assert!(sound.tape_position(&p,key,&items).is_none());
        let _=std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tape_uses_real_pcm_in_pool_order_without_fractional_frame_gaps() {
        let dir=std::env::temp_dir().join(format!("picasso-tape-audio-{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p=Project::start("Tape audio");
        p.fps=Fps::FPS_2997;
        let mut ids=Vec::new();
        for (i,(value,duration)) in [(0.2,1u64),(0.4,1u64),(0.6,2u64)].into_iter().enumerate(){
            let path=dir.join(format!("{i}.wav"));
            std::fs::write(&path,picasso_audio::recorder::wav_file(&vec![value;96000],48000).unwrap()).unwrap();
            let Outcome::Media(id)=Command::AddMedia{name:format!("source{i}"),source:MediaSource::Audio{path:path.to_string_lossy().into_owned()},length:Some(duration),default_duration:duration}.apply(&mut p).unwrap()else{panic!("media")};
            ids.push((id,duration));
        }
        let before=p.clone();
        let plan=source_tape_plan(&p,&ids);
        assert_eq!(p,before,"audition must never edit working project");
        let pool=picasso_audio::AudioPool::new(||{});
        let source=picasso_audio::Offline(&pool);
        let end=picasso_audio::frames_to_samples(&p,4);
        let mut actual=vec![0.0;(end+1) as usize*2];
        assert!(picasso_audio::mix_block(&plan,&source,0,&mut actual));
        for (i,frame) in actual.chunks_exact(2).enumerate(){
            let expected=if (i as u64)<picasso_audio::frames_to_samples(&p,1){0.2}
                else if (i as u64)<picasso_audio::frames_to_samples(&p,2){0.4}
                else if (i as u64)<end{0.6}else{0.0};
            assert!(frame.iter().all(|v|(*v-expected).abs()<0.0001),"sample {i} {frame:?} {expected}");
        }
        let _=std::fs::remove_dir_all(dir);
    }
}
