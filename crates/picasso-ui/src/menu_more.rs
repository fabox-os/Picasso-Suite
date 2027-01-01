//! More menu entries: Add Outside Node, Create Timeline Using Bin and Bounce Mix to Track.

use picasso_core::{Command, Outcome, Project, TrackId, TrackKind};

use crate::app::StudioApp;
use crate::pool::BinView;

impl StudioApp {
    /// Dynamic Trim Mode (J/K/L): choose the nearest editable cut. J/L shuttle away from the
    /// cut, K (or stopping playback) rolls to the closest legal source handle.
    pub(crate) fn toggle_dynamic_trim(&mut self) {
        if self.extra.dynamic_trim {
            self.extra.dynamic_trim = false;
            self.extra.dynamic_edit = None;
            self.extra.dynamic_preview = false;
            self.info("Dynamic Trim is off");
            return;
        }
        match crate::trim_editor::dynamic_edit(self.project(), self.selection, self.playhead) {
            Some((left, right, at)) => {
                self.extra.dynamic_trim = true;
                self.extra.dynamic_edit = Some((left, right));
                self.extra.dynamic_preview = false;
                self.extra.was_playing = false;
                self.playing = false;
                self.go_to(at);
                self.info("Dynamic Trim: J/L shuttle, K stops at the edit");
            }
            None => self.fail("there is no unlocked edit between two adjoining clips"),
        }
    }

    /// Rolls the dynamic trim edit to the closest legal position. The video/audio link rules,
    /// handle limits and Undo are the same as the standard Roll Trim command.
    pub(crate) fn dynamic_trim_apply(&mut self) {
        if !self.extra.dynamic_trim || self.extra.dynamic_preview { return; }
        let Some((left, right)) = self.extra.dynamic_edit else { return; };
        let Some(old) = self.project().clip(right).map(|(_, c)| c.start) else {
            self.extra.dynamic_trim = false;
            self.extra.dynamic_edit = None;
            return;
        };
        if self.extra.position_lock {
            self.go_to(old);
            self.fail("Position Lock is on");
            return;
        }
        let wanted = self.playhead;
        let Some(to) = crate::trim_editor::clamp_roll(self.project(), left, right, wanted) else {
            self.go_to(old);
            self.fail("the edit is no longer available for a roll trim");
            return;
        };
        self.go_to(to);
        if to != old && self.run(Command::RollTrim { left, right, to }).is_some() {
            if self.extra.loop_trim { self.loop_around(to); }
        }
        if to != wanted { self.info("Dynamic trim reached the available source handle"); }
    }

    /// Called every frame: playback that just stopped ends a dynamic trim, except for an
    /// explicit preview around an edit, which must not accidentally change the project.
    pub(crate) fn dynamic_trim_tick(&mut self) {
        let stopped = self.extra.was_playing && !self.playing;
        self.extra.was_playing = self.playing;
        if stopped {
            if self.extra.dynamic_preview { self.extra.dynamic_preview = false; }
            else { self.dynamic_trim_apply(); }
        }
    }

    /// Plays around frame `at` to judge a trim without treating the return as another edit.
    pub(crate) fn loop_around(&mut self, at: u64) {
        self.go_to(at);
        self.extra.dynamic_preview = true;
        self.play_around();
    }

    /// Add Outside Node: a node after the current one that grades everything the current node's
    /// qualifier and windows leave alone.
    pub(crate) fn add_outside_node(&mut self) {
        let Some(clip) = self.current_clip() else {
            self.fail("there is no clip at the playhead");
            return;
        };
        let n = self.node_for(clip);
        let Some(current) = self
            .project()
            .clip(clip)
            .and_then(|(_, c)| c.node(n))
            .cloned()
        else {
            return;
        };
        if current.qualifier.is_none() && current.windows.is_empty() {
            self.fail("the current node has no qualifier or window to take the outside of");
            return;
        }
        let mut grade = picasso_color::ColorGrade {
            qualifier: current.qualifier,
            windows: current.windows,
            ..Default::default()
        };
        if let Some(q) = &mut grade.qualifier {
            q.invert = !q.invert;
        }
        for w in &mut grade.windows {
            w.invert = !w.invert;
        }
        let result = self.session.dispatch_all(vec![
            Command::AddSerialNode { clip, after: n },
            Command::SetGrade {
                clip,
                grade,
                node: n + 1,
            },
        ]);
        match result {
            Ok(_) => {
                self.color_node = n + 1;
                self.info(format!("Added outside node {:02}", n + 2));
            }
            Err(e) => self.fail(e),
        }
    }

