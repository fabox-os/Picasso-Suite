//! Exercise the same project/preview/frame export path with independent SDR input/output nodes.
#![allow(clippy::unwrap_used, clippy::panic)]
use picasso_color::{ColorGrade, ColorSpaceTransform, TransferCurve};
use picasso_core::{Command, MediaSource, Outcome, Project, Session};
use picasso_render::{export_sequence, render_frame, Decoded, MediaCache};

#[test]
fn color_space_nodes_render_in_order_and_png_export_matches_preview_after_reload() {
    let mut p = Project::new("Explicit color-space conversion");
    p.width = 32;
    p.height = 32;
    let mut s = Session::new(p);
    let Outcome::Media(media) = s
        .dispatch(Command::AddMedia {
            name: "Known RGB".into(),
            source: MediaSource::Solid {
                rgb: [128, 64, 200],
            },
            length: None,
            default_duration: 12,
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
    let cst = |input_transfer, output_transfer| ColorSpaceTransform {
        enabled: true,
        input_transfer,
        output_transfer,
        ..Default::default()
    };
    s.dispatch(Command::SetGrade {
        clip,
        node: 0,
        grade: ColorGrade {
            color_space: cst(TransferCurve::Srgb, TransferCurve::Linear),
            gain: [0.5; 3],
            ..Default::default()
        },
    })
    .unwrap();
    s.dispatch(Command::AddSerialNode { clip, after: 0 })
        .unwrap();
    s.dispatch(Command::SetGrade {
        clip,
        node: 1,
        grade: ColorGrade {
            color_space: cst(TransferCurve::Linear, TransferCurve::Srgb),
            ..Default::default()
        },
    })
    .unwrap();
    let cache = MediaCache::new();
    let p = Project::from_json(&s.project().to_json().unwrap()).unwrap();
    let preview = render_frame(&p, &cache, 0, 32, 32).unwrap();
    // Independently calculated reference: sRGB decode, half gain, current 8-bit node
    // boundary [28, 7, 74], then sRGB encode -> [93,46,147].
    assert!(preview
        .rgba
        .chunks_exact(4)
        .all(|px| px == [93, 46, 147, 255]));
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
    assert_eq!(Decoded::from_bytes(&png).unwrap().rgba, preview.rgba);
    assert!(s.undo());
    let input_only = render_frame(s.project(), &cache, 0, 32, 32).unwrap();
    assert!(input_only
        .rgba
        .chunks_exact(4)
        .all(|px| px == [28, 7, 74, 255]));
    assert!(s.redo());
    assert_eq!(
        render_frame(s.project(), &cache, 0, 32, 32).unwrap().rgba,
        preview.rgba
    );
}
