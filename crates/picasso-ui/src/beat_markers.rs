//! Beat analysis and beat-aware editing. Generated beat marker names persist with the timeline,
//! and regular marker snapping works with them without creating a separate magnetic mode.

use crate::app::StudioApp;
use egui::Context;
use picasso_core::beats::Beats;
use picasso_core::{ClipId, Command, Marker, Project, TrackKind};

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};

#[cfg(not(target_arch = "wasm32"))]
const WINDOW_SECONDS: f64 = 180.0;
const MAX_MARKERS: usize = 600;
const MAX_SPLITS: usize = 1000;
const BEATS_PER_BAR: usize = 4;
pub(crate) type NewMarker = (u64, String, u8);

/// The beat shown by an explicitly named generated marker. Strong hits from non-periodic
/// material are also cut targets, but do not claim a tempo or bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BeatPoint {
    frame: u64,
    position: Option<(u32, u8)>,
}

fn named_point(marker: &Marker) -> Option<BeatPoint> {
    if marker.color == 5 && marker.name == "Hit" {
        return Some(BeatPoint {
            frame: marker.frame,
            position: None,
        });
    }
    let name = marker.name.strip_prefix("Bar ")?;
    let (bar, beat) = if let Some((bar, beat)) = name.split_once(" · Beat ") {
        (bar.parse::<u32>().ok()?, beat.parse::<u8>().ok()?)
    } else {
        (name.parse::<u32>().ok()?, 1)
    };
    if !(1..=4).contains(&beat)
        || (beat == 1 && marker.color != 3)
        || (beat != 1 && marker.color != 0)
    {
        return None;
    }
    Some(BeatPoint {
        frame: marker.frame,
        position: Some((bar, beat)),
    })
}

/// Minor beat names stay in the marker editor for persistence but do not paint large duplicate
/// labels over every few frames of the Cut page. Bar and ordinary marker labels remain visible.
pub(crate) fn minor_beat_marker(marker: &Marker) -> bool {
    named_point(marker).is_some_and(|p| p.position.is_some_and(|(_, beat)| beat > 1))
}

/// Recover anonymous markers between consecutive, explicitly numbered bar markers emitted by
/// older versions. An ordinary blank marker is NOT a beat just because it has the same color:
/// it must lie within one frame of an actual quarter division of consecutive bars.
pub(crate) fn analysed_beat_frames(project: &Project) -> Vec<u64> { grid_points(&project.markers).into_iter().map(|p|p.frame).collect() }

fn grid_points(markers: &[Marker]) -> Vec<BeatPoint> {
    let mut points: Vec<_> = markers.iter().filter_map(named_point).collect();
    let bars: Vec<_> = points
        .iter()
        .filter_map(|p| match p.position {
            Some((bar, 1)) => Some((p.frame, bar)),
            _ => None,
        })
        .collect();
    for bars in bars.windows(2) {
        let [(a, n), (b, m)] = bars else {
            continue;
        };
        if n.checked_add(1) != Some(*m) || b - a < 4 {
            continue;
        }
        for beat in 1..4u64 {
            let expected = a + ((b - a) * beat + 2) / 4;
            let start = markers.partition_point(|x| x.frame < expected.saturating_sub(1));
            if let Some(marker) = markers[start..]
                .iter()
                .take_while(|x| x.frame <= expected + 1)
                .filter(|x| x.name.is_empty() && x.color == 0)
                .min_by_key(|x| x.frame.abs_diff(expected))
            {
                points.push(BeatPoint {
                    frame: marker.frame,
                    position: Some((*n, (beat + 1) as u8)),
                });
            }
        }
    }
    points.sort_by_key(|p| p.frame);
    points.dedup_by_key(|p| p.frame);
    points
}

