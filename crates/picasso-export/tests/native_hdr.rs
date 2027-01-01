//! Real native HDR YUV10 source and independent FFmpeg sample/tag readback from Deliver.
#![allow(clippy::unwrap_used, clippy::panic)]
use picasso_core::{ColorGrade, Command, Fps, MediaSource, Outcome, Project, Session};
use picasso_export::{render, HdrOutput, Options, Preset, Settings};
use picasso_render::MediaCache;
use std::{
    io::Write,
    path::Path,
    process::{Command as Process, Stdio},
};
const W: usize = 64;
const H: usize = 32;
fn source_raw() -> Vec<u8> {
    let mut raw = Vec::new();
    for frame in 0..2u16 {
        for _y in 0..H {
            for x in 0..W {
                raw.extend((480 + frame * 10 + x as u16).to_le_bytes());
            }
        }
        for plane in 0..2 {
            for _y in 0..H {
                for x in 0..W {
                    let code = if x >= 32 {
                        if plane == 0 {
                            600u16
                        } else {
                            430u16
                        }
                    } else {
                        512u16
                    };
                    raw.extend(code.to_le_bytes());
                }
            }
        }
    }
    raw
}
fn make_source(path: &Path, transfer: &str, raw: &[u8]) {
    let mut child=Process::new("ffmpeg").args(["-y","-v","error","-f","rawvideo","-pix_fmt","yuv444p10le","-s","64x32","-r","24","-i","pipe:0","-f","lavfi","-i","sine=frequency=997:sample_rate=48000:duration=0.084","-frames:v","2","-vf",&format!("setparams=color_trc={transfer}:color_primaries=bt2020:colorspace=bt2020nc:range=limited"),"-c:v","ffv1","-color_trc",transfer,"-color_primaries","bt2020","-colorspace","bt2020nc","-color_range","tv","-c:a","pcm_s16le","-shortest"]).arg(path).stdin(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(raw).unwrap();
    assert!(child.wait().unwrap().success());
}
fn decode(path: &Path) -> Vec<u8> {
    let ff = Process::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-pix_fmt", "yuv444p10le", "-f", "rawvideo", "pipe:1"])
        .output()
        .unwrap();
    assert!(ff.status.success());
    ff.stdout
}
fn audible(path: &Path) {
    let out = Process::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-map", "0:a:0", "-ar", "48000", "-ac", "2", "-f", "s16le", "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "missing audio in {}", path.display());
    assert!(
        out.stdout
            .chunks_exact(2)
            .any(|p| i16::from_le_bytes([p[0], p[1]]).unsigned_abs() > 100),
        "HDR audio should contain real non-silent samples"
    );
}
fn tags(path: &Path, transfer: &str, format: &str) {
    let out = Process::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=pix_fmt,color_range,color_space,color_transfer,color_primaries",
            "-of",
            "default=nw=1",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let t = String::from_utf8_lossy(&out.stdout);
    for expected in [
        format!("pix_fmt={format}"),
        "color_range=tv".into(),
        "color_space=bt2020nc".into(),
        format!("color_transfer={transfer}"),
        "color_primaries=bt2020".into(),
    ] {
        assert!(t.contains(&expected), "expected {expected}, got {t}");
    }
}
fn project(path: &Path) -> (Session, picasso_core::ClipId) {
    let mut p = Project::new("Native HDR");
    p.width = W as u32;
    p.height = H as u32;
    p.fps = Fps { num: 24, den: 1 };
    let mut s = Session::new(p);
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Native HDR fixture".into(),
            source: MediaSource::Video {
                path: path.to_string_lossy().into(),
            },
            length: Some(2),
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
            with_sound: true,
        })
        .unwrap()
    else {
        panic!()
    };
    (s, clip)
}
#[test]
fn native_hdr_ffv1_preserves_real_pq_hlg_codes_and_applies_exposure() {
    if Process::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let root = std::env::temp_dir().join(format!("picasso-native-hdr-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let raw = source_raw();
    for (mode, transfer) in [
        (HdrOutput::Pq, "smpte2084"),
        (HdrOutput::Hlg, "arib-std-b67"),
    ] {
        let source = root.join(format!("source-{transfer}.mkv"));
        make_source(&source, transfer, &raw);
        tags(&source, transfer, "yuv444p10le");
        let info = picasso_decode::probe(&source).unwrap();
        assert!(info.codec_label().contains(if mode == HdrOutput::Pq {
            "PQ tag"
        } else {
            "HLG tag"
        }));
        assert_eq!(decode(&source), raw);
        let (mut session, clip) = project(&source);
        let mut settings = Settings {
            preset: Preset::Ffv1,
            path: root.join(format!("master-{transfer}.mkv")),
            start: 0,
            end: 2,
            options: Options {
                hdr_output: mode,
                audio: true,
                ..Default::default()
            },
        };
        let cache = MediaCache::new();
        render(session.project(), &cache, &settings, &mut |_, _| true).unwrap();
        tags(&settings.path, transfer, "yuv444p10le");
        audible(&settings.path);
        assert!(
            decode(&settings.path) == raw,
            "actual source precision and frame sequence preserved"
        );
        settings.options.hdr_exposure = 100;
        render(session.project(), &cache, &settings, &mut |_, _| true).unwrap();
        let adjusted = decode(&settings.path);
        tags(&settings.path, transfer, "yuv444p10le");
        let y = |bytes: &[u8], i: usize| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]);
        assert!(y(&adjusted, 20) > y(&raw, 20) + 15, "actual HDR gain");
        // Independent expected signal: y=500 means E' ~0.498; +1 stop maps PQ ~0.569,
        // HLG ~0.655. Compare limited-range Y directly, not the SDR preview.
        let expected = if mode == HdrOutput::Pq { 563 } else { 637 };
        assert!(
            (i32::from(y(&adjusted, 20)) - expected).abs() <= 8,
            "{mode:?} gain code {} vs {expected}",
            y(&adjusted, 20)
        );
        assert!(
            (i32::from(y(&adjusted, W * H)) - 512).abs() <= 3,
            "neutral chroma preserved"
        );
        let idx = 40;
        let signal_y = (f64::from(y(&raw, idx)) - 64.0) / 876.0;
        let cb = (600.0 - 512.0) / 896.0;
        let cr = (430.0 - 512.0) / 896.0;
        let red = signal_y + 1.4746 * cr;
        let blue = signal_y + 1.8814 * cb;
        let green = (signal_y - 0.2627 * red - 0.0593 * blue) / 0.678;
        let gain = |v: f64| -> f64 {
            if mode == HdrOutput::Pq {
                let p = v.powf(1.0 / 78.84375);
                let l = (2.0
                    * ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p))
                        .powf(1.0 / 0.1593017578125))
                .min(1.0)
                .powf(0.1593017578125);
                ((0.8359375 + 18.8515625 * l) / (1.0 + 18.6875 * l)).powf(78.84375)
            } else {
                let a = 0.17883277;
                let b = 0.28466892;
                let c = 0.55991073;
                let lin = if v <= 0.5 {
                    v * v / 3.0
                } else {
                    (((v - c) / a).exp() + b) / 12.0
                };
                let l = (lin * 2.0).min(1.0);
                if l <= 1.0 / 12.0 {
                    (l * 3.0).sqrt()
                } else {
                    a * (12.0 * l - b).ln() + c
                }
            }
        };
        let (r, g, b) = (gain(red), gain(green), gain(blue));
        let luma = 0.2627 * r + 0.678 * g + 0.0593 * b;
        let expected = [
            64.0 + luma * 876.0,
            512.0 + (b - luma) / 1.8814 * 896.0,
            512.0 + (r - luma) / 1.4746 * 896.0,
        ];
        for (plane, want) in expected.iter().enumerate() {
            let got = y(&adjusted, plane * W * H + idx);
            assert!(
                (f64::from(got) - want).abs() <= 8.0,
                "{mode:?} BT.2020 color plane {plane}: {got} vs {want}"
            );
        }
        let other = if mode == HdrOutput::Pq {
            HdrOutput::Hlg
        } else {
            HdrOutput::Pq
        };
        let existing = std::fs::read(&settings.path).unwrap();
        settings.options.hdr_output = other;
        assert!(render(session.project(), &cache, &settings, &mut |_, _| true).is_err());
        assert_eq!(
            std::fs::read(&settings.path).unwrap(),
            existing,
            "invalid options do not delete existing output"
        );
        settings.options.hdr_output = mode;
        session
            .dispatch(Command::SetGrade {
                clip,
                node: 0,
                grade: ColorGrade {
                    offset: [0.02; 3],
                    ..Default::default()
                },
            })
            .unwrap();
        assert!(render(session.project(), &cache, &settings, &mut |_, _| true).is_err());
        assert_eq!(std::fs::read(&settings.path).unwrap(), existing);
        assert!(session.undo());
        settings.options.hdr_exposure = 0;
        if Preset::H265.available() {
            settings.preset = Preset::H265;
            settings.path = root.join(format!("master-{transfer}.mp4"));
            render(session.project(), &cache, &settings, &mut |_, _| true).unwrap();
            tags(&settings.path, transfer, "yuv420p10le");
            audible(&settings.path);
            let lossy = decode(&settings.path);
            assert_eq!(lossy.len(), raw.len());
            assert!((i32::from(y(&lossy, 20)) - i32::from(y(&raw, 20))).abs() < 15);
        }
        settings.preset = Preset::Ffv1;
        settings.path = source.clone();
        assert!(render(session.project(), &cache, &settings, &mut |_, _| true).is_err());
        assert_eq!(decode(&source), raw, "source unchanged");
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn clip_local_hdr_grade_is_real_linear_light_per_cut_and_sdr_cannot_omit_it() {
    use picasso_core::HdrGrade;
    if Process::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let root = std::env::temp_dir().join(format!("picasso-clip-hdr-grade-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let raw = source_raw();
    let y = |bytes: &[u8], i: usize| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]);
    for (mode, transfer) in [
        (HdrOutput::Pq, "smpte2084"),
        (HdrOutput::Hlg, "arib-std-b67"),
    ] {
        let path = root.join(format!("source-{transfer}.mkv"));
        make_source(&path, transfer, &raw);
        let (mut session, clip) = project(&path);
        let grade = HdrGrade {
            exposure: 25,
            balance: [50, -25, 0],
            saturation: 60,
        };
        assert!(!session.project().to_json().unwrap().contains("hdr_grade"));
        assert!(session
            .dispatch(Command::SetHdrGrade {
                clip,
                grade: HdrGrade {
                    exposure: 401,
                    ..grade
                }
            })
            .is_err());
        session
            .dispatch(Command::SetHdrGrade { clip, grade })
            .unwrap();
        let Outcome::Split(left, right) = session.dispatch(Command::Split { clip, at: 1 }).unwrap()
        else {
            panic!("split")
        };
        assert_eq!(session.project().clip(left).unwrap().1.hdr_grade, grade);
        assert_eq!(session.project().clip(right).unwrap().1.hdr_grade, grade);
        session
            .dispatch(Command::SetHdrGrade {
                clip: right,
                grade: HdrGrade::default(),
            })
            .unwrap();
        assert!(session.undo());
        assert_eq!(session.project().clip(right).unwrap().1.hdr_grade, grade);
        assert!(session.redo());
        let saved = Project::from_json(&session.project().to_json().unwrap()).unwrap();
        assert_eq!(saved.clip(left).unwrap().1.hdr_grade, grade);
        let mut settings = Settings {
            preset: Preset::Ffv1,
            path: root.join(format!("grade-{transfer}.mkv")),
            start: 0,
            end: 2,
            options: Options {
                hdr_output: mode,
                audio: true,
                ..Default::default()
            },
        };
        let cache = MediaCache::new();
        render(&saved, &cache, &settings, &mut |_, _| true).unwrap();
        tags(&settings.path, transfer, "yuv444p10le");
        audible(&settings.path);
        let output = decode(&settings.path);
        assert_eq!(
            &output[W * H * 3 * 2..],
            &raw[W * H * 3 * 2..],
            "neutral cut must return to lossless original, same decoder"
        );
        let idx = 40;
        let luma = (f64::from(y(&raw, idx)) - 64.) / 876.;
        let cb = (f64::from(y(&raw, W * H + idx)) - 512.) / 896.;
        let cr = (f64::from(y(&raw, 2 * W * H + idx)) - 512.) / 896.;
        let r = luma + 1.4746 * cr;
        let b = luma + 1.8814 * cb;
        let g = (luma - 0.2627 * r - 0.0593 * b) / 0.678;
        let linear = |x: f64| {
            if mode == HdrOutput::Pq {
                let p = x.powf(1. / 78.84375);
                ((p - 0.8359375).max(0.) / (18.8515625 - 18.6875 * p)).powf(1. / 0.1593017578125)
            } else if x <= 0.5 {
                x * x / 3.
            } else {
                (((x - 0.55991073) / 0.17883277).exp() + 0.28466892) / 12.
            }
        };
        let encode = |x: f64| {
            let x = x.clamp(0., 1.);
            if mode == HdrOutput::Pq {
                let p = x.powf(0.1593017578125);
                ((0.8359375 + 18.8515625 * p) / (1. + 18.6875 * p)).powf(78.84375)
            } else if x <= 1. / 12. {
                (3. * x).sqrt()
            } else {
                0.17883277 * (12. * x - 0.28466892).ln() + 0.55991073
            }
        };
        let r = linear(r) * 2f64.powf(0.75);
        let g = linear(g);
        let b = linear(b) * 2f64.powf(0.25);
        let light = 0.2627 * r + 0.678 * g + 0.0593 * b;
        let (r, g, b) = (
            encode(light + (r - light) * 0.6),
            encode(light + (g - light) * 0.6),
            encode(light + (b - light) * 0.6),
        );
        let out_luma = 0.2627 * r + 0.678 * g + 0.0593 * b;
        let expected = [
            64. + 876. * out_luma,
            512. + 896. * (b - out_luma) / 1.8814,
            512. + 896. * (r - out_luma) / 1.4746,
        ];
        for (plane, want) in expected.iter().enumerate() {
            let got = y(&output, plane * W * H + idx);
            assert!(
                (f64::from(got) - want).abs() <= 8.,
                "{mode:?} plane {plane}: got {got} expected {want}"
            );
        }
        assert_ne!(&output[..W * H * 3 * 2], &raw[..W * H * 3 * 2]);
        let existing = std::fs::read(&settings.path).unwrap();
        settings.options.hdr_output = HdrOutput::Off;
        assert!(render(&saved, &cache, &settings, &mut |_, _| true).is_err());
        assert_eq!(std::fs::read(&settings.path).unwrap(), existing);
        assert_eq!(decode(&path), raw, "original source remains untouched");
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn native_hdr_reference_uses_actual_high_depth_grade_before_sdr_tonemap() {
    use picasso_core::HdrGrade;
    use picasso_decode::hdr_native::{preview_native_hdr, HdrSignal};
    if Process::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let root = std::env::temp_dir().join(format!("picasso-hdr-reference-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let raw = source_raw();
    for (signal, transfer) in [
        (HdrSignal::Pq, "smpte2084"),
        (HdrSignal::Hlg, "arib-std-b67"),
    ] {
        let path = root.join(format!("{transfer}.mkv"));
        make_source(&path, transfer, &raw);
        let source_bytes = std::fs::read(&path).unwrap();
        let grade = HdrGrade {
            exposure: 25,
            balance: [50, -25, 0],
            saturation: 60,
        };
        let neutral = preview_native_hdr(&path, 0, signal, HdrGrade::default(), 0).unwrap();
        let graded = preview_native_hdr(&path, 0, signal, grade, 0).unwrap();
        assert_eq!(graded.signal, signal);
        assert_eq!(graded.source_size, (W as u32, H as u32));
        assert_eq!(
            (graded.frame.width, graded.frame.height),
            (W as u32, H as u32)
        );
        assert_eq!(graded.frame.rgba.len(), W * H * 4);
        assert_ne!(neutral.frame.rgba, graded.frame.rgba);
        // Independent expected transfer/BT.2020 matrix at a non-neutral pixel of the
        // original lossless YUV10 fixture; no use of Picasso's grade or tone-map functions.
        let idx = 40;
        let y = (520. - 64.) / 876.;
        let cb = (600. - 512.) / 896.;
        let cr = (430. - 512.) / 896.;
        let r = y + 1.4746 * cr;
        let b = y + 1.8814 * cb;
        let g = (y - 0.2627 * r - 0.0593 * b) / 0.678;
        let decode_light = |v: f64| {
            if signal == HdrSignal::Pq {
                let p = v.powf(1. / 78.84375);
                ((p - 0.8359375).max(0.) / (18.8515625 - 18.6875 * p)).powf(1. / 0.1593017578125)
            } else if v <= 0.5 {
                v * v / 3.
            } else {
                (((v - 0.55991073) / 0.17883277).exp() + 0.28466892) / 12.
            }
        };
        let reference = |correct: bool| {
            let mut rgb = [r, g, b].map(decode_light);
            if correct {
                rgb[0] *= 2f64.powf(0.75);
                rgb[2] *= 2f64.powf(0.25);
                let l = 0.2627 * rgb[0] + 0.678 * rgb[1] + 0.0593 * rgb[2];
                rgb = rgb.map(|v| (l + (v - l) * 0.6).clamp(0., 1.));
            }
            if signal == HdrSignal::Pq {
                rgb = rgb.map(|v| v * 10000. / 203.);
            } else {
                let l = 0.2627 * rgb[0] + 0.678 * rgb[1] + 0.0593 * rgb[2];
                let gain = l.powf(0.2) / decode_light(0.75).powf(1.2);
                rgb = rgb.map(|v| v * gain);
            }
            [
                [1.660491, -0.5876411, -0.0728499],
                [-0.1245505, 1.1328999, -0.0083494],
                [-0.0181508, -0.1005789, 1.1187297],
            ]
            .map(|m| {
                let v = (m[0] * rgb[0] + m[1] * rgb[1] + m[2] * rgb[2]).max(0.);
                let tone = if v <= 0.8 {
                    v
                } else {
                    let t = (v - 0.8) / 0.2;
                    0.8 + 0.2 * t / (1. + t)
                };
                (tone.powf(1. / 2.4) * 255.).round() as u8
            })
        };
        for (frame, correct) in [(&neutral.frame, false), (&graded.frame, true)] {
            let want = reference(correct);
            let actual = &frame.rgba[idx * 4..idx * 4 + 4];
            for c in 0..3 {
                assert!(
                    (i32::from(actual[c]) - i32::from(want[c])).abs() <= 5,
                    "{signal:?} grade {correct}, actual {actual:?} expected {want:?}"
                );
            }
            assert_eq!(actual[3], 255);
        }
        let second = preview_native_hdr(&path, 41666, signal, grade, 0).unwrap();
        assert!(second.frame.pts_us > graded.frame.pts_us);
        assert_ne!(second.frame.rgba, graded.frame.rgba);
        let other = if signal == HdrSignal::Pq {
            HdrSignal::Hlg
        } else {
            HdrSignal::Pq
        };
        assert!(preview_native_hdr(&path, 0, other, grade, 0).is_err());
        assert!(preview_native_hdr(&path, -1, signal, grade, 0).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), source_bytes);
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn native_hdr_reference_bounds_real_large_source_and_never_upscales() {
    use picasso_core::HdrGrade;
    use picasso_decode::hdr_native::{preview_native_hdr, HdrSignal};
    if Process::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let path = std::env::temp_dir().join(format!(
        "picasso-hdr-reference-size-{}.mkv",
        std::process::id()
    ));
    let output = Process::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "nullsrc=s=1920x1080:r=24,format=yuv444p10le,geq=lum=500:cb=512:cr=512",
            "-frames:v",
            "1",
            "-vf",
            "setparams=color_trc=smpte2084:color_primaries=bt2020:colorspace=bt2020nc:range=limited",
            "-c:v",
            "ffv1",
            "-color_trc",
            "smpte2084",
            "-color_primaries",
            "bt2020",
            "-colorspace",
            "bt2020nc",
            "-color_range",
            "tv",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let before = std::fs::read(&path).unwrap();
    let preview = preview_native_hdr(&path, 0, HdrSignal::Pq, HdrGrade::default(), 0).unwrap();
    assert_eq!(preview.source_size, (1920, 1080));
    assert_eq!((preview.frame.width, preview.frame.height), (1280, 720));
    assert_eq!(preview.frame.rgba.len(), 1280 * 720 * 4);
    assert!(preview
        .frame
        .rgba
        .chunks_exact(4)
        .all(|p| p[3] == 255 && p[0].abs_diff(p[1]) <= 1 && p[0].abs_diff(p[2]) <= 1));
    assert!(preview_native_hdr(&path, 9_000_000, HdrSignal::Pq, HdrGrade::default(), 0).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn native_hdr_refuses_source_aliases_and_preserves_destinations_on_late_abort() {
    use ffmpeg_next::format::Pixel;
    use picasso_decode::hdr_native::{HdrNativeDecoder, HdrSignal};
    if Process::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let root = std::env::temp_dir().join(format!("picasso-hdr-security-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let source = root.join("source.mkv");
    let raw = source_raw();
    make_source(&source, "smpte2084", &raw);
    let initial_source = std::fs::read(&source).unwrap();
    let (session, clip) = project(&source);
    let cache = MediaCache::new();
    let destination = root.join("destination.mkv");
    let mut settings = Settings {
        preset: Preset::Ffv1,
        path: destination.clone(),
        start: 0,
        end: 2,
        options: Options {
            hdr_output: HdrOutput::Pq,
            audio: true,
            ..Default::default()
        },
    };
    std::fs::write(&destination, b"existing result").unwrap();
    let cancelled = render(session.project(), &cache, &settings, &mut |n, _| n == 0);
    assert_eq!(cancelled, Err(picasso_export::ExportError::Cancelled));
    assert_eq!(std::fs::read(&destination).unwrap(), b"existing result");
    // Simulate another local writer during the encode. The completed master must not
    // replace an output file which has changed since the user started the export.
    let changed = render(session.project(), &cache, &settings, &mut |n, _| {
        if n == 1 {
            std::fs::write(&destination, b"changed during export").unwrap();
        }
        true
    });
    assert!(changed.is_err());
    assert_eq!(
        std::fs::read(&destination).unwrap(),
        b"changed during export"
    );
    let hardlink = root.join("hardlink.mkv");
    std::fs::hard_link(&source, &hardlink).unwrap();
    settings.path = hardlink.clone();
    assert!(render(session.project(), &cache, &settings, &mut |_, _| true).is_err());
    assert_eq!(std::fs::read(&hardlink).unwrap(), initial_source);
    #[cfg(unix)]
    {
        let symlink = root.join("symlink.mkv");
        std::os::unix::fs::symlink(&source, &symlink).unwrap();
        settings.path = symlink;
        assert!(render(session.project(), &cache, &settings, &mut |_, _| true).is_err());
    }
    settings.path = destination.clone();
    let mut malformed = session.project().clone();
    malformed.clip_mut(clip).unwrap().hdr_grade.exposure = 401;
    assert!(render(&malformed, &cache, &settings, &mut |_, _| true).is_err());
    let mut malformed = session.project().clone();
    malformed.clip_mut(clip).unwrap().source_in = u64::MAX;
    assert!(render(&malformed, &cache, &settings, &mut |_, _| true).is_err());
    let mut malformed = session.project().clone();
    malformed.fps = Fps {
        num: u32::MAX,
        den: u32::MAX,
    };
    assert!(render(&malformed, &cache, &settings, &mut |_, _| true).is_err());
    assert_eq!(
        std::fs::read(&destination).unwrap(),
        b"changed during export"
    );
    assert!(HdrNativeDecoder::open(&source, HdrSignal::Pq, 401).is_err());
    let mut decoder = HdrNativeDecoder::open(&source, HdrSignal::Pq, 0).unwrap();
    assert!(decoder
        .frame_at(-1, Pixel::YUV444P10LE, (W as u32, H as u32))
        .is_err());
    assert!(decoder
        .frame_at(9_000_000, Pixel::YUV444P10LE, (W as u32, H as u32))
        .is_err());
    assert!(decoder
        .frame_at(0, Pixel::YUV444P10LE, (u32::MAX, 1))
        .is_err());
    assert_eq!(std::fs::read(&source).unwrap(), initial_source);
    assert!(std::fs::read_dir(&root).unwrap().all(|e| !e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".picasso-hdr-")));
    let _ = std::fs::remove_dir_all(root);
}
