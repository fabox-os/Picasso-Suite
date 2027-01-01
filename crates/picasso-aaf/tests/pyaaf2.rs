//! The AAF reader on a file it did not write: `data/pyaaf2-edit.aaf`, written by pyaaf2 (see
//! `data/make_pyaaf2_sample.py` for what is in it), laid out as Avid Media Composer lays out an
//! edit (master mobs, file source mobs with locators, tape mobs at 10:00:00:00).

use picasso_core::otio::{OtioMedia, OtioTrack};
use picasso_core::{Fps, TrackKind, Transition, TransitionKind};

const SAMPLE: &[u8] = include_bytes!("data/pyaaf2-edit.aaf");

fn places(track: &OtioTrack) -> Vec<(u64, u64, u64)> {
    track
        .clips
        .iter()
        .map(|c| (c.record, c.duration, c.source_in))
        .collect()
}

fn file(path: &str) -> OtioMedia {
    OtioMedia::File { path: path.into() }
}

#[test]
fn an_edit_written_by_pyaaf2_is_read() {
    let t = picasso_aaf::read_aaf(SAMPLE, Fps { num: 25, den: 1 }).unwrap();
    assert_eq!(t.name, "Edit from pyaaf2");
    assert_eq!(
        t.markers
            .iter()
            .map(|m| (m.frame, m.name.as_str()))
            .collect::<Vec<_>>(),
        [(15, "First marker"), (75, "Second marker")]
    );
    assert_eq!(
        t.markers.iter().map(|m| m.color).collect::<Vec<_>>(),
        [0, 6]
    );
    let kinds: Vec<TrackKind> = t.tracks.iter().map(|t| t.kind).collect();
    assert_eq!(kinds, [TrackKind::Video, TrackKind::Audio]);
    let (v1, a1) = (&t.tracks[0], &t.tracks[1]);

    // Shot A ends at the dissolve's cut (5 frames into it) and shot B starts there, with the
    // dissolve's frames before the cut as its handle; after a 25-frame filler, shot A again from
    // inside its effect, then a clip referencing the picture slot of the nested composition.
    assert_eq!(
        places(v1),
        [
            (0, 45, 10),
            (45, 35, 5),
            (105, 30, 100),
            (135, 20, 200),
            (155, 20, 300),
            (175, 20, 400),
            (195, 20, 0),
            (215, 10, 0)
        ]
    );
    assert_eq!(t.skipped, 0);
    assert_eq!(v1.clips[0].transition, None);
    assert_eq!(
        v1.clips[1].transition,
        Some(Transition {
            kind: TransitionKind::CrossDissolve,
            frames: 10,
            settings: Default::default()
        })
    );
    // Each clip is found through its master and file source mob, to the file's address; the
    // name is the master clip's, as the editor shows it.
    assert_eq!(v1.clips[0].media, file("C:/Media/shot A.mov"));
    assert_eq!(v1.clips[0].media_name, "shot A.mov");
    assert_eq!(v1.clips[0].name, "Shot A");
    assert_eq!(v1.clips[0].available, Some(600));
    assert_eq!(v1.clips[1].media, file("/Volumes/Media/B.mxf"));
    assert_eq!(v1.clips[2].media, file("C:/Media/shot A.mov"));

    // Three isolated time warps are standard AAF operations, independently authored.
    assert_eq!(
        (v1.clips[3].speed, v1.clips[3].reverse, v1.clips[3].freeze),
        (2.0, false, false)
    );
    assert_eq!(
        (v1.clips[4].speed, v1.clips[4].reverse, v1.clips[4].freeze),
        (1.0, true, false)
    );
    assert_eq!(
        (v1.clips[5].speed, v1.clips[5].reverse, v1.clips[5].freeze),
        (1.0, false, true)
    );

    let OtioMedia::Nested(nested) = &v1.clips[6].media else {
        panic!("expected referenced composition slot")
    };
    assert_eq!(v1.clips[6].available, Some(20));
    assert_eq!(nested.tracks.len(), 1);
    assert_eq!(
        nested.tracks[0].clips[0].media,
        file("/Volumes/Media/B.mxf")
    );

    assert_eq!((v1.clips[7].speed, v1.clips[7].reverse), (2.0, true));
    assert!(matches!(v1.clips[7].media, OtioMedia::Nested(_)));
    // The sound's master counts 48 kHz samples: 19200 of them is frame 10 at 25 fps, and the
    // file's 60 seconds are 1500 frames.
    assert_eq!(places(a1), [(0, 50, 10), (60, 20, 5), (195, 15, 2)]);
    assert_eq!(a1.clips[0].media, file("C:/Media/sound.wav"));
    assert_eq!(a1.clips[0].available, Some(1500));
    let OtioMedia::Nested(audio) = &a1.clips[1].media else {
        panic!("audio nested slot")
    };
    assert_eq!(audio.tracks[0].kind, TrackKind::Audio);
    assert_eq!(audio.tracks[0].clips[0].source_in, 20);
    assert_eq!(a1.clips[1].available, Some(30));
    let OtioMedia::Nested(mixed_sound) = &a1.clips[2].media else {
        panic!("mixed sound slot")
    };
    assert_eq!(mixed_sound.name, nested.name);
    assert_eq!(mixed_sound.tracks.len(), 1);
    assert_eq!(mixed_sound.tracks[0].kind, TrackKind::Audio);
    assert_eq!(mixed_sound.tracks[0].clips[0].source_in, 30);
    assert_eq!(a1.clips[2].available, Some(20));
}

