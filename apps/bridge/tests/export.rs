#![allow(clippy::unwrap_used, clippy::panic)] // Test-only fixture assertions, never production paths.
//! Exercise the real CLI (not a mock) and both interchange readers against native projects.
use picasso_core::otio::OtioMedia;
use picasso_core::{
    Command, ImportedClip, ImportedTrack, Marker, MediaSource, Outcome, Project, TrackKind,
};
use std::path::PathBuf;
use std::process::Command as Process;

fn nested_project() -> Project {
    let mut p = Project::new("Bridge editorial export");
    let Ok(Outcome::Media(media)) = (Command::AddMedia {
        name: "shot.mov".into(),
        source: MediaSource::Video {
            path: "/media/shot.mov".into(),
        },
        length: Some(120),
        default_duration: 60,
    })
    .apply(&mut p) else {
        panic!("media")
    };
    let inner = ImportedClip {
        media,
        name: "Inside".into(),
        start: 4,
        source_in: 7,
        duration: 20,
        speed: 1.0,
        reverse: false,
        freeze: false,
        enabled: true,
        picture_only: false,
        audio_gain_db: None,
        transition: None,
    };
    let Ok(Outcome::Media(compound)) = (Command::ImportCompound {
        name: "Nested scene".into(),
        tracks: vec![
            ImportedTrack {
                kind: TrackKind::Video,
                muted: false,
                clips: vec![inner.clone()],
            },
            ImportedTrack {
                kind: TrackKind::Audio,
                muted: false,
                clips: vec![inner],
            },
        ],
        markers: vec![Marker {
            frame: 12,
            name: "Inner note".into(),
            color: 2,
        }],
        length: 40,
    })
    .apply(&mut p) else {
        panic!("compound")
    };
    let track = p.tracks[0].id;
    for (start, duration, source_in) in [(0, 18, 3), (30, 14, 5), (50, 10, 0)] {
        let Ok(Outcome::Clip(clip)) = (Command::AddClip {
            track,
            media: compound,
            start,
            duration: Some(duration),
            with_sound: false,
        })
        .apply(&mut p) else {
            panic!("outer")
        };
        Command::SlipClip { clip, source_in }.apply(&mut p).unwrap();
    }
    p.tracks[0].clips[2].reverse = true;
    p.validate().unwrap();
    p
}

