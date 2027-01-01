//! The project command, persistent parameters, undo and the same frame compositor/PNG export
//! used by the desktop viewer and Deliver page must exercise the actual effects.
#![allow(clippy::unwrap_used, clippy::panic)]

use picasso_core::{Command, Effect, EffectKind, MediaId, MediaSource, Outcome, Project, Session};
use picasso_render::{export_sequence, render_frame, Decoded, Frame, MediaCache};

fn place(s: &mut Session, track: usize, source: MediaSource) -> (MediaId, picasso_core::ClipId) {
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Fixture".into(),
            source,
            length: None,
            default_duration: 12,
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
    (media, clip)
}

fn px(f: &Frame, x: usize, y: usize) -> [u8; 4] {
    let i = (y * f.width as usize + x) * 4;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

fn set(s: &mut Session, clip: picasso_core::ClipId, effect: Effect) {
    s.dispatch(Command::AddEffect {
        clip,
        kind: effect.kind,
    })
    .unwrap();
    s.dispatch(Command::SetEffect {
        clip,
        index: 0,
        effect,
    })
    .unwrap();
}

#[test]
fn custom_key_composites_saved_project_and_export_and_undo() {
    let mut p = Project::new("Key test");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    place(&mut s, 0, MediaSource::Solid { rgb: [220, 12, 35] });
    let (_, clip) = place(
        &mut s,
        1,
        MediaSource::Solid {
            rgb: [232, 21, 179],
        },
    );
    let mut e = Effect::new(EffectKind::Custom3dKey);
    e.params[..3].copy_from_slice(&[232.0 / 255.0, 21.0 / 255.0, 179.0 / 255.0]);
    set(&mut s, clip, e);
    let cache = MediaCache::new();
    let p = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    let f = render_frame(&p, &cache, 0, 32, 32).unwrap();
    assert_eq!(px(&f, 16, 16), [220, 12, 35, 255]);
    // Deliver's PNG sequence exports the identical composited result.
    let mut png = Vec::new();
    assert_eq!(
        export_sequence(
            &p,
            &cache,
            0,
            1,
            (32, 32),
            |_, bytes| {
                png = bytes;
                Ok(())
            },
            |_, _| true
        )
        .unwrap(),
        1
    );
    assert_eq!(Decoded::from_bytes(&png).unwrap().rgba, f.rgba);
    assert!(s.undo());
    assert_eq!(
        px(
            &render_frame(s.project(), &cache, 0, 32, 32).unwrap(),
            16,
            16
        ),
        [232, 21, 179, 255]
    );
    assert!(s.redo());
    assert_eq!(
        px(
            &render_frame(s.project(), &cache, 0, 32, 32).unwrap(),
            16,
            16
        ),
        [220, 12, 35, 255]
    );
}

#[test]
fn palette_and_patch_render_at_project_resolution() {
    let mut p = Project::new("Repair");
    p.width = 40;
    p.height = 40;
    let mut s = Session::new(p);
    let (media, clip) = place(
        &mut s,
        0,
        MediaSource::Image {
            path: "fixture.png".into(),
        },
    );
    let mut rgba = Vec::new();
    for _ in 0..40 {
        for x in 0..40 {
            rgba.extend_from_slice(if x < 20 {
                &[200, 30, 60, 255]
            } else {
                &[12, 125, 210, 255]
            });
        }
    }
    let mut cache = MediaCache::new();
    cache.insert(
        media,
        Decoded {
            width: 40,
            height: 40,
            rgba,
        },
    );
    let mut patch = Effect::new(EffectKind::PatchReplacer);
    patch.params[..7].copy_from_slice(&[0.75, 0.5, 0.15, 0.15, 0.6, 0.25, 0.5]);
    set(&mut s, clip, patch);
    let f = render_frame(s.project(), &cache, 0, 40, 40).unwrap();
    assert_eq!(px(&f, 30, 20), [200, 30, 60, 255]);
    assert_eq!(px(&f, 39, 20), [12, 125, 210, 255]);
    s.dispatch(Command::RemoveEffect { clip, index: 0 })
        .unwrap();
    let palette = Effect::new(EffectKind::ColorPalette);
    set(&mut s, clip, palette);
    let f = render_frame(s.project(), &cache, 0, 40, 40).unwrap();
    assert_eq!(px(&f, 1, 39), [12, 125, 210, 255]);
    assert_eq!(px(&f, 39, 39), [200, 30, 60, 255]);
    assert_eq!(px(&f, 1, 5), [200, 30, 60, 255]);
}

#[test]
fn rgb_branches_and_path_masks_survive_project_reload_and_png_export() {
    use picasso_color::{ColorGrade, NodeMode, PowerWindow, WindowShape};
    let mut p = Project::new("RGB and mask");
    p.width = 64;
    p.height = 64;
    let mut s = Session::new(p);
    let (_, clip) = place(
        &mut s,
        0,
        MediaSource::Solid {
            rgb: [80, 120, 160],
        },
    );
    let mut commands = Vec::new();
    for (i, mode) in NodeMode::RGB_BRANCHES.into_iter().enumerate() {
        commands.push(Command::AddSerialNode { clip, after: i });
        commands.push(Command::SetGrade {
            clip,
            node: i + 1,
            grade: ColorGrade {
                mode,
                gain: if i == 0 { [2.0; 3] } else { [0.5; 3] },
                ..Default::default()
            },
        });
    }
    s.dispatch_all(commands).unwrap();
    let cache = MediaCache::new();
    let graded = render_frame(s.project(), &cache, 0, 64, 64).unwrap();
    assert_eq!(px(&graded, 32, 32), [160, 60, 80, 255]);
    assert!(s.undo());
    assert_eq!(
        px(
            &render_frame(s.project(), &cache, 0, 64, 64).unwrap(),
            32,
            32
        ),
        [80, 120, 160, 255]
    );
    assert!(s.redo());
    // Deleting the neutral serial node before the splitter must keep red as a channel branch.
    s.dispatch(Command::DeleteNode { clip, node: 0 }).unwrap();
    assert_eq!(
        s.project().clip(clip).unwrap().1.grade.mode,
        NodeMode::RedChannel
    );
    assert_eq!(
        px(
            &render_frame(s.project(), &cache, 0, 64, 64).unwrap(),
            32,
            32
        ),
        [160, 60, 80, 255]
    );
    assert!(s.undo());
    for shape in [WindowShape::Polygon, WindowShape::BSpline] {
        let mut window = PowerWindow::new(shape);
        window.softness = 0.0;
        s.dispatch(Command::SetGrade {
            clip,
            node: 1,
            grade: ColorGrade {
                mode: NodeMode::RedChannel,
                gain: [2.0; 3],
                windows: vec![window],
                ..Default::default()
            },
        })
        .unwrap();
        let reloaded = Project::from_json(&s.project().to_json().unwrap()).unwrap();
        let frame = render_frame(&reloaded, &cache, 0, 64, 64).unwrap();
        assert_eq!(px(&frame, 32, 32), [160, 60, 80, 255]);
        assert_eq!(px(&frame, 0, 0), [80, 60, 80, 255]);
        let mut png = Vec::new();
        export_sequence(
            &reloaded,
            &cache,
            0,
            1,
            (64, 64),
            |_, bytes| {
                png = bytes;
                Ok(())
            },
            |_, _| true,
        )
        .unwrap();
        assert_eq!(Decoded::from_bytes(&png).unwrap().rgba, frame.rgba);
    }
}

#[test]
fn lightbox_grades_lower_shot_even_if_another_track_covers_it() {
    use picasso_color::ColorGrade;
    let mut p = Project::new("Overlapping shots");
    p.width = 64;
    p.height = 64;
    let mut s = Session::new(p);
    let (_, lower) = place(
        &mut s,
        0,
        MediaSource::Solid {
            rgb: [80, 100, 120],
        },
    );
    place(&mut s, 1, MediaSource::Solid { rgb: [30, 200, 80] });
    s.dispatch(Command::SetGrade {
        clip: lower,
        node: 0,
        grade: ColorGrade {
            gain: [2.0; 3],
            ..Default::default()
        },
    })
    .unwrap();
    let cache = MediaCache::new();
    let (_, lower) = s.project().clip(lower).unwrap();
    let (frame, exact) = picasso_render::render_clip_thumbnail_exact(
        s.project(),
        lower,
        &cache,
        lower.start,
        64,
        64,
    )
    .unwrap();
    assert!(exact);
    assert_eq!(px(&frame, 32, 32), [160, 200, 240, 255]);
    let full = render_frame(s.project(), &cache, 0, 64, 64).unwrap();
    assert_eq!(px(&full, 32, 32), [30, 200, 80, 255]);
}

#[test]
fn free_corner_pin_and_mesh_warper_render_saved_project_and_export() {
    for kind in [EffectKind::FreeCornerPin, EffectKind::MeshWarper] {
        let mut p = Project::new("Warp fixture");
        p.width = 64;
        p.height = 64;
        let mut s = Session::new(p);
        place(&mut s, 0, MediaSource::Solid { rgb: [10, 20, 220] });
        let (media, clip) = place(
            &mut s,
            1,
            MediaSource::Image {
                path: "warp-fixture.png".into(),
            },
        );
        let rgba = (0..64 * 64)
            .flat_map(|i| {
                if i % 64 < 32 {
                    [210, 30, 20, 255]
                } else {
                    [15, 190, 40, 255]
                }
            })
            .collect();
        let mut cache = MediaCache::new();
        cache.insert(
            media,
            Decoded {
                width: 64,
                height: 64,
                rgba,
            },
        );
        let before = render_frame(s.project(), &cache, 0, 64, 64).unwrap();
        let mut e = Effect::new(kind);
        if kind == EffectKind::FreeCornerPin {
            assert!(e.set_warp_vertex(0, [0.25, 0.2]));
        } else {
            assert!(e.set_warp_vertex(4, [0.7, 0.5]));
        }
        set(&mut s, clip, e);
        let reloaded = Project::from_json(&s.project().to_json().unwrap()).unwrap();
        assert_eq!(reloaded.clip(clip).unwrap().1.effects[0], e);
        let f = render_frame(&reloaded, &cache, 0, 64, 64).unwrap();
        assert_ne!(before.rgba, f.rgba);
        if kind == EffectKind::FreeCornerPin {
            assert_eq!(px(&f, 0, 0), [10, 20, 220, 255]);
            assert_eq!(px(&f, 61, 61), [15, 190, 40, 255]);
        } else {
            assert_eq!(px(&before, 39, 32), [15, 190, 40, 255]);
            assert_eq!(px(&f, 39, 32), [210, 30, 20, 255]);
        }
        let mut png = Vec::new();
        export_sequence(
            &reloaded,
            &cache,
            0,
            1,
            (64, 64),
            |_, bytes| {
                png = bytes;
                Ok(())
            },
            |_, _| true,
        )
        .unwrap();
        assert_eq!(Decoded::from_bytes(&png).unwrap().rgba, f.rgba);
        assert!(s.undo());
        assert_eq!(
            render_frame(s.project(), &cache, 0, 64, 64).unwrap().rgba,
            before.rgba
        );
        assert!(s.redo());
        assert_eq!(
            render_frame(s.project(), &cache, 0, 64, 64).unwrap().rgba,
            f.rgba
        );
    }
}

#[test]
fn expanded_settings_keyframe_and_render_saved_project_through_deliver() {
    use picasso_core::{EffectProperty as P, KeyParam};
    let mut p = Project::new("Animated tilt shift");
    p.width = 128;
    p.height = 128;
    let mut s = Session::new(p);
    let (media, clip) = place(
        &mut s,
        0,
        MediaSource::Image {
            path: "detail-grid.png".into(),
        },
    );
    let rgba = (0..128 * 128)
        .flat_map(|i| {
            if (i / 128 + i % 128) % 2 == 0 {
                [250, 230, 200, 255]
            } else {
                [10, 20, 30, 255]
            }
        })
        .collect();
    let mut cache = MediaCache::new();
    cache.insert(
        media,
        Decoded {
            width: 128,
            height: 128,
            rgba,
        },
    );
    let mut e = Effect::new(EffectKind::TiltShift);
    e.amount = 100.;
    P::Param(0).set(&mut e, 100.);
    P::Param(3).set(&mut e, 30.);
    P::Param(4).set(&mut e, 20.);
    set(&mut s, clip, e);
    let param = KeyParam::Effect {
        index: 0,
        property: P::Param(2),
    };
    for (at, value) in [(0, 0.25), (10, 0.75)] {
        s.dispatch(Command::SetKeyframe {
            clip,
            param,
            at,
            value: Some(value),
            ease: false,
        })
        .unwrap();
    }
    let p = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    let c = p.clip(clip).unwrap().1;
    assert!((P::Param(2).get(c.effect_at(0, 5).unwrap()) - 0.5).abs() < 0.0001);
    let first = render_frame(&p, &cache, 0, 128, 128).unwrap();
    let last = render_frame(&p, &cache, 10, 128, 128).unwrap();
    assert_ne!(first.rgba, last.rgba);
    let top_first = px(&first, 64, 32)[0];
    let top_last = px(&last, 64, 32)[0];
    assert!(
        top_first > 200 && top_last < 180,
        "sharp region actually follows keyframed band: {top_first} {top_last}"
    );
    let mut png = Vec::new();
    export_sequence(
        &p,
        &cache,
        10,
        11,
        (128, 128),
        |_, bytes| {
            png = bytes;
            Ok(())
        },
        |_, _| true,
    )
    .unwrap();
    assert_eq!(Decoded::from_bytes(&png).unwrap().rgba, last.rgba);

    // High-value spatial parameters must not be truncated to the former generic ±360 range.
    s.dispatch(Command::AddEffect {
        clip,
        kind: EffectKind::LensFlare,
    })
    .unwrap();
    let x = KeyParam::Effect {
        index: 1,
        property: P::Param(0),
    };
    s.dispatch(Command::SetKeyframe {
        clip,
        param: x,
        at: 0,
        value: Some(1000.),
        ease: false,
    })
    .unwrap();
    s.dispatch(Command::SetKeyframe {
        clip,
        param: x,
        at: 10,
        value: Some(-1200.),
        ease: false,
    })
    .unwrap();
    let loaded = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    let c = loaded.clip(clip).unwrap().1;
    assert_eq!(P::Param(0).get(c.effect_at(1, 0).unwrap()), 1000.);
    assert_eq!(P::Param(0).get(c.effect_at(1, 10).unwrap()), -1200.);
    assert!(P::Param(8).descriptor(EffectKind::LensFlare).is_none());
}

#[test]
fn professional_color_palettes_match_preview_export_and_saved_project() {
    use picasso_color::{ColorGrade, NodeKeyOutput};
    let mut p = Project::new("Professional Color");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    let (_, clip) = place(&mut s, 0, MediaSource::Solid { rgb: [190, 80, 54] });
    let cache = MediaCache::new();
    let baseline = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    let mut cases = Vec::new();
    let mut g = ColorGrade::default();
    g.log.midtones = [0.6, -0.3, 0.2];
    cases.push(g);
    let mut g = ColorGrade::default();
    g.tonal.exposure = 0.8;
    g.tonal.zones[2].saturation = 0.3;
    cases.push(g);
    let mut g = ColorGrade::default();
    g.mixer.monochrome = true;
    cases.push(g);
    let mut g = ColorGrade::default();
    g.hue_warp.set_point(2, 0, [55., 0.6]);
    g.hue_warp.set_point(1, 0, [45., 0.45]);
    cases.push(g);
    cases.push(ColorGrade {
        gain: [1.6; 3],
        key_output: NodeKeyOutput { gain: 50., offset: 0., invert: false },
        ..ColorGrade::default()
    });
    for (i, g) in cases.into_iter().enumerate() {
        s.dispatch(Command::SetGrade {
            clip,
            node: 0,
            grade: g.clone(),
        })
        .unwrap();
        let preview = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
        assert_ne!(
            preview.rgba, baseline.rgba,
            "palette {i} must actually change image"
        );
        let restored = Project::from_json(&s.project().to_json().unwrap()).unwrap();
        assert_eq!(restored.clip(clip).unwrap().1.grade, g.sanitized());
        let mut png = Vec::new();
        export_sequence(
            &restored,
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
        assert_eq!(
            Decoded::from_bytes(&png).unwrap().rgba,
            preview.rgba,
            "palette {i} must export exactly what viewer renders"
        );
        assert!(s.undo());
        assert_eq!(
            render_frame(s.project(), &cache, 0, 32, 32).unwrap().rgba,
            baseline.rgba
        );
    }
}

#[test]
fn static_subject_matte_is_rendered_and_exported_without_model_file() {
    use picasso_color::{ColorGrade, PowerWindow};
    let mut p = Project::new("Static foreground matte");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    let (_, clip) = place(&mut s, 0, MediaSource::Solid { rgb: [70, 80, 90] });
    let mut data = vec![0; 320 * 320];
    for row in data.chunks_exact_mut(320) {
        row[..160].fill(255);
    }
    let grade = ColorGrade {
        gain: [2.; 3],
        windows: vec![PowerWindow::from_subject_matte(data).unwrap()],
        ..Default::default()
    };
    s.dispatch(Command::SetGrade {
        clip,
        node: 0,
        grade,
    })
    .unwrap();
    let restored = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    let cache = MediaCache::new();
    let preview = render_frame(&restored, &cache, 0, 32, 32).unwrap();
    assert_eq!(px(&preview, 2, 16), [140, 160, 180, 255]);
    assert_eq!(px(&preview, 29, 16), [70, 80, 90, 255]);
    let mut png = Vec::new();
    export_sequence(
        &restored,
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
