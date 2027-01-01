//! The real Picasso executable is the worker, not a stand-in. The original C reference filter
//! runs through the exact shared timeline compositor and the final PNG sequence exporter.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use picasso_core::{
    project::OpenFxEffect, ClipId, Command, MediaSource, Outcome, Project, Session,
};
use picasso_render::{openfx::OpenFxInspection, MediaCache, RenderError};
use std::{path::PathBuf, process::Command as SystemCommand};

struct Fixture {
    root: PathBuf,
    binary: PathBuf,
}
impl Fixture {
    fn compile() -> Self {
        Self::compile_context(false)
    }
    fn compile_context(general: bool) -> Self {
        Self::compile_mode(general, None)
    }
    fn compile_mode(general: bool, depth: Option<picasso_ofx::cpu::PixelDepth>) -> Self {
        Self::compile_extended(general, depth, false)
    }
    fn compile_extended(
        general: bool,
        depth: Option<picasso_ofx::cpu::PixelDepth>,
        temporal: bool,
    ) -> Self {
        Self::compile_all(general, depth, temporal, None)
    }
    fn compile_all(
        general: bool,
        depth: Option<picasso_ofx::cpu::PixelDepth>,
        temporal: bool,
        aux: Option<bool>,
    ) -> Self {
        Self::compile_flags(general,depth,temporal,aux,&[])
    }
    fn compile_flags(general:bool,depth:Option<picasso_ofx::cpu::PixelDepth>,temporal:bool,aux:Option<bool>,flags:&[&str])->Self {
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "picasso-ofx-studio-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&root).expect("scratch folder");
        let binary = root.join("Reference.ofx");
        let fixture = Self { root, binary };
        let ofx = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../crates/picasso-ofx");
        let mut compiler = SystemCommand::new("gcc");
        compiler.args(flags);
        compiler.args([
            "-shared", "-fPIC", "-std=c11", "-Wall", "-Wextra", "-Werror",
        ]);
        if general {
            compiler.arg("-DREFERENCE_GENERAL_ONLY");
        }
        if temporal {
            compiler.arg("-DREFERENCE_TEMPORAL_ONLY");
        }
        if let Some(optional) = aux {
            compiler.arg(if optional {
                "-DREFERENCE_AUXILIARY_OPTIONAL"
            } else {
                "-DREFERENCE_AUXILIARY_REQUIRED"
            });
        }
        match depth {
            Some(picasso_ofx::cpu::PixelDepth::Short) => {
                compiler.arg("-DREFERENCE_SHORT_ONLY");
            }
            Some(picasso_ofx::cpu::PixelDepth::Float) => {
                compiler.arg("-DREFERENCE_FLOAT_ONLY");
            }
            _ => {}
        }
        assert!(compiler
            .arg("-I")
            .arg(ofx.join("vendor/include"))
            .arg(ofx.join("tests/cpu_filter.c"))
            .arg("-o")
            .arg(&fixture.binary)
            .status()
            .expect("compile reference plugin")
            .success());
        fixture
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn project_with_effect() -> (Session, ClipId, OpenFxEffect) {
    let mut project = Project::new("OpenFX timeline");
    let track = project.tracks[0].id;
    let Outcome::Media(media) = (Command::AddMedia {
        name: "Fixture".into(),
        source: MediaSource::Solid { rgb: [32, 64, 96] },
        length: None,
        default_duration: 4,
    })
    .apply(&mut project)
    .unwrap() else {
        panic!("media")
    };
    let Outcome::Clip(clip) = (Command::AddClip {
        track,
        media,
        start: 0,
        duration: Some(4),
        with_sound: false,
    })
    .apply(&mut project)
    .unwrap() else {
        panic!("clip")
    };
    let effect = OpenFxEffect {
        identifier: "org.picasso.reference.invert".into(),
        version_major: 1,
        enabled: true,
        parameters: Default::default(),
        animation: Default::default(),
        auxiliary: None,
    };
    (Session::new(project), clip, effect)
}

#[test]
fn general_only_plugin_through_actual_studio_worker_preview_export_and_saved_project() {
    use picasso_ofx::cpu::EffectContext;
    let fixture = Fixture::compile_context(true);
    let (mut session, clip, mut effect) = project_with_effect();
    effect.identifier = "org.picasso.reference.general-invert".into();
    effect.parameters.insert("mix".into(), 0.5);
    session
        .dispatch(Command::SetOpenFxEffects {
            clip,
            effects: vec![effect.clone()],
        })
        .unwrap();
    let cache = MediaCache::new();
    let executable = std::path::Path::new(env!("CARGO_BIN_EXE_picasso-suite"));
    assert!(matches!(
        picasso_render::render_frame(session.project(), &cache.blocking(), 1, 4, 3),
        Err(RenderError::OpenFx(_))
    ));
    assert_eq!(
        cache
            .openfx()
            .register(OpenFxInspection::inspect(executable, &fixture.binary).unwrap())
            .unwrap(),
        1
    );
    let metadata = cache.openfx().description(&effect).unwrap();
    assert_eq!(metadata.context, EffectContext::General);
    let preview = picasso_render::render_frame(session.project(), &cache, 1, 4, 3).unwrap();
    assert_eq!(&preview.rgba[..4], &[128, 128, 128, 255]);
    let saved = Project::from_json(&session.project().to_json().unwrap()).unwrap();
    let mut png = Vec::new();
    picasso_render::export_sequence(
        &saved,
        &cache.blocking(),
        1,
        2,
        (4, 3),
        |_, bytes| {
            png = bytes;
            Ok(())
        },
        |_, _| true,
    )
    .unwrap();
    assert_eq!(
        image::load_from_memory(&png)
            .unwrap()
            .into_rgba8()
            .into_raw(),
        preview.rgba
    );
    let reopened = MediaCache::new();
    assert!(matches!(
        picasso_render::render_frame(&saved, &reopened.blocking(), 1, 4, 3),
        Err(RenderError::OpenFx(_))
    ));
}

#[test]
fn short_and_float_only_plugins_render_actual_studio_preview_and_export() {
    use picasso_ofx::cpu::PixelDepth;
    let executable = std::path::Path::new(env!("CARGO_BIN_EXE_picasso-suite"));
    for (depth, identifier) in [
        (PixelDepth::Short, "org.picasso.reference.short-invert"),
        (PixelDepth::Float, "org.picasso.reference.float-invert"),
    ] {
        let fixture = Fixture::compile_mode(false, Some(depth));
        let (mut session, clip, mut effect) = project_with_effect();
        effect.identifier = identifier.into();
        effect.parameters.insert("mix".into(), 0.5);
        effect.parameters.insert("offset".into(), 5.0);
        session
            .dispatch(Command::SetOpenFxEffects {
                clip,
                effects: vec![effect.clone()],
            })
            .unwrap();
        let cache = MediaCache::new();
        assert!(matches!(
            picasso_render::render_frame(session.project(), &cache.blocking(), 1, 4, 3),
            Err(RenderError::OpenFx(_))
        ));
        assert_eq!(
            cache
                .openfx()
                .register(OpenFxInspection::inspect(executable, &fixture.binary).unwrap())
                .unwrap(),
            1
        );
        assert_eq!(
            cache.openfx().description(&effect).unwrap().pixel_depth,
            depth
        );
        let preview = picasso_render::render_frame(session.project(), &cache, 1, 4, 3).unwrap();
        // Half-byte ties can round to either adjacent integer in the plugin's native
        // float/short arithmetic. Alpha and export must still be exact.
        assert!(
            preview.rgba[..3].iter().all(|v| v.abs_diff(133) <= 1),
            "{depth:?}: {:?}",
            &preview.rgba[..4]
        );
        assert_eq!(preview.rgba[3], 255);
        let saved = Project::from_json(&session.project().to_json().unwrap()).unwrap();
        let mut png = Vec::new();
        picasso_render::export_sequence(
            &saved,
            &cache.blocking(),
            1,
            2,
            (4, 3),
            |_, bytes| {
                png = bytes;
                Ok(())
            },
            |_, _| true,
        )
        .unwrap();
        assert_eq!(
            image::load_from_memory(&png)
                .unwrap()
                .into_rgba8()
                .into_raw(),
            preview.rgba
        );
    }
}

#[test]
fn actual_studio_worker_filters_preview_and_final_export_and_roundtrips_project() {
    let fixture = Fixture::compile();
    let (mut session, clip, effect) = project_with_effect();
    let cache = MediaCache::new();
    let base = picasso_render::render_frame(session.project(), &cache, 1, 4, 3).unwrap();
    assert_eq!(&base.rgba[..4], &[32, 64, 96, 255]);
    let old_text = session.project().to_json().unwrap();
    assert!(!old_text.contains("ofx_effects"));
    assert!(Project::from_json(&old_text)
        .unwrap()
        .clip(clip)
        .unwrap()
        .1
        .ofx_effects
        .is_empty());
    assert!(session
        .dispatch(Command::SetOpenFxEffects {
            clip,
            effects: vec![effect.clone(); picasso_core::project::MAX_OPENFX_EFFECTS + 1],
        })
        .is_err());
    assert_eq!(session.project().to_json().unwrap(), old_text);
    session
        .dispatch(Command::SetOpenFxEffects {
            clip,
            effects: vec![effect.clone()],
        })
        .unwrap();
    let text = session.project().to_json().unwrap();
    let hostile = text.replace(
        "\"identifier\": \"org.picasso.reference.invert\"",
        "\"identifier\": \"org.picasso.reference.invert\", \"binary\": \"/untrusted/native.ofx\"",
    );
    assert_ne!(hostile, text);
    assert!(Project::from_json(&hostile).is_err());
    assert!(!text.contains(&fixture.binary.to_string_lossy().to_string()));
    assert_eq!(
        Project::from_json(&text)
            .unwrap()
            .clip(clip)
            .unwrap()
            .1
            .ofx_effects,
        vec![effect.clone()]
    );

    // Loading an arbitrary project cannot approve native code. Preview is clearly non-final,
    // and no blocking render silently writes pixels without an enabled requested plugin.
    let (bypassed, exact) =
        picasso_render::render_frame_exact(session.project(), &cache, 1, 4, 3).unwrap();
    assert!(!exact);
    assert_eq!(bypassed, base);
    assert!(matches!(
        picasso_render::render_frame(session.project(), &cache.blocking(), 1, 4, 3),
        Err(RenderError::OpenFx(_))
    ));

    let executable = std::path::Path::new(env!("CARGO_BIN_EXE_picasso-suite"));
    let inspection =
        OpenFxInspection::inspect(executable, &fixture.binary).expect("inspect via studio");
    assert_eq!(cache.openfx().register(inspection).unwrap(), 1);
    let description = cache.openfx().description(&effect).unwrap();
    assert_eq!(description.parameters.len(), 4);
    let (filtered, exact) =
        picasso_render::render_frame_exact(session.project(), &cache, 1, 4, 3).unwrap();
    assert!(
        !exact,
        "session-specific plugin frames must not enter persistent cache"
    );
    assert_eq!(&filtered.rgba[..4], &[223, 191, 159, 255]);
    let mut exported = None;
    assert_eq!(
        picasso_render::export_sequence(
            session.project(),
            &cache,
            1,
            2,
            (4, 3),
            |frame, bytes| {
                assert_eq!(frame, 1);
                exported = Some(bytes);
                Ok(())
            },
            |done, total| done <= total
        )
        .unwrap(),
        1
    );
    let png = image::load_from_memory(&exported.unwrap())
        .unwrap()
        .into_rgba8();
    assert_eq!(&png.into_raw(), &filtered.rgba);

    let mut half = effect.clone();
    half.parameters.insert("mix".into(), 0.5);
    session
        .dispatch(Command::SetOpenFxEffects {
            clip,
            effects: vec![half],
        })
        .unwrap();
    let gray = picasso_render::render_frame(session.project(), &cache, 1, 4, 3).unwrap();
    assert_eq!(&gray.rgba[..4], &[128, 128, 128, 255]);
    assert!(session.undo());
    assert_eq!(
        picasso_render::render_frame(session.project(), &cache, 1, 4, 3).unwrap(),
        filtered
    );

    // A compound's actual timeline still renders its nested OFX filter; its raw source/thumbnail
    // representations do not start a slow native worker on the UI thread.
    let Outcome::Clip(compound) = session
        .dispatch(Command::CreateCompound {
            clips: vec![clip],
            name: "Nested OFX".into(),
        })
        .unwrap()
    else {
        panic!("compound")
    };
    assert_eq!(
        picasso_render::render_frame(session.project(), &cache.blocking(), 1, 4, 3).unwrap(),
        filtered
    );
    let media = session.project().clip(compound).unwrap().1.media;
    let item = session.project().media(media).unwrap();
    assert_eq!(
        picasso_render::render_thumbnail(session.project(), item, &cache, 4, 3).unwrap(),
        base
    );
    assert_eq!(
        picasso_render::render_media_frame(session.project(), item, &cache, 1, 4, 3).unwrap(),
        base
    );
    assert!(session.undo());

    // Host-driven keyframes sample the same native plugin per timeline frame. Choice values
    // hold while Double values interpolate, and trimming/splitting keeps the exact curve.
    let mut animated = effect.clone();
    animated.set_key("mix", 0, 0.0).unwrap();
    animated.set_key("mix", 3, 1.0).unwrap();
    animated.set_key("channels", 0, 0.0).unwrap();
    animated.set_key("channels", 2, 1.0).unwrap();
    assert!(animated.set_key("mix", 1, f64::NAN).is_err());
    session
        .dispatch(Command::SetOpenFxEffects {
            clip,
            effects: vec![animated.clone()],
        })
        .unwrap();
    assert_eq!(
        Project::from_json(&session.project().to_json().unwrap())
            .unwrap()
            .clip(clip)
            .unwrap()
            .1
            .ofx_effects,
        vec![animated]
    );
    let rendered: Vec<_> = (0..4)
        .map(|at| {
            picasso_render::render_frame(session.project(), &cache.blocking(), at, 4, 3).unwrap()
        })
        .collect();
    assert_eq!(rendered[0], base);
    assert_eq!(&rendered[1].rgba[..4], &[96, 106, 117, 255]);
    assert_eq!(&rendered[2].rgba[..4], &[159, 64, 96, 255]);
    assert_eq!(&rendered[3].rgba[..4], &[223, 64, 96, 255]);
    assert!(matches!(
        session.dispatch(Command::Split { clip, at: 2 }).unwrap(),
        Outcome::Split(_, _)
    ));
    for (at, wanted) in rendered.iter().enumerate() {
        assert_eq!(
            &picasso_render::render_frame(session.project(), &cache.blocking(), at as u64, 4, 3)
                .unwrap(),
            wanted,
            "animation survives split at frame {at}"
        );
    }
    let mut count = 0;
    picasso_render::export_sequence(
        session.project(),
        &cache,
        0,
        4,
        (4, 3),
        |at, bytes| {
            assert_eq!(
                image::load_from_memory(&bytes)
                    .unwrap()
                    .into_rgba8()
                    .into_raw(),
                rendered[at as usize].rgba
            );
            count += 1;
            Ok(())
        },
        |_, _| true,
    )
    .unwrap();
    assert_eq!(count, 4);
    assert!(session.undo());
    assert!(session.undo());

    // Corrupt parameter values fail the worker and are quarantined. The preview remains usable;
    // the exporter reports the failure and never emits a silently bypassed frame.
    let mut bad = effect.clone();
    bad.parameters.insert("not_a_real_parameter".into(), 1.0);
    session
        .dispatch(Command::SetOpenFxEffects {
            clip,
            effects: vec![bad],
        })
        .unwrap();
    let failed = picasso_render::render_frame(session.project(), &cache, 1, 4, 3).unwrap();
    assert_eq!(failed, base);
    assert!(cache.openfx().problem(&effect).is_some());
    let mut written = false;
    assert!(matches!(
        picasso_render::export_sequence(
            session.project(),
            &cache,
            1,
            2,
            (4, 3),
            |_, _| {
                written = true;
                Ok(())
            },
            |_, _| true
        ),
        Err(RenderError::OpenFx(_))
    ));
    assert!(!written);
    assert!(session.undo());
    cache.openfx().retry(&effect);
    assert_eq!(
        picasso_render::render_frame(session.project(), &cache, 1, 4, 3).unwrap(),
        filtered
    );

    // Replacing an authorized file after inspection is refused before running it again.
    std::fs::write(&fixture.binary, b"no longer the same native binary").unwrap();
    let result = picasso_render::render_frame(session.project(), &cache.blocking(), 1, 4, 3);
    assert!(matches!(result, Err(RenderError::OpenFx(ref e)) if e.contains("changed")));
}

#[test]
fn actual_studio_temporal_uses_prior_native_stage_neighbors_preview_and_export() {
    use picasso_ofx::cpu::PixelDepth;
    for depth in [PixelDepth::Byte, PixelDepth::Short, PixelDepth::Float] {
        let regular = Fixture::compile();
        let temporal = Fixture::compile_extended(false, Some(depth), true);
        let (mut session, clip, mut prior) = project_with_effect();
        prior.set_key("mix", 0, 0.).unwrap();
        prior.set_key("mix", 1, 0.).unwrap();
        prior.set_key("mix", 2, 1.).unwrap();
        prior.set_key("mix", 3, 1.).unwrap();
        let mut second = prior.clone();
        second.identifier = "org.picasso.reference.temporal-average".into();
        second.animation.clear();
        session
            .dispatch(Command::SetOpenFxEffects {
                clip,
                effects: vec![prior, second.clone()],
            })
            .unwrap();
        let cache = MediaCache::new();
        let executable = std::path::Path::new(env!("CARGO_BIN_EXE_picasso-suite"));
        for fixture in [&regular, &temporal] {
            cache
                .openfx()
                .register(OpenFxInspection::inspect(executable, &fixture.binary).unwrap())
                .unwrap();
        }
        let metadata = cache.openfx().description(&second).unwrap();
        assert_eq!(metadata.pixel_depth, depth);
        assert!(metadata.temporal_access);
        // Static media itself is [32,64,96]. The native first stage animates to inverted [223,191,159].
        // At time one its neighbors are different because the preceding stage is evaluated at each sample.
        for (frame, expected) in [
            (0, [32, 64, 96]),
            (1, [128, 128, 128]),
            (2, [128, 128, 128]),
            (3, [223, 191, 159]),
        ] {
            let picture =
                picasso_render::render_frame(session.project(), &cache, frame, 4, 3).unwrap();
            // Float/short normalization can quantize halfway by one code value.
            for i in 0..3 {
                assert!(
                    (i16::from(picture.rgba[i]) - expected[i] as i16).abs() <= 1,
                    "{depth:?} time {frame}: {:?}",
                    &picture.rgba[..4]
                );
            }
        }
        let saved = Project::from_json(&session.project().to_json().unwrap()).unwrap();
        let mut png = Vec::new();
        picasso_render::export_sequence(
            &saved,
            &cache.blocking(),
            1,
            2,
            (4, 3),
            |_, bytes| {
                png = bytes;
                Ok(())
            },
            |_, _| true,
        )
        .unwrap();
        let rendered = image::load_from_memory(&png).unwrap().into_rgba8();
        assert!(rendered.as_raw()[..3]
            .iter()
            .all(|&v| (i16::from(v) - 128).abs() <= 1));
        // Two temporal stages expand required source frames but preserve stage order.
        let mut effects = saved.tracks[0].clips[0].ofx_effects.clone();
        effects.push(second);
        session
            .dispatch(Command::SetOpenFxEffects { clip, effects })
            .unwrap();
        let frame =
            picasso_render::render_frame(session.project(), &cache.blocking(), 1, 4, 3).unwrap();
        // First temporal stage yields original at 0 and approx gray at 2; second averages those.
        assert!(
            (i16::from(frame.rgba[0]) - 80).abs() <= 1,
            "{depth:?} {:?}",
            &frame.rgba[..4]
        );
    }
}

#[test]
fn actual_studio_temporal_adjustment_uses_composited_earlier_plugin_at_neighbors() {
    let regular = Fixture::compile();
    let temporal = Fixture::compile_extended(false, None, true);
    let (mut session, clip, mut prior) = project_with_effect();
    prior.set_key("mix", 0, 0.).unwrap();
    prior.set_key("mix", 1, 0.).unwrap();
    prior.set_key("mix", 2, 1.).unwrap();
    session
        .dispatch(Command::SetOpenFxEffects {
            clip,
            effects: vec![prior.clone()],
        })
        .unwrap();
    let Outcome::Clip(adjustment) = session
        .dispatch(Command::CreateEffectsClip {
            start: 0,
            name: "Temporal test adjustment".into(),
        })
        .unwrap()
    else {
        panic!("adjustment")
    };
    prior.identifier = "org.picasso.reference.temporal-average".into();
    prior.animation.clear();
    session
        .dispatch(Command::SetOpenFxEffects {
            clip: adjustment,
            effects: vec![prior],
        })
        .unwrap();
    let cache = MediaCache::new();
    let executable = std::path::Path::new(env!("CARGO_BIN_EXE_picasso-suite"));
    for fixture in [&regular, &temporal] {
        cache
            .openfx()
            .register(OpenFxInspection::inspect(executable, &fixture.binary).unwrap())
            .unwrap();
    }
    for cache in [cache.clone(), cache.blocking()] {
        let picture = picasso_render::render_frame(session.project(), &cache, 1, 4, 3).unwrap();
        assert_eq!(&picture.rgba[..4], &[128, 128, 128, 255]);
    }
}

#[test]
fn actual_studio_general_auxiliary_still_is_persisted_alpha_composited_and_exported() {
    use picasso_core::project::OpenFxAuxiliary;
    use picasso_ofx::cpu::PixelDepth;
    for (depth, optional) in [
        (PixelDepth::Byte, false),
        (PixelDepth::Short, false),
        (PixelDepth::Float, true),
    ] {
        let fixture = Fixture::compile_all(false, Some(depth), false, Some(optional));
        let (mut session, clip, mut effect) = project_with_effect();
        effect.identifier = if optional {
            "org.picasso.reference.auxiliary-optional"
        } else {
            "org.picasso.reference.auxiliary-required"
        }
        .into();
        let mut pixels = vec![132u8, 164, 196, 128].repeat(8);
        pixels.extend([200u8, 0, 20, 255].repeat(4));
        let path = fixture.root.join("actual-overlay.png");
        image::save_buffer(&path, &pixels, 4, 3, image::ColorType::Rgba8).unwrap();
        let Outcome::Media(media) = session
            .dispatch(Command::AddMedia {
                name: "Explicit Overlay PNG".into(),
                source: MediaSource::Image {
                    path: path.to_string_lossy().into_owned(),
                },
                length: None,
                default_duration: 4,
            })
            .unwrap()
        else {
            panic!("media")
        };
        let mut cache = MediaCache::new();
        cache.insert(
            media,
            picasso_render::Decoded::from_bytes(&std::fs::read(path).unwrap()).unwrap(),
        );
        let exe = std::path::Path::new(env!("CARGO_BIN_EXE_picasso-suite"));
        cache
            .openfx()
            .register(OpenFxInspection::inspect(exe, &fixture.binary).unwrap())
            .unwrap();
        session
            .dispatch(Command::SetOpenFxEffects {
                clip,
                effects: vec![effect.clone()],
            })
            .unwrap();
        let disconnected =
            picasso_render::render_frame(session.project(), &cache.blocking(), 1, 4, 3);
        if optional {
            assert_eq!(&disconnected.unwrap().rgba[..4], &[32, 64, 96, 255]);
        } else {
            assert!(matches!(disconnected, Err(RenderError::OpenFx(_))));
        }
        // Non-image assets cannot be routed even by a direct command, without UI.
        let bad_media = session.project().clip(clip).unwrap().1.media;
        let mut bad = effect.clone();
        bad.auxiliary = Some(OpenFxAuxiliary {
            name: "Overlay".into(),
            media: bad_media,
        });
        assert!(session
            .dispatch(Command::SetOpenFxEffects {
                clip,
                effects: vec![bad]
            })
            .is_err());
        effect.auxiliary = Some(OpenFxAuxiliary {
            name: "Overlay".into(),
            media,
        });
        session
            .dispatch(Command::SetOpenFxEffects {
                clip,
                effects: vec![effect],
            })
            .unwrap();
        assert!(session.project().uses_media(media));
        assert!(session.project().media_used().contains(&media));
        assert!(session.dispatch(Command::RemoveMedia { media }).is_err());
        let saved = Project::from_json(&session.project().to_json().unwrap()).unwrap();
        let preview = picasso_render::render_frame(&saved, &cache, 1, 4, 3).unwrap();
        for (i, want) in [82, 114, 146].iter().enumerate() {
            assert!(
                (i16::from(preview.rgba[i]) - *want).abs() <= 1,
                "{depth:?} {:?}",
                &preview.rgba[..4]
            );
        }
        assert_eq!(&preview.rgba[32..36], &[200, 0, 20, 255]);
        let mut png = Vec::new();
        picasso_render::export_sequence(
            &saved,
            &cache.blocking(),
            1,
            2,
            (4, 3),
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
        // A selected but offline auxiliary never invents transparent placeholder pixels in export.
        cache.remove(media);
        assert!(matches!(
            picasso_render::render_frame(&saved, &cache.blocking(), 1, 4, 3),
            Err(RenderError::OpenFx(_))
        ));
        // Reload still requires explicit plugin approval, route alone grants no native execution.
        assert!(matches!(
            picasso_render::render_frame(&saved, &MediaCache::new().blocking(), 1, 4, 3),
            Err(RenderError::OpenFx(_))
        ));
    }
}

#[test]
fn actual_studio_combined_temporal_and_auxiliary_still_use_animated_prefix_preview_and_export() {
    use picasso_core::project::OpenFxAuxiliary;
    use picasso_ofx::cpu::PixelDepth;
    let regular=Fixture::compile();
    for depth in [PixelDepth::Byte,PixelDepth::Short,PixelDepth::Float] {
        let fixture=Fixture::compile_all(false,Some(depth),true,Some(false));
        let (mut session,clip,mut prior)=project_with_effect();
        prior.set_key("mix",0,0.).unwrap();prior.set_key("mix",1,0.).unwrap();prior.set_key("mix",2,1.).unwrap();prior.set_key("mix",3,1.).unwrap();
        let path=fixture.root.join("combined-overlay.png");
        image::save_buffer(&path,&[220u8,36,80,128].repeat(12),4,3,image::ColorType::Rgba8).unwrap();
        let Outcome::Media(media)=session.dispatch(Command::AddMedia{name:"Temporal Overlay".into(),source:MediaSource::Image{path:path.to_string_lossy().into_owned()},length:None,default_duration:4}).unwrap() else {panic!("media")};
        let mut effect=prior.clone();effect.identifier="org.picasso.reference.auxiliary-required".into();effect.animation.clear();effect.auxiliary=Some(OpenFxAuxiliary{name:"Overlay".into(),media});
        session.dispatch(Command::SetOpenFxEffects{clip,effects:vec![prior,effect.clone()]}).unwrap();
        let mut cache=MediaCache::new();cache.insert(media,picasso_render::Decoded::from_bytes(&std::fs::read(path).unwrap()).unwrap());
        let exe=std::path::Path::new(env!("CARGO_BIN_EXE_picasso-suite"));
        for f in [&regular,&fixture] {cache.openfx().register(OpenFxInspection::inspect(exe,&f.binary).unwrap()).unwrap();}
        let description=cache.openfx().description(&effect).unwrap();assert!(description.temporal_access);assert_eq!(description.pixel_depth,depth);assert!(description.auxiliary_input.is_some());
        let saved=Project::from_json(&session.project().to_json().unwrap()).unwrap();
        // Source neighbors differ because the preceding filter is animated at each sample.
        // Their approximately gray average is composited with the actual half-alpha still.
        let preview=picasso_render::render_frame(&saved,&cache,1,4,3).unwrap();
        for (i,want) in [174,82,104,255].iter().enumerate(){assert!((i16::from(preview.rgba[i])-want).abs()<=1,"{depth:?} {:?}",&preview.rgba[..4]);}
        let mut png=Vec::new();picasso_render::export_sequence(&saved,&cache.blocking(),1,2,(4,3),|_,bytes|{png=bytes;Ok(())},|_,_|true).unwrap();
        assert_eq!(image::load_from_memory(&png).unwrap().into_rgba8().as_raw(),&preview.rgba);
        cache.remove(media);assert!(matches!(picasso_render::render_frame(&saved,&cache.blocking(),1,4,3),Err(RenderError::OpenFx(_))));
        assert!(matches!(picasso_render::render_frame(&saved,&MediaCache::new().blocking(),1,4,3),Err(RenderError::OpenFx(_))));
    }
}

#[test]
fn actual_studio_premultiplied_output_alpha_composites_once_and_exports() {
    use picasso_ofx::cpu::PixelDepth;
    for depth in [PixelDepth::Byte,PixelDepth::Short,PixelDepth::Float] {
        for (premult,flag,name) in [(true,"-DREFERENCE_PREMULT_OUTPUT","org.picasso.reference.premult-output"),(false,"-DREFERENCE_OPAQUE_OUTPUT","org.picasso.reference.opaque-output")] {
            let fixture=Fixture::compile_flags(false,Some(depth),false,None,&[flag]);
            let (mut session,clip,mut effect)=project_with_effect();effect.identifier=name.into();
            session.dispatch(Command::SetOpenFxEffects{clip,effects:vec![effect.clone()]}).unwrap();
            let cache=MediaCache::new();cache.openfx().register(OpenFxInspection::inspect(std::path::Path::new(env!("CARGO_BIN_EXE_picasso-suite")),&fixture.binary).unwrap()).unwrap();
            let saved=Project::from_json(&session.project().to_json().unwrap()).unwrap();
            let (alpha,_)=picasso_render::render_frame_alpha(&saved,&cache,1,4,3,true).unwrap();
            assert!(cache.openfx().problem(&effect).is_none());
            let preview=picasso_render::render_frame(&saved,&cache,1,4,3).unwrap();
            for (idx,pixel) in alpha.rgba.chunks_exact(4).enumerate(){
                let a=if premult {match (idx%4)%3 {0=>128,1=>0,_=>255}}else{255};assert_eq!(pixel[3],a,"{depth:?}: {pixel:?}");
                for c in 0..3 {let value=[32,64,96][c];let want=if a==0{0}else{value};assert!(pixel[c].abs_diff(want)<=1);let composed=((u16::from(value)*u16::from(a)+127)/255) as u8;assert!(preview.rgba[idx*4+c].abs_diff(composed)<=1);}
            }
            let mut png=Vec::new();picasso_render::export_sequence(&saved,&cache.blocking(),1,2,(4,3),|_,bytes|{png=bytes;Ok(())},|_,_|true).unwrap();
            assert_eq!(image::load_from_memory(&png).unwrap().into_rgba8().as_raw(),&preview.rgba);
        }
    }
}

#[test]
fn actual_studio_bounded_output_region_preserves_transparent_outside_and_exact_export() {
    use picasso_ofx::cpu::PixelDepth;
    for depth in [PixelDepth::Byte,PixelDepth::Short,PixelDepth::Float] {
        let f=Fixture::compile_flags(false,Some(depth),false,None,&["-DREFERENCE_REGION_OUTPUT","-DREFERENCE_OPAQUE_OUTPUT"]);
        let (mut session,clip,mut effect)=project_with_effect();effect.identifier="org.picasso.reference.region-output".into();
        session.dispatch(Command::SetOpenFxEffects{clip,effects:vec![effect.clone()]}).unwrap();
        let cache=MediaCache::new();cache.openfx().register(OpenFxInspection::inspect(std::path::Path::new(env!("CARGO_BIN_EXE_picasso-suite")),&f.binary).unwrap()).unwrap();
        let saved=Project::from_json(&session.project().to_json().unwrap()).unwrap();
        let (alpha,_)=picasso_render::render_frame_alpha(&saved,&cache,1,4,3,true).unwrap();assert!(cache.openfx().problem(&effect).is_none());
        let preview=picasso_render::render_frame(&saved,&cache,1,4,3).unwrap();
        // OFX is lower-left; the renderer returns top-left rows. RoD [1,1,3,3] is top two rows, middle two columns.
        for (idx,pixel) in alpha.rgba.chunks_exact(4).enumerate(){let inside=idx/4<2&&(1..3).contains(&(idx%4));assert_eq!(pixel,if inside{&[223,191,159,255]}else{&[0,0,0,0]},"{depth:?} pixel {idx}");assert_eq!(&preview.rgba[idx*4..idx*4+4],if inside{&[223,191,159,255]}else{&[0,0,0,255]});}
        let mut png=Vec::new();picasso_render::export_sequence(&saved,&cache.blocking(),1,2,(4,3),|_,bytes|{png=bytes;Ok(())},|_,_|true).unwrap();assert_eq!(image::load_from_memory(&png).unwrap().into_rgba8().as_raw(),&preview.rgba);
    }
}

#[test]
fn actual_approval_rejects_replaced_bytes_same_size_mtime_and_symlink() {
    use std::{fs::{FileTimes,OpenOptions},os::unix::fs::symlink};
    let fixture=Fixture::compile();let (mut session,clip,effect)=project_with_effect();
    session.dispatch(Command::SetOpenFxEffects{clip,effects:vec![effect.clone()]}).unwrap();
    let exe=std::path::Path::new(env!("CARGO_BIN_EXE_picasso-suite"));let cache=MediaCache::new();
    let original=std::fs::read(&fixture.binary).unwrap();let mtime=std::fs::metadata(&fixture.binary).unwrap().modified().unwrap();
    let inspection=OpenFxInspection::inspect(exe,&fixture.binary).unwrap();
    let mut modified=original.clone();let last=modified.len()-1;modified[last]^=1;std::fs::write(&fixture.binary,&modified).unwrap();OpenOptions::new().write(true).open(&fixture.binary).unwrap().set_times(FileTimes::new().set_modified(mtime)).unwrap();
    assert_eq!(std::fs::metadata(&fixture.binary).unwrap().len(),original.len() as u64);assert_eq!(std::fs::metadata(&fixture.binary).unwrap().modified().unwrap(),mtime);
    assert!(cache.openfx().register(inspection).is_err());
    std::fs::write(&fixture.binary,&original).unwrap();cache.openfx().register(OpenFxInspection::inspect(exe,&fixture.binary).unwrap()).unwrap();
    assert!(picasso_render::render_frame(session.project(),&cache.blocking(),1,4,3).is_ok());
    let mtime=std::fs::metadata(&fixture.binary).unwrap().modified().unwrap();
    std::fs::write(&fixture.binary,&modified).unwrap();OpenOptions::new().write(true).open(&fixture.binary).unwrap().set_times(FileTimes::new().set_modified(mtime)).unwrap();
    assert!(matches!(picasso_render::render_frame(session.project(),&cache.blocking(),1,4,3),Err(RenderError::OpenFx(ref e)) if e.contains("changed")));
    std::fs::write(&fixture.binary,&original).unwrap();cache.openfx().register(OpenFxInspection::inspect(exe,&fixture.binary).unwrap()).unwrap();
    let replacement=fixture.root.join("same-approved-bytes.ofx");std::fs::rename(&fixture.binary,&replacement).unwrap();symlink(&replacement,&fixture.binary).unwrap();
    assert!(matches!(picasso_render::render_frame(session.project(),&cache.blocking(),1,4,3),Err(RenderError::OpenFx(ref e)) if e.contains("symlink")));
    let saved=Project::from_json(&session.project().to_json().unwrap()).unwrap();
    assert!(matches!(picasso_render::render_frame(&saved,&MediaCache::new().blocking(),1,4,3),Err(RenderError::OpenFx(ref e)) if e.contains("not approved")));
}
