//! Opt-in native driver/codec integration probe. No hardware support is inferred from FFmpeg's
//! advertised codec list: every successful combination must produce independently decoded media.
use picasso_core::{Command, MediaSource, Outcome, Project};
use picasso_export::{render, ExportError, Hardware, Options, Preset, Settings};
use picasso_render::MediaCache;
use std::process::Command as Process;

#[test]
#[ignore = "requires actual GPU/driver and ffprobe/ffmpeg executables; no CPU fallback allowed"]
fn real_hardware_codec_matrix() {
    let mut p = Project::new("real device codec matrix");
    p.width = 640;
    p.height = 360;
    let track = p.tracks[0].id;
    let Outcome::Media(media) = Command::AddMedia {
        name: "Test colour bars".into(),
        source: MediaSource::ColorBars,
        length: None,
        default_duration: 12,
    }
    .apply(&mut p)
    .unwrap() else {
        panic!("media")
    };
    Command::AddClip {
        track,
        media,
        start: 0,
        duration: Some(12),
        with_sound: false,
    }
    .apply(&mut p)
    .unwrap();
    let root = std::env::temp_dir().join(format!("picasso-driver-codecs-{}", std::process::id()));
    std::fs::create_dir(&root).expect("new test output folder");
    let mut passed = Vec::new();
    for (preset, codec, ten) in [
        (Preset::H264Web, "h264", false),
        (Preset::H265, "hevc", false),
        (Preset::H265, "hevc", true),
        (Preset::Av1, "av1", false),
        (Preset::Av1, "av1", true),
    ] {
        let settings = Settings {
            preset,
            path: root.join(format!("{codec}-{ten}.mp4")),
            start: 0,
            end: 12,
            options: Options {
                hardware: Hardware::Vaapi,
                ten_bit: ten,
                audio: false,
                ..Options::default()
            },
        };
        match render(&p, &MediaCache::new(), &settings, &mut |_, _| true) {
            Ok(()) => {
                let output = Process::new("ffprobe")
                    .args([
                        "-v",
                        "error",
                        "-select_streams",
                        "v:0",
                        "-count_frames",
                        "-show_entries",
                        "stream=codec_name,width,height,pix_fmt,nb_read_frames",
                        "-of",
                        "default=noprint_wrappers=1",
                    ])
                    .arg(&settings.path)
                    .output()
                    .expect("ffprobe");
                assert!(output.status.success());
                let info = String::from_utf8_lossy(&output.stdout);
                assert!(
                    info.contains(&format!("codec_name={codec}"))
                        && info.contains("width=640")
                        && info.contains("height=360")
                        && info.contains("nb_read_frames=12"),
                    "{info}"
                );
                assert_eq!(info.contains("10le"), ten, "{info}");
                assert!(
                    Process::new("ffmpeg")
                        .args(["-v", "error", "-i"])
                        .arg(&settings.path)
                        .args(["-f", "null", "-"])
                        .status()
                        .unwrap()
                        .success(),
                    "independent decode failed"
                );
                eprintln!(
                    "VAAPI {codec} {}-bit: independently decoded 12 frames",
                    if ten { 10 } else { 8 }
                );
                passed.push((codec, ten));
                std::fs::remove_file(&settings.path).unwrap();
            }
            Err(
                e @ (ExportError::NoEncoder(_)
                | ExportError::NoTenBit(_)
                | ExportError::Hardware { .. }),
            ) => {
                assert!(
                    !settings.path.exists(),
                    "unavailable codec retained stale file"
                );
                eprintln!(
                    "VAAPI {codec} {}-bit unavailable: {e}",
                    if ten { 10 } else { 8 }
                );
            }
            Err(e) => panic!("Unexpected driver failure for {codec} {ten}: {e}"),
        }
    }
    std::fs::remove_dir(&root).unwrap();
    if std::env::var_os("PICASSO_REQUIRE_VAAPI").is_some() {
        assert!(
            passed.contains(&("h264", false)),
            "actual VAAPI H.264 must encode on this declared fixture machine"
        );
    }
}
