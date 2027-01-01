//! Geometric propagation of a saved subject matte from its selected reference frame.
//! The existing point/planar trackers analyse the reference region in actual source footage.
//! No model inference, identity recognition, segmentation updates or guessed motion on loss.

use crate::app::StudioApp;
use egui::Context;
use picasso_color::{PowerWindow, RasterMotion, RasterTrackingMode, WindowShape};
use picasso_core::{ClipId, Command};

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Pending {
    epoch: u64,
    revision: u64,
    clip: ClipId,
    node: usize,
    index: usize,
    reference: u64,
    cancel: Arc<AtomicBool>,
    rx: std::sync::mpsc::Receiver<Result<RasterMotion, String>>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl StudioApp {
    pub(crate) fn raster_tracking(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.raster_track_rx.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    pub(crate) fn cancel_raster_tracking(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.raster_track_rx = None;
            self.info("Matte motion tracking cancelled");
        }
    }

    pub(crate) fn clear_raster_tracking(&mut self, id: ClipId, node: usize, index: usize) {
        let Some(mut grade) = self
            .project()
            .clip(id)
            .and_then(|(_, c)| c.node(node))
            .cloned()
        else {
            return;
        };
        let Some(window) = grade
            .windows
            .get_mut(index)
            .filter(|w| w.shape == WindowShape::Raster)
        else {
            return;
        };
        window.raster_motion = None;
        window.raster_frame = Default::default();
        self.run(Command::SetGrade {
            clip: id,
            node,
            grade,
        });
    }

    pub(crate) fn start_raster_tracking(
        &mut self,
        ctx: &Context,
        id: ClipId,
        node: usize,
        index: usize,
    ) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (ctx, id, node, index);
            self.fail("Matte motion tracking needs the desktop app");
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use picasso_core::MediaSource;
            if self.raster_tracking() {
                return;
            }
            let Some((track, clip)) = self.project().clip(id) else {
                return;
            };
            if track.kind != picasso_core::TrackKind::Video
                || clip.freeze
                || (clip.speed - 1.).abs() > 1e-6
            {
                self.fail("Track a normal-speed video clip (reverse is supported); retiming invalidates the matte path");
                return;
            }
            if clip.duration < 2 || clip.duration > picasso_color::MAX_RASTER_MOTION_FRAMES as u64 {
                self.fail("Trim the clip to 2–3600 frames for matte motion tracking");
                return;
            }
            let Some(window) = clip
                .node(node)
                .and_then(|g| g.windows.get(index))
                .filter(|w| w.shape == WindowShape::Raster)
                .cloned()
            else {
                return;
            };
            if window.raster_sequence.is_some() {
                self.fail("Clear the AI matte range before applying geometric tracking");
                return;
            }
            if window.raster_bounds().is_none() {
                self.fail("The reference matte has no foreground region to track");
                return;
            }
            let Some(MediaSource::Video { path }) =
                self.project().media(clip.media).map(|m| &m.source)
            else {
                self.fail("Matte motion tracking requires a video file");
                return;
            };
            let reference = match window.raster_reference_frame {
                Some(at) if at < clip.duration => at,
                Some(_) => {
                    self.fail("The reference frame is outside this clip. Generate or import a new reference matte.");
                    return;
                }
                None if clip.contains(self.playhead) => self.playhead - clip.start,
                None => {
                    self.fail("Choose the assumed reference frame inside this clip first");
                    return;
                }
            };
            let path = path.clone();
            let times = crate::app::clip_frame_times_us(self.project(), clip);
            let size = (self.project().width, self.project().height);
            let (tx, rx) = std::sync::mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let stopped = cancel.clone();
            let ctx = ctx.clone();
            let spawn = std::thread::Builder::new()
                .name("Picasso raster motion".into())
                .spawn(move || {
                    let result =
                        analyse(&path, &times, reference as usize, &window, size, &stopped);
                    let _ = tx.send(result);
                    ctx.request_repaint();
                });
            if let Err(e) = spawn {
                self.fail(e);
                return;
            }
            self.raster_track_rx = Some(Pending {
                epoch: self.epoch,
                revision: self.session.revision(),
                clip: id,
                node,
                index,
                reference,
                cancel,
                rx,
            });
            self.info("Tracking geometric motion from the reference matte…");
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_raster_tracking(&mut self) {
        let Some(pending) = self.raster_track_rx.as_ref() else {
            return;
        };
        let result = match pending.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Matte tracking worker disconnected".into()),
        };
        let Some(pending) = self.raster_track_rx.take() else {
            return;
        };
        if pending.epoch != self.epoch || pending.revision != self.session.revision() {
            self.info("Matte motion result discarded because the edit changed");
            return;
        }
        let motion = match result {
            Ok(m) => m,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let Some(mut grade) = self
            .project()
            .clip(pending.clip)
            .and_then(|(_, c)| c.node(pending.node))
            .cloned()
        else {
            return;
        };
        let Some(window) = grade
            .windows
            .get_mut(pending.index)
            .filter(|w| w.shape == WindowShape::Raster)
        else {
            return;
        };
        let frames = motion.matrices.len();
        let mode = motion.mode.label();
        window.raster_reference_frame = Some(pending.reference);
        window.raster_motion = Some(motion);
        window.raster_frame = Default::default();
        self.run(Command::SetGrade {
            clip: pending.clip,
            node: pending.node,
            grade,
        });
        self.info(format!("Matte motion tracked: {frames} frames ({mode})"));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn analyse(
    path: &str,
    times: &[i64],
    anchor: usize,
    window: &PowerWindow,
    size: (u32, u32),
    cancel: &AtomicBool,
) -> Result<RasterMotion, String> {
    let mut decoder = picasso_decode::VideoDecoder::open(std::path::Path::new(path))
        .map_err(|e| e.to_string())?;
    let mut get = |i: usize| {
        let mut frame = crate::app::decode_gray(&mut decoder, times[i])?;
        // Bound tracker workload for large footage, while preserving aspect and coordinates.
        while frame.width().max(frame.height()) > 960 {
            frame = frame.halved();
        }
        Some(frame)
    };
    let reference = get(anchor).ok_or("Cannot decode the matte reference frame")?;
    measure(
        &reference,
        times.len(),
        anchor,
        window,
        size,
        &mut get,
        cancel,
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn measure(
    reference: &picasso_track::GrayImage,
    count: usize,
    anchor: usize,
    window: &PowerWindow,
    size: (u32, u32),
    mut get: impl FnMut(usize) -> Option<picasso_track::GrayImage>,
    cancel: &AtomicBool,
) -> Result<RasterMotion, String> {
    use picasso_color::{RasterFrame, RASTER_IDENTITY};
    use picasso_track::{
        GrayImage, Homography, PlanarSettings, PlanarTracker, PointTracker, TrackerSettings, Vec2,
    };
    if count < 2
        || count > picasso_color::MAX_RASTER_MOTION_FRAMES
        || anchor >= count
        || size.0 == 0
        || size.1 == 0
    {
        return Err("Invalid matte tracking range".into());
    }
    let (w, h) = (reference.width() as f64, reference.height() as f64);
    if w < 32. || h < 32. {
        return Err("Source picture is too small to track".into());
    }
    let (pw, ph) = (f64::from(size.0), f64::from(size.1));
    let fit = (pw / w).min(ph / h);
    // Matches the letterbox fit used before node grading. Map project UV into decoded pixels.
    let to_px = Homography {
        m: [
            pw / fit,
            0.,
            (w - pw / fit) * 0.5,
            0.,
            ph / fit,
            (h - ph / fit) * 0.5,
            0.,
            0.,
            1.,
        ],
    };
    let to_uv = to_px.inverse().ok_or("Invalid picture fit")?;
    let (lo, hi) = window
        .raster_bounds()
        .ok_or("The matte has no foreground area")?;
    let lo = to_px.map(Vec2::new(f64::from(lo[0]), f64::from(lo[1])));
    let hi = to_px.map(Vec2::new(f64::from(hi[0]), f64::from(hi[1])));
    // Keep patch centres inside the recorded image, not the letterbox border.
    let left = (lo.x + (hi.x - lo.x) * 0.06).clamp(12., w - 13.);
    let right = (hi.x - (hi.x - lo.x) * 0.06).clamp(12., w - 13.);
    let top = (lo.y + (hi.y - lo.y) * 0.06).clamp(12., h - 13.);
    let bottom = (hi.y - (hi.y - lo.y) * 0.06).clamp(12., h - 13.);
    if right - left < 3. || bottom - top < 3. {
        return Err("The reference matte region is too small or outside the video".into());
    }
    let quad = [
        Vec2::new(left, top),
        Vec2::new(right, top),
        Vec2::new(right, bottom),
        Vec2::new(left, bottom),
    ];

    #[derive(Clone)]
    enum Tracker {
        Plane(PlanarTracker),
        Point(PointTracker, Vec2),
    }
    impl Tracker {
        fn step(&mut self, frame: &GrayImage) -> Option<Homography> {
            match self {
                Self::Plane(tracker) => {
                    let r = tracker.track(frame);
                    r.ok.then_some(r.motion)
                }
                Self::Point(tracker, start) => {
                    let r = tracker.track(frame);
                    r.ok.then_some(Homography {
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
                    })
                }
            }
        }
    }
    let mut planar = PlanarTracker::new(PlanarSettings {
        min_correlation: 0.72,
        min_inlier_fraction: 0.5,
        ..Default::default()
    });
    let (initial, mode) =
        if right - left >= 25. && bottom - top >= 25. && planar.reset(reference, &quad) {
            (Tracker::Plane(planar), RasterTrackingMode::Planar)
        } else {
            // A sufficiently detailed point inside the original foreground is a useful, honest
            // fallback for translation. Do not select an arbitrary pixel outside the saved matte.
            let mut raw = window.clone();
            raw.invert = false;
            raw.raster_frame = RasterFrame::Static;
            let mut candidates = Vec::new();
            for iy in 0..5 {
                for ix in 0..5 {
                    let x = (left + (right - left) * (ix as f64 + 0.5) / 5.).clamp(16., w - 17.);
                    let y = (top + (bottom - top) * (iy as f64 + 0.5) / 5.).clamp(16., h - 17.);
                    let uv = to_uv.map(Vec2::new(x, y));
                    if raw.value(uv.x as f32, uv.y as f32, 1., 1.) < 0.5 {
                        continue;
                    }
                    let mut sum = 0.0;
                    let mut square = 0.0;
                    let mut n = 0.;
                    for j in -5..=5 {
                        for i in -5..=5 {
                            let v = f64::from(reference.sample(x + f64::from(i), y + f64::from(j)));
                            sum += v;
                            square += v * v;
                            n += 1.;
                        }
                    }
                    candidates.push((square / n - (sum / n).powi(2), Vec2::new(x, y)));
                }
            }
            candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut found = None;
            for (_, position) in candidates {
                let mut point = PointTracker::new(TrackerSettings {
                    min_correlation: 0.75,
                    ..Default::default()
                });
                if point.reset(reference, position) {
                    found = Some(Tracker::Point(point, position));
                    break;
                }
            }
            (
                found.ok_or("Not enough textured foreground to measure a matte path")?,
                RasterTrackingMode::Point,
            )
        };

    let mut matrices = vec![RASTER_IDENTITY; count];
    let mut path = |indices: Vec<usize>| -> Result<(), String> {
        let mut tracker = initial.clone();
        for i in indices {
            if cancel.load(Ordering::Relaxed) {
                return Err("Matte motion tracking cancelled".into());
            }
            let frame = get(i).ok_or_else(|| format!("Cannot decode clip frame {i}"))?;
            if frame.width() != reference.width() || frame.height() != reference.height() {
                return Err("Video dimensions changed while tracking".into());
            }
            let forward = tracker.step(&frame).ok_or_else(|| {
                format!("Reference region lost at clip frame {i}; no guessed path was saved")
            })?;
            let inverse = forward.inverse().ok_or("Singular tracking transform")?;
            matrices[i] = crate::app::homography_matrix(&to_uv.after(&inverse).after(&to_px));
        }
        Ok(())
    };
    path((anchor + 1..count).collect())?;
    path((0..anchor).rev().collect())?;
    RasterMotion::new(mode, matrices)
        .ok_or_else(|| "Measured path exceeded safe geometric bounds; no path was saved".into())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use picasso_core::{MediaId, MediaSource, Outcome, Project, Session};
    use picasso_render::{render_frame, Decoded, FrameSource, MediaCache, VideoFrame};
    use picasso_track::{GrayImage, Homography, Vec2};
    const W: usize = 320;
    const H: usize = 240;
    const ANCHOR: usize = 8;
    const COUNT: usize = 17;
    fn picture(motion: Homography) -> GrayImage {
        let inv = motion.inverse().unwrap();
        let data = (0..H)
            .flat_map(|y| {
                (0..W).map(move |x| {
                    let p = inv.map(Vec2::new(x as f64, y as f64));
                    let (x, y) = (p.x, p.y);
                    (0.44
                        + 0.07 * (x * 0.37 + y * 0.21).sin()
                        + 0.1 * (x * 0.11 - y * 0.49).sin()
                        + 0.12 * (x * 0.23 + y * 0.31).cos()
                        + 0.08 * (x * 0.67 - y * 0.13).cos()) as f32
                })
            })
            .collect();
        GrayImage::new(W, H, data).unwrap()
    }
    fn translation(i: usize) -> Homography {
        let k = i as f64 - ANCHOR as f64;
        Homography {
            m: [1., 0., 4. * k, 0., 1., k, 0., 0., 1.],
        }
    }
    fn matte() -> PowerWindow {
        let mut raster = vec![0; 320 * 320];
        for y in 122..198 {
            for x in 135..185 {
                raster[y * 320 + x] = 255;
            }
        }
        let mut w = PowerWindow::from_subject_matte(raster).unwrap();
        w.raster_reference_frame = Some(ANCHOR as u64);
        w
    }
    #[derive(Debug)]
    struct SyntheticVideo(Vec<Arc<Decoded>>);
    impl FrameSource for SyntheticVideo {
        fn video_frame(&self, _: MediaId, _: &str, time_us: i64, _: u32, _: bool) -> VideoFrame {
            let frame = (time_us as f64 * 24. / 1_000_000.).round().max(0.) as usize;
            self.0
                .get(frame)
                .cloned()
                .map_or(VideoFrame::Offline, VideoFrame::Ready)
        }
    }
    fn video() -> MediaCache {
        let frames = (0..COUNT)
            .map(|i| {
                let gray = picture(translation(i));
                let rgba = (0..H)
                    .flat_map(|y| {
                        (0..W).flat_map({
                            let gray = &gray;
                            move |x| {
                                let v = (gray.at(x, y).clamp(0., 1.) * 255.).round() as u8;
                                [v, v, v, 255]
                            }
                        })
                    })
                    .collect();
                Arc::new(Decoded {
                    width: W as u32,
                    height: H as u32,
                    rgba,
                })
            })
            .collect();
        MediaCache::with_video_source(Arc::new(SyntheticVideo(frames)))
    }

    #[test]
    fn measured_matte_follows_synthetic_video_both_directions_and_survives_reload() {
        let mut window = matte();
        let ref_image = picture(translation(ANCHOR));
        let motion = measure(
            &ref_image,
            COUNT,
            ANCHOR,
            &window,
            (W as u32, H as u32),
            |i| Some(picture(translation(i))),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(motion.matrices.len(), COUNT);
        for i in [0, ANCHOR, COUNT - 1] {
            let k = i as f32 - ANCHOR as f32;
            let (u, v) = picasso_color::RasterFrame::Matrix(motion.matrices[i])
                .uv(0.5 + 4. * k / W as f32, 0.5 + k / H as f32)
                .unwrap();
            assert!(
                (u - 0.5).abs() < 0.012 && (v - 0.5).abs() < 0.012,
                "{i}: {u} {v}"
            );
        }
        let mut p = Project::new("Tracked matte");
        p.width = W as u32;
        p.height = H as u32;
        let mut s = Session::new(p);
        let Outcome::Media(media) = s
            .dispatch(Command::AddMedia {
                name: "Moving texture".into(),
                source: MediaSource::Video {
                    path: "synthetic.mov".into(),
                },
                length: Some(COUNT as u64),
                default_duration: COUNT as u64,
            })
            .unwrap()
        else {
            panic!()
        };
        let track = s.project().tracks[0].id;
        let Outcome::Clip(clip) = s
            .dispatch(Command::AddClip {
                track,
                media,
                start: 0,
                duration: None,
                with_sound: false,
            })
            .unwrap()
        else {
            panic!()
        };
        let cache = video();
        let raw = s.project().clone();
        window.raster_motion = Some(motion);
        s.dispatch(Command::SetGrade {
            clip,
            node: 0,
            grade: picasso_color::ColorGrade {
                gain: [1.7; 3],
                windows: vec![window],
                ..Default::default()
            },
        })
        .unwrap();
        let saved = Project::from_json(&s.project().to_json().unwrap()).unwrap();
        for i in [0, COUNT - 1] {
            let k = i as isize - ANCHOR as isize;
            let x = (W as isize / 2 + 4 * k) as usize;
            let y = (H as isize / 2 + k) as usize;
            let before = render_frame(&raw, &cache, i as u64, W as u32, H as u32).unwrap();
            let after = render_frame(&saved, &cache, i as u64, W as u32, H as u32).unwrap();
            let moving = (y * W + x) * 4;
            let old = (H / 2 * W + W / 2) * 4;
            assert!(
                after.rgba[moving] > before.rgba[moving] + 15,
                "mask must move with feature"
            );
            assert_eq!(
                after.rgba[old], before.rgba[old],
                "old reference center must not remain keyed"
            );
        }
        let expected = render_frame(&saved, &cache, 16, W as u32, H as u32)
            .unwrap()
            .rgba;
        let mut png = Vec::new();
        assert_eq!(
            picasso_render::export_sequence(
                &saved,
                &cache,
                16,
                17,
                (W as u32, H as u32),
                |_, bytes| {
                    png = bytes;
                    Ok(())
                },
                |_, _| true
            )
            .unwrap(),
            1
        );
        assert_eq!(Decoded::from_bytes(&png).unwrap().rgba, expected);

        let Outcome::Split(_, right) = s.dispatch(Command::Split { clip, at: 9 }).unwrap() else {
            panic!()
        };
        assert_eq!(
            render_frame(s.project(), &cache, 16, W as u32, H as u32)
                .unwrap()
                .rgba,
            expected
        );
        assert!(s.project().clip(right).unwrap().1.grade.windows[0]
            .raster_reference_frame
            .is_none());
        assert!(s.undo());
        assert_eq!(
            render_frame(s.project(), &cache, 16, W as u32, H as u32)
                .unwrap()
                .rgba,
            expected
        );
        s.dispatch(Command::SetClipSpeed { clip, speed: 0.5 })
            .unwrap();
        let w = &s.project().clip(clip).unwrap().1.grade.windows[0];
        assert!(w.raster_motion.is_none() && w.raster_reference_frame.is_none());
        assert!(s.undo());
        assert!(s.project().clip(clip).unwrap().1.grade.windows[0]
            .raster_motion
            .is_some());
        // Relinking or replacing the clip's actual file must not carry a previous subject's motion.
        s.dispatch(Command::RelinkMedia {
            media,
            path: "synthetic-relinked.mov".into(),
        })
        .unwrap();
        assert!(s.project().clip(clip).unwrap().1.grade.windows[0]
            .raster_motion
            .is_none());
        assert!(s.undo());
        let Outcome::Media(replacement) = s
            .dispatch(Command::AddMedia {
                name: "Different footage".into(),
                source: MediaSource::Video {
                    path: "another.mov".into(),
                },
                length: Some(COUNT as u64),
                default_duration: COUNT as u64,
            })
            .unwrap()
        else {
            panic!()
        };
        s.dispatch(Command::ReplaceClip {
            clip,
            media: replacement,
        })
        .unwrap();
        assert!(s.project().clip(clip).unwrap().1.grade.windows[0]
            .raster_motion
            .is_none());
        assert!(s.undo());
        assert!(s.project().clip(clip).unwrap().1.grade.windows[0]
            .raster_motion
            .is_some());
    }

    #[test]
    fn planar_matte_tracks_rotation_scale_and_project_fit() {
        // The reference is in a 640×240 project, so decoded 320×240 footage is pillarboxed.
        let mut raster = vec![0; 320 * 320];
        for y in 80..240 {
            for x in 108..212 {
                raster[y * 320 + x] = 255;
            }
        }
        let window = PowerWindow::from_subject_matte(raster).unwrap();
        let warp = |i: usize| {
            let k = i as f64 - 1.;
            let angle = (k * 3.).to_radians();
            let scale = 1. + k * 0.035;
            let (sin, cos) = angle.sin_cos();
            let (a, b) = (scale * cos, scale * sin);
            Homography {
                m: [
                    a,
                    -b,
                    160. - a * 160. + b * 120. + k * 4.,
                    b,
                    a,
                    120. - b * 160. - a * 120. + k * 2.,
                    0.,
                    0.,
                    1.,
                ],
            }
        };
        let reference = picture(warp(1));
        let result = measure(
            &reference,
            3,
            1,
            &window,
            (640, 240),
            |i| Some(picture(warp(i))),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            result.mode,
            RasterTrackingMode::Planar,
            "textured region should support plane tracking"
        );
        for i in [0, 2] {
            // Independent landmark check. Project UV accounts for the 160px side bars.
            for p in [
                Vec2::new(105., 88.),
                Vec2::new(217., 151.),
                Vec2::new(160., 120.),
            ] {
                let moved = warp(i).map(p);
                let (u, v) = picasso_color::RasterFrame::Matrix(result.matrices[i])
                    .uv(((moved.x + 160.) / 640.) as f32, (moved.y / 240.) as f32)
                    .unwrap();
                assert!(
                    (u as f64 * 640. - 160. - p.x).abs() < 3.0
                        && (v as f64 * 240. - p.y).abs() < 3.0,
                    "frame {i}, {p:?}, inverse returned {u} {v}"
                );
            }
        }
    }

    #[test]
    fn lost_feature_and_cancel_do_not_invent_matte_motion() {
        let w = matte();
        let reference = picture(Homography::default());
        let flat = GrayImage::new(W, H, vec![0.4; W * H]).unwrap();
        assert!(measure(
            &reference,
            3,
            1,
            &w,
            (W as u32, H as u32),
            |_| Some(flat.clone()),
            &AtomicBool::new(false)
        )
        .is_err());
        assert!(measure(
            &reference,
            3,
            1,
            &w,
            (W as u32, H as u32),
            |_| panic!("cancelled"),
            &AtomicBool::new(true)
        )
        .is_err());
    }
}
