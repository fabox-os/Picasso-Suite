//! Recording on the Audio page: R arms sound tracks, the record button starts the input device
//! and plays the timeline from the playhead; stopping writes the take to a WAV file, imports
//! it and lays it on each armed track where recording started (over what was there).

// The browser build cannot record, so it leaves most of this unused.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

use picasso_core::{Command, MediaId, TrackId};

use crate::app::StudioApp;

type TrackInputGroups = Vec<(Option<picasso_core::project::RecordingInput>, Vec<TrackId>)>;

/// A recording in progress.
#[derive(Default)]
pub(crate) struct Recording {
    #[cfg(not(target_arch = "wasm32"))]
    input_scan: InputScan,
    #[cfg(not(target_arch = "wasm32"))]
    recorder: Option<picasso_audio::recorder::Recorder>,
    /// Where on the timeline it started, and the tracks it goes on.
    pub start: u64,
    pub tracks: Vec<TrackId>,
    /// Per-route groups captured from a single device and common sample clock.
    routes: TrackInputGroups,
    /// A dialogue take is bounded by an explicit cue and placed on a newly created audio track.
    adr_end: Option<u64>,
    /// What was recorded so far (interleaved captured channels at `rate`).
    pub samples: Vec<f32>,
    pub rate: u32,
    /// The input level, for the record button's light.
    pub level: f32,
}

