#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]
use picasso_core::{
    ColorGrade, Command, DepthEffect, DepthMode, MediaId, MediaSource, Outcome, PowerWindow,
    Project, RasterSequence, Session,
};
use picasso_render::{Decoded, FrameSource, MediaCache, VideoFrame, export_sequence, render_frame};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

#[derive(Debug)]
struct Moving(Vec<Arc<Decoded>>);
impl FrameSource for Moving {
    fn video_frame(&self, _: MediaId, _: &str, time_us: i64, _: u32, _: bool) -> VideoFrame {
        self.0
            .get((time_us as f64 * 24. / 1_000_000.).round().max(0.) as usize)
            .cloned()
            .map_or(VideoFrame::Offline, VideoFrame::Ready)
    }
}
fn check_grade(pictures: [image::RgbaImage; 2], grade: ColorGrade) {
    let (w, h) = pictures[0].dimensions();
    let cache = MediaCache::with_video_source(Arc::new(Moving(
        [&pictures[0], &pictures[1], &pictures[1]]
            .into_iter()
            .map(|p| {
                Arc::new(Decoded {
                    width: w,
                    height: h,
                    rgba: p.as_raw().clone(),
                })
            })
            .collect(),
    )));
    let mut p = Project::new("Actual temporal AI");
    p.width = w;
    p.height = h;
    let track = p.tracks[0].id;
    let mut s = Session::new(p);
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Independent source frames".into(),
            source: MediaSource::Video {
                path: "synthetic.mov".into(),
            },
            length: None,
            default_duration: 3,
        })
        .unwrap()
    else {
        panic!()
    };
    let Outcome::Clip(clip) = s
        .dispatch(Command::AddClip {
            track,
            media,
            start: 0,
            duration: Some(3),
            with_sound: false,
        })
        .unwrap()
    else {
        panic!()
    };
    let raw: Vec<_> = (0..3)
        .map(|i| render_frame(s.project(), &cache, i, w, h).unwrap().rgba)
        .collect();
    s.dispatch_all(vec![
        Command::AddSerialNode { clip, after: 0 },
        Command::SetGrade {
            clip,
            node: 1,
            grade,
        },
    ])
    .unwrap();
    let saved = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    let frames: Vec<_> = (0..3)
        .map(|i| render_frame(&saved, &cache, i, w, h).unwrap().rgba)
        .collect();
    assert_ne!(frames[0], raw[0]);
    assert_ne!(frames[1], raw[1]);
    assert_eq!(frames[2], raw[2]);
    let mut png = Vec::new();
    export_sequence(
        &saved,
        &cache,
        0,
        3,
        (w, h),
        |_, b| {
            png.push(b);
            Ok(())
        },
        |_, _| true,
    )
    .unwrap();
    for (i, p) in png.iter().enumerate() {
        assert_eq!(Decoded::from_bytes(p).unwrap().rgba, frames[i]);
    }
    s.dispatch(Command::Split { clip, at: 1 }).unwrap();
    assert_eq!(
        render_frame(s.project(), &cache, 1, w, h).unwrap().rgba,
        frames[1]
    );
    assert!(s.undo());
    assert!(s.undo());
    assert_eq!(
        render_frame(s.project(), &cache, 0, w, h).unwrap().rgba,
        raw[0]
    );
    assert!(s.redo());
    assert_eq!(
        render_frame(s.project(), &cache, 1, w, h).unwrap().rgba,
        frames[1]
    );
}
#[test]
#[ignore = "requires explicit verified local Depth Anything V2 runtime/model and synthetic scene"]
fn actual_depth_video_relight_range() {
    let py = std::env::var("PICASSO_DEPTH_TEST_PYTHON").unwrap();
    let model = std::env::var("PICASSO_DEPTH_TEST_MODEL").unwrap();
    let pic = image::open(std::env::var("PICASSO_DEPTH_TEST_IMAGE").unwrap())
        .unwrap()
        .to_rgba8();
    let flipped = image::imageops::flip_horizontal(&pic);
    let pictures = [pic, flipped];
    let maps: Vec<_> = pictures
        .iter()
        .map(|p| {
            picasso_segment::run_depth(
                Path::new(&py),
                Path::new(&model),
                p.as_raw(),
                p.width(),
                p.height(),
                Duration::from_secs(120),
                &AtomicBool::new(false),
            )
            .unwrap()
        })
        .collect();
    assert_ne!(maps[0], maps[1]);
    let mut effect = DepthEffect::new_sequence(0, maps).unwrap();
    let mut a = effect.clone();
    assert!(a.select_frame(0));
    let mut b = effect.clone();
    assert!(b.select_frame(1));
    assert!(a.sample(0.78, 0.78) > b.sample(0.78, 0.78));
    assert!(a.sample(0.22, 0.78) < b.sample(0.22, 0.78));
    effect.mode = DepthMode::Relight;
    effect.amount = 100.;
    check_grade(
        pictures,
        ColorGrade {
            depth: Some(effect),
            ..Default::default()
        },
    );
}
#[test]
#[ignore = "requires verified local MediaPipe runtime/model and authorized public-domain portrait"]
fn actual_face_video_retouch_range() {
    let runtime = std::env::var("PICASSO_FACE_TEST_RUNTIME").unwrap();
    let model = std::env::var("PICASSO_FACE_TEST_MODEL").unwrap();
    let pic = image::open(std::env::var("PICASSO_FACE_TEST_PORTRAIT").unwrap())
        .unwrap()
        .to_rgba8();
    let flipped = image::imageops::flip_horizontal(&pic);
    let pictures = [pic, flipped];
    let masks: Vec<_> = pictures
        .iter()
        .map(|p| {
            picasso_segment::run_face_matte(
                Path::new(env!("CARGO_BIN_EXE_picasso-suite")),
                Path::new(&runtime),
                Path::new(&model),
                p.as_raw(),
                p.width(),
                p.height(),
                Duration::from_secs(90),
                &AtomicBool::new(false),
            )
            .unwrap()
        })
        .collect();
    assert_ne!(masks[0], masks[1]);
    let mut window = PowerWindow::from_subject_matte(masks[0].clone()).unwrap();
    window.raster_reference_frame = Some(0);
    window.raster_sequence = Some(RasterSequence::new(0, masks).unwrap());
    check_grade(
        pictures,
        ColorGrade {
            midtone_detail: -35.,
            windows: vec![window],
            ..Default::default()
        },
    );
}
