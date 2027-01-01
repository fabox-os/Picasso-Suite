//! An opt-in float grading chain changes real viewer/Deliver pixels, not just model flags.
#![allow(clippy::unwrap_used, clippy::panic)]
use picasso_color::ColorGrade;
use picasso_core::{Command, MediaSource, Outcome, Project, Session};
use picasso_render::{export_sequence, render_frame, render_frame_exact, Decoded, MediaCache};

#[test]
fn float_serial_grade_is_opt_in_undoable_saved_split_and_exported() {
    let mut p = Project::new("Precision grade");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Fixture".into(),
            source: MediaSource::Solid {
                rgb: [100, 100, 100],
            },
            length: None,
            default_duration: 16,
        })
        .unwrap()
    else {
        panic!("media")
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
        panic!("clip")
    };
    let grade = ColorGrade {
        offset: [0.0015; 3],
        ..Default::default()
    };
    s.dispatch(Command::SetGrade {
        clip,
        grade: grade.clone(),
        node: 0,
    })
    .unwrap();
    for i in 1..8 {
        s.dispatch(Command::AddSerialNode { clip, after: i - 1 })
            .unwrap();
        s.dispatch(Command::SetGrade {
            clip,
            grade: grade.clone(),
            node: i,
        })
        .unwrap();
    }
    let cache = MediaCache::new();
    let legacy = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    assert_eq!(&legacy.rgba[..4], &[100, 100, 100, 255]);
    let legacy_json = s.project().to_json().unwrap();
    assert!(!legacy_json.contains("high_precision_grade"));
    assert!(
        !Project::from_json(&legacy_json)
            .unwrap()
            .clip(clip)
            .unwrap()
            .1
            .high_precision_grade
    );

    s.dispatch(Command::SetGradePrecision {
        clip,
        high_precision: true,
    })
    .unwrap();
    let (preview, exact) = render_frame_exact(s.project(), &cache, 0, 32, 32).unwrap();
    assert!(exact);
    assert_eq!(&preview.rgba[..4], &[103, 103, 103, 255]);
    assert!(s.undo());
    assert_eq!(
        render_frame(s.project(), &cache, 0, 32, 32).unwrap(),
        legacy
    );
    assert!(s.redo());
    assert_eq!(
        render_frame(s.project(), &cache, 0, 32, 32).unwrap(),
        preview
    );
    let loaded = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    assert!(loaded.clip(clip).unwrap().1.high_precision_grade);
    let mut png = Vec::new();
    export_sequence(
        &loaded,
        &cache,
        0,
        1,
        (32, 32),
        |_, bytes| {
            png = bytes;
            Ok(())
        },
        |_, _| true,
    )
    .unwrap();
    assert_eq!(Decoded::from_bytes(&png).unwrap().rgba, preview.rgba);

    let Outcome::Split(left, right) = s.dispatch(Command::Split { clip, at: 8 }).unwrap() else {
        panic!("split")
    };
    assert!(s.project().clip(left).unwrap().1.high_precision_grade);
    assert!(s.project().clip(right).unwrap().1.high_precision_grade);
    assert_eq!(
        render_frame(s.project(), &cache, 10, 32, 32).unwrap(),
        preview
    );
    let c = s.project().clip(right).unwrap().1.clone();
    let Outcome::Clip(pasted) = s
        .dispatch(Command::PasteClip {
            track,
            media,
            name: "Copied precision clip".into(),
            start: 20,
            source_in: c.source_in,
            duration: c.duration,
            opacity: c.opacity,
            grade: c.grade,
            enabled: c.enabled,
            audio: c.audio,
            speed: c.speed,
            transform: c.transform,
            blend: c.blend,
            sound: c.sound,
            nodes: c.nodes,
            high_precision_grade: c.high_precision_grade,
            hdr_grade: c.hdr_grade,
            reverse: c.reverse,
            freeze: c.freeze,
        })
        .unwrap()
    else {
        panic!("paste")
    };
    assert!(s.project().clip(pasted).unwrap().1.high_precision_grade);
    assert_eq!(
        render_frame(s.project(), &cache, 22, 32, 32).unwrap(),
        preview
    );
}

