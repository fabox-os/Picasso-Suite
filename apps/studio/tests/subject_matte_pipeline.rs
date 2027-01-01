#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]
use picasso_segment::{MATTE_BYTES, MATTE_SIDE};
use std::{
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[test]
#[ignore = "explicit verified U²-NetP ONNX weight required (PICASSO_SEGMENT_TEST_MODEL); not redistributed"]
fn actual_studio_foreground_worker_infers_a_real_matte() {
    let model = std::env::var("PICASSO_SEGMENT_TEST_MODEL").expect("explicit model path");
    let picture: Vec<u8> = (0..MATTE_BYTES)
        .flat_map(|i| {
            let x = (i % MATTE_SIDE) as f32 - 160.0;
            let y = (i / MATTE_SIDE) as f32 - 155.0;
            let ellipse = x * x / 65.0f32.powi(2) + y * y / 100.0f32.powi(2);
            if ellipse < 1.0 {
                let light = (195.0 + 38.0 * (-x / 65.0)).clamp(0.0, 255.0) as u8;
                [light, 62, 38, 255]
            } else {
                let b = 24 + ((i % MATTE_SIDE) / 22 % 2 * 4) as u8;
                [b, b + 6, b + 10, 255]
            }
        })
        .collect();
    let start = Instant::now();
    let matte = picasso_segment::run(
        Path::new(env!("CARGO_BIN_EXE_picasso-suite")),
        Path::new(&model),
        &picture,
        MATTE_SIDE as u32,
        MATTE_SIDE as u32,
        Duration::from_secs(120),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(matte.len(), MATTE_BYTES);
    let center = (120..200)
        .flat_map(|y| (130..190).map(move |x| y * MATTE_SIDE + x))
        .map(|i| matte[i] as u64)
        .sum::<u64>()
        / (80 * 60);
    let outer = (0..40)
        .flat_map(|y| (0..40).map(move |x| y * MATTE_SIDE + x))
        .map(|i| matte[i] as u64)
        .sum::<u64>()
        / 1600;
    assert!(center > outer + 40, "subject {center}, border {outer}");
    // Opt-in evidence from this exact successful worker run, never from a mocked matte.
    if let Some(dir) = std::env::var_os("PICASSO_SEGMENT_EVIDENCE_DIR") {
        let dir = Path::new(&dir);
        image::save_buffer(
            dir.join("synthetic_input.png"),
            &picture,
            MATTE_SIDE as u32,
            MATTE_SIDE as u32,
            image::ColorType::Rgba8,
        )
        .unwrap();
        image::save_buffer(
            dir.join("actual_subject_matte.png"),
            &matte,
            MATTE_SIDE as u32,
            MATTE_SIDE as u32,
            image::ColorType::L8,
        )
        .unwrap();
    }

    println!(
        "Actual Studio worker real foreground: subject {center}, border {outer}, {:?}",
        start.elapsed()
    );
}

#[test]
#[ignore = "explicit verified U²-NetP ONNX weight required (PICASSO_SEGMENT_TEST_MODEL); not redistributed"]
fn actual_studio_range_inference_moves_real_cutout_in_preview_and_export() {
    use picasso_core::{
        ColorGrade, Command, MediaId, MediaSource, Outcome, PowerWindow, Project, RasterSequence,
        Session,
    };
    use picasso_render::{
        export_sequence, render_frame, Decoded, FrameSource, MediaCache, VideoFrame,
    };
    use std::sync::Arc;
    let model = std::env::var("PICASSO_SEGMENT_TEST_MODEL").expect("explicit model path");
    let picture = |center: f32| -> Vec<u8> {
        (0..MATTE_BYTES)
            .flat_map(|i| {
                let x = (i % MATTE_SIDE) as f32 - center;
                let y = (i / MATTE_SIDE) as f32 - 155.;
                let ellipse = x * x / 49.0f32.powi(2) + y * y / 90.0f32.powi(2);
                if ellipse < 1. {
                    [(195. + 38. * (-x / 49.)).clamp(0., 255.) as u8, 62, 38, 255]
                } else {
                    let b = 24 + ((i % MATTE_SIDE) / 22 % 2 * 4) as u8;
                    [b, b + 6, b + 10, 255]
                }
            })
            .collect()
    };
    let pictures = [picture(114.), picture(206.)];
    let mut progress = Vec::new();
    let start = Instant::now();
    let mattes = picasso_segment::run_sequence(
        Path::new(env!("CARGO_BIN_EXE_picasso-suite")),
        Path::new(&model),
        2,
        |i| Ok((pictures[i].clone(), 320, 320)),
        |done, total| progress.push((done, total)),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(progress, vec![(1, 2), (2, 2)]);
    assert_ne!(
        mattes[0], mattes[1],
        "independent actual model predictions must change with the picture"
    );
    let at = |m: &[u8], x: usize, y: usize| m[y * MATTE_SIDE + x];
    assert!(u16::from(at(&mattes[0], 114, 155)) > u16::from(at(&mattes[0], 206, 155)) + 70);
    assert!(u16::from(at(&mattes[1], 206, 155)) > u16::from(at(&mattes[1], 114, 155)) + 70);
    #[derive(Debug)]
    struct MovingPictures(Vec<Arc<Decoded>>);
    impl FrameSource for MovingPictures {
        fn video_frame(&self, _: MediaId, _: &str, time_us: i64, _: u32, _: bool) -> VideoFrame {
            let i = (time_us as f64 * 24. / 1_000_000.).round().max(0.) as usize;
            self.0
                .get(i)
                .cloned()
                .map_or(VideoFrame::Offline, VideoFrame::Ready)
        }
    }
    let raw = vec![
        pictures[0].clone(),
        pictures[1].clone(),
        pictures[1].clone(),
    ];
    let cache = MediaCache::with_video_source(Arc::new(MovingPictures(
        raw.into_iter()
            .map(|rgba| {
                Arc::new(Decoded {
                    width: 320,
                    height: 320,
                    rgba,
                })
            })
            .collect(),
    )));
    let mut p = Project::new("Semantic foreground range");
    p.width = 320;
    p.height = 320;
    let mut s = Session::new(p);
    let add = |s: &mut Session, track: usize, source: MediaSource| {
        let Outcome::Media(media) = s
            .dispatch(Command::AddMedia {
                name: "Fixture".into(),
                source,
                length: None,
                default_duration: 3,
            })
            .unwrap()
        else {
            panic!()
        };
        let track = s.project().tracks[track].id;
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
        clip
    };
    add(&mut s, 0, MediaSource::Solid { rgb: [20, 80, 200] });
    let clip = add(
        &mut s,
        1,
        MediaSource::Video {
            path: "synthetic.mov".into(),
        },
    );
    let mut window = PowerWindow::from_subject_matte(mattes[0].clone()).unwrap();
    window.raster_reference_frame = Some(0);
    window.raster_sequence = Some(RasterSequence::new(0, mattes).unwrap());
    s.dispatch(Command::SetGrade {
        clip,
        node: 0,
        grade: ColorGrade {
            windows: vec![window],
            matte_alpha: true,
            ..Default::default()
        },
    })
    .unwrap();
    let saved = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    let a = render_frame(&saved, &cache, 0, 320, 320).unwrap();
    let b = render_frame(&saved, &cache, 1, 320, 320).unwrap();
    let pixel = |rgba: &[u8], x: usize| {
        let i = (155 * 320 + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };
    assert!(
        pixel(&a.rgba, 114)[0] > 150 && pixel(&a.rgba, 206)[2] > 150,
        "left foreground and right underlying overlay"
    );
    assert!(
        pixel(&b.rgba, 206)[0] > 150 && pixel(&b.rgba, 114)[2] > 150,
        "new independently inferred right foreground"
    );
    let outside = render_frame(&saved, &cache, 2, 320, 320).unwrap();
    assert!(
        outside
            .rgba
            .chunks_exact(4)
            .all(|p| p == [20, 80, 200, 255]),
        "unanalysed frame must not retain stale foreground cutout"
    );
    let mut frames = Vec::new();
    assert_eq!(
        export_sequence(
            &saved,
            &cache,
            0,
            2,
            (320, 320),
            |_, png| {
                frames.push(png);
                Ok(())
            },
            |_, _| true
        )
        .unwrap(),
        2
    );
    assert_eq!(Decoded::from_bytes(&frames[0]).unwrap().rgba, a.rgba);
    assert_eq!(Decoded::from_bytes(&frames[1]).unwrap().rgba, b.rgba);
    s.dispatch(Command::Split { clip, at: 1 }).unwrap();
    assert_eq!(
        render_frame(s.project(), &cache, 1, 320, 320).unwrap().rgba,
        b.rgba
    );
    assert!(s.undo());
    assert_eq!(
        render_frame(s.project(), &cache, 1, 320, 320).unwrap().rgba,
        b.rgba
    );
    println!(
        "Actual 2-frame foreground inference + tracked-by-frame cutout + PNG equality: {:?}",
        start.elapsed()
    );
}