/// Local tempo inferred from bookmarked beats on this timeline, not source-file tempo.
/// Independent sections (where numbering starts over) don't corrupt the local readout.
fn tempo_at(project: &Project, points: &[BeatPoint], index: usize) -> Option<f64> {
    let p = points.get(index)?;
    p.position?;
    let mut periods = Vec::new();
    let lo = index.saturating_sub(4);
    let hi = (index + 5).min(points.len());
    for pair in points[lo..hi].windows(2) {
        let (Some((a_bar, a_beat)), Some((b_bar, b_beat))) = (pair[0].position, pair[1].position)
        else {
            continue;
        };
        let a = i64::from(a_bar) * 4 + i64::from(a_beat);
        let b = i64::from(b_bar) * 4 + i64::from(b_beat);
        let steps = b - a;
        if !(1..=4).contains(&steps) {
            continue;
        }
        let period = (pair[1].frame - pair[0].frame) as f64 / steps as f64;
        if period >= 1.0 {
            periods.push(period);
        }
    }
    periods.sort_by(f64::total_cmp);
    let period = *periods.get(periods.len() / 2)?;
    let bpm = 60.0 * project.fps.as_f64() / period;
    (bpm.is_finite() && bpm > 0.0).then_some(bpm)
}

pub(crate) fn beat_readout(project: &Project, at: u64) -> (String, String) {
    // Decibel asks on every frame: only inspect a bounded neighbourhood around the playhead,
    // not every marker of a long project. It includes several bars even for legacy grids.
    let pivot = project.markers.partition_point(|m| m.frame <= at);
    let lo = pivot.saturating_sub(32);
    let hi = (pivot + 33).min(project.markers.len());
    let points = grid_points(&project.markers[lo..hi]);
    let Some(point) = points.get(points.partition_point(|p| p.frame <= at).saturating_sub(1))
    else {
        return ("— BPM".into(), "No beat grid".into());
    };
    let index = points.partition_point(|p| p.frame < point.frame);
    let tempo = tempo_at(project, &points, index)
        .map_or_else(|| "— BPM".into(), |bpm| format!("{bpm:.1} BPM"));
    let bar = match point.position {
        Some((bar, beat)) if bar == 0 => format!("Pickup · {beat}"),
        Some((bar, 1)) => format!("Bar {bar} · 1"),
        Some((bar, beat)) => format!("Bar {bar} · {beat}"),
        None => "Hit · no steady tempo".into(),
    };
    (tempo, bar)
}

