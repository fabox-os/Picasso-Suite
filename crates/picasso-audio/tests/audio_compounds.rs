use picasso_audio::{frames_to_samples, mix_block, plan, SampleSource};
use picasso_core::{
    Command, ImportedClip, ImportedTrack, MediaId, MediaSource, Outcome, Project, TrackKind,
};
struct Signal;
impl SampleSource for Signal {
    fn add_samples(&self, _: MediaId, _: &str, _: u64, gain: f32, out: &mut [f32]) -> bool {
        for sample in out {
            *sample += 0.25 * gain;
        }
        true
    }
}
#[test]
fn audio_only_compound_remains_on_audio_lane_and_is_audible_after_otio_xml_roundtrip() {
    let mut p = Project::start("audio nested");
    let Outcome::Media(src) = (Command::AddMedia {
        name: "sound".into(),
        source: MediaSource::Audio {
            path: "/media/sound.wav".into(),
        },
        length: Some(120),
        default_duration: 30,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!("media")
    };
    let inner = ImportedClip {
        media: src,
        name: "inside".into(),
        start: 4,
        source_in: 7,
        duration: 20,
        speed: 1.0,
        reverse: false,
        freeze: false,
        enabled: true,
        picture_only: false, audio_gain_db: None,
        transition: None,
    };
    let Outcome::Media(compound) = (Command::ImportCompound {
        name: "Audio scene".into(),
        tracks: vec![ImportedTrack {
            kind: TrackKind::Audio,
            muted: false,
            clips: vec![inner],
        }],
        markers: vec![picasso_core::Marker {
            frame: 12,
            name: "audio note".into(),
            color: 3,
        }],
        length: 40,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!("compound")
    };
    assert!(matches!(
        p.media(compound).unwrap().source,
        MediaSource::Compound {
            audio_only: true,
            ..
        }
    ));
    let a = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    let Outcome::Clip(outer) = (Command::AddClip {
        track: a,
        media: compound,
        start: 10,
        duration: Some(18),
        with_sound: false,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!("clip")
    };
    Command::SlipClip {
        clip: outer,
        source_in: 5,
    }
    .apply(&mut p)
    .unwrap();
    let p = Project::from_json(&p.to_json().unwrap()).unwrap();
    let audio = plan(&p);
    assert_eq!(audio.clips.len(), 1);
    assert_eq!(audio.clips[0].start, frames_to_samples(&p, 10));
    assert_eq!(audio.clips[0].source_in, frames_to_samples(&p, 8));
    let mut block = vec![0.0; 256];
    assert!(mix_block(
        &audio,
        &Signal,
        frames_to_samples(&p, 10),
        &mut block
    ));
    assert!(block.iter().all(|v| (*v - 0.25).abs() < 1e-4));
    let otio = picasso_core::otio::to_otio_report(&p);
    assert_eq!(otio.skipped_nested, 0);
    let xml = picasso_core::xmeml::to_xmeml(&p);
    assert_eq!(xml.skipped, 0);
    for timeline in [
        picasso_core::otio::read_otio(&otio.text, p.fps).unwrap(),
        picasso_core::xmeml::read_xmeml(&xml.text, p.fps).unwrap(),
    ] {
        assert_eq!(timeline.skipped, 0);
        let c = &timeline
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .clips[0];
        assert_eq!(
            (c.record, c.source_in, c.duration, c.available),
            (10, 5, 18, Some(40))
        );
        let picasso_core::otio::OtioMedia::Nested(nested) = &c.media else {
            panic!("nested")
        };
        assert_eq!(nested.markers[0].name, "audio note");
        let inner = &nested
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .clips[0];
        assert_eq!((inner.record, inner.source_in, inner.duration), (4, 7, 20));
        let imported = ImportedClip {
            media: src,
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
        };
        let mut round = p.clone();
        let Outcome::Media(new) = (Command::ImportCompound {
            name: nested.name.clone(),
            tracks: vec![ImportedTrack {
                kind: TrackKind::Audio,
                muted: false,
                clips: vec![imported],
            }],
            markers: nested.markers.clone(),
            length: c.available.unwrap(),
        })
        .apply(&mut round)
        .unwrap() else {
            panic!("compound")
        };
        Command::ImportTimeline {
            name: "Round trip".into(),
            tracks: vec![ImportedTrack {
                kind: TrackKind::Audio,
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
        .apply(&mut round)
        .unwrap();
        let audio = plan(&round);
        let mut block = vec![0.0; 256];
        assert!(mix_block(
            &audio,
            &Signal,
            frames_to_samples(&round, 10),
            &mut block
        ));
        assert!(block.iter().all(|v| (*v - 0.25).abs() < 1e-4));
    }
}

#[test]
fn native_audio_compound_can_be_created_and_decomposed_on_its_track() {
    let mut p = Project::start("audio edit");
    let Outcome::Media(src) = (Command::AddMedia {
        name: "sound".into(),
        source: MediaSource::Audio {
            path: "/media/a.wav".into(),
        },
        length: Some(100),
        default_duration: 20,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    let a = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    let Outcome::Clip(clip) = (Command::AddClip {
        track: a,
        media: src,
        start: 20,
        duration: Some(20),
        with_sound: false,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    let Outcome::Clip(compound) = (Command::CreateCompound {
        clips: vec![clip],
        name: "Audio compound".into(),
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    let (_, outer) = p.clip(compound).unwrap();
    assert_eq!(
        p.media(outer.media).unwrap().source.track_kind(),
        TrackKind::Audio
    );
    Command::DecomposeCompound { clip: compound }
        .apply(&mut p)
        .unwrap();
    let audio = &p.track(a).unwrap().clips;
    assert_eq!(audio.len(), 1);
    assert_eq!(
        (audio[0].media, audio[0].start, audio[0].duration),
        (src, 20, 20)
    );
    p.validate().unwrap();
}

struct GradientSound;
impl SampleSource for GradientSound {
    fn add_samples(&self, _: MediaId, path: &str, from: u64, gain: f32, out: &mut [f32]) -> bool {
        let base = if path.ends_with("a.wav") { 0.1 } else { 0.4 };
        for (i, s) in out.chunks_exact_mut(2).enumerate() {
            let v = (base + (from + i as u64) as f32 * 0.000001) * gain;
            s[0] += v;
            s[1] += v;
        }
        true
    }
}

#[test]
fn retimed_audio_compound_projects_actual_samples_and_gaps_through_otio_xml() {
    let mut p = Project::start("retime audio");
    let mut sources = Vec::new();
    for path in ["/media/a.wav", "/media/b.wav"] {
        let Outcome::Media(id) = (Command::AddMedia {
            name: path.into(),
            source: MediaSource::Audio { path: path.into() },
            length: Some(120),
            default_duration: 30,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        sources.push(id);
    }
    let inner = |media, start, source_in| ImportedClip {
        media,
        name: "inner".into(),
        start,
        source_in,
        duration: 20,
        speed: 1.0,
        reverse: false,
        freeze: false,
        enabled: true,
        picture_only: false, audio_gain_db: None,
        transition: None,
    };
    let Outcome::Media(compound) = (Command::ImportCompound {
        name: "Retimed scene".into(),
        tracks: vec![ImportedTrack {
            kind: TrackKind::Audio,
            muted: false,
            clips: vec![inner(sources[0], 0, 7), inner(sources[1], 30, 2)],
        }],
        markers: vec![],
        length: 50,
    })
    .apply(&mut p)
    .unwrap() else {
        panic!()
    };
    let a = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    let Outcome::Clip(outer) = (Command::AddClip {
        track: a,
        media: compound,
        start: 10,
        duration: Some(40),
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
    Command::SetClipSpeed {
        clip: outer,
        speed: 2.0,
    }
    .apply(&mut p)
    .unwrap();
    let forward = plan(&p);
    assert_eq!(forward.clips.len(), 2);
    let x = &forward.clips[0];
    let y = &forward.clips[1];
    assert_eq!(
        (
            x.start,
            x.len,
            x.source_in,
            x.speed,
            x.reverse,
            x.preserve_pitch
        ),
        (20_000, 15_000, 24_000, 2.0, false, false)
    );
    assert_eq!(
        (y.start, y.len, y.source_in, y.speed),
        (45_000, 15_000, 4_000, 2.0)
    );
    let mut block = [0.0; 8];
    assert!(mix_block(&forward, &GradientSound, 20_000, &mut block));
    assert!((block[0] - 0.124).abs() < 0.00001 && (block[2] - 0.124002).abs() < 0.00001);
    assert!(mix_block(&forward, &GradientSound, 36_000, &mut block));
    assert_eq!(block, [0.0; 8]);
    Command::SetReverse {
        clip: outer,
        reverse: true,
    }
    .apply(&mut p)
    .unwrap();
    let reverse = plan(&p);
    let b = reverse
        .clips
        .iter()
        .find(|c| c.path.ends_with("b.wav"))
        .unwrap();
    let a = reverse
        .clips
        .iter()
        .find(|c| c.path.ends_with("a.wav"))
        .unwrap();
    assert_eq!(
        (b.start, b.len, b.source_in, b.speed, b.reverse),
        (20_000, 15_000, 4_000, 2.0, true)
    );
    assert_eq!(
        (a.start, a.len, a.source_in, a.speed, a.reverse),
        (45_000, 15_000, 24_000, 2.0, true)
    );
    assert!(mix_block(&reverse, &GradientSound, 20_000, &mut block));
    assert!((block[0] - 0.433999).abs() < 0.00001 && (block[2] - 0.433997).abs() < 0.00001);
    assert!(mix_block(&reverse, &GradientSound, 36_000, &mut block));
    assert_eq!(block, [0.0; 8]);
    let otio = picasso_core::otio::to_otio_report(&p);
    assert_eq!(otio.skipped_nested, 0);
    let xml = picasso_core::xmeml::to_xmeml(&p);
    assert_eq!(xml.skipped, 0);
    for timeline in [
        picasso_core::otio::read_otio(&otio.text, p.fps).unwrap(),
        picasso_core::xmeml::read_xmeml(&xml.text, p.fps).unwrap(),
    ] {
        let c = &timeline
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .clips[0];
        assert_eq!(
            (
                c.record,
                c.source_in,
                c.duration,
                c.speed,
                c.reverse,
                c.available
            ),
            (10, 5, 20, 2.0, true, Some(50))
        );
        let picasso_core::otio::OtioMedia::Nested(nested) = &c.media else {
            panic!()
        };
        let imported = nested
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .clips
            .iter()
            .map(|inner| {
                let picasso_core::otio::OtioMedia::File { path } = &inner.media else {
                    panic!()
                };
                ImportedClip {
                    media: if path.ends_with("a.wav") {
                        sources[0]
                    } else {
                        sources[1]
                    },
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
                }
            })
            .collect();
        let mut round = p.clone();
        let Outcome::Media(new) = (Command::ImportCompound {
            name: nested.name.clone(),
            tracks: vec![ImportedTrack {
                kind: TrackKind::Audio,
                muted: false,
                clips: imported,
            }],
            markers: nested.markers.clone(),
            length: c.available.unwrap(),
        })
        .apply(&mut round)
        .unwrap() else {
            panic!()
        };
        Command::ImportTimeline {
            name: "Retimed import".into(),
            tracks: vec![ImportedTrack {
                kind: TrackKind::Audio,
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
        .apply(&mut round)
        .unwrap();
        let plan = plan(&round);
        let mut actual = [0.0; 8];
        assert!(mix_block(&plan, &GradientSound, 20_000, &mut actual));
        assert!(mix_block(&reverse, &GradientSound, 20_000, &mut block));
        assert_eq!(actual, block);
    }
}

#[test]
fn mixed_multilayer_compound_keeps_picture_tracks_and_audible_mix_in_otio_and_xml() {
    let mut p = Project::start("mixed scene");
    let mut sources = Vec::new();
    for (name, source) in [
        (
            "still A",
            MediaSource::Image {
                path: "/media/a.png".into(),
            },
        ),
        (
            "still B",
            MediaSource::Image {
                path: "/media/b.png".into(),
            },
        ),
        (
            "voice A",
            MediaSource::Audio {
                path: "/media/a.wav".into(),
            },
        ),
        (
            "voice B",
            MediaSource::Audio {
                path: "/media/b.wav".into(),
            },
        ),
    ] {
        let Outcome::Media(id) = (Command::AddMedia {
            name: name.into(),
            source,
            length: Some(100),
            default_duration: 20,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        sources.push(id);
    }
    let clip = |index: usize, start, source_in, duration| ImportedClip {
        media: sources[index],
        name: format!("leaf {index}"),
        start,
        source_in,
        duration,
        speed: 1.0,
        reverse: false,
        freeze: false,
        enabled: true,
        picture_only: false, audio_gain_db: None,
        transition: None,
    };
    let tracks = vec![
        ImportedTrack {
            kind: TrackKind::Video,
            muted: false,
            clips: vec![clip(0, 0, 0, 30)],
        },
        ImportedTrack {
            kind: TrackKind::Video,
            muted: false,
            clips: vec![clip(1, 12, 0, 12)],
        },
        ImportedTrack {
            kind: TrackKind::Audio,
            muted: false,
            clips: vec![clip(2, 4, 7, 20)],
        },
        ImportedTrack {
            kind: TrackKind::Audio,
            muted: false,
            clips: vec![clip(3, 12, 2, 12)],
        },
    ];
    let Outcome::Media(compound) = (Command::ImportCompound {
        name: "Mixed edit".into(),
        tracks,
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
    let original = plan(&p);
    assert_eq!(original.clips.len(), 2);
    let mut expected = [0.0; 8];
    let at = frames_to_samples(&p, 18);
    assert!(mix_block(&original, &GradientSound, at, &mut expected));
    assert!(expected[0] > 0.5);
    let otio = picasso_core::otio::to_otio_report(&p);
    assert_eq!(otio.skipped_nested, 0);
    let xml = picasso_core::xmeml::to_xmeml(&p);
    assert_eq!(xml.skipped, 0);
    for read in [
        picasso_core::otio::read_otio(&otio.text, p.fps).unwrap(),
        picasso_core::xmeml::read_xmeml(&xml.text, p.fps).unwrap(),
    ] {
        assert_eq!(read.skipped, 0);
        let outer = &read.tracks[0].clips[0];
        let picasso_core::otio::OtioMedia::Nested(nested) = &outer.media else {
            panic!()
        };
        let imported: Vec<_> = nested
            .tracks
            .iter()
            .map(|t| ImportedTrack {
                kind: t.kind,
                muted: !t.enabled,
                clips: t
                    .clips
                    .iter()
                    .map(|c| {
                        let picasso_core::otio::OtioMedia::File { path } = &c.media else {
                            panic!()
                        };
                        let media = sources
                            .iter()
                            .find(|id| match &p.media(**id).unwrap().source {
                                MediaSource::Image { path: q } | MediaSource::Audio { path: q } => {
                                    q == path
                                }
                                _ => false,
                            })
                            .copied()
                            .unwrap();
                        ImportedClip {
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
                        }
                    })
                    .collect(),
            })
            .collect();
        assert_eq!(
            imported
                .iter()
                .filter(|t| t.kind == TrackKind::Video && !t.clips.is_empty())
                .count(),
            2
        );
        assert_eq!(
            imported
                .iter()
                .filter(|t| t.kind == TrackKind::Audio && !t.clips.is_empty())
                .count(),
            2
        );
        let mut round = p.clone();
        let Outcome::Media(media) = (Command::ImportCompound {
            name: nested.name.clone(),
            tracks: imported,
            markers: nested.markers.clone(),
            length: outer.available.unwrap(),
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
                    name: outer.name.clone(),
                    start: outer.record,
                    source_in: outer.source_in,
                    duration: outer.duration,
                    speed: outer.speed,
                    reverse: outer.reverse,
                    freeze: outer.freeze,
                    enabled: outer.enabled,
                    picture_only: outer.picture_only, audio_gain_db: outer.audio_gain_db,
                    transition: outer.transition,
                }],
            }],
            markers: vec![],
        }
        .apply(&mut round)
        .unwrap();
        let restored = plan(&round);
        assert_eq!(restored.clips.len(), 2);
        let mut actual = [0.0; 8];
        assert!(mix_block(&restored, &GradientSound, at, &mut actual));
        assert_eq!(actual, expected);
    }
}

#[test]
fn normal_compound_keeps_inner_track_and_shared_bus_dsp_before_outer_gain() {
    let mut p=Project::start("nested bus DSP");
    let frames=p.fps.nominal();
    let Outcome::Media(src)=Command::AddMedia{name:"tone".into(),source:MediaSource::Audio{path:"tone.wav".into()},length:Some(frames*4),default_duration:frames}.apply(&mut p).unwrap() else {panic!("media")};
    let inner=ImportedClip{media:src,name:"inside".into(),start:0,source_in:0,duration:frames,speed:1.0,reverse:false,freeze:false,enabled:true,picture_only: false, audio_gain_db: None,transition:None};
    let Outcome::Media(compound)=Command::ImportCompound{name:"two dialogue tracks".into(),tracks:vec![
        ImportedTrack{kind:TrackKind::Audio,muted:false,clips:vec![inner.clone()]},
        ImportedTrack{kind:TrackKind::Audio,muted:false,clips:vec![inner]},
    ],markers:vec![],length:frames}.apply(&mut p).unwrap() else {panic!("compound")};
    let MediaSource::Compound{timeline,..}=p.media(compound).unwrap().source else{panic!("compound")};
    Command::AddAudioBus{name:"inside".into()}.apply(&mut p).unwrap();
    let bus_id=p.audio_buses[0].id;
    let mut limiter=picasso_core::AudioEffect::new(picasso_core::AudioEffectKind::Limiter);
    limiter.params[0]=6.0;limiter.params[1]=-6.0;
    let mut bus=p.audio_bus(bus_id).unwrap().clone();bus.fx.chain.push(limiter);
    Command::SetAudioBus{bus}.apply(&mut p).unwrap();
    let child=p.timelines.iter_mut().find(|t|t.id==timeline).unwrap();
    for t in &mut child.tracks{t.audio_output=Some(bus_id);}
    child.tracks[0].fx.eq.enabled=true;
    child.tracks[0].fx.eq.low_gain=6.0;
    // The independently mixed inner timeline is our reference before outer clip gain.
    let child_tracks=child.tracks.clone();
    let mut reference=p.clone();
    reference.tracks=child_tracks;
    let reference_plan=plan(&reference);
    let mut expected=vec![0.0;48000*2];
    let mut ref_mixer=picasso_audio::Mixer::new();
    for (i,chunk) in expected.chunks_mut(4800*2).enumerate(){ref_mixer.mix(&reference_plan,&Signal,i as u64*4800,chunk);}
    let track=p.tracks.iter().find(|t|t.kind==TrackKind::Audio).unwrap().id;
    for start in [0,frames*2]{
        let Outcome::Clip(outer)=Command::AddClip{track,media:compound,start,duration:Some(frames),with_sound:false}.apply(&mut p).unwrap()else{panic!("clip")};
        let mut audio=p.clip(outer).unwrap().1.audio;audio.gain_db=-6.0206;
        Command::SetClipAudio{clip:outer,audio}.apply(&mut p).unwrap();
    }
    let nested=plan(&p);
    assert!(nested.clips.iter().all(|c|c.route_override.is_some()));
    let mut actual=vec![0.0;48000*3*2];
    let mut mixer=picasso_audio::Mixer::new();
    for (i,chunk) in actual.chunks_mut(4800*2).enumerate(){mixer.mix(&nested,&Signal,i as u64*4800,chunk);}
    for (i,sample) in expected.iter().enumerate(){
        assert!((actual[i]-sample*0.5).abs()<2e-5,"first instance sample {i}");
        assert!((actual[192000+i]-sample*0.5).abs()<2e-5,"second instance sample {i}");
    }
    assert!(actual[96000..192000].iter().all(|v|*v==0.0));
}

#[test]
fn opt_in_nested_pitch_lock_retains_tone_pitch_and_roundtrips() {
    struct Tone;
    impl SampleSource for Tone{
        fn add_samples(&self,_:MediaId,_:&str,from:u64,gain:f32,out:&mut[f32])->bool{
            for (i,frame) in out.chunks_exact_mut(2).enumerate(){
                let v=((from+i as u64) as f64*std::f64::consts::TAU*440.0/48000.0).sin() as f32 *gain*0.25;
                frame[0]+=v;frame[1]+=v;
            }
            true
        }
    }
    let mut p=Project::start("pitch lock");
    let frames=p.fps.nominal()*2;
    let Outcome::Media(src)=Command::AddMedia{name:"tone".into(),source:MediaSource::Audio{path:"tone.wav".into()},length:Some(frames*2),default_duration:frames}.apply(&mut p).unwrap() else{panic!("media")};
    let inner=ImportedClip{media:src,name:"tone".into(),start:0,source_in:0,duration:frames,speed:1.0,reverse:false,freeze:false,enabled:true,picture_only: false, audio_gain_db: None,transition:None};
    let Outcome::Media(compound)=Command::ImportCompound{name:"retime".into(),tracks:vec![ImportedTrack{kind:TrackKind::Audio,muted:false,clips:vec![inner]}],markers:vec![],length:frames}.apply(&mut p).unwrap()else{panic!("compound")};
    let track=p.tracks.iter().find(|t|t.kind==TrackKind::Audio).unwrap().id;
    let Outcome::Clip(outer)=Command::AddClip{track,media:compound,start:0,duration:Some(frames),with_sound:false}.apply(&mut p).unwrap()else{panic!("clip")};
    Command::SetClipSpeed{clip:outer,speed:2.0}.apply(&mut p).unwrap();
    let measure=|p:&Project|{
        let mut all=vec![0.0;48000*2];
        let mut m=picasso_audio::Mixer::new();
        let plan=plan(p);
        for (i,chunk) in all.chunks_mut(4800*2).enumerate(){m.mix(&plan,&Tone,i as u64*4800,chunk);}
        let left:Vec<_>=all[9600*2..36000*2].chunks_exact(2).map(|s|s[0]).collect();
        let count=left.windows(2).filter(|s|s[0]<=0.0&&s[1]>0.0).count();
        count as f64*48000.0/left.len() as f64
    };
    assert!((measure(&p)-880.0).abs()<10.0);
    let mut audio=p.clip(outer).unwrap().1.audio;audio.compound_pitch_lock=true;
    Command::SetClipAudio{clip:outer,audio}.apply(&mut p).unwrap();
    let reopened=Project::from_json(&p.to_json().unwrap()).unwrap();
    assert!(reopened.clip(outer).unwrap().1.audio.compound_pitch_lock);
    let hz=measure(&reopened);
    assert!((hz-440.0).abs()<15.0,"pitch-locked {hz}Hz");
}
