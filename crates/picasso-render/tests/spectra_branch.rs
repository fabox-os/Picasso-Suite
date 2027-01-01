//! Native Spectra split/merge topology is real project state and real picture processing:
//! commands, undo, hostile graph validation, source alpha, animation, temporal stages and Deliver.
#![allow(clippy::unwrap_used, clippy::panic)]
use picasso_core::{
    Command, Effect, EffectKind as K, EffectProperty, KeyParam, MediaSource, Outcome, Project,
    Session, SpectraBranch, SpectraMergeMode,
};
use picasso_render::{export_sequence, render_frame, Decoded, MediaCache};

fn place(s: &mut Session, track: usize, rgb: [u8; 3]) -> picasso_core::ClipId {
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Fixture".into(),
            source: MediaSource::Solid { rgb },
            length: None,
            default_duration: 16,
        })
        .unwrap()
    else {
        panic!("media")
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
        panic!("clip")
    };
    clip
}

fn effects(s: &mut Session, clip: picasso_core::ClipId, kinds: &[K]) {
    for &kind in kinds {
        s.dispatch(Command::AddEffect { clip, kind }).unwrap();
    }
}
fn branch(s: &mut Session, clip: picasso_core::ClipId, branch: Option<SpectraBranch>) {
    s.dispatch(Command::SetSpectraBranch { clip, branch })
        .unwrap();
}

#[test]
fn branches_receive_same_input_not_serial_result_and_png_matches_after_save() {
    let mut p = Project::new("Branched composition");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    let clip = place(&mut s, 0, [80, 130, 200]);
    effects(&mut s, clip, &[K::Invert, K::Invert]);
    for index in 0..2 {
        s.dispatch(Command::SetEffect {
            clip,
            index,
            effect: Effect {
                amount: 100.,
                ..Effect::new(K::Invert)
            },
        })
        .unwrap();
    }
    let cache = MediaCache::new();
    let serial = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    assert_eq!(&serial.rgba[..4], &[80, 130, 200, 255]);
    let graph = SpectraBranch::new(0, 1, 2);
    branch(&mut s, clip, Some(graph));
    let changed = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    assert_eq!(&changed.rgba[..4], &[175, 125, 55, 255]);
    assert!(s.undo());
    assert_eq!(
        render_frame(s.project(), &cache, 0, 32, 32).unwrap(),
        serial
    );
    assert!(s.redo());
    assert_eq!(
        render_frame(s.project(), &cache, 0, 32, 32).unwrap(),
        changed
    );
    let loaded = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    assert_eq!(loaded.clip(clip).unwrap().1.spectra_branch, Some(graph));
    assert_eq!(render_frame(&loaded, &cache, 0, 32, 32).unwrap(), changed);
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
    assert_eq!(Decoded::from_bytes(&png).unwrap().rgba, changed.rgba);

    // Per-effect animation still uses original index, even when the effect is in branch B.
    let parameter = KeyParam::Effect {
        index: 1,
        property: EffectProperty::Amount,
    };
    s.dispatch(Command::SetKeyframe {
        clip,
        param: parameter,
        at: 0,
        value: Some(0.),
        ease: false,
    })
    .unwrap();
    s.dispatch(Command::SetKeyframe {
        clip,
        param: parameter,
        at: 10,
        value: Some(100.),
        ease: false,
    })
    .unwrap();
    let a = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    let b = render_frame(s.project(), &cache, 10, 32, 32).unwrap();
    assert_eq!(&a.rgba[..4], &[128, 128, 128, 255]);
    assert_eq!(b, changed);
}

#[test]
fn branch_crossfade_uses_premultiplied_alpha_and_over_keeps_background_lane() {
    let mut p = Project::new("Keyed branches");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    place(&mut s, 0, [0, 0, 220]);
    let clip = place(&mut s, 1, [220, 0, 0]);
    effects(&mut s, clip, &[K::Custom3dKey]);
    let mut key = Effect::new(K::Custom3dKey);
    key.params[..3].copy_from_slice(&[220. / 255., 0., 0.]);
    s.dispatch(Command::SetEffect {
        clip,
        index: 0,
        effect: key,
    })
    .unwrap();
    let mut graph = SpectraBranch::new(0, 0, 1);
    branch(&mut s, clip, Some(graph));
    let cache = MediaCache::new();
    let out = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    assert!(
        (108..=112).contains(&out.rgba[0]) && (108..=112).contains(&out.rgba[2]),
        "{:?}",
        &out.rgba[..4]
    );
    graph.mode = SpectraMergeMode::Over;
    graph.mix = 100.;
    branch(&mut s, clip, Some(graph));
    let over = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    assert_eq!(&over.rgba[..4], &[220, 0, 0, 255]);
}