/// Markers from a local recording window, whose first sample is the first displayed moment of
/// the clip (for reverse, the original waveform is analyzed in reverse playback order).
pub(crate) fn markers_for(
    found: &Beats,
    (start, duration): (u64, u64),
    seconds_per_frame: f64,
    speed: f64,
    taken: &[u64],
) -> Vec<NewMarker> {
    let frame_of = |seconds: f64| {
        let frames = seconds / speed.max(0.01) / seconds_per_frame;
        (frames.is_finite() && frames >= 0.0).then(|| start.saturating_add(frames.round() as u64))
    };
    let mut out: Vec<NewMarker> = Vec::new();
    let mut push = |frame: Option<u64>, name: String, color: u8| {
        let Some(frame) = frame else {
            return;
        };
        if frame >= start.saturating_add(duration)
            || taken.contains(&frame)
            || out.iter().any(|m| m.0 == frame)
        {
            return;
        }
        out.push((frame, name, color));
    };
    if found.bpm.is_some() {
        let phase = found.downbeat_phase().unwrap_or(0);
        for (i, &beat) in found.beats.iter().enumerate() {
            let (bar, number) = if i < phase {
                (0, BEATS_PER_BAR - phase + i + 1)
            } else {
                (
                    (i - phase) / BEATS_PER_BAR + 1,
                    (i - phase) % BEATS_PER_BAR + 1,
                )
            };
            if number == 1 {
                push(frame_of(beat), format!("Bar {bar}"), 3);
            } else {
                push(frame_of(beat), format!("Bar {bar} · Beat {number}"), 0);
            }
        }
    } else {
        for onset in found.onsets.iter().filter(|o| o.strength >= 0.5) {
            push(frame_of(onset.seconds), "Hit".into(), 5);
        }
    }
    out.truncate(MAX_MARKERS);
    out
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq)]
struct AnalysisClip {
    id: ClipId,
    media: picasso_core::MediaId,
    path: String,
    start: u64,
    duration: u64,
    source_in: u64,
    source_span: u64,
    speed: f32,
    reverse: bool,
    freeze: bool,
}
#[cfg(not(target_arch = "wasm32"))]
fn analysis_clip(project: &Project, id: ClipId) -> Option<AnalysisClip> {
    let (_, clip) = project.clip(id)?;
    Some(AnalysisClip {
        id,
        media: clip.media,
        path: crate::waveform_align::sound_path(project, id)?,
        start: clip.start,
        duration: clip.duration,
        source_in: clip.source_in,
        source_span: clip.source_span(),
        speed: clip.speed,
        reverse: clip.reverse,
        freeze: clip.freeze,
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct BeatAnalysis {
    epoch: u64,
    timeline: u64,
    fps: picasso_core::Fps,
    clip: AnalysisClip,
    result: mpsc::Receiver<Result<Beats, String>>,
    cancel: Arc<AtomicBool>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for BeatAnalysis {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// First analyze the source's forward recording (a reverse playback has the same rhythmic
/// moments in the opposite order); then map those moments onto the clip's actual play direction.
#[cfg(not(target_arch = "wasm32"))]
fn analyze_clip(
    clip: &AnalysisClip,
    fps: picasso_core::Fps,
    cancel: &AtomicBool,
) -> Result<Beats, String> {
    if clip.freeze {
        return Err("Frozen clips are silent; use the sound track's beat markers".into());
    }
    let seconds_per_frame = f64::from(fps.den) / f64::from(fps.num.max(1));
    let source_seconds = clip.source_span as f64 * seconds_per_frame;
    let span = source_seconds.min(WINDOW_SECONDS);
    let from = clip.source_in as f64 * seconds_per_frame
        + if clip.reverse {
            source_seconds - span
        } else {
            0.0
        };
    if cancel.load(Ordering::Relaxed) {
        return Err("Beat analysis cancelled".into());
    }
    let sound = crate::waveform_align::clip_sound(&clip.path, from, span)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Beat analysis cancelled".into());
    }
    let mut found = picasso_core::beats::analyze(&sound, picasso_core::sync::SYNC_RATE);
    if clip.reverse {
        // Reverse the already located rhythmic moments: this preserves their musical spacing
        // without asking an onset detector to recognize reversed attack envelopes.
        for beat in &mut found.beats {
            *beat = (span - *beat).max(0.0);
        }
        found.beats.reverse();
        for onset in &mut found.onsets {
            onset.seconds = (span - onset.seconds).max(0.0);
        }
        found.onsets.reverse();
    }
    Ok(found)
}

fn cut_targets(
    project: &Project,
    selected: &[ClipId],
    at: u64,
    needs_selection: bool,
) -> Vec<ClipId> {
    let mut ids: Vec<ClipId> = if selected.is_empty() && !needs_selection {
        project
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter(|c| c.contains(at))
            .map(|c| c.id)
            .collect()
    } else {
        selected.to_vec()
    };
    ids.retain(|id| {
        project
            .clip(*id)
            .is_some_and(|(t, c)| !t.locked && !c.locked)
    });
    ids.sort_by_key(|id| {
        project.clip(*id).map_or((2, id.0), |(t, _)| {
            (u8::from(t.kind != TrackKind::Video), id.0)
        })
    });
    let mut chosen: Vec<ClipId> = Vec::new();
    for id in ids {
        if !chosen.contains(&id)
            && !chosen
                .iter()
                .any(|other| project.partners(*other).contains(&id))
        {
            chosen.push(id);
        }
    }
    chosen
}
fn points_inside<'a>(project: &Project, id: ClipId, points: &'a [BeatPoint]) -> &'a [BeatPoint] {
    let Some((_, clip)) = project.clip(id) else {
        return &[];
    };
    let lo = points.partition_point(|p| p.frame <= clip.start);
    let hi = points.partition_point(|p| p.frame < clip.end());
    &points[lo..hi.max(lo)]
}
fn nearest_cut(project: &Project, ids: &[ClipId], points: &[BeatPoint], at: u64) -> Option<u64> {
    ids.iter()
        .filter_map(|id| {
            let candidates = points_inside(project, *id, points);
            let i = candidates.partition_point(|p| p.frame < at);
            [
                i.checked_sub(1).and_then(|i| candidates.get(i)),
                candidates.get(i),
            ]
            .into_iter()
            .flatten()
            .min_by_key(|p| p.frame.abs_diff(at))
            .map(|p| p.frame)
        })
        .min_by_key(|frame| frame.abs_diff(at))
}

impl StudioApp {
    pub(crate) fn can_mark_beats(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.extra.beat_analysis.is_none()
                && self
                    .target_clip()
                    .and_then(|id| analysis_clip(self.project(), id))
                    .is_some_and(|clip| !clip.freeze)
        }
    }
    pub(crate) fn beat_analysis_running(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.extra.beat_analysis.is_some()
        }
    }
    pub(crate) fn cancel_beat_analysis(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.extra.beat_analysis = None;
            self.info("Beat analysis cancelled");
        }
    }
    pub(crate) fn mark_beats(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            self.fail("finding the beat needs the desktop app");
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.extra.beat_analysis.is_some() {
                self.fail("Beat analysis is already running");
                return;
            }
            let Some(clip) = self
                .target_clip()
                .and_then(|id| analysis_clip(self.project(), id))
            else {
                self.fail("select a clip with sound first");
                return;
            };
            if clip.freeze {
                self.fail("Frozen clips are silent; mark the sound track's beats instead");
                return;
            }
            let fps = self.project().fps;
            let worker_clip = clip.clone();
            let ctx = self.ctx.clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let worker_cancel = Arc::clone(&cancel);
            let (sender, result) = mpsc::channel();
            if std::thread::Builder::new()
                .name("beat-analysis".into())
                .spawn(move || {
                    let answer = analyze_clip(&worker_clip, fps, &worker_cancel);
                    let _ = sender.send(answer);
                    ctx.request_repaint();
                })
                .is_err()
            {
                self.fail("Could not start beat analysis");
                return;
            }
            self.extra.beat_analysis = Some(BeatAnalysis {
                epoch: self.epoch,
                timeline: self.project().timeline_id,
                fps,
                clip,
                result,
                cancel,
            });
            self.info("Analyzing beat grid in the background…");
        }
    }
    /// A result belongs only to the clip version that was analyzed; changing project, timeline,
    /// speed or trim during the analysis cannot leave stale markers on the current timeline.
    pub(crate) fn poll_beat_analysis(&mut self, ctx: &Context) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(job) = self.extra.beat_analysis.take() else {
                return;
            };
            if job.epoch != self.epoch
                || job.timeline != self.project().timeline_id
                || job.fps != self.project().fps
                || analysis_clip(self.project(), job.clip.id).as_ref() != Some(&job.clip)
            {
                self.info("Beat analysis discarded because the clip changed");
                return;
            }
            let result = match job.result.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("Beat analysis worker ended unexpectedly".into())
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.extra.beat_analysis = Some(job);
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return;
                }
            };
            match result {
                Ok(found) => {
                    let taken: Vec<u64> = self.project().markers.iter().map(|m| m.frame).collect();
                    let markers = markers_for(
                        &found,
                        (job.clip.start, job.clip.duration),
                        f64::from(job.fps.den) / f64::from(job.fps.num.max(1)),
                        f64::from(job.clip.speed),
                        &taken,
                    );
                    if markers.is_empty() {
                        self.info("No new beat markers found (existing markers preserved)");
                        return;
                    }
                    let count = markers.len();
                    let commands = markers
                        .into_iter()
                        .map(|(frame, name, color)| Command::SetMarker { frame, name, color })
                        .collect();
                    match self.session.dispatch_all(commands) {
                        Ok(_) => self.info(match found.bpm {
                            Some(bpm) => format!(
                                "Marked {count} beats at {:.1} playback BPM",
                                bpm * f64::from(job.clip.speed)
                            ),
                            None => format!("Marked {count} hits (no steady tempo)"),
                        }),
                        Err(e) => self.fail(e),
                    }
                }
                Err(e) => self.fail(e),
            }
        }
    }
    pub(crate) fn can_cut_at_beat(&self) -> bool {
        let points = grid_points(&self.project().markers);
        let ids = cut_targets(self.project(), &self.selected_ids(), self.playhead, false);
        nearest_cut(self.project(), &ids, &points, self.playhead).is_some()
    }
    pub(crate) fn can_cut_on_beats(&self) -> bool {
        let points = grid_points(&self.project().markers);
        let ids = cut_targets(self.project(), &self.selected_ids(), self.playhead, true);
        ids.iter()
            .any(|id| !points_inside(self.project(), *id, &points).is_empty())
    }
    pub(crate) fn cut_at_beat(&mut self) {
        let points = grid_points(&self.project().markers);
        let ids = cut_targets(self.project(), &self.selected_ids(), self.playhead, false);
        let Some(at) = nearest_cut(self.project(), &ids, &points, self.playhead) else {
            self.fail("No beat or hit marker inside the chosen clips");
            return;
        };
        let commands = ids
            .into_iter()
            .filter(|id| {
                self.project()
                    .clip(*id)
                    .is_some_and(|(_, clip)| clip.start < at && at < clip.end())
            })
            .map(|clip| Command::Split { clip, at })
            .collect();
        match self.session.dispatch_all(commands) {
            Ok(_) => {
                self.go_to(at);
                self.info(format!("Cut at beat · {}", self.tc(at as i64)));
            }
            Err(e) => self.fail(e),
        }
    }
    /// A montage edit: split only explicitly selected clips at their existing beat/hit markers.
    /// Descending times keep the original (left) clip id valid until all its cuts are made.
    pub(crate) fn cut_on_beats(&mut self) {
        let points = grid_points(&self.project().markers);
        let ids = cut_targets(self.project(), &self.selected_ids(), self.playhead, true);
        let mut commands = Vec::new();
        for id in ids {
            for point in points_inside(self.project(), id, &points).iter().rev() {
                if commands.len() >= MAX_SPLITS {
                    self.fail("Select a smaller range for cutting on beats (at most 1000 cuts)");
                    return;
                }
                commands.push(Command::Split {
                    clip: id,
                    at: point.frame,
                });
            }
        }
        if commands.is_empty() {
            self.fail("Select clips spanning beat markers first");
            return;
        }
        let count = commands.len();
        match self.session.dispatch_all(commands) {
            Ok(_) => self.info(format!("Cut selected clips on {count} beats/hits")),
            Err(e) => self.fail(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::beats::Onset;

    fn found(bpm: Option<f64>, beats: &[f64], onsets: &[(f64, f32)]) -> Beats {
        Beats {
            onsets: onsets
                .iter()
                .map(|&(seconds, strength)| Onset { seconds, strength })
                .collect(),
            bpm,
            confidence: 0.9,
            beats: beats.to_vec(),
        }
    }

    #[test]
    fn beats_become_markers_with_the_first_of_each_bar_named() {
        // 120 BPM at 25 frames a second: a beat every 12.5 frames.
        let beats: Vec<f64> = (0..9).map(|k| 0.2 + 0.5 * k as f64).collect();
        let markers = markers_for(
            &found(Some(120.0), &beats, &[]),
            (100, 1000),
            0.04,
            1.0,
            &[],
        );
        assert_eq!(markers.len(), 9);
        assert_eq!(markers[0], (105, "Bar 1".to_string(), 3));
        assert_eq!(markers[1].0, 118);
        assert_eq!(markers[1].2, 0);
        assert_eq!(markers[4].1, "Bar 2");
        assert_eq!(markers[8].1, "Bar 3");
        // Faster playback puts them closer together; markers that are taken are not covered.
        let fast = markers_for(
            &found(Some(120.0), &beats, &[]),
            (100, 1000),
            0.04,
            2.0,
            &[102],
        );
        assert_eq!(fast[0].0, 103, "{fast:?}");
        assert!(fast.iter().all(|m| m.0 != 102));
        let busy = markers_for(
            &found(Some(120.0), &beats, &[]),
            (100, 1000),
            0.04,
            1.0,
            &[105],
        );
        assert_eq!(busy.len(), 8);
    }

    #[test]
    fn without_a_tempo_the_strong_hits_are_marked_and_nothing_past_the_clip() {
        let hits = [(1.0, 0.9f32), (2.0, 0.3), (3.0, 0.7), (200.0, 1.0)];
        let markers = markers_for(&found(None, &[], &hits), (0, 100), 0.04, 1.0, &[]);
        // 1.0 s and 3.0 s are frames 25 and 75; the weak hit and the one past the clip are left.
        assert_eq!(
            markers,
            vec![(25, "Hit".to_string(), 5), (75, "Hit".to_string(), 5)]
        );
        assert!(markers_for(&found(None, &[], &[]), (0, 100), 0.04, 1.0, &[]).is_empty());
    }

    #[test]
    fn legacy_bar_markers_identify_only_quarter_divisions_and_show_playback_tempo() {
        let mut project = Project::new("grid");
        for (frame, name, color) in [
            (12, "Bar 1", 3),
            (18, "", 0),
            (24, "", 0),
            (36, "", 0),
            (48, "", 0),
            (60, "Bar 2", 3),
            (72, "Bar 2 · Beat 2", 0),
            (84, "Bar 2 · Beat 3", 0),
        ] {
            Command::SetMarker {
                frame,
                name: name.into(),
                color,
            }
            .apply(&mut project)
            .unwrap();
        }
        let points = grid_points(&project.markers);
        assert_eq!(
            points.iter().map(|p| p.frame).collect::<Vec<_>>(),
            vec![12, 24, 36, 48, 60, 72, 84]
        );
        assert_eq!(
            beat_readout(&project, 68),
            ("120.0 BPM".into(), "Bar 2 · 1".into())
        );
        assert_eq!(beat_readout(&project, 75).1, "Bar 2 · 2");
        let loaded = Project::from_json(&project.to_json().unwrap()).unwrap();
        assert_eq!(grid_points(&loaded.markers), points);
    }

    #[test]
    fn cut_nearest_and_cut_all_on_existing_beats_work_on_frozen_video_and_linked_sound() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.replace_session(Project::new("beat cuts"), None);
        let track = app.project().tracks[0].id;
        let picasso_core::Outcome::Media(media) = app
            .session
            .dispatch(Command::AddMedia {
                name: "shot".into(),
                source: picasso_core::MediaSource::Video {
                    path: "fake.mov".into(),
                },
                length: Some(120),
                default_duration: 96,
            })
            .unwrap()
        else {
            panic!("media")
        };
        let picasso_core::Outcome::Clip(video) = app
            .session
            .dispatch(Command::AddClip {
                track,
                media,
                start: 0,
                duration: Some(96),
                with_sound: true,
            })
            .unwrap()
        else {
            panic!("clip")
        };
        let sound = app.project().linked_to(video)[0];
        app.session
            .dispatch(Command::SetFreeze {
                clip: video,
                frame: Some(10),
            })
            .unwrap();
        for (frame, name, color) in [
            (12, "Bar 1", 3),
            (24, "Bar 1 · Beat 2", 0),
            (36, "normal note", 1),
            (48, "Bar 1 · Beat 4", 0),
            (60, "Bar 2", 3),
        ] {
            app.session
                .dispatch(Command::SetMarker {
                    frame,
                    name: name.into(),
                    color,
                })
                .unwrap();
        }
        app.select_only(video);
        app.go_to(34);
        let before = app.project().clone();
        assert!(app.can_cut_at_beat());
        app.cut_at_beat();
        assert_eq!(app.playhead, 24, "ordinary note is not a beat cut target");
        assert_eq!(app.project().clip(video).unwrap().1.end(), 24);
        assert_eq!(app.project().clip(sound).unwrap().1.end(), 24);
        assert!(app.session.undo());
        assert_eq!(app.project(), &before);
        app.select_only(video);
        assert!(app.can_cut_on_beats());
        app.cut_on_beats();
        let video_starts: Vec<_> = app
            .project()
            .track(track)
            .unwrap()
            .clips
            .iter()
            .map(|c| c.start)
            .collect();
        assert_eq!(video_starts, vec![0, 12, 24, 48, 60]);
        let audio = app
            .project()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap();
        assert_eq!(
            audio.clips.iter().map(|c| c.start).collect::<Vec<_>>(),
            video_starts
        );
        assert!(app
            .project()
            .track(track)
            .unwrap()
            .clips
            .iter()
            .all(|c| c.freeze && c.source_in == 10));
        assert!(app.session.undo());
        assert_eq!(app.project(), &before);
    }

    #[test]
    fn decibel_paints_real_tempo_and_cut_button_uses_the_grid() {
        let ctx = Context::default();
        let mut app = StudioApp::new(&ctx);
        app.load_demo();
        app.set_page(crate::app::Page::Audio);
        let clip = app.project().tracks[0].clips[0].id;
        app.select_only(clip);
        app.go_to(23);
        for (frame, name, color) in [
            (12, "Bar 1", 3),
            (24, "Bar 1 · Beat 2", 0),
            (36, "Bar 1 · Beat 3", 0),
            (48, "Bar 1 · Beat 4", 0),
            (60, "Bar 2", 3),
        ] {
            app.session
                .dispatch(Command::SetMarker {
                    frame,
                    name: name.into(),
                    color,
                })
                .unwrap();
        }
        assert!(!minor_beat_marker(&app.project().markers[0]));
        assert!(minor_beat_marker(&app.project().markers[1]));
        fn labels(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                egui::Shape::Text(t) => {
                    let r = t.visual_bounding_rect();
                    if r.is_positive() && clip.contains_rect(r) {
                        out.push((t.galley.job.text.clone(), r.center()));
                    }
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        labels(shape, clip, out);
                    }
                }
                _ => {}
            }
        }
        let frame = |app: &mut StudioApp, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(crate::chrome::DESIGN_WIDTH, 1080.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.ui(ui),
            );
            let mut found = Vec::new();
            for shape in &output.shapes {
                labels(&shape.shape, shape.clip_rect, &mut found);
            }
            output.textures_delta.clear();
            found
        };
        let _ = frame(&mut app, Vec::new());
        let shown = frame(&mut app, Vec::new());
        assert!(
            shown.iter().any(|(t, _)| t == "120.0 BPM"),
            "tempo must be drawn on Decibel"
        );
        assert!(shown.iter().any(|(t, _)| t == "Bar 1 · 1"));
        let button = shown
            .iter()
            .find(|(t, _)| t == "Cut beat")
            .expect("real cut control")
            .1;
        let before = app.project().clone();
        frame(&mut app, vec![egui::Event::PointerMoved(button)]);
        for pressed in [true, false] {
            frame(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos: button,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
        assert_eq!(app.project().clip(clip).unwrap().1.end(), 24);
        assert!(app.session.undo());
        assert_eq!(app.project(), &before);
    }
}
