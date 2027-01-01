//! The public Deliver entry point writes actual native 16-bit samples, not an upconverted PNG.
#![allow(clippy::unwrap_used, clippy::panic)]
use picasso_core::{ColorGrade, Command, MediaSource, Outcome, Project, Session};
use picasso_export::{render, Options, Preset, Settings};
use picasso_render::MediaCache;
use std::{
    io::Write,
    process::{Command as Process, Stdio},
};

#[test]
fn deliver_writes_genuine_native_16_bit_png() {
    // As with other real codec fixtures, this test uses the installed FFmpeg executable.
    if Process::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let root =
        std::env::temp_dir().join(format!("picasso-deliver-native16-{}", std::process::id()));
    let output = root.join("output");
    let source = root.join("source.png");
    std::fs::create_dir_all(&root).unwrap();
    let mut raw = Vec::new();
    for i in 0..16u16 {
        for x in [22000 + i, 30000 + i, 40000 + i, 65535] {
            raw.extend(x.to_le_bytes());
        }
    }
    let mut ff = Process::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba64le",
            "-s",
            "4x4",
            "-i",
            "pipe:0",
            "-frames:v",
            "1",
            "-c:v",
            "png",
            "-pix_fmt",
            "rgba64be",
        ])
        .arg(&source)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    ff.stdin.take().unwrap().write_all(&raw).unwrap();
    assert!(ff.wait().unwrap().success());
    let mut p = Project::new("Native PNG16");
    p.width = 4;
    p.height = 4;
    let mut s = Session::new(p);
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Native 16".into(),
            source: MediaSource::Image {
                path: source.to_string_lossy().into(),
            },
            length: None,
            default_duration: 2,
        })
        .unwrap()
    else {
        panic!()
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
        panic!()
    };
    let options = Options {
        png_16_bit: true,
        ..Default::default()
    };
    let settings = Settings {
        preset: Preset::PngSequence,
        path: output.clone(),
        start: 0,
        end: 1,
        options,
    };
    let file = output.join("frame_000001.png");
    let bytes = || {
        let ff = Process::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&file)
            .args([
                "-frames:v",
                "1",
                "-pix_fmt",
                "rgba64le",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()
            .unwrap();
        assert!(ff.status.success());
        ff.stdout
    };
    render(s.project(), &MediaCache::new(), &settings, &mut |_, _| true).unwrap();
    assert_eq!(std::fs::read(&file).unwrap()[24], 16); // PNG IHDR bit depth, not merely an expanded readback
    assert_eq!(bytes(), raw);
    s.dispatch(Command::SetGrade {
        clip,
        node: 0,
        grade: ColorGrade {
            offset: [0.0005; 3],
            ..Default::default()
        },
    })
    .unwrap();
    render(s.project(), &MediaCache::new(), &settings, &mut |_, _| true).unwrap();
    let corrected = bytes();
    let red = |x: usize| u16::from_le_bytes([corrected[x * 8], corrected[x * 8 + 1]]);
    assert!(red(0) > 22000 && red(0) < 22100);
    assert_eq!(red(1) - red(0), 1);
    let _ = std::fs::remove_dir_all(root);
}