    /// Create Timeline Using Bin: a new timeline holding the media of the bin the pool shows,
    /// one after the other (pictures on the first video track, sound files on the first sound
    /// track).
    pub(crate) fn timeline_from_bin(&mut self) {
        let items = self.pool_items();
        if items.is_empty() {
            self.fail("this bin has no media");
            return;
        }
        let name = match self.pool.bin {
            BinView::Master => self.project().name.clone(),
            _ => self.pool_bin_title(),
        };
        if self.run(Command::NewTimeline { name }).is_none() {
            return;
        }
        let mut audio = self
            .project()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .map(|t| t.id);
        if audio.is_none()
            && items
                .iter()
                .any(|m| m.source.track_kind() == TrackKind::Audio)
        {
            if let Some(Outcome::Track(t)) = self.run(Command::AddTrack {
                kind: TrackKind::Audio,
            }) {
                audio = Some(t);
            }
        }
        let video = self
            .project()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Video)
            .map(|t| t.id);
        let (mut at_video, mut at_audio) = (0u64, 0u64);
        let mut commands = Vec::new();
        for item in &items {
            let (track, at) = match item.source.track_kind() {
                TrackKind::Video => (video, &mut at_video),
                TrackKind::Audio => (audio, &mut at_audio),
            };
            let Some(track) = track else {
                continue;
            };
            commands.push(Command::AddClip {
                track,
                media: item.id,
                start: *at,
                duration: None,
                with_sound: true,
            });
            *at += item.default_duration;
        }
        match self.session.dispatch_all(commands) {
            Ok(_) => self.info(format!("Timeline made from {} clip(s)", items.len())),
            Err(e) => self.fail(e),
        }
    }

    /// Bounce Mix to Track: mixes the whole timeline's sound into a WAV file in the background,
    /// then puts it on a new sound track.
    pub(crate) fn bounce_mix(&mut self, ctx: &egui::Context) {
        if self.project().duration() == 0 {
            self.fail("there is nothing to bounce");
            return;
        }
        self.start_bounce(ctx, self.project().clone(), "the mix");
    }

    /// Bounce Selected Tracks: the same, of the tracks the selected clips are on, and of nothing
    /// else. A track is chosen by selecting a clip on it, since this timeline selects clips
    /// rather than tracks; the sound of a picture track chosen this way comes along too.
    pub(crate) fn bounce_tracks(&mut self, ctx: &egui::Context) {
        let tracks = self.bounced_tracks();
        if tracks.is_empty() {
            self.fail("select a clip on the track or tracks to bounce");
            return;
        }
        if self.project().duration() == 0 {
            self.fail("there is nothing to bounce");
            return;
        }
        let project = bounced(self.project(), &tracks);
        self.start_bounce(ctx, project, "the selected tracks");
    }

    /// The tracks holding a selected clip, in the project's order and without repeats.
    pub(crate) fn bounced_tracks(&self) -> Vec<TrackId> {
        let mut tracks: Vec<TrackId> = self
            .selected_ids()
            .iter()
            .filter_map(|id| self.project().clip(*id).map(|(t, _)| t.id))
            .collect();
        tracks.sort_by_key(|id| {
            self.project()
                .tracks
                .iter()
                .position(|t| t.id == *id)
                .unwrap_or(usize::MAX)
        });
        tracks.dedup();
        tracks
    }

    /// Renders `project`'s sound from its start to its end into a WAV file in the background; the
    /// file comes back through the inbox, which imports it and lays it on a new sound track.
    fn start_bounce(&mut self, ctx: &egui::Context, project: Project, what: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (ctx, project, what);
            self.fail("bouncing needs the desktop app");
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dir = if cfg!(test) {
                Some(std::env::temp_dir().join("picasso_bounces_test"))
            } else {
                crate::project_manager::data_dir().map(|d| d.join("Bounces"))
            };
            let Some(dir) = dir.filter(|d| std::fs::create_dir_all(d).is_ok()) else {
                self.fail("cannot make the Bounces folder");
                return;
            };
            let Some(path) = (1..)
                .map(|n| dir.join(format!("{} Bounce {n}.wav", self.project().name)))
                .find(|p| !p.exists())
            else {
                return;
            };
            let settings = picasso_export::Settings {
                preset: picasso_export::Preset::Wav,
                path: path.clone(),
                start: 0,
                end: project.duration(),
                options: picasso_export::Options::default(),
            };
            let (inbox, ctx) = (self.inbox.clone(), ctx.clone());
            self.info(format!("Bouncing {what}..."));
            std::thread::spawn(move || {
                let cache = picasso_render::MediaCache::new();
                let result = picasso_export::render(&project, &cache, &settings, &mut |_, _| true);
                inbox.push(
                    &ctx,
                    match result {
                        Ok(()) => {
                            crate::platform::Incoming::Bounced(path.to_string_lossy().into_owned())
                        }
                        Err(e) => crate::platform::Incoming::Error(format!("bounce failed: {e}")),
                    },
                );
            });
        }
    }

    /// The bounced file is ready: imports it and lays it on a new sound track from frame 0.
    pub(crate) fn finish_bounce(&mut self, path: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = path;
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.finish_bounce_native(path);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn finish_bounce_native(&mut self, path: &str) {
        let before = self.project().media.len();
        self.open_path_now(path);
        if self.project().media.len() == before {
            return;
        }
        let Some(media) = self.project().media.last().map(|m| m.id) else {
            return;
        };
        self.place_on_new_sound_track(media);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn place_on_new_sound_track(&mut self, media: picasso_core::MediaId) {
        let Some(Outcome::Track(track)) = self.run(Command::AddTrack {
            kind: TrackKind::Audio,
        }) else {
            return;
        };
        let placed = self.run(Command::AddClip {
            track,
            media,
            start: 0,
            duration: None,
            with_sound: false,
        });
        if placed.is_some() {
            self.info("The bounce is on a new sound track; mute the tracks it came from to hear only it");
        }
    }
}

/// `project` as the bounce of `tracks` hears it: every track but those is muted, and solo is
/// cleared so a soloed track elsewhere cannot leak into the mix. What is left is exactly the
/// chosen tracks' sound, which is what Bounce Selected Tracks means.
pub(crate) fn bounced(project: &Project, tracks: &[TrackId]) -> Project {
    let mut out = project.clone();
    for track in &mut out.tracks {
        track.solo = false;
        track.muted = !tracks.contains(&track.id);
    }
    out
}
