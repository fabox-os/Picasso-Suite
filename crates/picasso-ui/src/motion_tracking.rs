//! Point and planar motion paths, shared by Match Move and Surface Tracker.
use crate::{app::StudioApp, widgets::heading};
use egui::{Context, Ui};
use picasso_core::{ClipId, Command, MediaSource, TrackData, TrackKind, TrackPoint, TrackerType};

fn is_source(kind: TrackerType, surface: bool) -> bool {
    if surface {
        matches!(kind, TrackerType::Surface | TrackerType::MotionSurface)
    } else {
        matches!(kind, TrackerType::Point | TrackerType::MotionPoint)
    }
}

fn default_points(surface: bool) -> Vec<TrackPoint> {
    let point = |id, x, y| TrackPoint {
        id,
        x,
        y,
        ..Default::default()
    };
    if surface {
        vec![
            point(0, 0.3, 0.3),
            point(1, 0.7, 0.3),
            point(2, 0.7, 0.7),
            point(3, 0.3, 0.7),
        ]
    } else {
        vec![point(0, 0.5, 0.5)]
    }
}

impl StudioApp {
    pub(crate) fn match_move_controls(&mut self, ui: &mut Ui, ctx: &Context, id: ClipId) {
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        let attached = clip
            .tracking_data
            .iter()
            .find(|t| t.tracker_type == TrackerType::MatchMove)
            .cloned();
        if let Some(t) = attached {
            heading(ui, "Attached motion");
            ui.label(format!(
                "{} tracked frames · {}",
                t.analyzed_frames.len(),
                if t.points.len() == 4 {
                    "Surface"
                } else {
                    "Point"
                }
            ));
            if ui.button("Detach motion").clicked() {
                let tracking_data = clip
                    .tracking_data
                    .iter()
                    .filter(|t| t.tracker_type != TrackerType::MatchMove)
                    .cloned()
                    .collect();
                self.run(Command::SetTrackingData {
                    clip: id,
                    tracking_data,
                });
            }
        }
        let Some((track, clip)) = self.project().clip(id) else {
            return;
        };
        if track.locked || track.kind != TrackKind::Video {
            return;
        }
        if !self
            .project()
            .media(clip.media)
            .is_some_and(|m| matches!(&m.source, MediaSource::Video { .. }))
        {
            return;
        }
        ui.push_id("point_motion", |ui| {
            self.tracking_controls(ui, ctx, id, false)
        });
        ui.push_id("surface_motion", |ui| {
            self.tracking_controls(ui, ctx, id, true)
        });
    }