#[test]
fn temporal_suffix_samples_previous_merged_frame_not_raw_or_serial_footage() {
    let mut p = Project::new("Temporal and graph");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    let clip = place(&mut s, 0, [80, 110, 180]);
    effects(
        &mut s,
        clip,
        &[
            K::Flicker,
            K::Invert,
            K::BlackAndWhite,
            K::FrameReplacerPrevious,
        ],
    );
    branch(&mut s, clip, Some(SpectraBranch::new(1, 2, 3)));
    let cache = MediaCache::new();
    let mut temporal = Effect {
        amount: 100.,
        enabled: false,
        ..Effect::new(K::FrameReplacerPrevious)
    };
    s.dispatch(Command::SetEffect {
        clip,
        index: 3,
        effect: temporal,
    })
    .unwrap();
    let previous = render_frame(s.project(), &cache, 3, 32, 32).unwrap();
    let current = render_frame(s.project(), &cache, 4, 32, 32).unwrap();
    assert_ne!(previous, current);
    temporal.enabled = true;
    s.dispatch(Command::SetEffect {
        clip,
        index: 3,
        effect: temporal,
    })
    .unwrap();
    assert_eq!(
        render_frame(s.project(), &cache, 4, 32, 32).unwrap(),
        previous
    );
}

#[test]
fn graph_mutations_are_atomic_bounded_and_remap_branch_ranges() {
    let mut s = Session::new(Project::new("Graph edit"));
    let clip = place(&mut s, 0, [80, 120, 160]);
    effects(&mut s, clip, &[K::Invert, K::BlackAndWhite, K::Echo]);
    let initial = SpectraBranch::new(0, 1, 2);
    branch(&mut s, clip, Some(initial));
    let stable = s.project().to_json().unwrap();
    for invalid in [
        SpectraBranch::new(2, 1, 2),
        SpectraBranch::new(0, 2, 3),
        SpectraBranch::new(0, 0, 0),
        SpectraBranch::new(0, 1, usize::MAX),
    ] {
        assert!(s
            .dispatch(Command::SetSpectraBranch {
                clip,
                branch: Some(invalid)
            })
            .is_err());
        assert_eq!(s.project().to_json().unwrap(), stable);
    }
    assert!(s
        .dispatch(Command::SwapEffects {
            clip,
            first: 0,
            second: 2
        })
        .is_err());
    assert!(s
        .dispatch(Command::SetEffect {
            clip,
            index: 0,
            effect: Effect::new(K::MotionSmoothing)
        })
        .is_err());
    assert!(s
        .dispatch(Command::InsertEffect {
            clip,
            index: 1,
            kind: K::Echo
        })
        .is_err());
    assert_eq!(s.project().to_json().unwrap(), stable);
    s.dispatch(Command::InsertEffect {
        clip,
        index: 1,
        kind: K::Glow,
    })
    .unwrap();
    assert_eq!(
        s.project().clip(clip).unwrap().1.spectra_branch,
        Some(SpectraBranch::new(0, 2, 3))
    );
    s.dispatch(Command::RemoveEffect { clip, index: 1 })
        .unwrap();
    assert_eq!(
        s.project().clip(clip).unwrap().1.spectra_branch,
        Some(initial)
    );
    s.dispatch(Command::AddEffect {
        clip,
        kind: K::Sepia,
    })
    .unwrap();
    assert_eq!(
        s.project().clip(clip).unwrap().1.spectra_branch,
        Some(initial)
    );
    let mut effects = s.project().clip(clip).unwrap().1.effects.clone();
    effects.push(Effect::new(K::Glow));
    s.dispatch(Command::SetEffects { clip, effects }).unwrap();
    assert_eq!(
        s.project().clip(clip).unwrap().1.spectra_branch,
        Some(initial)
    );
    s.dispatch(Command::SetEffects {
        clip,
        effects: vec![Effect::new(K::Glow)],
    })
    .unwrap();
    assert_eq!(s.project().clip(clip).unwrap().1.spectra_branch, None);
    assert!(s.undo());
    assert_eq!(
        s.project().clip(clip).unwrap().1.spectra_branch,
        Some(initial)
    );
    // A corrupted serialized topology cannot bypass command validation.
    let broken = s
        .project()
        .to_json()
        .unwrap()
        .replace("\"end\": 2", "\"end\": 999")
        .replace("\"end\":2", "\"end\":999");
    assert_ne!(broken, s.project().to_json().unwrap());
    assert!(Project::from_json(&broken).is_err());
}
