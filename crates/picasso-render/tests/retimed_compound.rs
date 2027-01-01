use picasso_core::{
    Command, ImportedClip, ImportedTrack, MediaSource, Outcome, Project, TrackKind,
};
use picasso_render::{render_frame, MediaCache};

fn assert_pixel(p: &Project, at: u64, rgb: [u8; 3]) {
    let mut cache = MediaCache::new();
    for media in &p.media {
        if let MediaSource::Image { path } = &media.source {
            let opened=image::open(path);
            assert!(opened.is_ok(),"decode test picture: {:?}",opened.as_ref().err());
            let Ok(image) = opened else { return };
            let image = image.to_rgba8();
            cache.insert(
                media.id,
                picasso_render::Decoded {
                    width: image.width(),
                    height: image.height(),
                    rgba: image.into_raw(),
                },
            );
        }
    }
    let rendered=render_frame(p,&cache,at,8,8);
    assert!(rendered.is_ok(),"render retimed test frame: {:?}",rendered.as_ref().err());
    let Ok(rendered)=rendered else { return };
    assert_eq!(&rendered.rgba[0..4], &[rgb[0], rgb[1], rgb[2], 255]);
}

#[test]
fn a_retimed_nested_picture_renders_real_different_source_frames_and_survives_otio() {
    let mut p = Project::start("retime picture");
    let mut media = Vec::new();
    for (name, rgb) in [("Red", [255, 0, 0]), ("Blue", [0, 0, 255])] {
        let Outcome::Media(id) = (Command::AddMedia {
            name: name.into(),
            source: MediaSource::Solid { rgb },
            length: None,
            default_duration: 12,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        media.push(id);
    }
    let inside = |media, start| ImportedClip {
        media,
        name: "inside".into(),
        start,
        source_in: 0,
        duration: 12,
        speed: 1.0,
        reverse: false,
        freeze: false,
        enabled: true,
        picture_only: false, audio_gain_db: None,
        transition: None,
    };
    let Outcome::Media(compound) = (Command::ImportCompound {
        name: "Nested picture".into(),
        tracks: vec![ImportedTrack {
            kind: TrackKind::Video,
            muted: false,
            clips: vec![inside(media[0], 0), inside(media[1], 12)],
        }],
        markers: vec![],
        length: 24,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    let track = p.tracks[0].id;
    let Outcome::Clip(outer) = (Command::AddClip {
        track,
        media: compound,
        start: 0,
        duration: Some(24),
        with_sound: false,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    Command::SetClipSpeed {
        clip: outer,
        speed: 2.0,
    }
    .apply(&mut p)
    .unwrap();
    assert_pixel(&p, 0, [255, 0, 0]);
    assert_pixel(&p, 6, [0, 0, 255]);
    Command::SetReverse {
        clip: outer,
        reverse: true,
    }
    .apply(&mut p)
    .unwrap();
    assert_pixel(&p, 0, [0, 0, 255]);
    assert_pixel(&p, 6, [255, 0, 0]);
    let written = picasso_core::otio::to_otio_report(&p);
    assert_eq!(written.skipped_nested, 0);
    let read = picasso_core::otio::read_otio(&written.text, p.fps).unwrap();
    let c = &read.tracks[0].clips[0];
    assert_eq!((c.speed, c.reverse, c.duration), (2.0, true, 12));
    let picasso_core::otio::OtioMedia::Nested(nested) = &c.media else {
        panic!()
    };
    let mut tracks = Vec::new();
    for t in &nested.tracks {
        let mut clips = Vec::new();
        for inner in &t.clips {
            let picasso_core::otio::OtioMedia::Generated(source) = &inner.media else {
                panic!()
            };
            let Outcome::Media(id) = (Command::AddMedia {
                name: inner.name.clone(),
                source: source.clone(),
                length: None,
                default_duration: inner.duration,
            })
            .apply(&mut p)
            .unwrap() else {
                panic!()
            };
            clips.push(ImportedClip {
                media: id,
                name: inner.name.clone(),
                start: inner.record,
                source_in: inner.source_in,
                duration: inner.duration,
                speed: inner.speed,
                reverse: inner.reverse,
                freeze: inner.freeze,
                enabled: inner.enabled,
                picture_only: inner.picture_only, audio_gain_db: inner.audio_gain_db,
                transition: inner.transition,
            });
        }
        tracks.push(ImportedTrack {
            kind: t.kind,
            muted: !t.enabled,
            clips,
        });
    }
    let Outcome::Media(new) = (Command::ImportCompound {
        name: nested.name.clone(),
        tracks,
        markers: nested.markers.clone(),
        length: c.available.unwrap(),
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    Command::ImportTimeline {
        name: "Retimed restored".into(),
        tracks: vec![ImportedTrack {
            kind: TrackKind::Video,
            muted: false,
            clips: vec![ImportedClip {
                media: new,
                name: c.name.clone(),
                start: c.record,
                source_in: c.source_in,
                duration: c.duration,
                speed: c.speed,
                reverse: c.reverse,
                freeze: c.freeze,
                enabled: c.enabled,
                picture_only: c.picture_only, audio_gain_db: c.audio_gain_db,
                transition: c.transition,
            }],
        }],
        markers: vec![],
    }
    .apply(&mut p)
    .unwrap();
    assert_pixel(&p, 0, [0, 0, 255]);
    assert_pixel(&p, 6, [255, 0, 0]);
}

#[test]
fn mixed_multilayer_stills_render_identical_pixels_after_otio_xml() {
    let root = std::env::temp_dir().join(format!("picasso-mixed-render-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut p = Project::start("Mixed multilayer");
    let mut ids = Vec::new();
    for (name, rgb) in [("Red.png", [255, 0, 0]), ("Blue.png", [0, 0, 255])] {
        let file = root.join(name);
        image::RgbImage::from_pixel(8, 8, image::Rgb(rgb))
            .save(&file)
            .unwrap();
        let Outcome::Media(id) = (Command::AddMedia {
            name: name.into(),
            source: MediaSource::Image {
                path: file.to_string_lossy().into_owned(),
            },
            length: Some(100),
            default_duration: 30,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        ids.push(id);
    }
    let Outcome::Media(audio) = (Command::AddMedia {
        name: "Audio".into(),
        source: MediaSource::Audio {
            path: root.join("audio.wav").to_string_lossy().into_owned(),
        },
        length: Some(100),
        default_duration: 30,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    ids.push(audio);
    let make_clip = |media, start, duration| ImportedClip {
        media,
        name: "inside".into(),
        start,
        source_in: 0,
        duration,
        speed: 1.0,
        reverse: false,
        freeze: false,
        enabled: true,
        picture_only: false, audio_gain_db: None,
        transition: None,
    };
    let Outcome::Media(compound) = (Command::ImportCompound {
        name: "Mix".into(),
        tracks: vec![
            ImportedTrack {
                kind: TrackKind::Video,
                muted: false,
                clips: vec![make_clip(ids[0], 0, 30)],
            },
            ImportedTrack {
                kind: TrackKind::Video,
                muted: false,
                clips: vec![make_clip(ids[1], 12, 12)],
            },
            ImportedTrack {
                kind: TrackKind::Audio,
                muted: false,
                clips: vec![make_clip(ids[2], 4, 20)],
            },
        ],
        markers: vec![],
        length: 40,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    let target = p.tracks[0].id;
    let Outcome::Clip(outer) = (Command::AddClip {
        track: target,
        media: compound,
        start: 10,
        duration: Some(30),
        with_sound: false,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    Command::SlipClip {
        clip: outer,
        source_in: 5,
    }
    .apply(&mut p)
    .unwrap();
    assert_pixel(&p, 10, [255, 0, 0]);
    assert_pixel(&p, 18, [0, 0, 255]);
    assert_pixel(&p, 30, [255, 0, 0]);
    let otio = picasso_core::otio::to_otio_report(&p);
    assert_eq!(otio.skipped_nested, 0);
    let xml = picasso_core::xmeml::to_xmeml(&p);
    assert_eq!(xml.skipped, 0);
    for restored in [
        picasso_core::otio::read_otio(&otio.text, p.fps).unwrap(),
        picasso_core::xmeml::read_xmeml(&xml.text, p.fps).unwrap(),
    ] {
        assert_eq!(restored.skipped, 0);
        let c = &restored.tracks[0].clips[0];
        let picasso_core::otio::OtioMedia::Nested(nested) = &c.media else {
            panic!()
        };
        let tracks = nested
            .tracks
            .iter()
            .map(|t| ImportedTrack {
                kind: t.kind,
                muted: !t.enabled,
                clips: t
                    .clips
                    .iter()
                    .map(|leaf| {
                        let picasso_core::otio::OtioMedia::File { path } = &leaf.media else {
                            panic!()
                        };
                        let media =
                            ids.iter()
                                .find(|id| match &p.media(**id).unwrap().source {
                                    MediaSource::Image { path: q }
                                    | MediaSource::Audio { path: q } => q == path,
                                    _ => false,
                                })
                                .copied()
                                .unwrap();
                        ImportedClip {
                            media,
                            name: leaf.name.clone(),
                            start: leaf.record,
                            source_in: leaf.source_in,
                            duration: leaf.duration,
                            speed: leaf.speed,
                            reverse: leaf.reverse,
                            freeze: leaf.freeze,
                            enabled: leaf.enabled,
                            picture_only: leaf.picture_only, audio_gain_db: leaf.audio_gain_db,
                            transition: leaf.transition,
                        }
                    })
                    .collect(),
            })
            .collect();
        let mut round = p.clone();
        let Outcome::Media(media) = (Command::ImportCompound {
            name: nested.name.clone(),
            tracks,
            markers: nested.markers.clone(),
            length: c.available.unwrap(),
        })
        .apply(&mut round)
        .unwrap() else {
            panic!()
        };
        Command::ImportTimeline {
            name: "Restored mixed".into(),
            tracks: vec![ImportedTrack {
                kind: TrackKind::Video,
                muted: false,
                clips: vec![ImportedClip {
                    media,
                    name: c.name.clone(),
                    start: c.record,
                    source_in: c.source_in,
                    duration: c.duration,
                    speed: c.speed,
                    reverse: c.reverse,
                    freeze: c.freeze,
                    enabled: c.enabled,
                    picture_only: c.picture_only, audio_gain_db: c.audio_gain_db,
                    transition: c.transition,
                }],
            }],
            markers: vec![],
        }
        .apply(&mut round)
        .unwrap();
        assert_pixel(&round, 10, [255, 0, 0]);
        assert_pixel(&round, 18, [0, 0, 255]);
        assert_pixel(&round, 30, [255, 0, 0]);
    }
    std::fs::remove_dir_all(root).unwrap();
}
