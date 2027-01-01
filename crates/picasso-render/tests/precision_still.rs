//! Real native 16-bit PNG source and output: no 8-bit intermediate, strict incompatibility.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::panic)]
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use picasso_core::{ColorGrade, Command, MediaSource, Outcome, Project, Session};
use picasso_render::export_native_png16;

#[test]
fn native_png16_preserves_sub_byte_inputs_and_real_grading() {
    let root = std::env::temp_dir().join(format!("picasso-native16-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("source.png");
    let mut raw = Vec::new();
    for i in 0..16u16 {
        for x in [22000 + i, 30000 + i, 40000 + i, 65535] {
            raw.extend(x.to_ne_bytes());
        }
    }
    PngEncoder::new(std::fs::File::create(&path).unwrap())
        .write_image(&raw, 4, 4, ExtendedColorType::Rgba16)
        .unwrap();
    let mut p = Project::new("16-bit");
    p.width = 4;
    p.height = 4;
    let mut s = Session::new(p);
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "16 bit source".into(),
            source: MediaSource::Image {
                path: path.to_string_lossy().into(),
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
    let mut frames = Vec::new();
    export_native_png16(
        s.project(),
        0,
        2,
        (4, 4),
        |_, png| {
            frames.push(png.to_vec());
            Ok(())
        },
        &mut |_, _| true,
    )
    .unwrap();
    let got = image::load_from_memory(&frames[0]).unwrap();
    assert_eq!(got.color(), image::ColorType::Rgba16);
    let got = got.into_rgba16().into_raw();
    assert_eq!(
        got.iter().flat_map(|x| x.to_ne_bytes()).collect::<Vec<_>>(),
        raw
    );
    assert_eq!(frames[0], frames[1]);
    let grade = ColorGrade {
        offset: [0.0005; 3],
        ..Default::default()
    };
    s.dispatch(Command::SetGrade {
        clip,
        node: 0,
        grade,
    })
    .unwrap();
    let mut graded = Vec::new();
    export_native_png16(
        s.project(),
        0,
        1,
        (4, 4),
        |_, png| {
            graded = png.to_vec();
            Ok(())
        },
        &mut |_, _| true,
    )
    .unwrap();
    let corrected = image::load_from_memory(&graded)
        .unwrap()
        .into_rgba16()
        .into_raw();
    assert!(corrected[0] > got[0] && corrected[0] - got[0] < 100);
    assert_eq!(corrected[4] - corrected[0], 1); // even 1/65535 signal differences survive
                                                // The branch receives the input before the serial parent, layers mix their grade,
                                                // and the independent Red branch contributes only to R. Quantization occurs once.
    use picasso_color::NodeMode;
    for (node, (mode, mix)) in [
        (NodeMode::Parallel, 50.),
        (NodeMode::Layer, 50.),
        (NodeMode::RedChannel, 100.),
    ]
    .into_iter()
    .enumerate()
    {
        s.dispatch(Command::AddSerialNode { clip, after: node })
            .unwrap();
        s.dispatch(Command::SetGrade {
            clip,
            node: node + 1,
            grade: ColorGrade {
                offset: [0.0005; 3],
                mode,
                mix,
                ..Default::default()
            },
        })
        .unwrap();
    }
    let saved = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    let mut branch_png = Vec::new();
    export_native_png16(
        &saved,
        0,
        1,
        (4, 4),
        |_, bytes| {
            branch_png = bytes.to_vec();
            Ok(())
        },
        &mut |_, _| true,
    )
    .unwrap();
    let branch_output = image::load_from_memory(&branch_png)
        .unwrap()
        .into_rgba16()
        .into_raw();
    assert_eq!(&branch_output[..4], &[22098, 30066, 40066, 65535]);
    assert_eq!(branch_output[4] - branch_output[0], 1);
    // Spatial windows are deliberately unsupported by native 16-bit path.
    s.dispatch(Command::SetGrade {
        clip,
        node: 0,
        grade: ColorGrade {
            offset: [0.1; 3],
            windows: vec![picasso_core::PowerWindow::default()],
            ..Default::default()
        },
    })
    .unwrap();
    let mut spatial_writes = 0;
    assert!(export_native_png16(
        s.project(),
        0,
        1,
        (4, 4),
        |_, _| {
            spatial_writes += 1;
            Ok(())
        },
        &mut |_, _| true
    )
    .is_err());
    assert_eq!(spatial_writes, 0);
    assert!(s.undo());

    let mut written = 0;
    assert!(export_native_png16(
        s.project(),
        0,
        3,
        (4, 4),
        |_, _| {
            written += 1;
            Ok(())
        },
        &mut |_, _| true
    )
    .is_err());
    assert_eq!(written, 0); // whole range preflight, not a partial export
    assert!(
        export_native_png16(s.project(), 0, 1, (2, 2), |_, _| Ok(()), &mut |_, _| true).is_err()
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn native_png16_hsl_qualifies_adjacent_16_bit_values_that_share_one_byte() {
    use picasso_color::{NodeKeyOutput, Qualifier};
    let root = std::env::temp_dir().join(format!("picasso-native16-key-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("source.png");
    let raw = [22000_u16, 22000, 22000, 65535, 22001, 22001, 22001, 65535]
        .into_iter()
        .flat_map(u16::to_ne_bytes)
        .collect::<Vec<_>>();
    PngEncoder::new(std::fs::File::create(&path).unwrap())
        .write_image(&raw, 2, 1, ExtendedColorType::Rgba16)
        .unwrap();
    let mut p = Project::new("16-bit qualifier");
    p.width = 2;
    p.height = 1;
    let mut s = Session::new(p);
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Source".into(),
            source: MediaSource::Image {
                path: path.to_string_lossy().into(),
            },
            length: None,
            default_duration: 2,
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
    let grade = ColorGrade {
        offset: [0.1; 3],
        qualifier: Some(Qualifier {
            lum_low: 22000.5 / 65535.,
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
        node: 0,
        grade: grade.clone(),
    })
    .unwrap();
    let saved = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    let mut png = Vec::new();
    export_native_png16(
        &saved,
        0,
        1,
        (2, 1),
        |_, bytes| {
            png = bytes.to_vec();
            Ok(())
        },
        &mut |_, _| true,
    )
    .unwrap();
    let out = image::load_from_memory(&png)
        .unwrap()
        .into_rgba16()
        .into_raw();
    assert_eq!(
        out,
        vec![22000, 22000, 22000, 65535, 25278, 25278, 25278, 65535]
    );
    let mut blurred = grade;
    blurred.qualifier.as_mut().unwrap().blur = 5.;
    s.dispatch(Command::SetGrade {
        clip,
        node: 0,
        grade: blurred,
    })
    .unwrap();
    let mut written = 0;
    assert!(export_native_png16(
        s.project(),
        0,
        1,
        (2, 1),
        |_, _| {
            written += 1;
            Ok(())
        },
        &mut |_, _| true
    )
    .is_err());
    assert_eq!(written, 0);
    assert!(s.undo());
    let _ = std::fs::remove_dir_all(root);
}
