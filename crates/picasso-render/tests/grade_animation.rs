//! Color keyframes run on the real frame compositor and PNG delivery path, not only in UI.
#![allow(clippy::unwrap_used, clippy::panic)]
use picasso_color::{GradeCurve, GradeParam};
use picasso_core::{ClipId, Command, MediaSource, Outcome, Project, Session};
use picasso_render::{export_sequence, render_frame, Decoded, MediaCache};

fn fixture() -> (Session, ClipId) {
    let mut p = Project::new("Color animation");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Sample".into(),
            source: MediaSource::Solid {
                rgb: [96, 128, 160],
            },
            length: None,
            default_duration: 24,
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
    (s, clip)
}
fn key(s: &mut Session, clip: ClipId, node: usize, at: u64, value: f32, curve: GradeCurve) {
    s.dispatch(Command::SetGradeKey {
        clip,
        node,
        param: GradeParam::GainR,
        at,
        value: Some(value),
        curve,
    })
    .unwrap();
}
fn red(p: &Project, at: u64) -> u8 {
    render_frame(p, &MediaCache::new(), at, 32, 32)
        .unwrap()
        .rgba[0]
}

#[test]
fn animated_node_drives_preview_delivery_reload_and_undo() {
    let (mut s, clip) = fixture();
    s.dispatch(Command::AddSerialNode { clip, after: 0 })
        .unwrap();
    key(&mut s, clip, 1, 0, 0.5, GradeCurve::Linear);
    key(&mut s, clip, 1, 10, 1.5, GradeCurve::Smooth);
    // Inserting before an animated node must not leave the keys on the wrong graph index.
    s.dispatch(Command::AddSerialNode { clip, after: 0 })
        .unwrap();
    assert!(s
        .project()
        .clip(clip)
        .unwrap()
        .1
        .node(1)
        .unwrap()
        .animation
        .is_empty());
    assert_eq!(
        s.project()
            .clip(clip)
            .unwrap()
            .1
            .node(2)
            .unwrap()
            .animation
            .keys(GradeParam::GainR)
            .len(),
        2
    );
    s.dispatch(Command::DeleteNode { clip, node: 1 }).unwrap();
    let p = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    assert_eq!([red(&p, 0), red(&p, 5), red(&p, 10)], [48, 96, 144]);
    let cache = MediaCache::new();
    let mut frames = Vec::new();
    assert_eq!(
        export_sequence(
            &p,
            &cache,
            4,
            7,
            (32, 32),
            |_, bytes| {
                frames.push(bytes);
                Ok(())
            },
            |_, _| true
        )
        .unwrap(),
        3
    );
    for (i, png) in frames.iter().enumerate() {
        let expected = render_frame(&p, &cache, 4 + i as u64, 32, 32).unwrap();
        assert_eq!(Decoded::from_bytes(png).unwrap().rgba, expected.rgba);
    }
    // Remove a key, hold the remaining key, undo and redo with persisted data.
    s.dispatch(Command::SetGradeKey {
        clip,
        node: 1,
        param: GradeParam::GainR,
        at: 10,
        value: None,
        curve: GradeCurve::Linear,
    })
    .unwrap();
    assert_eq!(red(s.project(), 10), 48);
    assert!(s.undo());
    assert_eq!(red(s.project(), 10), 144);
    assert!(s.redo());
    assert_eq!(red(s.project(), 10), 48);
}

#[test]
fn split_and_speed_keep_timeline_automation_on_the_correct_frames() {
    let (mut s, clip) = fixture();
    key(&mut s, clip, 0, 0, 0.5, GradeCurve::Smooth);
    key(&mut s, clip, 0, 20, 1.5, GradeCurve::Hold);
    let expected = (0..24).map(|i| red(s.project(), i)).collect::<Vec<_>>();
    let original = s.project().clone();
    let Outcome::Split(_, right) = s.dispatch(Command::Split { clip, at: 7 }).unwrap() else {
        panic!("split")
    };
    assert_eq!(
        (0..24).map(|i| red(s.project(), i)).collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        s.project()
            .clip(right)
            .unwrap()
            .1
            .grade
            .animation
            .keys(GradeParam::GainR)[0]
            .at,
        0
    );
    // Retiming changes the footage mapping, not independently painted timeline-local automation.
    let mut speed = Session::new(original);
    speed
        .dispatch(Command::SetClipSpeed { clip, speed: 2.0 })
        .unwrap();
    assert_eq!(speed.project().clip(clip).unwrap().1.duration, 12);
    assert_eq!(
        (0..12).map(|i| red(speed.project(), i)).collect::<Vec<_>>(),
        expected[..12]
    );
    speed
        .dispatch(Command::SetClipSpeed { clip, speed: 1.0 })
        .unwrap();
    assert_eq!(
        (0..24).map(|i| red(speed.project(), i)).collect::<Vec<_>>(),
        expected
    );
    assert!(speed
        .dispatch(Command::SetGradeKey {
            clip,
            node: 0,
            param: GradeParam::GainR,
            at: 24,
            value: Some(2.),
            curve: GradeCurve::Linear
        })
        .is_err());
    assert_eq!(
        (0..24).map(|i| red(speed.project(), i)).collect::<Vec<_>>(),
        expected
    );
}
