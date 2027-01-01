#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]
use picasso_segment::{MATTE_BYTES, MATTE_SIDE};
use std::{
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires explicit verified official MediaPipe runtime and model and public-domain NASA test photo"]
fn actual_studio_mediapipe_face_matte_and_masked_retouch() {
    let runtime = std::env::var("PICASSO_FACE_TEST_RUNTIME").expect("official runtime path");
    let model = std::env::var("PICASSO_FACE_TEST_MODEL").expect("official model path");
    let portrait =
        std::env::var("PICASSO_FACE_TEST_PORTRAIT").expect("public-domain NASA test photo path");
    let picture = image::open(&portrait).unwrap().to_rgba8();
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let exe = Path::new(env!("CARGO_BIN_EXE_picasso-suite"));
    let mask = picasso_segment::run_face_matte(
        exe,
        Path::new(&runtime),
        Path::new(&model),
        picture.as_raw(),
        picture.width(),
        picture.height(),
        Duration::from_secs(60),
        &cancel,
    )
    .unwrap();
    assert_eq!(mask.len(), MATTE_BYTES);
    let visible = mask.iter().filter(|&&m| m > 128).count();
    assert!(
        visible > 200 && visible < MATTE_BYTES / 3,
        "visible {visible}"
    );
    assert!(mask[..MATTE_SIDE * 20].iter().all(|&m| m == 0));
    let mut retouched = picture.clone();
    let window = picasso_core::PowerWindow::from_subject_matte(mask.clone()).unwrap();
    let grade = picasso_core::ColorGrade {
        midtone_detail: -35.,
        windows: vec![window],
        label: "Face Retouch".into(),
        ..Default::default()
    };
    let (width, height) = retouched.dimensions();
    grade.apply_frame(retouched.as_mut(), width as usize, height as usize);
    assert_ne!(retouched.as_raw(), picture.as_raw());
    // The correction is a real project color node; render/PNG export needs no model/runtime.
    use picasso_core::{Command, MediaSource, Outcome, Project};
    let mut project = Project::new("Face retouch test");
    project.width = width;
    project.height = height;
    let track = project.tracks[0].id;
    let Outcome::Media(media) = Command::AddMedia {
        name: "Public domain portrait".into(),
        source: MediaSource::Image {
            path: portrait.clone(),
        },
        length: None,
        default_duration: 4,
    }
    .apply(&mut project)
    .unwrap() else {
        panic!("media")
    };
    let Outcome::Clip(clip) = Command::AddClip {
        track,
        media,
        start: 0,
        duration: Some(4),
        with_sound: false,
    }
    .apply(&mut project)
    .unwrap() else {
        panic!("clip")
    };
    let mut cache = picasso_render::MediaCache::new();
    cache.insert(
        media,
        picasso_render::Decoded {
            width,
            height,
            rgba: picture.as_raw().clone(),
        },
    );
    let original = picasso_render::render_frame(&project, &cache, 0, width, height).unwrap();
    Command::AddSerialNode { clip, after: 0 }
        .apply(&mut project)
        .unwrap();
    Command::SetGrade {
        clip,
        node: 1,
        grade: grade.clone(),
    }
    .apply(&mut project)
    .unwrap();
    let restored = Project::from_json(&project.to_json().unwrap()).unwrap();
    let preview = picasso_render::render_frame(&restored, &cache, 0, width, height).unwrap();
    assert_ne!(original.rgba, preview.rgba);
    assert_eq!(
        &preview.rgba[..width as usize * 4 * 10],
        &original.rgba[..width as usize * 4 * 10]
    );
    let mut png = Vec::new();
    picasso_render::export_sequence(
        &restored,
        &cache.blocking(),
        0,
        1,
        (width, height),
        |_, bytes| {
            png = bytes;
            Ok(())
        },
        |_, _| true,
    )
    .unwrap();
    assert_eq!(
        image::load_from_memory(&png).unwrap().into_rgba8().as_raw(),
        &preview.rgba
    );

    assert_eq!(
        &retouched.as_raw()[..width as usize * 4 * 10],
        &picture.as_raw()[..width as usize * 4 * 10]
    );
    let empty = vec![80; 320 * 320 * 4];
    let no_face = picasso_segment::run_face_matte(
        exe,
        Path::new(&runtime),
        Path::new(&model),
        &empty,
        320,
        320,
        Duration::from_secs(60),
        &cancel,
    )
    .unwrap_err();
    assert!(no_face.contains("No face detected"), "{no_face}");
    if let Some(dir) = std::env::var_os("PICASSO_FACE_TEST_EVIDENCE") {
        let dir = Path::new(&dir);
        picture
            .save(dir.join("public_domain_portrait.png"))
            .unwrap();
        image::save_buffer(
            dir.join("actual_face_matte.png"),
            &mask,
            MATTE_SIDE as u32,
            MATTE_SIDE as u32,
            image::ColorType::L8,
        )
        .unwrap();
        retouched.save(dir.join("masked_face_retouch.png")).unwrap();
    }
    println!("Actual MediaPipe face matte: {visible} covered pixels of {MATTE_BYTES}; actual retouch changes, outside unchanged, no-face rejection; elapsed {:?}",start.elapsed());
}
