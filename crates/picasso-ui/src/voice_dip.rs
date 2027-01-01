//! Clip > Dip Music Under Voice: finds where there is speech on the other tracks and takes
//! the sound of the selected clips down there (`picasso_core::voice_dip`), with a ramp down before
//! the speech and a ramp up after it. Clip > Remove Voice Dip takes it away.
//!
//! Adapted from Drift 0.9.4 by CutWire Studios (GPL-3.0,
//! <https://github.com/CutWire-Studios/Drift>). Local recurrent speech-activity detection
//! distinguishes speech from ordinary non-speech sounds; nothing is sent to a service.

use picasso_core::voice_dip::{merge_spans, Span, VoiceDipSettings};
use picasso_core::{Command, VoiceDip};

use crate::app::StudioApp;

/// How much of one clip's sound is listened to, in seconds of the file; and how much in all for
/// one music clip. The listening is done before the window draws again, so it is kept short.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
const MAX_LISTEN_SECONDS: f64 = 300.0;
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
const MAX_LISTEN_TOTAL_SECONDS: f64 = 900.0;

/// The speech `found` (in seconds of the timeline) made into the voice dip of a clip that spans
/// timeline frames `music.0` to `music.1`, at `seconds_per_frame`. `None` when no speech is
/// inside the clip.
pub(crate) fn dips_for(
    found: Vec<Span>,
    music: (u64, u64),
    seconds_per_frame: f64,
    settings: &VoiceDipSettings,
) -> Option<VoiceDip> {
    if seconds_per_frame.is_nan() || seconds_per_frame <= 0.0 {
        return None;
    }
    let frame = |seconds: f64| (seconds / seconds_per_frame).round().max(0.0) as u64;
    let dips: Vec<(u64, u64)> = merge_spans(found, settings)
        .into_iter()
        .map(|s| (frame(s.start).max(music.0), frame(s.end).min(music.1)))
        .filter(|d| d.1 > d.0)
        .collect();
    if dips.is_empty() {
        return None;
    }
    Some(
        VoiceDip {
            dips,
            reduce_db: settings.reduce_db as f32,
            attack: frame(settings.attack),
            release: frame(settings.release),
        }
        .sanitized(),
    )
}

/// Where speech found at `spans` seconds into what a clip plays of its file (`from` seconds in)
/// is on the timeline, for a clip that plays at `speed` and has its first frame at timeline
/// second `start`.
pub(crate) fn on_timeline(spans: &[Span], start: f64, speed: f64) -> Vec<Span> {
    let speed = speed.max(0.01);
    spans
        .iter()
        .map(|s| Span {
            start: start + s.start / speed,
            end: start + s.end / speed,
        })
        .collect()
}

impl StudioApp {
    /// The selected clips that are heard and have a file: the music.
    #[cfg(not(target_arch = "wasm32"))]
    fn music_clips(&self) -> Vec<picasso_core::ClipId> {
        let project = self.project();
        self.selected_ids()
            .into_iter()
            .chain(self.target_clip())
            .filter(|id| {
                project.clip(*id).is_some_and(|(_, c)| c.sound)
                    && crate::waveform_align::sound_path(project, *id).is_some()
            })
            .fold(Vec::new(), |mut v, id| {
                if !v.contains(&id) {
                    v.push(id);
                }
                v
            })
    }