fn run_cli(args: &[&str]) -> std::process::Output {
    Process::new(env!("CARGO_BIN_EXE_picasso-bridge"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn bridge_exports_json_and_sqlite_projects_with_repeated_editable_nested_sequences() {
    let dir = std::env::temp_dir().join(format!("picasso-bridge-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let p = nested_project();
    let json = p.to_json().unwrap();
    let json_path = dir.join("source-json.picasso");
    std::fs::write(&json_path, &json).unwrap();
    let database = dir.join("source-db.picasso");
    std::fs::write(&database, picasso_media::to_bytes(&json, &[]).unwrap()).unwrap();
    for (command, input, ext) in [
        ("export-otio", &json_path, "otio"),
        ("export-xml", &database, "xml"),
    ] {
        let target = PathBuf::from(input).with_extension(ext);
        let result = run_cli(&[command, input.to_str().unwrap(), target.to_str().unwrap()]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!String::from_utf8_lossy(&result.stderr).contains("Warning:"));
        let exported = std::fs::read_to_string(&target).unwrap();
        let imported = if ext == "xml" {
            picasso_core::xmeml::read_xmeml(&exported, p.fps).unwrap()
        } else {
            picasso_core::otio::read_otio(&exported, p.fps).unwrap()
        };
        let clips = &imported.tracks[0].clips;
        assert_eq!(
            clips.len(),
            3,
            "reversed compound must remain an editable clip"
        );
        for (c, expected) in clips.iter().zip([(0, 3, 18), (30, 5, 14), (50, 0, 10)]) {
            assert_eq!((c.record, c.source_in, c.duration), expected);
            let OtioMedia::Nested(nested) = &c.media else {
                panic!("not editable")
            };
            assert_eq!(nested.markers[0].name, "Inner note");
            let video = nested
                .tracks
                .iter()
                .find(|t| t.kind == TrackKind::Video && !t.clips.is_empty())
                .unwrap();
            let audio = nested
                .tracks
                .iter()
                .find(|t| t.kind == TrackKind::Audio && !t.clips.is_empty())
                .unwrap();
            assert_eq!(video.clips[0].source_in, 7);
            assert_eq!(audio.clips[0].record, 4);
            assert_eq!(c.available, Some(40));
        }
        assert!(clips[2].reverse);
        if ext == "xml" {
            assert_eq!(
                exported.matches("<sequence id=\"nested-sequence-").count(),
                3
            );
            assert!(exported.contains("<sequence id=\"nested-sequence-"));
        }
        let previous = std::fs::read(&target).unwrap();
        assert!(
            !run_cli(&[command, input.to_str().unwrap(), target.to_str().unwrap()])
                .status
                .success()
        );
        assert_eq!(std::fs::read(&target).unwrap(), previous);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
#[ignore = "requires explicit IMF external tool environment"]
fn bridge_authors_actual_imf_package_from_native_project() {
    let dir = std::env::temp_dir().join(format!("picasso-bridge-imf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let mut p = Project::start("Bridge IMF");
    p.width = 1920;
    p.height = 1080;
    p.fps = picasso_core::Fps { num: 24, den: 1 };
    let Outcome::Media(media) = (Command::AddMedia {
        name: "red".into(),
        source: MediaSource::Solid { rgb: [255, 0, 0] },
        length: None,
        default_duration: 1,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    let track = p.tracks[0].id;
    Command::AddClip {
        track,
        media,
        start: 0,
        duration: Some(1),
        with_sound: false,
    }
    .apply(&mut p)
    .unwrap();
    let input = dir.join("source.picasso");
    std::fs::write(
        &input,
        picasso_media::to_bytes(&p.to_json().unwrap(), &[]).unwrap(),
    )
    .unwrap();
    let target = dir.join("master");
    let result = run_cli(&[
        "export-imf",
        input.to_str().unwrap(),
        target.to_str().unwrap(),
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(target.join("ASSETMAP.xml").is_file());
    assert!(target.join("VIDEO.mxf").is_file());
    assert!(target.join("AUDIO.mxf").is_file());
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 5);
    assert!(
        !run_cli(&[
            "export-imf",
            input.to_str().unwrap(),
            target.to_str().unwrap()
        ])
        .status
        .success()
    );
    let wav = dir.join("pt.wav");
    let mut bytes = picasso_audio::wav_header(picasso_audio::WavFormat::Pcm24, 48_000, 2000)
        .unwrap()
        .to_vec();
    let mut pcm = Vec::new();
    picasso_audio::encode_wav(
        picasso_audio::WavFormat::Pcm24,
        &vec![0.125; 4000],
        &mut pcm,
    );
    bytes.extend(pcm);
    std::fs::write(&wav, bytes).unwrap();
    let multi = dir.join("multi");
    let spec = format!("pt={}", wav.display());
    let result = run_cli(&[
        "export-imf",
        input.to_str().unwrap(),
        multi.to_str().unwrap(),
        "--language",
        "en",
        "--audio",
        &spec,
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(std::fs::read_dir(&multi).unwrap().count(), 6);
    assert!(multi.join("AUDIO-002.mxf").is_file());
    let bad = dir.join("bad");
    assert!(
        !run_cli(&[
            "export-imf",
            input.to_str().unwrap(),
            bad.to_str().unwrap(),
            "--language",
            "pt",
            "--audio",
            &spec
        ])
        .status
        .success()
    );
    assert!(!bad.exists());
    std::fs::remove_dir_all(dir).unwrap();
}
