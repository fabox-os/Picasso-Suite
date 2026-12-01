#![cfg(all(target_os = "linux", feature = "editor"))]
use picasso_core::{Command, MediaSource, Outcome, Project};
use picasso_ofx::editor::OpenFxHost;
use picasso_render::{render_frame, Decoded, MediaCache, RenderError};
use std::{
    path::PathBuf,
    process::Command as Process,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};

struct Fixture {
    root: PathBuf,
    binary: PathBuf,
}
impl Fixture {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "picasso-ofx-editor-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&root)?;
        let binary = root.join("Reference.ofx");
        let result = Self { root, binary };
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        assert!(Process::new("gcc")
            .args(["-shared", "-fPIC", "-DPICASSO_EDITOR_REFERENCE"])
            .arg("-I")
            .arg(source.join("vendor/include"))
            .arg(source.join("tests/cpu_filter.c"))
            .arg("-o")
            .arg(&result.binary)
            .arg("-lm")
            .status()?
            .success());
        Ok(result)
    }
    fn project(
        &self,
    ) -> Result<(Project, MediaCache, picasso_core::ClipId), Box<dyn std::error::Error>> {
        let mut p = Project::start("OpenFX");
        p.width = 3;
        p.height = 2;
        let Outcome::Media(media) = (Command::AddMedia {
            name: "Pixels".into(),
            source: MediaSource::Image {
                path: "memory.png".into(),
            },
            length: None,
            default_duration: 30,
        })
        .apply(&mut p)?
        else {
            return Err("media outcome".into());
        };
        let Outcome::Clip(clip) = (Command::AddClip {
            track: p.tracks[0].id,
            media,
            start: 10,
            duration: Some(30),
            with_sound: false,
        })
        .apply(&mut p)?
        else {
            return Err("clip outcome".into());
        };
        let description = picasso_ofx::cpu::describe(
            std::path::Path::new(env!("CARGO_BIN_EXE_picasso-ofx")),
            &self.binary,
            0,
            Duration::from_secs(5),
        )?;
        let effect = picasso_ofx::editor::effect_settings(&self.binary, 0, description)?;
        Command::SetOpenFxEffects {
            clip,
            effects: vec![effect],
        }
        .apply(&mut p)?;
        let mut cache = MediaCache::default();
        cache.insert(
            media,
            Decoded {
                width: 3,
                height: 2,
                rgba: vec![
                    10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255, 130,
                    140, 150, 255, 160, 170, 180, 255,
                ],
            },
        );
        Ok((p, cache, clip))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
fn host() -> Arc<OpenFxHost> {
    Arc::new(OpenFxHost::new(PathBuf::from(env!(
        "CARGO_BIN_EXE_picasso-ofx"
    ))))
}

#[test]
fn native_clip_pixels_match_export_and_keep_editor_orientation(
) -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new()?;
    let (project, cache, _) = fixture.project()?;
    let host = host();
    host.allow(&fixture.binary)?;
    let cache = cache.with_openfx_processor(host);
    let frame = render_frame(&project, &cache, 10, 3, 2)?;
    assert_eq!(
        frame.rgba,
        [
            80, 235, 225, 255, 80, 205, 195, 255, 80, 175, 165, 255, 0, 145, 135, 255, 0, 115, 105,
            255, 0, 85, 75, 255
        ]
    );
    let preview = render_frame(&project, &cache, 10, 2, 1)?;
    assert!(
        preview.rgba.chunks_exact(4).all(|p| p[0] == 40),
        "native pixel coordinates must be evaluated before preview downsampling"
    );
    let mut exported = Vec::new();
    picasso_render::export_sequence(
        &project,
        &cache,
        10,
        11,
        (3, 2),
        |_, png| {
            exported.push(png);
            Ok(())
        },
        |_, _| true,
    )?;
    assert_eq!(exported, [picasso_render::encode_png(&frame)?]);
    Ok(())
}
#[test]
fn reopened_project_needs_fresh_authorization_and_failure_aborts_export(
) -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new()?;
    let (project, cache, _) = fixture.project()?;
    let reopened = Project::from_json(&project.to_json()?)?;
    let host = host();
    let cache = cache.with_openfx_processor(host.clone());
    assert!(matches!(
        render_frame(&reopened, &cache, 10, 3, 2),
        Err(RenderError::OpenFx(_))
    ));
    let mut writes = 0;
    assert!(picasso_render::export_sequence(
        &reopened,
        &cache,
        10,
        11,
        (3, 2),
        |_, _| {
            writes += 1;
            Ok(())
        },
        |_, _| true
    )
    .is_err());
    assert_eq!(writes, 0);
    assert!(host.take_error().is_some());
    host.allow(&fixture.binary)?;
    assert!(render_frame(&reopened, &cache, 10, 3, 2).is_ok());
    Ok(())
}
#[test]
fn bypass_works_without_a_host_and_identity_mismatch_is_rejected(
) -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new()?;
    let (mut project, cache, clip) = fixture.project()?;
    let mut effects = project.clip(clip).ok_or("clip")?.1.openfx.clone();
    effects[0].enabled = false;
    Command::SetOpenFxEffects {
        clip,
        effects: effects.clone(),
    }
    .apply(&mut project)?;
    assert!(render_frame(&project, &cache, 10, 3, 2).is_ok());
    effects[0].enabled = true;
    effects[0].identifier = "different.plugin".into();
    Command::SetOpenFxEffects { clip, effects }.apply(&mut project)?;
    let host = host();
    host.allow(&fixture.binary)?;
    let error = render_frame(&project, &cache.with_openfx_processor(host), 10, 3, 2)
        .err()
        .ok_or("identity mismatch accepted")?;
    assert!(error.to_string().contains("identity or version"));
    Ok(())
}
#[test]
fn nested_compound_filters_use_the_same_native_pipeline() -> Result<(), Box<dyn std::error::Error>>
{
    let fixture = Fixture::new()?;
    let (mut project, cache, clip) = fixture.project()?;
    Command::CreateCompound {
        clips: vec![clip],
        name: "Nested".into(),
    }
    .apply(&mut project)?;
    let host = host();
    host.allow(&fixture.binary)?;
    let frame = render_frame(&project, &cache.with_openfx_processor(host), 10, 3, 2)?;
    assert_eq!(&frame.rgba[..4], [80, 235, 225, 255]);
    Ok(())
}

#[test]
fn splitting_a_clip_preserves_native_effect_time() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new()?;
    let (mut project, cache, clip) = fixture.project()?;
    let host = host();
    host.allow(&fixture.binary)?;
    let cache = cache.with_openfx_processor(host);
    let before = render_frame(&project, &cache, 11, 3, 2)?;
    Command::Split { clip, at: 11 }.apply(&mut project)?;
    let after = render_frame(&project, &cache, 11, 3, 2)?;
    assert_eq!(before, after);
    Ok(())
}