    /// Whether there is a clip with a file to voice_dip.
    pub(crate) fn can_dip_music(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            !self.music_clips().is_empty()
        }
    }

    /// Whether the target clip is dipped.
    pub(crate) fn can_remove_voice_dip(&self) -> bool {
        let project = self.project();
        self.selected_ids()
            .into_iter()
            .chain(self.target_clip())
            .any(|id| project.clip(id).is_some_and(|(_, c)| c.voice_dip.is_some()))
    }

    /// Clip > Dip Music Under Voice.
    pub(crate) fn dip_music(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            self.fail("voice dip needs the desktop app");
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let music = self.music_clips();
            if music.is_empty() {
                self.fail("select the music clips to voice_dip first");
                return;
            }
            let settings = self.extra.prefs.voice_dip.settings();
            let sensitivity = f64::from(self.extra.prefs.voice_dip.sensitivity_percent) / 100.0;
            let mut commands = Vec::new();
            let mut dips = 0;
            let mut cut_short = false;
            for id in music {
                match self.speech_over(id, sensitivity) {
                    Ok((found, truncated)) => {
                        cut_short |= truncated;
                        let project = self.project();
                        let Some((_, clip)) = project.clip(id) else {
                            continue;
                        };
                        let spf = f64::from(project.fps.den) / f64::from(project.fps.num.max(1));
                        if let Some(voice_dip) =
                            dips_for(found, (clip.start, clip.end()), spf, &settings)
                        {
                            dips += voice_dip.dips.len();
                            commands.push(Command::SetVoiceDip {
                                clip: id,
                                voice_dip: Some(voice_dip),
                            });
                        }
                    }
                    Err(e) => {
                        self.fail(e);
                        return;
                    }
                }
            }
            if commands.is_empty() {
                self.fail("no speech found on the other tracks under the selected clips");
                return;
            }
            match self.session.dispatch_all(commands) {
                Ok(_) => self.info(format!(
                    "Dipped the music {dips} time{} by {} dB under speech{}",
                    if dips == 1 { "" } else { "s" },
                    -settings.reduce_db,
                    if cut_short {
                        " (only the first minutes of long clips were listened to)"
                    } else {
                        ""
                    }
                )),
                Err(e) => self.fail(e),
            }
        }
    }

    /// Clip > Remove Voice Dip.
    pub(crate) fn remove_voice_dip(&mut self) {
        let project = self.project();
        let commands: Vec<Command> = self
            .selected_ids()
            .into_iter()
            .chain(self.target_clip())
            .filter(|id| {
                project
                    .clip(*id)
                    .is_some_and(|(_, c)| c.voice_dip.is_some())
            })
            .fold(Vec::new(), |mut v: Vec<_>, id| {
                if !v.contains(&id) {
                    v.push(id);
                }
                v
            })
            .into_iter()
            .map(|clip| Command::SetVoiceDip {
                clip,
                voice_dip: None,
            })
            .collect();
        if commands.is_empty() {
            self.fail("the selected clips are not dipped");
            return;
        }
        match self.session.dispatch_all(commands) {
            Ok(_) => self.info("Voice dip removed"),
            Err(e) => self.fail(e),
        }
    }

    /// The speech under the clip `music`, in seconds of the timeline: where the sound of the
    /// clips on the other tracks is classified as likely speech.
    #[cfg(not(target_arch = "wasm32"))]
    fn speech_over(
        &self,
        music: picasso_core::ClipId,
        sensitivity: f64,
    ) -> Result<(Vec<Span>, bool), String> {
        use picasso_core::voice_dip::speech_spans;
        let project = self.project();
        let Some((_, m)) = project.clip(music) else {
            return Ok((Vec::new(), false));
        };
        let spf = f64::from(project.fps.den) / f64::from(project.fps.num.max(1));
        let own_track = project
            .tracks
            .iter()
            .position(|t| t.clips.iter().any(|c| c.id == music));
        let mut found = Vec::new();
        let (mut budget, mut truncated) = (MAX_LISTEN_TOTAL_SECONDS, false);
        for (ti, track) in project.tracks.iter().enumerate() {
            if Some(ti) == own_track || track.muted {
                continue;
            }
            for clip in &track.clips {
                // Not the picture that belongs to the music, nor what is silent or cannot be read.
                if clip.link.is_some() && clip.link == m.link
                    || !clip.enabled
                    || !clip.sound
                    || clip.freeze
                    || clip.reverse
                {
                    continue;
                }
                let (a, b) = (clip.start.max(m.start), clip.end().min(m.end()));
                if a >= b {
                    continue;
                }
                let Some(path) = crate::waveform_align::sound_path(project, clip.id) else {
                    continue;
                };
                let speed = f64::from(clip.speed).max(0.01);
                let from = (clip.source_in + clip.source_frames(a - clip.start)) as f64 * spf;
                let wanted = (b - a) as f64 * spf * speed;
                let shown = wanted.min(MAX_LISTEN_SECONDS).min(budget);
                if shown < wanted {
                    truncated = true;
                }
                if shown <= 0.0 {
                    continue;
                }
                budget -= shown;
                let sound = crate::waveform_align::clip_sound(&path, from, shown)?;
                let spans =
                    speech_spans(&sound, picasso_core::sync::SYNC_RATE, 0.0, sensitivity);
                found.extend(on_timeline(&spans, a as f64 * spf, speed));
            }
        }
        Ok((found, truncated))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: f64, end: f64) -> Span {
        Span { start, end }
    }

    #[test]
    fn speech_becomes_dips_kept_inside_the_music_with_ramps_in_frames() {
        // 25 frames a second, the music from frame 50 to 500 (2 s to 20 s).
        let found = vec![span(1.0, 3.0), span(10.0, 11.0), span(30.0, 31.0)];
        let voice_dip = dips_for(found, (50, 500), 0.04, &VoiceDipSettings::default()).unwrap();
        // The first starts before the music (frame 25): cut to frame 50. The last is after it.
        assert_eq!(voice_dip.dips, vec![(50, 75), (250, 275)]);
        assert_eq!((voice_dip.attack, voice_dip.release), (5, 13));
        assert_eq!(voice_dip.reduce_db, -12.0);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn custom_voice_dip_preferences_drive_dip_level_and_timeline_ramps() {
        let prefs = crate::prefs::VoiceDipPreferences {
            reduction_db: 24,
            attack_ms: 400,
            release_ms: 800,
            hold_ms: 1000,
            sensitivity_percent: 75,
        };
        let dip = dips_for(
            vec![span(1.0, 2.0), span(3.0, 4.0)],
            (0, 500),
            0.04,
            &prefs.settings(),
        )
        .unwrap();
        assert_eq!(dip.reduce_db, -24.0);
        assert_eq!((dip.attack, dip.release), (10, 20));
        assert_eq!(dip.dips, vec![(25, 100)]);
        assert!((dip.gain() - 0.06309573).abs() < 0.0001);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn real_dip_action_uses_saved_sensitivity_and_reduction() {
        use picasso_core::{MediaSource, Outcome, TrackKind};
        let dir = std::env::temp_dir().join(format!("picasso-voice-prefs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let voice_path = dir.join("voice.wav");
        let music_path = dir.join("music.wav");
        // A genuine locally synthesized speech fixture, rather than a constant
        // signal pretending to be voice. The same source is used by core VAD
        // regression tests.
        let samples: Vec<f32> = include_bytes!("../../picasso-core/tests/fixtures/voice_dip_speech.pcm")
            .chunks_exact(2)
            .flat_map(|s| {
                let speech = f32::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0 * 0.06;
                [speech, speech]
            })
            .collect();
        std::fs::write(
            &voice_path,
            picasso_audio::recorder::wav_file(&samples, 8_000).unwrap(),
        )
        .unwrap();
        std::fs::write(
            &music_path,
            picasso_audio::recorder::wav_file(&vec![0.4f32; samples.len()], 8_000).unwrap(),
        )
        .unwrap();
        let mut app = StudioApp::new(&egui::Context::default());
        let frames = app.project().fps.nominal() * 4;
        let add = |app: &mut StudioApp, name: &str, path: &std::path::Path| {
            let Some(Outcome::Media(media)) = app.run(Command::AddMedia {
                name: name.into(),
                source: MediaSource::Audio {
                    path: path.to_string_lossy().into_owned(),
                },
                length: Some(frames),
                default_duration: frames,
            }) else {
                panic!("media")
            };
            let Some(Outcome::Track(track)) = app.run(Command::AddTrack {
                kind: TrackKind::Audio,
            }) else {
                panic!("track")
            };
            let Some(Outcome::Clip(clip)) = app.run(Command::AddClip {
                track,
                media,
                start: 0,
                duration: Some(frames),
                with_sound: false,
            }) else {
                panic!("clip")
            };
            clip
        };
        let voice = add(&mut app, "voice", &voice_path);
        let music = add(&mut app, "music", &music_path);
        app.select_only(music);
        app.extra.prefs.voice_dip.sensitivity_percent = 0;
        app.dip_music();
        assert!(app.project().clip(music).unwrap().1.voice_dip.is_none());
        app.extra.prefs.voice_dip.sensitivity_percent = 90;
        app.extra.prefs.voice_dip.reduction_db = 24;
        app.extra.prefs.voice_dip.attack_ms = 300;
        app.extra.prefs.voice_dip.release_ms = 700;
        app.dip_music();
        let dip = app
            .project()
            .clip(music)
            .unwrap()
            .1
            .voice_dip
            .as_ref()
            .unwrap();
        assert_eq!(dip.reduce_db, -24.0);
        assert!(!dip.dips.is_empty());
        assert!(app.project().clip(voice).unwrap().1.voice_dip.is_none());
        assert!(app.session.undo());
        assert!(app.project().clip(music).unwrap().1.voice_dip.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn no_speech_in_the_clip_gives_no_voice_dip() {
        let s = VoiceDipSettings::default();
        assert!(dips_for(vec![], (0, 100), 0.04, &s).is_none());
        assert!(dips_for(vec![span(50.0, 60.0)], (0, 100), 0.04, &s).is_none());
        assert!(dips_for(vec![span(1.0, 2.0)], (0, 100), 0.0, &s).is_none());
    }

    #[test]
    fn faster_playback_brings_the_speech_closer_and_the_start_moves_it() {
        let spans = [span(2.0, 4.0)];
        let there = on_timeline(&spans, 10.0, 2.0);
        assert_eq!(there, vec![span(11.0, 12.0)]);
        // A speed that is not usable is the slowest there is, not a division by zero.
        assert!(on_timeline(&spans, 0.0, 0.0)[0].end.is_finite());
    }
}