    fn tracking_controls(&mut self, ui: &mut Ui, ctx: &Context, id: ClipId, surface: bool) {
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        let original = clip
            .tracking_data
            .iter()
            .find(|t| is_source(t.tracker_type, surface))
            .cloned();
        let kind = if surface {
            TrackerType::MotionSurface
        } else {
            TrackerType::MotionPoint
        };
        let hold_kind = if surface {
            TrackerType::Surface
        } else {
            TrackerType::Point
        };
        let mut data = original.clone().unwrap_or_else(|| TrackData {
            track_id: id.0,
            tracker_type: kind,
            points: default_points(surface),
            analyzed_frames: vec![],
        });
        if data.points.len() != if surface { 4 } else { 1 } {
            data.points = default_points(surface);
            data.analyzed_frames.clear();
        }
        heading(
            ui,
            if surface {
                "Surface Tracker"
            } else {
                "Match Move"
            },
        );
        ui.small("Coordinates on the first clip frame (0–1).");
        #[cfg(not(target_arch = "wasm32"))]
        let busy = self.match_move_rx.is_some();
        #[cfg(target_arch = "wasm32")]
        let busy = false;
        let old_points = data.points.clone();
        ui.add_enabled_ui(!busy, |ui| {
            for (i, p) in data.points.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(if surface {
                        ["Top left", "Top right", "Bottom right", "Bottom left"][i]
                    } else {
                        "Point"
                    });
                    ui.label("X");
                    ui.add(egui::DragValue::new(&mut p.x).range(0.0..=1.0).speed(0.005));
                    ui.label("Y");
                    ui.add(egui::DragValue::new(&mut p.y).range(0.0..=1.0).speed(0.005));
                });
            }
        });
        if old_points != data.points {
            data.analyzed_frames.clear();
        }
        let mut hold = data.tracker_type == hold_kind;
        ui.add_enabled(
            !busy,
            egui::Checkbox::new(&mut hold, "Hold tracked feature still"),
        );
        data.tracker_type = if hold { hold_kind } else { kind };
        let changed = original
            .as_ref()
            .map_or(old_points != data.points || hold, |old| old != &data);
        if changed {
            self.store_motion(id, surface, data.clone());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if busy {
                if ui.button("Cancel tracking").clicked() {
                    self.match_move_rx = None;
                }
            } else if ui
                .button(if surface {
                    "Track surface"
                } else {
                    "Track point"
                })
                .clicked()
            {
                self.start_motion_analysis(ctx, id, data.clone());
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (ctx, busy);
            ui.add_enabled(false, egui::Button::new("Track"))
                .on_disabled_hover_text("Tracking needs the desktop app");
        }
        if data.analyzed_frames.is_empty() {
            return;
        }
        ui.label(format!("{} frames tracked", data.analyzed_frames.len()));
        // A follow path is a snapshot in timeline coordinates, not a live reference.
        let eligible = self.overlay_targets(id);
        if !hold && !eligible.is_empty() {
            ui.menu_button("Apply motion to overlay…", |ui| {
                for (target, name) in eligible {
                    if ui.button(name).clicked() {
                        self.attach_motion(id, target, &data);
                        ui.close();
                    }
                }
            });
            ui.small(
                "Position an overlay above this clip first. Its starting placement is preserved.",
            );
        } else if hold {
            ui.small("Disable Hold to use this path on an overlay.");
        } else {
            ui.small("Place an unlocked picture clip above this one, within its time range.");
        }
        if ui.button("Clear measured path").clicked() {
            data.analyzed_frames.clear();
            self.store_motion(id, surface, data);
        }
    }

    fn store_motion(&mut self, id: ClipId, surface: bool, data: TrackData) {
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        let mut tracking_data: Vec<_> = clip
            .tracking_data
            .iter()
            .filter(|t| !is_source(t.tracker_type, surface))
            .cloned()
            .collect();
        if matches!(data.tracker_type, TrackerType::Point | TrackerType::Surface) {
            for other in &mut tracking_data {
                other.tracker_type = match other.tracker_type {
                    TrackerType::Point => TrackerType::MotionPoint,
                    TrackerType::Surface => TrackerType::MotionSurface,
                    kind => kind,
                };
            }
        }
        tracking_data.push(data);
        self.run(Command::SetTrackingData {
            clip: id,
            tracking_data,
        });
    }

    fn overlay_targets(&self, id: ClipId) -> Vec<(ClipId, String)> {
        let Some((track, source)) = self.project().clip(id) else {
            return vec![];
        };
        // A source's placement and stabilized geometry must be known to map measured pixels to
        // the timeline. Refuse transformed sources rather than silently tracking the wrong place.
        if !source.transform.is_identity()
            || !source.keyframes.is_empty()
            || source.stabilization.has_analysis()
            || source.tracking_data.iter().any(|t| {
                matches!(
                    t.tracker_type,
                    TrackerType::Point | TrackerType::Surface | TrackerType::MatchMove
                ) && !t.analyzed_frames.is_empty()
            })
        {
            return vec![];
        }
        self.project()
            .tracks
            .iter()
            .skip_while(|t| t.id != track.id)
            .skip(1)
            .filter(|t| t.kind == TrackKind::Video && !t.locked && t.picture)
            .flat_map(|t| {
                t.clips
                    .iter()
                    .filter(move |c| {
                        c.start >= source.start && c.end() <= source.end() && c.enabled
                    })
                    .filter(|c| {
                        self.project()
                            .media(c.media)
                            .is_some_and(|m| !matches!(m.source, MediaSource::EffectsClip))
                    })
                    .map(move |c| (c.id, format!("{} · {}", t.name, c.name)))
            })
            .collect()
    }

    fn attach_motion(&mut self, source: ClipId, target: ClipId, data: &TrackData) {
        if !self
            .overlay_targets(source)
            .iter()
            .any(|(id, _)| *id == target)
        {
            return;
        }
        let Some((_, s)) = self.project().clip(source) else {
            return;
        };
        let Some((_, t)) = self.project().clip(target) else {
            return;
        };
        let Some(mut moved) = picasso_core::tracking::overlay_track(
            data,
            (t.start - s.start) as usize,
            t.duration as usize,
        ) else {
            self.fail("Overlay extends beyond the measured motion path");
            return;
        };
        moved.track_id = source.0;
        let mut tracking_data: Vec<_> = t
            .tracking_data
            .iter()
            .filter(|t| t.tracker_type != TrackerType::MatchMove)
            .cloned()
            .collect();
        tracking_data.push(moved);
        self.run(Command::SetTrackingData {
            clip: target,
            tracking_data,
        });
        self.info("Motion applied to overlay");
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Analysis {
    epoch: u64,
    revision: u64,
    id: ClipId,
    surface: bool,
    data: TrackData,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    rx: std::sync::mpsc::Receiver<Result<Vec<picasso_core::FrameTransform>, String>>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Analysis {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl StudioApp {
    fn start_motion_analysis(&mut self, ctx: &Context, id: ClipId, data: TrackData) {
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        if clip.duration < 2 || clip.duration > 18000 {
            self.fail("Tracking needs 2–18,000 clip frames. Trim the range first.");
            return;
        }
        let Some(MediaSource::Video { path }) = self.project().media(clip.media).map(|m| &m.source)
        else {
            return;
        };
        let path = path.clone();
        let times = crate::app::clip_frame_times_us(self.project(), clip);
        let size = (self.project().width, self.project().height);
        let surface = data.points.len() == 4;
        let points = data.points.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker = cancel.clone();
        self.match_move_rx = Some(Analysis {
            epoch: self.epoch,
            revision: self.session.revision(),
            id,
            surface,
            data,
            cancel,
            rx,
        });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = analyse(&path, &times, &points, size, &worker);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.info("Tracking clip…");
    }

    pub(crate) fn apply_match_move_result(&mut self) {
        let Some(a) = self.match_move_rx.as_ref() else {
            return;
        };
        let result = match a.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Tracking worker disconnected".into()),
        };
        let Some(a) = self.match_move_rx.take() else {
            return;
        };
        if a.epoch != self.epoch || a.revision != self.session.revision() {
            self.info("Tracking result discarded because the edit changed");
            return;
        }
        match result {
            Ok(frames) => {
                let n = frames.len();
                let mut data = a.data.clone();
                data.analyzed_frames = frames;
                self.store_motion(a.id, a.surface, data);
                self.info(format!("Tracked {n} frames"));
            }
            Err(e) => self.fail(e),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn analyse(
    path: &str,
    times: &[i64],
    points: &[TrackPoint],
    size: (u32, u32),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<picasso_core::FrameTransform>, String> {
    let mut decoder = picasso_decode::VideoDecoder::open(std::path::Path::new(path))
        .map_err(|e| e.to_string())?;
    let first = crate::app::decode_gray(&mut decoder, times[0]).ok_or("Cannot read first frame")?;
    measure(
        &first,
        times.len(),
        points,
        size,
        |i| crate::app::decode_gray(&mut decoder, times[i]),
        cancel,
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn measure(
    first: &picasso_track::GrayImage,
    count: usize,
    points: &[TrackPoint],
    size: (u32, u32),
    mut frame: impl FnMut(usize) -> Option<picasso_track::GrayImage>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<picasso_core::FrameTransform>, String> {
    use picasso_core::{FrameTransform, IDENTITY};
    use picasso_track::{Homography, PlanarTracker, PointTracker, Vec2};
    let (w, h) = (first.width() as f64, first.height() as f64);
    let convert = |p: &TrackPoint| Vec2::new(f64::from(p.x) * w, f64::from(p.y) * h);
    let mut point = PointTracker::new(picasso_track::TrackerSettings {
        pattern_size: points[0].template_width as usize,
        search_size: points[0].search_width as usize,
        ..Default::default()
    });
    let mut plane = PlanarTracker::new(Default::default());
    let start = convert(&points[0]);
    let planar = points.len() == 4;
    if !(if planar {
        plane.reset(first, &std::array::from_fn(|i| convert(&points[i])))
    } else {
        point.reset(first, start)
    }) {
        return Err("Not enough detail inside the tracking region".into());
    }
    // Match the source renderer's fit inside the project aspect ratio.
    let fit = (f64::from(size.0) / w).min(f64::from(size.1) / h);
    let unit = f64::from(size.0) / fit;
    let to_px = Homography {
        m: [unit, 0., w / 2., 0., unit, h / 2., 0., 0., 1.],
    };
    let to_norm = to_px.inverse().ok_or("Invalid picture size")?;
    let mut out = vec![FrameTransform {
        frame_number: 0,
        matrix: IDENTITY,
    }];
    for i in 1..count {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("Tracking cancelled".into());
        }
        let image = frame(i).ok_or_else(|| format!("Cannot decode clip frame {i}"))?;
        let motion = if planar {
            let r = plane.track(&image);
            if !r.ok {
                return Err(format!(
                    "Surface lost at frame {i}; adjust its region and retry"
                ));
            }
            r.motion
        } else {
            let r = point.track(&image);
            if !r.ok {
                return Err(format!(
                    "Point lost at frame {i}; choose a more detailed feature"
                ));
            }
            Homography {
                m: [
                    1.,
                    0.,
                    r.position.x - start.x,
                    0.,
                    1.,
                    r.position.y - start.y,
                    0.,
                    0.,
                    1.,
                ],
            }
        };
        out.push(FrameTransform {
            frame_number: i as i64,
            matrix: crate::app::homography_matrix(&to_norm.after(&motion).after(&to_px)),
        });
    }
    Ok(out)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use picasso_track::{GrayImage, Homography, Vec2};
    fn picture(motion: Homography) -> GrayImage {
        let (w, h) = (320, 240);
        let inv = motion.inverse().unwrap();
        let data = (0..h)
            .flat_map(|y| {
                (0..w).map(move |x| {
                    let p = inv.map(Vec2::new(x as f64, y as f64));
                    let (x, y) = (p.x, p.y);
                    (0.5 + 0.12 * (x * 0.37 + y * 0.21).sin()
                        + 0.12 * (x * 0.11 - y * 0.49).sin()
                        + 0.15 * (x * 0.23 + y * 0.31).cos()
                        + 0.1 * (x * 0.67 - y * 0.13).cos()) as f32
                })
            })
            .collect();
        GrayImage::new(w, h, data).unwrap()
    }
    #[test]
    fn real_point_and_surface_motion_measure_known_translation() {
        let a = picture(Homography::default());
        let next = Homography {
            m: [1., 0., 4., 0., 1., -3., 0., 0., 1.],
        };
        for surface in [false, true] {
            let path = measure(
                &a,
                2,
                &default_points(surface),
                (320, 240),
                |_| Some(picture(next)),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap();
            let m = path[1].matrix;
            assert!((m[0][2] - 4. / 320.).abs() < 0.005, "{surface}: {m:?}");
            assert!((m[1][2] + 3. / 320.).abs() < 0.005, "{surface}: {m:?}");
            let source = TrackData {
                tracker_type: if surface {
                    TrackerType::MotionSurface
                } else {
                    TrackerType::MotionPoint
                },
                points: default_points(surface),
                analyzed_frames: path,
                ..Default::default()
            };
            let overlay = picasso_core::tracking::overlay_track(&source, 0, 2).unwrap();
            let inverse = picasso_core::tracking::overlay_warp(&[overlay], 1).unwrap();
            assert!((inverse.matrix[0][2] + 4. / 320.).abs() < 0.006);
        }
    }

    #[test]
    fn attaching_to_upper_clip_keeps_existing_tracks_and_is_undoable() {
        use picasso_core::{Outcome, Project};
        let ctx = Context::default();
        let mut p = Project::new("Track motion");
        let Outcome::Media(video) = Command::AddMedia {
            name: "Source".into(),
            source: MediaSource::Video {
                path: "source.mov".into(),
            },
            length: Some(12),
            default_duration: 12,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let Outcome::Media(overlay) = Command::AddMedia {
            name: "Overlay".into(),
            source: MediaSource::Solid { rgb: [255, 0, 0] },
            length: None,
            default_duration: 4,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let v1 = p.tracks[0].id;
        let v2 = p.tracks[1].id;
        let Outcome::Clip(source) = Command::AddClip {
            track: v1,
            media: video,
            start: 0,
            duration: Some(12),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let Outcome::Clip(target) = Command::AddClip {
            track: v2,
            media: overlay,
            start: 2,
            duration: Some(4),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let mut app = StudioApp::new(&ctx);
        app.replace_session(p, None);
        let path = TrackData {
            tracker_type: TrackerType::MotionSurface,
            points: default_points(true),
            track_id: source.0,
            analyzed_frames: (0..12)
                .map(|i| picasso_core::FrameTransform {
                    frame_number: i,
                    matrix: [[1., 0., i as f32 * 0.01], [0., 1., 0.], [0., 0., 1.]],
                })
                .collect(),
        };
        let other = TrackData {
            tracker_type: TrackerType::Planar,
            track_id: 99,
            ..Default::default()
        };
        app.run(Command::SetTrackingData {
            clip: source,
            tracking_data: vec![other.clone()],
        });
        app.store_motion(source, true, path.clone());
        assert_eq!(
            app.project().clip(source).unwrap().1.tracking_data[0],
            other
        );
        assert!(app
            .overlay_targets(source)
            .iter()
            .any(|(id, _)| *id == target));
        app.attach_motion(source, target, &path);
        let target_path = &app.project().clip(target).unwrap().1.tracking_data[0];
        assert!((target_path.analyzed_frames[0].matrix[0][2]).abs() < 0.0001);
        assert!((target_path.analyzed_frames[3].matrix[0][2] - 0.03).abs() < 0.0001);
        assert!(app.session.undo());
        assert!(app
            .project()
            .clip(target)
            .unwrap()
            .1
            .tracking_data
            .is_empty());
        assert!(app.session.redo());
        let reload = Project::from_json(&app.project().to_json().unwrap()).unwrap();
        assert_eq!(
            reload.clip(target).unwrap().1.tracking_data,
            app.project().clip(target).unwrap().1.tracking_data
        );
        app.run(Command::Split {
            clip: target,
            at: 4,
        })
        .unwrap();
        let right = &app.project().tracks[1].clips[1];
        assert!((right.tracking_data[0].analyzed_frames[0].matrix[0][2] - 0.02).abs() < 0.0001);
    }

    #[test]
    fn editing_source_sequence_invalidates_its_analysis_but_not_copied_overlay() {
        use picasso_core::{Outcome, Project};
        let mut p = Project::new("Tracking");
        let Outcome::Media(media) = Command::AddMedia {
            name: "Source".into(),
            source: MediaSource::Video {
                path: "source.mov".into(),
            },
            length: Some(100),
            default_duration: 12,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let track = p.tracks[0].id;
        let Outcome::Clip(clip) = Command::AddClip {
            track,
            media,
            start: 0,
            duration: Some(12),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let tracks = vec![
            TrackData {
                tracker_type: TrackerType::MotionPoint,
                analyzed_frames: vec![Default::default()],
                ..Default::default()
            },
            TrackData {
                tracker_type: TrackerType::MatchMove,
                analyzed_frames: vec![Default::default()],
                ..Default::default()
            },
        ];
        for cmd in [
            Command::SlipClip { clip, source_in: 3 },
            Command::SetReverse {
                clip,
                reverse: true,
            },
            Command::SetFreeze {
                clip,
                frame: Some(5),
            },
            Command::SetClipSpeed { clip, speed: 2.0 },
        ] {
            let mut q = p.clone();
            Command::SetTrackingData {
                clip,
                tracking_data: tracks.clone(),
            }
            .apply(&mut q)
            .unwrap();
            cmd.apply(&mut q).unwrap();
            let c = q.clip(clip).unwrap().1;
            assert!(c.tracking_data[0].analyzed_frames.is_empty());
            assert_eq!(c.tracking_data[1], tracks[1]);
        }
    }

    #[test]
    fn cancelled_and_textureless_analysis_does_not_create_fake_paths() {
        let a = picture(Homography::default());
        let cancel = std::sync::atomic::AtomicBool::new(true);
        assert!(measure(
            &a,
            2,
            &default_points(false),
            (320, 240),
            |_| panic!("cancelled"),
            &cancel
        )
        .is_err());
        let flat = GrayImage::new(320, 240, vec![0.5; 320 * 240]).unwrap();
        assert!(measure(
            &flat,
            2,
            &default_points(true),
            (320, 240),
            |_| None,
            &cancel
        )
        .is_err());
    }
}
