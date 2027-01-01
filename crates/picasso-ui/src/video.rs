//! Video files: decoded with FFmpeg on the desktop, in background threads. The browser build has
//! no FFmpeg, so a video there shows the offline picture and cannot be imported.

use picasso_render::MediaCache;

/// A media cache for a new project, with the video source for this platform attached. `ctx` is
/// asked to repaint when a decoded picture arrives.
pub(crate) fn new_cache(ctx: &egui::Context) -> MediaCache {
    #[cfg(not(target_arch = "wasm32"))]
    {
        MediaCache::with_video_source(std::sync::Arc::new(native::VideoPool::new(ctx.clone())))
            .with_thumbnail_source(std::sync::Arc::new(native::VideoPool::for_thumbnails(
                ctx.clone(),
            )))
            .with_source_viewer_source(std::sync::Arc::new(native::VideoPool::new(ctx.clone())))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = ctx;
        MediaCache::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::fmt;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Condvar, Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use picasso_core::MediaId;
    use picasso_decode::{DecodeError, Scrub, VideoDecoder};
    use picasso_render::{Decoded, FrameSource, VideoFrame};

    /// Pictures kept per video, so stepping back and forth, or drawing the same frame twice,
    /// does not decode again.
    const KEEP: usize = 8;
    /// How many pictures a worker decodes ahead of the last one asked for while it has nothing
    /// else to do (playing forward asks for the next picture a moment later).
    const READ_AHEAD: u8 = 3;
    /// Two requests this close, forward, count as playing.
    const PLAY_STEP_US: i64 = 200_000;
    /// An exact picture that takes longer than this to arrive is given up on.
    const WAIT_LIMIT: Duration = Duration::from_secs(20);
    /// How many bytes of key frames are kept per video. A key frame is what the viewer shows
    /// while the picture being scrubbed to is still being decoded from it; the ones seen before
    /// make going over the same stretch again instant.
    /// (About 16 key frames of 1080p decoded at half size; a multicam of nine angles stays under
    /// 300 MB.)
    const KEY_BUDGET: usize = 32 * 1024 * 1024;
    /// How many times in a row a decode may be dropped for a newer request. Past it the next one
    /// is finished whatever comes, so two clips of one video asking for different times, or a
    /// playhead that never rests, cannot keep it from ever answering.
    const MAX_CANCELS: u8 = 4;

    /// The newest thing asked of a video's worker. Only the latest request matters: while the
    /// playhead is dragged, the pictures in between are skipped.
    struct Want {
        path: String,
        time_us: i64,
        reduce: u32,
        /// How far apart the last two requests were, when that looks like playing forward.
        step_us: i64,
        /// Someone waits for exactly this picture (an export): it is never dropped.
        wait: bool,
    }

    #[derive(Default)]
    struct State {
        /// Each picture with its time and how many times smaller than the file it was made.
        frames: HashMap<MediaId, VecDeque<(i64, u32, Arc<Decoded>)>>,
        /// The key frames passed on the way to pictures that were asked for, oldest first. They
        /// only stand in for pictures near them: none is ever the exact answer.
        keys: HashMap<MediaId, VecDeque<(i64, u32, Arc<Decoded>)>>,
        want: HashMap<MediaId, Want>,
        last_asked: HashMap<MediaId, i64>,
        workers: HashSet<MediaId>,
        /// Videos that could not be opened or decoded; they show the offline picture.
        broken: HashSet<MediaId>,
        /// Videos whose last successful decode was on the processor instead of the graphics
        /// card (a hardware read error, or the speed trial choosing the processor).
        fell_back: HashMap<MediaId, bool>,
        /// The file each media was most recently asked for (the original or its optimised copy),
        /// so a switch between them can drop the now-stale cached frames and reopen the decoder.
        last_path: HashMap<MediaId, String>,
        closed: bool,
    }

    struct Shared {
        state: Mutex<State>,
        changed: Condvar,
        generation: AtomicU64,
        /// Pictures kept per video.
        keep: usize,
        /// Whether a video's worker ends, and closes its decoder, once it has answered its
        /// request (the media pool's thumbnails: one picture per video, once).
        one_shot: bool,
        ctx: egui::Context,
    }

    impl Shared {
        fn lock(&self) -> MutexGuard<'_, State> {
            // A panic in a worker poisons the lock; the data is still usable.
            self.state.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// Wakes whoever waits for a picture and asks for a repaint.
        fn announce(&self) {
            self.generation.fetch_add(1, Ordering::Relaxed);
            self.changed.notify_all();
            self.ctx.request_repaint();
        }
    }

    /// Decodes the videos of one project, one worker thread per file, on demand.
    pub(super) struct VideoPool {
        shared: Arc<Shared>,
        // Separate, lazily opened audio decode cache, with the media path identity it belongs to.
        audio_visualizer: Mutex<Option<(u64, picasso_audio::AudioPool)>>,
    }

    impl VideoPool {
        pub(super) fn new(ctx: egui::Context) -> Self {
            Self::with(ctx, KEEP, false)
        }

        /// A pool for the media pool's thumbnails: it keeps one small picture per video and does
        /// not leave a thread and an open decoder behind for each.
        pub(super) fn for_thumbnails(ctx: egui::Context) -> Self {
            Self::with(ctx, 1, true)
        }

        fn with(ctx: egui::Context, keep: usize, one_shot: bool) -> Self {
            Self {
                audio_visualizer: Mutex::new(None),
                shared: Arc::new(Shared {
                    state: Mutex::default(),
                    changed: Condvar::new(),
                    generation: AtomicU64::new(0),
                    keep,
                    one_shot,
                    ctx,
                }),
            }
        }
    }

    impl fmt::Debug for VideoPool {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("VideoPool")
        }
    }

    impl Drop for VideoPool {
        fn drop(&mut self) {
            self.shared.lock().closed = true;
            self.shared.changed.notify_all();
        }
    }

    fn exact(state: &State, media: MediaId, time_us: i64, reduce: u32) -> Option<Arc<Decoded>> {
        state
            .frames
            .get(&media)?
            .iter()
            .find(|(t, r, _)| *t == time_us && *r == reduce)
            .map(|(_, _, f)| f.clone())
    }

    /// The picture closest in time to the one asked for, however far: while the playhead is
    /// dragged the exact picture takes a moment (the decoder starts from the key frame before it),
    /// and the viewer shows this one meanwhile instead of flashing black.
    fn nearest(state: &State, media: MediaId, time_us: i64, reduce: u32) -> Option<Arc<Decoded>> {
        let frames = state.frames.get(&media).into_iter().flatten();
        let keys = state.keys.get(&media).into_iter().flatten();
        frames
            .chain(keys)
            .filter(|(_, r, _)| *r == reduce)
            .min_by_key(|(t, _, _)| (t - time_us).abs())
            .map(|(_, _, f)| f.clone())
    }

    /// Keeps a key frame, forgetting the oldest ones past the budget. The same moment twice is
    /// kept once.
    fn keep_key(state: &mut State, media: MediaId, time_us: i64, reduce: u32, image: Arc<Decoded>) {
        let keys = state.keys.entry(media).or_default();
        keys.retain(|(t, r, _)| (*t, *r) != (time_us, reduce));
        keys.push_back((time_us, reduce, image));
        let mut bytes: usize = keys.iter().map(|(_, _, f)| f.rgba.len()).sum();
        while bytes > KEY_BUDGET && keys.len() > 1 {
            if let Some((_, _, old)) = keys.pop_front() {
                bytes -= old.rgba.len();
            }
        }
    }

    impl FrameSource for VideoPool {
        fn video_frame(
            &self,
            media: MediaId,
            path: &str,
            time_us: i64,
            reduce: u32,
            wait: bool,
        ) -> VideoFrame {
            let shared = &self.shared;
            let mut state = shared.lock();
            if state.broken.contains(&media) {
                return VideoFrame::Offline;
            }
            // The file backing this media changed (the original swapped for its optimised copy,
            // or back): the key frames and last pictures cached for the old file are not right
            // for the new one, so they are dropped and the worker is told to reopen the decoder.
            if let Some(prev) = state.last_path.get(&media) {
                if prev.as_str() != path {
                    state.frames.remove(&media);
                    state.keys.remove(&media);
                    state.last_path.insert(media, path.to_string());
                    shared.generation.fetch_add(1, Ordering::Relaxed);
                }
            } else {
                state.last_path.insert(media, path.to_string());
            }
            if let Some(hit) = exact(&state, media, time_us, reduce) {
                return VideoFrame::Ready(hit);
            }
            let step_us = match state.last_asked.insert(media, time_us) {
                Some(before) if time_us > before && time_us - before <= PLAY_STEP_US => {
                    time_us - before
                }
                _ => 0,
            };
            state.want.insert(
                media,
                Want {
                    path: path.to_string(),
                    time_us,
                    reduce,
                    step_us,
                    wait,
                },
            );
            if state.workers.insert(media) {
                let worker = shared.clone();
                std::thread::spawn(move || {
                    let worker_for_run = worker.clone();
                    run_with_panic_guard(&worker, media, move || run_worker(&worker_for_run, media))
                });
            }
            shared.changed.notify_all();
            if !wait {
                return nearest(&state, media, time_us, reduce)
                    .map_or(VideoFrame::Pending, VideoFrame::StandIn);
            }
            let deadline = Instant::now() + WAIT_LIMIT;
            loop {
                if state.broken.contains(&media) {
                    return VideoFrame::Offline;
                }
                if let Some(hit) = exact(&state, media, time_us, reduce) {
                    return VideoFrame::Ready(hit);
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return VideoFrame::Offline;
                }
                // Someone else's request may have replaced ours; ask again if nothing is queued.
                state.want.entry(media).or_insert_with(|| Want {
                    path: path.to_string(),
                    time_us,
                    reduce,
                    step_us: 0,
                    wait: true,
                });
                shared.changed.notify_all();
                state = shared
                    .changed
                    .wait_timeout(state, left.min(Duration::from_millis(200)))
                    .map(|(s, _)| s)
                    .unwrap_or_else(|e| e.into_inner().0);
            }
        }

        fn audio_window(&self,project:&picasso_core::Project,frame:u64,wait:bool)->picasso_render::AudioWindow {
            use picasso_render::{AudioWindow,AUDIO_VISUALIZER_SAMPLES};
            use picasso_audio::SampleSource;
            // Do not infer fake frequencies for a media file without sound; use exactly the
            // same plan and decoder as normal timeline audio. This pre-track-FX mix has no
            // stateful delay/reverb history, so seeking and export are deterministic.
            let mut plan=picasso_audio::plan(project);
            for track in &mut plan.tracks {*track=Default::default();}
            let from=picasso_audio::frames_to_samples(project,frame);
            let mut samples=vec![0.0;AUDIO_VISUALIZER_SAMPLES*2];
            if !plan.clips.iter().any(|clip|clip.gain>0.0 && clip.start<from.saturating_add(AUDIO_VISUALIZER_SAMPLES as u64) && clip.start.saturating_add(clip.len)>from) {
                return AudioWindow::Ready(samples);
            }
            use std::hash::{Hash,Hasher};
            let mut hash=std::collections::hash_map::DefaultHasher::new();
            for item in &project.media {
                item.id.0.hash(&mut hash);
                match &item.source {
                    picasso_core::MediaSource::Audio{path}|picasso_core::MediaSource::Video{path}=>path.hash(&mut hash),
                    _=>{}
                }
            }
            let signature=hash.finish();
            let mut state=self.audio_visualizer.lock().unwrap_or_else(|e|e.into_inner());
            if !state.as_ref().is_some_and(|(key,_)|*key==signature) {
                let shared=Arc::downgrade(&self.shared);
                *state=Some((signature,picasso_audio::AudioPool::new(move||{
                    if let Some(shared)=shared.upgrade(){shared.announce();}
                })));
            }
            let Some((_,pool))=state.as_ref() else {return AudioWindow::Unavailable("audio decoder unavailable".into());};
            if wait {
                // read_visualizer follows the existing decoder's explicit absent-audio state,
                // but returns false if requested samples are not available.
                struct Exact<'a>(&'a picasso_audio::AudioPool);
                impl SampleSource for Exact<'_> {
                    fn add_samples(&self,media:MediaId,path:&str,source_sample:u64,gain:f32,out:&mut[f32])->bool{
                        self.0.read_visualizer(media,path,source_sample,gain,out)
                    }
                }
                if !picasso_audio::mix_block(&plan,&Exact(pool),from,&mut samples){
                    return AudioWindow::Unavailable("audio visualization could not decode the requested window".into());
                }
            } else {
                pool.prefetch(&plan,from,1);
                if !picasso_audio::mix_block(&plan,pool,from,&mut samples) {
                    return AudioWindow::Pending;
                }
            }
            if plan.clips.iter().any(|clip|clip.start<from.saturating_add(AUDIO_VISUALIZER_SAMPLES as u64) && clip.start.saturating_add(clip.len)>from && pool.visualizer_failed(clip.media)) {
                return AudioWindow::Unavailable("audio visualization could not decode a sounding media item".into());
            }
            AudioWindow::Ready(samples)
        }

        fn generation(&self) -> u64 {
            self.shared.generation.load(Ordering::Relaxed)
        }

        fn fell_back(&self, media: MediaId) -> bool {
            self.shared
                .lock()
                .fell_back
                .get(&media)
                .copied()
                .unwrap_or(false)
        }
    }

    /// The thread of one video: waits for a request, decodes it, then a few pictures ahead.
    fn run_worker(shared: &Shared, media: MediaId) {
        let mut decoder: Option<VideoDecoder> = None;
        let mut path = String::new();
        // The next time to read ahead, how many more after it, and the step between them.
        let mut ahead: Option<(i64, u8, i64)> = None;
        let mut reduce = 1;
        // How many decodes in a row were dropped for a newer request.
        let mut dropped: u8 = 0;
        // The last picture made: its time in the file, its size and the converted picture.
        let mut last: Option<(i64, u32, Arc<Decoded>)> = None;
        loop {
            // Whether this picture is only read ahead (nobody asked for it yet).
            let mut reading_ahead = false;
            // Whether someone waits for this picture: an export, which it is never dropped for.
            let waited_for;
            let time_us = {
                let mut state = shared.lock();
                loop {
                    if state.closed {
                        return;
                    }
                    if let Some(w) = state.want.remove(&media) {
                        path = w.path;
                        reduce = w.reduce;
                        waited_for = w.wait;
                        ahead = (w.step_us > 0).then_some((
                            w.time_us + w.step_us,
                            READ_AHEAD,
                            w.step_us,
                        ));
                        break w.time_us;
                    }
                    if let Some((next, left, step)) = ahead {
                        ahead = (left > 1).then_some((next + step, left - 1, step));
                        if exact(&state, media, next, reduce).is_none() {
                            reading_ahead = true;
                            waited_for = false;
                            break next;
                        }
                        continue;
                    }
                    if shared.one_shot {
                        // Nothing more is wanted of this video: a later request starts a new
                        // worker (it is taken out of the set while the lock is held).
                        state.workers.remove(&media);
                        return;
                    }
                    state = shared
                        .changed
                        .wait(state)
                        .unwrap_or_else(|e| e.into_inner());
                }
            };
            if exact(&shared.lock(), media, time_us, reduce).is_some() {
                continue;
            }
            // Hardware decoding was turned on or off: open the file again the new way.
            if decoder.as_ref().is_some_and(VideoDecoder::is_stale) {
                decoder = None;
            }
            // The file this media reads from changed (a copy was made, or "Use Optimised Media"
            // was toggled) since the decoder was opened: reopen it so the right file is decoded.
            if decoder
                .as_ref()
                .is_some_and(|d| d.path() != Path::new(&path))
            {
                decoder = None;
            }
            if decoder.is_none() {
                match VideoDecoder::open(Path::new(&path)) {
                    Ok(d) => decoder = Some(d),
                    Err(e) => {
                        tracing::warn!("cannot open {path}: {e}");
                        fail(shared, media);
                        return;
                    }
                }
            }
            let Some(d) = decoder.as_mut() else { return };
            // The same picture as the last one (a project that plays faster than its video asks
            // for each picture several times): keep that answer, convert nothing.
            if let (Some(held), Some((at, size, image))) = (d.held_picture_at(time_us), &last) {
                if *at == held && *size == reduce {
                    let mut state = shared.lock();
                    let queue = state.frames.entry(media).or_default();
                    queue.push_back((time_us, reduce, image.clone()));
                    while queue.len() > shared.keep {
                        queue.pop_front();
                    }
                    drop(state);
                    shared.announce();
                    continue;
                }
            }
            // A newer request replaces this one: stop at once instead of decoding on to a
            // picture nobody wants any more. On the way, the key frame it starts from is shown
            // while the rest is decoded.
            let may_drop = !waited_for && dropped < MAX_CANCELS;
            let cancel = || {
                let state = shared.lock();
                state.closed
                    || (may_drop
                        && state
                            .want
                            .get(&media)
                            .is_some_and(|w| w.time_us != time_us || w.reduce != reduce))
            };
            let mut preview = |frame: picasso_decode::Frame| {
                if shared.one_shot {
                    return;
                }
                let image = Arc::new(Decoded {
                    width: frame.width,
                    height: frame.height,
                    rgba: frame.rgba,
                });
                keep_key(&mut shared.lock(), media, frame.pts_us, reduce, image);
                shared.announce();
            };
            let mut decoded = d.frame_at_scrub(
                time_us,
                reduce,
                &mut Scrub {
                    cancel: &cancel,
                    preview: &mut preview,
                },
            );
            let fell_back = d.fell_back();
            if matches!(decoded, Err(DecodeError::Cancelled)) {
                // The newer request is waiting at the top of the loop.
                dropped += 1;
                continue;
            }
            dropped = 0;
            if decoded.is_err() && reading_ahead {
                // Past the end of the file (playing up to the last frame): stop reading ahead.
                ahead = None;
                continue;
            }
            if decoded.is_err() {
                // A decoder left at the end of the file can fail to seek back (a loop to the
                // start): open the file again and try once more.
                decoder = VideoDecoder::open(Path::new(&path)).ok();
                if let Some(d) = decoder.as_mut() {
                    decoded = d.frame_at_reduced(time_us, reduce);
                }
            }
            if decoded.is_err() {
                // A time past the last picture keeps showing the nearest one.
                let mut state = shared.lock();
                let near = state
                    .frames
                    .get(&media)
                    .and_then(|q| {
                        q.iter()
                            .filter(|(_, r, _)| *r == reduce)
                            .max_by_key(|(t, _, _)| *t)
                    })
                    .filter(|(t, _, _)| *t < time_us)
                    .map(|(_, _, f)| f.clone());
                if let Some(image) = near {
                    let queue = state.frames.entry(media).or_default();
                    queue.push_back((time_us, reduce, image));
                    while queue.len() > shared.keep {
                        queue.pop_front();
                    }
                    drop(state);
                    shared.announce();
                    continue;
                }
            }
            match decoded {
                Ok(frame) => {
                    let pts_us = frame.pts_us;
                    let image = Arc::new(Decoded {
                        width: frame.width,
                        height: frame.height,
                        rgba: frame.rgba,
                    });
                    last = Some((pts_us, reduce, image.clone()));
                    let mut state = shared.lock();
                    state.fell_back.insert(media, fell_back);
                    let queue = state.frames.entry(media).or_default();
                    queue.push_back((time_us, reduce, image));
                    while queue.len() > shared.keep {
                        queue.pop_front();
                    }
                    drop(state);
                    shared.announce();
                }
                Err(e) => {
                    tracing::warn!("cannot decode at {time_us} us: {e}");
                    fail(shared, media);
                    return;
                }
            }
        }
    }

    fn fail(shared: &Shared, media: MediaId) {
        shared.lock().broken.insert(media);
        shared.announce();
    }

    /// Runs `f` under `std::panic::catch_unwind` so a panic in a decoding thread never
    /// propagates and kills the program. Returns `Err` with the panic payload when `f`
    /// panicked. Takes a plain closure so it can be tested without FFmpeg.
    fn catch_panic<F: FnOnce() -> R, R>(
        f: F,
    ) -> Result<R, Box<dyn std::any::Any + Send + 'static>> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
    }

    /// Runs `f` (normally `run_worker`) with panic catching. If `f` panics, the media is
    /// marked broken (the viewer shows it offline immediately), removed from `workers` so a
    /// new worker can be started for it, the change is announced, and one warning line is
    /// written to the session log. Always returns normally so the spawned thread exits
    /// cleanly and other media keep working.
    fn run_with_panic_guard<F: FnOnce()>(shared: &Shared, media: MediaId, f: F) {
        if let Err(err) = catch_panic(f) {
            fail(shared, media);
            shared.lock().workers.remove(&media);
            tracing::warn!("decode worker for media {media:?} panicked: {err:?}");
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn native_audio_visualizer_uses_decoded_tone_and_exports_same_pixels() {
            use picasso_core::{Command,Effect,EffectKind,MediaSource,Outcome,Project,TrackKind};
            use picasso_audio::{WavFormat,wav_header,encode_wav};
            let path=std::env::temp_dir().join(format!("picasso-viz-{}-{}.wav",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            let frames=96_000u64;
            let tone=(0..frames).flat_map(|i|{
                let frequency=if i<48_000{400.0}else{4000.0};
                let value=0.6*(std::f32::consts::TAU*frequency*i as f32/48_000.0).sin();
                [value,value]
            }).collect::<Vec<_>>();
            let mut wav=wav_header(WavFormat::Pcm16,48_000,frames).unwrap();
            encode_wav(WavFormat::Pcm16,&tone,&mut wav);
            std::fs::write(&path,wav).unwrap();
            let mut p=Project::new("Actual audio visualization");
            p.width=160;p.height=90;
            let v=p.tracks.iter().find(|t|t.kind==TrackKind::Video).unwrap().id;
            let Outcome::Track(a)=(Command::AddTrack{kind:TrackKind::Audio}).apply(&mut p).unwrap() else {panic!()};
            let Outcome::Media(card)=(Command::AddMedia{name:"Card".into(),source:MediaSource::Solid{rgb:[25,30,35]},length:None,default_duration:48}).apply(&mut p).unwrap() else {panic!()};
            let Outcome::Media(sound)=(Command::AddMedia{name:"Test tone".into(),source:MediaSource::Audio{path:path.to_string_lossy().into()},length:Some(48),default_duration:48}).apply(&mut p).unwrap() else {panic!()};
            let Outcome::Clip(video)=(Command::AddClip{track:v,media:card,start:0,duration:Some(48),with_sound:false}).apply(&mut p).unwrap() else {panic!()};
            Command::AddClip{track:a,media:sound,start:0,duration:Some(48),with_sound:true}.apply(&mut p).unwrap();
            let cache=super::super::new_cache(&egui::Context::default());
            let baseline=picasso_render::render_frame(&p,&cache,0,160,90).unwrap();
            p.clip_mut(video).unwrap().effects.push(Effect::new(EffectKind::AudioSpectrumBars));
            let (low,exact)=picasso_render::render_frame_exact(&p,&cache.blocking(),0,160,90).unwrap();
            assert!(exact);
            let high=picasso_render::render_frame(&p,&cache.blocking(),24,160,90).unwrap();
            assert_ne!(low,baseline);assert_ne!(low,high);
            p.clip_mut(video).unwrap().effects[0]=Effect::new(EffectKind::AudioWaveformLine);
            let line=picasso_render::render_frame(&p,&cache.blocking(),0,160,90).unwrap();
            assert_ne!(line,baseline);assert_ne!(line,low);
            let deadline=std::time::Instant::now()+std::time::Duration::from_secs(3);
            loop {
                let (preview,exact)=picasso_render::render_frame_exact(&p,&cache,0,160,90).unwrap();
                if exact {assert_eq!(preview,line);break;}
                assert!(std::time::Instant::now()<deadline,"audio preview never became exact");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let mut png=Vec::new();
            picasso_render::export_sequence(&p,&cache.blocking(),0,1,(160,90),|_,bytes|{png=bytes;Ok(())},|_,_|true).unwrap();
            assert_eq!(picasso_render::Decoded::from_bytes(&png).unwrap().rgba,line.rgba);
            drop(cache);
            let _=std::fs::remove_file(path);
        }

        use super::*;

        /// Eight seconds of 640x360 with a key frame only every 250 pictures; `None` when the
        /// `ffmpeg` program is not installed.
        fn long_gop(name: &str) -> Option<String> {
            let path = std::env::temp_dir().join(name);
            std::process::Command::new("ffmpeg")
                .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
                .arg("testsrc=duration=8:size=640x360:rate=25")
                .args(["-pix_fmt", "yuv420p", "-g", "250", "-keyint_min", "250"])
                .args(["-sc_threshold", "0"])
                .arg(&path)
                .status()
                .is_ok_and(|s| s.success())
                .then(|| path.to_string_lossy().into_owned())
        }

        /// Two seconds of `size` at 25 fps; `None` when `ffmpeg` is not installed.
        fn video_size(name: &str, size: &str) -> Option<String> {
            let path = std::env::temp_dir().join(name);
            std::process::Command::new("ffmpeg")
                .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
                .arg(format!("testsrc2=duration=2:size={size}:rate=25"))
                .args(["-pix_fmt", "yuv420p", "-g", "25"])
                .arg(&path)
                .status()
                .is_ok_and(|s| s.success())
                .then_some(path.to_string_lossy().into_owned())
        }

        /// Asks for the picture until it is the exact one (up to ten seconds).
        fn until_ready(pool: &VideoPool, media: MediaId, path: &str, t: i64) -> bool {
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                if matches!(
                    pool.video_frame(media, path, t, 1, false),
                    VideoFrame::Ready(_)
                ) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            false
        }

        /// Plays `path` (60 fps) as the viewer asks for it, in real time from `from_us` for
        /// `seconds`, and notes what each request drew: the time of the picture it got (the exact
        /// one, or the stand-in's own time), or `None` when nothing was there (black).
        fn play(
            pool: &VideoPool,
            media: MediaId,
            path: &str,
            from_us: i64,
            seconds: f64,
            speed: f64,
        ) -> Vec<(i64, Option<i64>)> {
            let start = Instant::now();
            let mut drawn = Vec::new();
            loop {
                let t = from_us
                    + (start.elapsed().as_secs_f64() * 60.0 * speed) as i64 * 1_000_000 / 60;
                if t > from_us + (seconds * 1e6) as i64 {
                    break;
                }
                let got = match pool.video_frame(media, path, t, 2, false) {
                    VideoFrame::Ready(_) => Some(t),
                    VideoFrame::StandIn(image) => {
                        let state = pool.shared.lock();
                        let all = state.frames.get(&media).into_iter().flatten();
                        let keys = state.keys.get(&media).into_iter().flatten();
                        all.chain(keys)
                            .find(|(_, _, f)| Arc::ptr_eq(f, &image))
                            .map(|(at, _, _)| *at)
                    }
                    _ => None,
                };
                drawn.push((t, got));
                std::thread::sleep(Duration::from_millis(16));
            }
            drawn
        }

        /// How often the picture drawn went back in time, how many requests drew nothing, and
        /// how many drew a stand-in later than the time asked for.
        fn judge(drawn: &[(i64, Option<i64>)]) -> (usize, usize, usize) {
            let mut last = i64::MIN;
            let (mut back, mut black, mut future) = (0, 0, 0);
            for (t, got) in drawn {
                match got {
                    Some(at) => {
                        if *at < last {
                            back += 1;
                        }
                        if at > t {
                            future += 1;
                        }
                        last = last.max(*at);
                    }
                    None => black += 1,
                }
            }
            (back, black, future)
        }

        /// Plays 4K in real time for about 12 seconds: run it with `--ignored` when playback is in
        /// doubt.
        #[test]
        #[ignore]
        fn playing_draws_pictures_in_order_and_never_black_once_started() {
            let path = std::env::temp_dir().join("picasso_pool_play_4k.mp4");
            let made = std::process::Command::new("ffmpeg")
                .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
                .arg("testsrc2=duration=8:size=2160x3840:rate=60")
                .args([
                    "-pix_fmt", "yuv420p", "-g", "120", "-c:v", "libx264", "-preset", "veryfast",
                ])
                .arg(&path)
                .status()
                .is_ok_and(|s| s.success());
            if !made {
                return;
            }
            let path = path.to_string_lossy().into_owned();
            let pool = VideoPool::new(egui::Context::default());
            let media = MediaId(3);
            // The first picture, as when the playhead rests before Play is pressed.
            assert!(until_ready_at(&pool, media, &path, 0, 2));
            let drawn = play(&pool, media, &path, 0, 4.0, 1.0);
            let (back, black, future) = judge(&drawn);
            eprintln!(
                "PLAY back={back} black={black} future={future} ticks={}",
                drawn.len()
            );
            // Faster than the pictures can be decoded, as on a slower computer.
            let pool = VideoPool::new(egui::Context::default());
            assert!(until_ready_at(&pool, media, &path, 0, 2));
            let slow = play(&pool, media, &path, 0, 7.5, 4.0);
            let (b, k, f) = judge(&slow);
            let exact = slow.iter().filter(|(t, got)| *got == Some(*t)).count();
            eprintln!(
                "PLAY4x back={b} black={k} future={f} exact={exact} ticks={}",
                slow.len()
            );
            let _ = std::fs::remove_file(&path);
            assert_eq!(back, 0, "the picture went back in time: {drawn:?}");
            assert_eq!(black, 0, "nothing was drawn: {drawn:?}");
        }

        fn until_ready_at(
            pool: &VideoPool,
            media: MediaId,
            path: &str,
            t: i64,
            reduce: u32,
        ) -> bool {
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                if matches!(
                    pool.video_frame(media, path, t, reduce, false),
                    VideoFrame::Ready(_)
                ) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            false
        }

        #[test]
        fn the_key_frame_stands_in_while_a_far_picture_is_decoded() {
            let Some(path) = long_gop("picasso_pool_long_gop.mp4") else {
                return;
            };
            let pool = VideoPool::new(egui::Context::default());
            let media = MediaId(1);
            assert!(until_ready(&pool, media, &path, 6_000_000));
            // The picture at the start of the file was passed on the way and is kept to stand in
            // for anything near it, though it was never asked for.
            let kept = pool.shared.lock().keys.get(&media).map(|k| k.len());
            assert_eq!(kept, Some(1));
            let near = nearest(&pool.shared.lock(), media, 100_000, 1);
            assert!(
                near.is_some(),
                "a picture near the start should have a stand-in"
            );
            let _ = std::fs::remove_file(path);
        }

        #[test]
        fn the_last_request_is_answered_after_a_burst_of_others() {
            let Some(path) = long_gop("picasso_pool_burst.mp4") else {
                return;
            };
            let pool = VideoPool::new(egui::Context::default());
            let media = MediaId(2);
            // The playhead is thrown about faster than the pictures can be decoded.
            for i in 0..40 {
                let t = if i % 2 == 0 { 7_000_000 } else { 3_000_000 } + i * 40_000;
                pool.video_frame(media, &path, t, 1, false);
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(
                until_ready(&pool, media, &path, 5_000_000),
                "it never settled"
            );
            // And an export that waits for each picture is not dropped for the others.
            let blocking = pool.video_frame(media, &path, 2_000_000, 1, true);
            assert!(matches!(blocking, VideoFrame::Ready(_)));
            let _ = std::fs::remove_file(path);
        }

        /// Swapping the file a media reads from (the original for its optimised copy, or back)
        /// must reopen the decoder and drop the old file's cached frames, not keep serving them.
        #[test]
        fn switching_the_backing_file_rereads_the_new_one() {
            let big = video_size("picasso_pool_switch_big.mp4", "1280x720");
            let small = video_size("picasso_pool_switch_small.mp4", "320x180");
            let (Some(big), Some(small)) = (big, small) else {
                return; // no ffmpeg here
            };
            let pool = VideoPool::new(egui::Context::default());
            let media = MediaId(9);
            // Prime the cache with the big file; the worker opens a decoder on it.
            assert!(
                until_ready_at(&pool, media, &big, 0, 1),
                "the big file decoded"
            );
            // Now the small file backs the same media: an optimised copy, in effect.
            assert!(
                until_ready_at(&pool, media, &small, 0, 1),
                "the small file decoded after the switch"
            );
            // The exact picture asked for must be the small file's, not the cached big one.
            match pool.video_frame(media, &small, 0, 1, true) {
                VideoFrame::Ready(f) => assert_eq!(
                    (f.width, f.height),
                    (320, 180),
                    "the switch read the new file, not the cached old one"
                ),
                other => panic!("expected a ready frame, got {other:?}"),
            }
            let _ = std::fs::remove_file(&big);
            let _ = std::fs::remove_file(&small);
        }

        /// A decode worker that panics is treated like a decode failure: the media is marked
        /// broken, removed from `workers`, and the guard returns normally. No FFmpeg needed.
        #[test]
        fn panicking_decode_worker_is_marked_broken_and_removed_from_workers() {
            let ctx = egui::Context::default();
            let shared = Arc::new(Shared {
                state: Mutex::default(),
                changed: Condvar::new(),
                generation: AtomicU64::new(0),
                keep: KEEP,
                one_shot: false,
                ctx,
            });
            let media = MediaId(0);
            shared.lock().workers.insert(media);

            // Without the guard, a panic in the closure propagates: catch_unwind sees it as Err.
            let unguarded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                panic!("decode worker panicked");
            }));
            assert!(
                unguarded.is_err(),
                "an unguarded panic propagates as Err from catch_unwind"
            );

            // With the guard, the panic is caught and the media is handled like a decode
            // failure: marked broken, removed from workers, guard returns normally.
            run_with_panic_guard(&shared, media, || panic!("decode worker panicked"));

            assert!(
                shared.lock().broken.contains(&media),
                "media should be marked broken"
            );
            assert!(
                !shared.lock().workers.contains(&media),
                "media should be removed from workers"
            );
        }

        /// The pool tells the caller which media is read on the processor: the flag it keeps
        /// for that media is what it says. No FFmpeg needed.
        #[test]
        fn a_video_pool_says_which_media_fell_back_to_the_processor() {
            let ctx = egui::Context::default();
            let shared = Arc::new(Shared {
                state: Mutex::default(),
                changed: Condvar::new(),
                generation: AtomicU64::new(0),
                keep: KEEP,
                one_shot: false,
                ctx,
            });
            let media = MediaId(0);
            shared.lock().fell_back.insert(media, true);
            let pool = VideoPool { shared, audio_visualizer: Mutex::new(None) };
            // Through the trait the cache asks, and not only for the media that did.
            assert!(FrameSource::fell_back(&pool, media));
            assert!(!FrameSource::fell_back(&pool, MediaId(1)));
        }
    }
}