#[test]
fn the_same_edit_is_read_at_another_frame_rate() {
    let t = picasso_aaf::read_aaf(SAMPLE, Fps { num: 50, den: 1 }).unwrap();
    assert_eq!(places(&t.tracks[0])[0], (0, 90, 20));
    assert_eq!(
        places(&t.tracks[1]),
        [(0, 100, 20), (120, 40, 10), (390, 30, 4)]
    );
}

#[test]
fn independently_authored_bad_slot_and_unknown_audio_warp_are_not_guessed() {
    let normal = picasso_aaf::read_aaf(SAMPLE, Fps { num: 25, den: 1 }).unwrap();
    let bad = picasso_aaf::read_aaf(
        include_bytes!("data/pyaaf2-invalid-slots.aaf"),
        Fps { num: 25, den: 1 },
    )
    .unwrap();
    assert_eq!(bad.skipped, 2);
    for (before, after, gap) in [
        (&normal.tracks[0], &bad.tracks[0], 5),
        (&normal.tracks[1], &bad.tracks[1], 7),
    ] {
        let old = before.clips.last().unwrap();
        let next = after.clips.last().unwrap();
        assert_eq!(after.clips.len(), before.clips.len() + 1);
        assert_eq!(
            (next.record, next.duration),
            (old.record + old.duration + gap, 5)
        );
    }
}

#[test]
fn independently_authored_constant_gain_and_invalid_negative_amplitude() {
    let t = picasso_aaf::read_aaf(
        include_bytes!("data/pyaaf2-audio-gain.aaf"),
        Fps { num: 25, den: 1 },
    )
    .unwrap();
    let a = &t.tracks[1];
    let last = &a.clips[3..];
    assert_eq!(last.len(), 4);
    assert_eq!(
        (
            last[0].record,
            last[1].record,
            last[2].record,
            last[3].record
        ),
        (210, 220, 230, 250)
    );
    assert!((last[0].audio_gain_db.unwrap() + 6.0206).abs() < 0.0001);
    assert!((last[1].audio_gain_db.unwrap() - 6.0206).abs() < 0.0001);
    assert_eq!(last[2].audio_gain_db, Some(picasso_core::MIN_GAIN_DB));
    assert_eq!(last[3].audio_gain_db, None);
    assert_eq!(t.skipped, 1);
}

#[test]
fn cfb_header_counts_and_truncated_sectors_are_refused_before_allocating() {
    for offset in [40usize, 44, 64, 72] {
        let mut bad = SAMPLE.to_vec();
        bad[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(
            picasso_aaf::read_aaf(&bad, Fps { num: 25, den: 1 }).is_err(),
            "{offset}"
        );
    }
    assert!(picasso_aaf::read_aaf(&SAMPLE[..SAMPLE.len() - 1], Fps { num: 25, den: 1 }).is_err());
}