#[cfg(not(target_arch = "wasm32"))]
type InputList = Result<Vec<picasso_audio::recorder::InputDeviceInfo>, String>;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct InputScan {
    list: Option<InputList>,
    receiver: Option<std::sync::mpsc::Receiver<InputList>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl InputScan {
    fn refresh(&mut self, ctx: &egui::Context) {
        if self.receiver.is_some() {
            return;
        }
        let (send, receive) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        self.receiver = Some(receive);
        std::thread::spawn(move || {
            let _ = send.send(picasso_audio::recorder::input_devices());
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(receiver) = &self.receiver else {
            return;
        };
        match receiver.try_recv() {
            Ok(list) => {
                self.list = Some(list);
                self.receiver = None;
            }
            Err(TryRecvError::Disconnected) => {
                self.list = Some(Err("could not find audio input devices".into()));
                self.receiver = None;
            }
            Err(TryRecvError::Empty) => {}
        }
    }
}

impl Recording {
    pub(crate) fn active(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.recorder.is_some();
        #[cfg(target_arch = "wasm32")]
        false
    }
}

/// A replace-dialogue cue chosen from the marked range or the selected clip. The existing clip
/// stays untouched; the take goes to a separate audio track so it can be auditioned or undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AdrCue {
    start: u64,
    end: u64,
    epoch: u64,
}

/// How many stereo samples fit the exact timeline interval, at the device's sample rate.
pub(crate) fn cue_samples(start: u64, end: u64, rate: u32, fps: picasso_core::Fps) -> usize {
    let frames = u128::from(end.saturating_sub(start)) * u128::from(rate) * u128::from(fps.den)
        / u128::from(fps.num.max(1));
    usize::try_from(frames.saturating_mul(2)).unwrap_or(usize::MAX & !1)
}

fn input_route_label(route: Option<picasso_core::project::RecordingInput>) -> String {
    use picasso_core::project::RecordingInput;
    match route {
        None => "Device default".into(),
        Some(RecordingInput::Mono { channel }) => format!("In {channel}"),
        Some(RecordingInput::Stereo { first }) => format!("In {first}–{}", first + 1),
    }
}

impl StudioApp {
    fn adr_cue(&self) -> Option<AdrCue> {
        let p = self.project();
        let (start, end) = match (p.mark_in, p.mark_out) {
            (Some(start), Some(end)) => (start, end.min(p.duration())),
            _ => self
                .target_clip()
                .and_then(|id| p.clip(id))
                .map(|(_, c)| (c.start, c.end()))?,
        };
        (start < end).then_some(AdrCue {
            start,
            end,
            epoch: self.epoch,
        })
    }

    pub(crate) fn can_adr(&self) -> bool {
        !cfg!(target_arch = "wasm32") && self.adr_cue().is_some()
    }

    pub(crate) fn open_adr(&mut self) {
        match self.adr_cue() {
            Some(cue) => self.extra.adr = Some(cue),
            None => self.fail("Set In and Out marks, or select a clip, to create an ADR cue"),
        }
    }

    /// Rehearsal plays the exact cue, then returns to its start. The user must separately press
    /// Record Take to enable a microphone. No existing audio is overwritten.
    fn rehearse_adr(&mut self, cue: AdrCue) {
        if self.recording.active() || cue.epoch != self.epoch || cue.end > self.project().duration()
        {
            return;
        }
        self.go_to(cue.start);
        self.play_speed = 1.0;
        self.playing = true;
        self.play_range = Some(crate::actions::PlayRange {
            stop_at: cue.end,
            return_to: Some(cue.start),
        });
    }

    fn record_adr(&mut self, cue: AdrCue) {
        if self.recording.active()
            || cue.epoch != self.epoch
            || cue.end > self.project().duration()
            || cue.start >= cue.end
        {
            return;
        }
        // Bound each cue to a sensible length: longer ADR should be split into lines.
        if (cue.end - cue.start) as f64 / self.project().fps.as_f64() > 300.0 {
            self.fail("ADR cues must be at most five minutes. Choose a shorter marked range.");
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        match picasso_audio::recorder::Recorder::start_on(
            self.extra.prefs.recording_input.as_deref(),
        ) {
            Ok(recorder) => {
                // Open the device before creating a take; an unavailable input must not alter the project.
                self.recording = Recording {
                    rate: recorder.sample_rate,
                    recorder: Some(recorder),
                    start: cue.start,
                    adr_end: Some(cue.end),
                    ..Default::default()
                };
                self.go_to(cue.start);
                self.play_speed = 1.0;
                self.playing = true;
                self.play_range = Some(crate::actions::PlayRange {
                    stop_at: cue.end,
                    return_to: None,
                });
                self.info("Recording ADR take…");
            }
            Err(e) => self.fail(format!("cannot record ADR: {e}")),
        }
    }

    pub(crate) fn adr_window(&mut self, ctx: &egui::Context) {
        let Some(mut cue) = self.extra.adr else {
            return;
        };
        if cue.epoch != self.epoch {
            self.extra.adr = None;
            return;
        }
        let mut open = true;
        let recording = self.recording.active();
        let mut rehearse = false;
        let mut record = false;
        let mut stop = false;
        let mut refresh = false;
        egui::Window::new("Automated Dialogue Replacement").id(egui::Id::new("adr_cue_window"))
            .open(&mut open).collapsible(false).resizable(true).default_width(430.0).show(ctx, |ui| {
                ui.strong("Dialogue cue");
                ui.label(format!("In  {}   |   Out  {}", self.tc(cue.start as i64), self.tc(cue.end as i64)));
                ui.weak(format!("Duration {:.2} seconds", (cue.end - cue.start) as f64 / self.project().fps.as_f64()));
                ui.horizontal(|ui| {
                    refresh = ui.add_enabled(!recording, egui::Button::new("Use current In/Out or clip")).clicked();
                });
                ui.separator();
                self.recording_input_controls(ui);
                if recording && self.recording.adr_end.is_some() {
                    let progress = self.playhead.saturating_sub(cue.start) as f32 / (cue.end - cue.start).max(1) as f32;
                    ui.add(egui::ProgressBar::new(progress.clamp(0.0, 1.0)).text("ADR cue progress"));
                    ui.add(egui::ProgressBar::new(self.recording.level.clamp(0.0, 1.0)).text("Input level"));
                    stop = ui.button("Stop and keep take").clicked();
                } else {
                    let valid = cue.start < cue.end && cue.end <= self.project().duration();
                    ui.horizontal(|ui| {
                        rehearse = ui.add_enabled(valid && !recording, egui::Button::new("Rehearse cue")).clicked();
                        record = ui.add_enabled(valid && !recording && !cfg!(target_arch = "wasm32"), egui::Button::new("Record take")).clicked();
                        stop = ui.add_enabled(self.playing && !recording, egui::Button::new("Stop playback")).clicked();
                    });
                }
                ui.weak("Records from the cue start and stops at its end. Each take is placed on a new audio track; the original dialogue is preserved.");
            });
        if refresh {
            if let Some(new_cue) = self.adr_cue() {
                cue = new_cue;
            } else {
                self.fail("No valid ADR cue selected");
            }
        }
        if rehearse {
            self.rehearse_adr(cue);
        }
        if record {
            self.record_adr(cue);
        }
        if stop {
            if self.recording.active() && self.recording.adr_end.is_some() {
                self.stop_recording();
            } else {
                self.playing = false;
                self.play_range = None;
            }
        }
        // Closing the window does not leave an unseen ADR recording running.
        if !open && self.recording.adr_end.is_some() {
            self.stop_recording();
        }
        self.extra.adr = open.then_some(cue);
    }

    /// Choose a recording source for all armed tracks. Native enumeration runs on demand, off the
    /// interface thread; the saved device ID is resolved at recording start rather than guessed.
    pub(crate) fn recording_input_controls(&mut self, ui: &mut egui::Ui) {
        #[cfg(target_arch = "wasm32")]
        ui.weak("Audio input selection needs the desktop app.");
        #[cfg(not(target_arch = "wasm32"))]
        {
            let active = self.recording.active();
            let scan = &mut self.recording.input_scan;
            scan.poll();
            let before = self.extra.prefs.recording_input.clone();
            let mut selected = before.clone();
            if scan.list.is_none() && scan.receiver.is_none() {
                scan.refresh(ui.ctx());
            }
            let list = scan.list.as_ref().and_then(|r| r.as_ref().ok());
            let label = match &selected {
                None => "System default".to_owned(),
                Some(id) => list
                    .and_then(|items| items.iter().find(|i| &i.id == id))
                    .map_or_else(|| "Selected device (not found)".into(), |i| i.name.clone()),
            };
            let mut refresh = false;
            ui.add_enabled_ui(!active, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Recording input");
                    egui::ComboBox::from_id_salt("recording_input")
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut selected, None, "System default");
                            if let Some(items) = list {
                                for device in items {
                                    if ui
                                        .selectable_value(
                                            &mut selected,
                                            Some(device.id.clone()),
                                            &device.name,
                                        )
                                        .on_hover_text(&device.id)
                                        .clicked()
                                    {
                                        ui.close();
                                    }
                                }
                            }
                        });
                    refresh = ui
                        .add_enabled(scan.receiver.is_none(), egui::Button::new("Refresh"))
                        .clicked();
                });
            });
            if refresh {
                scan.refresh(ui.ctx());
            }
            if scan.receiver.is_some() {
                ui.weak("Looking for audio inputs...");
            }
            if let Some(Err(error)) = &scan.list {
                ui.weak(format!("Cannot list inputs: {error}"));
            }
            if active {
                ui.weak("Stop recording before changing the input.");
            }
            ui.weak("Armed tracks share this device and its sample clock; each track can use a separate channel or pair. A disconnected device does not silently switch microphones.");
            if selected != before {
                self.extra.prefs.recording_input = selected;
                #[cfg(not(test))]
                self.extra.prefs.save();
            }
        }
    }

    /// Choose a channel/pair for each sound track, stored in the project (not in the OS).
    pub(crate) fn recording_track_input_controls(&mut self, ui: &mut egui::Ui) {
        use picasso_core::project::{RecordingInput, MAX_RECORD_CHANNELS};
        let active = self.recording.active();
        #[cfg(not(target_arch = "wasm32"))]
        let available = self.recording.input_scan.list.as_ref().and_then(|r| r.as_ref().ok())
            .and_then(|devices| devices.iter().find(|d| self.extra.prefs.recording_input.as_ref()
                .map_or(d.is_default, |id| id == &d.id)))
            .map(|d| d.channels);
        #[cfg(target_arch = "wasm32")]
        let available: Option<u16> = None;
        let routes: Vec<_> = self.project().tracks.iter()
            .filter(|t| t.kind == picasso_core::TrackKind::Audio)
            .map(|t| (t.id, t.name.clone(), t.audio_input)).collect();
        ui.collapsing("Track recording channels", |ui| {
            ui.weak("Choose mono channels or adjacent stereo pairs of the selected input device. Tracks share one clock.");
            if let Some(channels) = available {
                ui.label(format!("{channels} reported input channel(s)"));
            } else {
                ui.weak("Channel capacity not available yet. Explicit unavailable inputs prevent recording.");
            }
            ui.add_enabled_ui(!active && !cfg!(target_arch = "wasm32"), |ui| {
                for (id, name, before) in routes {
                    let mut selected = before;
                    ui.horizontal(|ui| {
                        ui.label(name);
                        egui::ComboBox::from_id_salt(("track_record_input",id.0))
                            .selected_text(input_route_label(selected))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut selected, None, "Device default");
                                for channel in 1..=MAX_RECORD_CHANNELS {
                                    let route = Some(RecordingInput::Mono { channel });
                                    ui.add_enabled_ui(available.is_none_or(|n| channel <= n), |ui| { ui.selectable_value(&mut selected, route, input_route_label(route)); });
                                }
                                for first in 1..MAX_RECORD_CHANNELS {
                                    let route = Some(RecordingInput::Stereo { first });
                                    ui.add_enabled_ui(available.is_none_or(|n| first < n), |ui| { ui.selectable_value(&mut selected, route, input_route_label(route)); });
                                }
                            });
                    });
                    if selected != before {
                        self.run(Command::SetTrackRecordingInput { track: id, input: selected });
                    }
                }
            });
        });
    }

    /// The recording input label for the compact mixer strip, even when not armed.
    pub(crate) fn recording_input_label(&self, track: Option<TrackId>) -> String {
        let route = track.and_then(|id| self.project().track(id)).and_then(|t| t.audio_input);
        match route {
            Some(_) => input_route_label(route),
            None if self.extra.prefs.recording_input.is_some() => "Selected".to_owned(),
            None => "Default".to_owned(),
        }
    }

    /// The record button: starts recording, or stops and keeps the take.
    pub(crate) fn toggle_recording(&mut self) {
        if self.recording.active() {
            self.stop_recording();
        } else {
            self.start_recording();
        }
    }

    /// Voice-over: records onto the armed sound tracks, or arms the first one (making a sound
    /// track when there is none).
    pub(crate) fn voice_over(&mut self) {
        if self.recording.active() {
            self.stop_recording();
            return;
        }
        let armed = self
            .project()
            .tracks
            .iter()
            .any(|t| self.armed.contains(&t.id));
        if !armed {
            let first = self
                .project()
                .tracks
                .iter()
                .find(|t| t.kind == picasso_core::TrackKind::Audio && !t.locked)
                .map(|t| t.id);
            let track = match first {
                Some(t) => Some(t),
                None => match self.run(Command::AddTrack {
                    kind: picasso_core::TrackKind::Audio,
                }) {
                    Some(picasso_core::Outcome::Track(t)) => Some(t),
                    _ => None,
                },
            };
            if let Some(t) = track {
                self.armed.insert(t);
            }
        }
        self.start_recording();
    }

    fn start_recording(&mut self) {
        let tracks: Vec<TrackId> = self
            .project()
            .tracks
            .iter()
            .filter(|t| self.armed.contains(&t.id) && !t.locked)
            .map(|t| t.id)
            .collect();
        if tracks.is_empty() {
            self.fail("arm a sound track first (its R button)");
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.fail("recording needs the desktop app");
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut routes: TrackInputGroups = Vec::new();
            for track in &tracks {
                let route = self.project().track(*track).and_then(|t| t.audio_input);
                if let Some((_, group)) = routes.iter_mut().find(|(r, _)| *r == route) {
                    group.push(*track);
                } else {
                    routes.push((route, vec![*track]));
                }
            }
            let required = routes.iter().filter_map(|(r,_)| r.and_then(|route| route.required_channels())).max();
            let input = self.extra.prefs.recording_input.as_deref();
            let result = if let Some(required) = required {
                picasso_audio::recorder::Recorder::start_routed_on(input, required)
            } else {
                picasso_audio::recorder::Recorder::start_on(input)
            };
            match result {
                Ok(recorder) => {
                    self.recording = Recording {
                        rate: recorder.sample_rate,
                        recorder: Some(recorder),
                        start: self.playhead,
                        tracks,
                        routes,
                        samples: Vec::new(),
                        level: 0.0,
                        ..Recording::default()
                    };
                    if !self.playing {
                        self.toggle_play();
                    }
                    self.info("Recording... press record again to stop");
                }
                Err(e) => self.fail(format!("cannot record: {e}")),
            }
        }
    }

    /// Gathers what the device recorded (called every frame while recording).
    pub(crate) fn tick_recording(&mut self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(recorder) = &self.recording.recorder else {
                return;
            };
            recorder.drain(&mut self.recording.samples);
            self.recording.level = recorder.take_level();
            ctx.request_repaint();
            // Playback stopping (or reaching the end) ends the take too.
            if !self.playing {
                self.stop_recording();
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = ctx;
    }

    fn stop_recording(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(recorder) = self.recording.recorder.take() else {
                return;
            };
            let channels = recorder.channels;
            let dropped = recorder.finish(&mut self.recording.samples);
            self.playing = false;
            let take = std::mem::take(&mut self.recording);
            if dropped > 0 {
                tracing::warn!("recording: {dropped} blocks were lost");
            }
            if let Some(end) = take.adr_end {
                self.play_range = None;
                let len = cue_samples(take.start, end, take.rate, self.project().fps)
                    .min(take.samples.len())
                    & !1;
                self.keep_adr_take(&take.samples[..len], take.rate, take.start);
                self.go_to(take.start);
            } else {
                if take.routes.iter().all(|(route, _)| route.is_none()) && channels == 2 {
                    self.keep_take(&take.samples, take.rate, take.start, &take.tracks);
                } else {
                    self.keep_routed_take(&take.samples, channels, take.rate, take.start, &take.routes);
                }
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn keep_routed_take(&mut self, samples: &[f32], channels: usize, rate: u32, start: u64, routes: &TrackInputGroups) {
        let mut count = 0;
        let wanted = routes.iter().map(|(_, tracks)| tracks.len()).sum::<usize>();
        for (route, tracks) in routes {
            match picasso_audio::recorder::route_stereo(samples, channels, *route) {
                Ok(samples) => {
                    if self.keep_take(&samples, rate, start, tracks).is_some() {
                        count += tracks.len();
                    }
                }
                Err(e) => { self.fail(e); return; }
            }
        }
        if count == wanted {
            self.info(format!("Recorded synchronized audio onto {count} track(s)"));
        } else {
            self.fail(format!("Recorded {count} of {wanted} tracks; check project and recording storage"));
        }
    }

    /// Only create a dedicated sound track if actual frames were captured. Reuse the normal WAV
    /// import/placement workflow, preserving the original dialogue and any armed tracks.
    pub(crate) fn keep_adr_take(
        &mut self,
        samples: &[f32],
        rate: u32,
        start: u64,
    ) -> Option<MediaId> {
        if samples.len() < 2 || rate == 0 {
            self.fail("nothing was recorded for the ADR cue");
            return None;
        }
        let Some(picasso_core::Outcome::Track(track)) = self.run(Command::AddTrack {
            kind: picasso_core::TrackKind::Audio,
        }) else {
            return None;
        };
        let media = self.keep_take(samples, rate, start, &[track]);
        if let Some(media) = media {
            if let Some(id) = self
                .project()
                .track(track)
                .and_then(|t| t.clips.first())
                .map(|c| c.id)
            {
                self.run(Command::RenameClip {
                    clip: id,
                    name: "ADR take".into(),
                });
            }
            Some(media)
        } else {
            // Do not leave an empty track after a failed write/import.
            self.run(Command::RemoveTrack { track });
            None
        }
    }

    /// Writes a take to a WAV file, imports it and puts it on `tracks` at `start`. Returns the
    /// new media.
    pub(crate) fn keep_take(
        &mut self,
        samples: &[f32],
        rate: u32,
        start: u64,
        tracks: &[TrackId],
    ) -> Option<MediaId> {
        if samples.len() < 2 || rate == 0 {
            self.fail("nothing was recorded");
            return None;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (start, tracks);
            None
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(bytes) = picasso_audio::recorder::wav_file(samples, rate) else {
                self.fail("the take is too long for a WAV file");
                return None;
            };
            let dir = if cfg!(test) {
                Some(std::env::temp_dir().join("picasso_recordings_test"))
            } else {
                crate::project_manager::data_dir().map(|d| d.join("Recordings"))
            };
            let Some(dir) = dir.filter(|d| std::fs::create_dir_all(d).is_ok()) else {
                self.fail("cannot make the Recordings folder");
                return None;
            };
            let take = (1..)
                .map(|n| dir.join(format!("{} Take {n}.wav", self.project().name)))
                .find(|p| !p.exists())?;
            if let Err(e) = std::fs::write(&take, bytes) {
                self.fail(format!("cannot write the take: {e}"));
                return None;
            }
            let path = take.to_string_lossy().into_owned();
            let before = self.project().media.len();
            self.open_path_now(&path);
            if self.project().media.len() == before {
                return None;
            }
            let media = self.project().media.last().map(|m| m.id)?;
            let commands: Vec<Command> = tracks
                .iter()
                .map(|&track| Command::OverwriteClip {
                    track,
                    media,
                    start,
                    duration: None,
                    with_sound: false,
                })
                .collect();
            match self.session.dispatch_all(commands) {
                Ok(_) => {
                    let seconds = samples.len() as f32 / 2.0 / rate as f32;
                    self.info(format!(
                        "Recorded {seconds:.1} s onto {} track(s)",
                        tracks.len()
                    ));
                }
                Err(e) => { self.fail(e); return None; }
            }
            Some(media)
        }
    }
}

#[cfg(test)]
mod adr_tests {
    use super::*;

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn routed_takes_write_distinct_wav_media_at_the_same_timeline_frame() {
        use picasso_core::{Outcome, TrackKind};
        use picasso_core::project::{RecordingInput, MediaSource};
        let mut app = StudioApp::new(&egui::Context::default());
        app.run(Command::RenameProject { name: format!("Routed takes {}",std::process::id()) });
        let Some(Outcome::Track(a)) = app.run(Command::AddTrack { kind: TrackKind::Audio }) else { panic!("track") };
        let Some(Outcome::Track(b)) = app.run(Command::AddTrack { kind: TrackKind::Audio }) else { panic!("track") };
        let routes = vec![(Some(RecordingInput::Mono {channel:2}),vec![a]),(Some(RecordingInput::Stereo {first:3}),vec![b])];
        let raw: Vec<f32> = (0..48000).flat_map(|_| [0.1, 0.2, 0.3, 0.4]).collect();
        app.keep_routed_take(&raw,4,48000,17,&routes);
        let ca = &app.project().track(a).unwrap().clips[0];
        let cb = &app.project().track(b).unwrap().clips[0];
        assert_eq!((ca.start,cb.start),(17,17));
        assert_eq!(ca.duration,cb.duration);
        assert_ne!(ca.media,cb.media);
        let path = |id| {
            let MediaSource::Audio {path} = &app.project().media(id).unwrap().source else { panic!("audio") };
            std::path::PathBuf::from(path)
        };
        let ap = path(ca.media);
        let bp = path(cb.media);
        let da = std::fs::read(&ap).unwrap();
        let db = std::fs::read(&bp).unwrap();
        let sample = |d: &[u8],i:usize| f32::from_le_bytes(d[44+i*4..48+i*4].try_into().unwrap());
        assert_eq!([sample(&da,0),sample(&da,1)],[0.2,0.2]);
        assert_eq!([sample(&db,0),sample(&db,1)],[0.3,0.4]);
        let _ = std::fs::remove_file(ap);
        let _ = std::fs::remove_file(bp);
    }

    #[test]
    fn adr_cue_rehearses_exact_marks_and_keeps_take_on_a_separate_track() {
        let mut app = StudioApp::new(&egui::Context::default());
        app.load_demo();
        let before = app.project().tracks.clone();
        let fps = app.project().fps;
        app.run(Command::SetMarks {
            mark_in: Some(12),
            mark_out: Some(36),
        });
        assert!(app.can_adr());
        app.open_adr();
        let cue = app.extra.adr.unwrap();
        assert_eq!((cue.start, cue.end), (12, 36));
        app.rehearse_adr(cue);
        assert!(app.playing);
        assert_eq!(app.playhead, 12);
        assert_eq!(app.play_range.unwrap().stop_at, 36);
        assert_eq!(app.play_range.unwrap().return_to, Some(12));
        app.playing = false;
        let count = cue_samples(12, 36, 48_000, fps);
        assert!(count > 0);
        let samples = vec![0.1; count];
        let media = app.keep_adr_take(&samples, 48_000, 12).unwrap();
        assert_eq!(&app.project().tracks[..before.len()], &before);
        let new = app.project().tracks.last().unwrap();
        assert_eq!(new.kind, picasso_core::TrackKind::Audio);
        assert_eq!((new.clips[0].start, new.clips[0].media), (12, media));
        assert_eq!(new.clips[0].name, "ADR take");
    }

    #[test]
    fn adr_capture_frame_limit_uses_exact_fractional_fps() {
        assert_eq!(
            cue_samples(
                1,
                25,
                48_000,
                picasso_core::Fps {
                    num: 24_000,
                    den: 1001
                }
            ),
            96_096
        );
        assert_eq!(
            cue_samples(50, 20, 48_000, picasso_core::Fps { num: 24, den: 1 }),
            0
        );
    }
}
