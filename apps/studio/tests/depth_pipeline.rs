#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]
use picasso_core::{ColorGrade, Command, DepthEffect, DepthMode, MediaSource, Outcome, Project};
use std::{path::Path, sync::atomic::AtomicBool, time::Duration};

#[test]
#[ignore = "requires explicit optional pinned official Depth Anything V2 Small model and trusted CPU runtime"]
fn actual_depth_model_fog_preview_and_export() {
    let runtime = std::env::var("PICASSO_DEPTH_TEST_PYTHON").expect("trusted Python runtime");
    let model = std::env::var("PICASSO_DEPTH_TEST_MODEL").expect("official model folder");
    let fixture = std::env::var("PICASSO_DEPTH_TEST_IMAGE").expect("synthetic depth scene");
    let image = image::open(&fixture).unwrap().to_rgba8();
    let (w, h) = image.dimensions();
    let data = picasso_segment::run_depth(
        Path::new(&runtime),
        Path::new(&model),
        image.as_raw(),
        w,
        h,
        Duration::from_secs(120),
        &AtomicBool::new(false),
    )
    .unwrap();
    let mut effect = DepthEffect::new(data, None).unwrap();
    let near = effect.sample(400.0 / 512., 300.0 / 384.);
    let far = effect.sample(255.0 / 512., 155.0 / 384.);
    assert!(near > far + 0.3, "near {near}, far {far}");
    effect.mode = DepthMode::Fog;
    effect.amount = 100.0;
    effect.fog_color = [235, 245, 255];
    let mut project = Project::new("Actual depth fusion test");
    project.width = w;
    project.height = h;
    let track = project.tracks[0].id;
    let Outcome::Media(media) = Command::AddMedia {
        name: "Synthetic geometric depth".into(),
        source: MediaSource::Image { path: fixture },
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
    let cache = picasso_render::MediaCache::new();
    let original = picasso_render::render_frame(&project, &cache, 0, w, h).unwrap();
    let grade = ColorGrade {
        depth: Some(effect.clone()),
        label: "Relative Depth".into(),
        ..Default::default()
    };
    Command::SetGrade {
        clip,
        node: 0,
        grade,
    }
    .apply(&mut project)
    .unwrap();
    let restored = Project::from_json(&project.to_json().unwrap()).unwrap();
    let preview = picasso_render::render_frame(&restored, &cache, 0, w, h).unwrap();
    assert_ne!(original.rgba, preview.rgba);
    let at = |x: usize, y: usize| (y * w as usize + x) * 4;
    let delta = |i: usize| -> u32 {
        (0..3)
            .map(|k| u32::from(original.rgba[i + k].abs_diff(preview.rgba[i + k])))
            .sum()
    };
    assert!(delta(at(255, 155)) > delta(at(400, 300)));
    let mut png = Vec::new();
    picasso_render::export_sequence(
        &restored,
        &cache.blocking(),
        0,
        1,
        (w, h),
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
    effect.reference_frame = Some(1);
    Command::SetGrade {
        clip,
        node: 0,
        grade: ColorGrade {
            depth: Some(effect),
            ..Default::default()
        },
    }
    .apply(&mut project)
    .unwrap();
    assert_eq!(
        picasso_render::render_frame(&project, &cache, 0, w, h)
            .unwrap()
            .rgba,
        original.rgba
    );
    assert_eq!(
        picasso_render::render_frame(&project, &cache, 1, w, h)
            .unwrap()
            .rgba,
        preview.rgba
    );
    assert_eq!(
        picasso_render::render_frame(&project, &cache, 2, w, h)
            .unwrap()
            .rgba,
        original.rgba
    );
    println!(
        "Actual model near {near:.3}, far {far:.3}; persistence, exact-frame gating and preview/export match"
    );
}