#[test]
fn float_parallel_layer_and_rgb_branches_retain_sub_byte_grades_in_preview_and_png() {
    use picasso_color::NodeMode;
    let mut p = Project::new("Precision branch graph");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Fixture".into(),
            source: MediaSource::Solid { rgb: [100; 3] },
            length: None,
            default_duration: 16,
        })
        .unwrap()
    else {
        panic!("media")
    };
    let Outcome::Clip(clip) = s
        .dispatch(Command::AddClip {
            track: s.project().tracks[0].id,
            media,
            start: 0,
            duration: None,
            with_sound: false,
        })
        .unwrap()
    else {
        panic!("clip")
    };
    for (node, (mode, mix)) in [
        (NodeMode::Serial, 100.),
        (NodeMode::Parallel, 50.),
        (NodeMode::Layer, 50.),
        (NodeMode::RedChannel, 100.),
        (NodeMode::GreenChannel, 100.),
        (NodeMode::BlueChannel, 100.),
    ]
    .into_iter()
    .enumerate()
    {
        if node > 0 {
            s.dispatch(Command::AddSerialNode {
                clip,
                after: node - 1,
            })
            .unwrap();
        }
        s.dispatch(Command::SetGrade {
            clip,
            node,
            grade: ColorGrade {
                offset: [0.0015; 3],
                mode,
                mix,
                ..Default::default()
            },
        })
        .unwrap();
    }
    let cache = MediaCache::new();
    let legacy = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    assert_eq!(&legacy.rgba[..4], &[100, 100, 100, 255]);
    s.dispatch(Command::SetGradePrecision {
        clip,
        high_precision: true,
    })
    .unwrap();
    let (preview, exact) = render_frame_exact(s.project(), &cache, 0, 32, 32).unwrap();
    assert!(exact);
    assert_eq!(&preview.rgba[..4], &[101, 101, 101, 255]);
    assert!(s.undo());
    assert_eq!(
        render_frame(s.project(), &cache, 0, 32, 32).unwrap(),
        legacy
    );
    assert!(s.redo());
    let saved = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    assert_eq!(render_frame(&saved, &cache, 0, 32, 32).unwrap(), preview);
    let mut png = Vec::new();
    export_sequence(
        &saved,
        &cache,
        0,
        1,
        (32, 32),
        |_, bytes| {
            png = bytes;
            Ok(())
        },
        |_, _| true,
    )
    .unwrap();
    assert_eq!(Decoded::from_bytes(&png).unwrap().rgba, preview.rgba);
}

#[test]
fn float_qualifier_sees_sub_byte_grade_and_native_node_key() {
    use picasso_color::{NodeKeyOutput, Qualifier};
    let mut p = Project::new("Float qualifier");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Fixture".into(),
            source: MediaSource::Solid { rgb: [100; 3] },
            length: None,
            default_duration: 16,
        })
        .unwrap()
    else {
        panic!("media")
    };
    let Outcome::Clip(clip) = s
        .dispatch(Command::AddClip {
            track: s.project().tracks[0].id,
            media,
            start: 0,
            duration: None,
            with_sound: false,
        })
        .unwrap()
    else {
        panic!("clip")
    };
    s.dispatch(Command::SetGrade {
        clip,
        node: 0,
        grade: ColorGrade {
            offset: [0.0015; 3],
            ..Default::default()
        },
    })
    .unwrap();
    s.dispatch(Command::AddSerialNode { clip, after: 0 })
        .unwrap();
    let keyed = ColorGrade {
        offset: [0.1; 3],
        qualifier: Some(Qualifier {
            lum_low: 0.393,
            lum_soft: 0.,
            ..Default::default()
        }),
        key_output: NodeKeyOutput {
            gain: 50.,
            ..Default::default()
        },
        ..Default::default()
    };
    s.dispatch(Command::SetGrade {
        clip,
        node: 1,
        grade: keyed.clone(),
    })
    .unwrap();
    let cache = MediaCache::new();
    let legacy = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    assert_eq!(&legacy.rgba[..4], &[100, 100, 100, 255]);
    s.dispatch(Command::SetGradePrecision {
        clip,
        high_precision: true,
    })
    .unwrap();
    let preview = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    assert_eq!(&preview.rgba[..4], &[113, 113, 113, 255]);
    assert!(s.undo());
    assert_eq!(
        render_frame(s.project(), &cache, 0, 32, 32).unwrap(),
        legacy
    );
    assert!(s.redo());
    let saved = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    let mut png = Vec::new();
    export_sequence(
        &saved,
        &cache,
        0,
        1,
        (32, 32),
        |_, bytes| {
            png = bytes;
            Ok(())
        },
        |_, _| true,
    )
    .unwrap();
    assert_eq!(Decoded::from_bytes(&png).unwrap().rgba, preview.rgba);
    let mut blurred = keyed;
    blurred.qualifier.as_mut().unwrap().blur = 5.;
    s.dispatch(Command::SetGrade {
        clip,
        node: 1,
        grade: blurred,
    })
    .unwrap();
    assert_eq!(
        render_frame(s.project(), &cache, 0, 32, 32).unwrap(),
        legacy
    );
}
