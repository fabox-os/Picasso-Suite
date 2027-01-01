//! Cut-page ripple replacement is a single native edit. Shift synchronized picture/sound
//! tracks together; refuse an ambiguous manually-linked group or a downstream separated link.
use super::*;

pub(super) fn range_clip(
    p: &Project,
    track: TrackId,
    media: MediaId,
    start: u64,
    source_in: u64,
    duration: Option<u64>,
) -> Result<Clip, EditError> {
    let mut clip = new_clip(p, track, media, start, duration)?;
    let end = source_in
        .checked_add(clip.duration)
        .filter(|v| *v <= MAX_FRAMES)
        .ok_or(EditError::OutOfRange)?;
    if p.media(media)
        .and_then(|m| m.length)
        .is_some_and(|l| end > l)
    {
        return Err(EditError::OutOfRange);
    }
    clip.source_in = source_in;
    Ok(clip)
}

pub(super) fn apply(
    p: &mut Project,
    id: ClipId,
    media: MediaId,
    source_in: u64,
    duration: Option<u64>,
    with_sound: bool,
) -> Result<Outcome, EditError> {
    let (ti, ci) = editable(p, id)?;
    let old = p.tracks[ti].clips[ci].clone();
    let track = p.tracks[ti].id;
    let kind = p.tracks[ti].kind;
    let mut replacement = range_clip(p, track, media, old.start, source_in, duration)?;
    let mut targets = vec![(ti, id)];
    let partners = p.linked_to(id);
    if !partners.is_empty() {
        // This is a true synchronized A/V replacement, not a bulk overwrite of arbitrary
        // editorial links. Deliberately refuse irregular/offset/multi-picture groups.
        if kind != TrackKind::Video || partners.len() != 1 {
            return Err(EditError::Invalid(
                "ripple overwrite needs a synchronized picture/audio pair or an independent clip",
            ));
        }
        let partner = partners[0];
        let (ati, aci) = editable(p, partner)?;
        let sound = &p.tracks[ati].clips[aci];
        if p.tracks[ati].kind != TrackKind::Audio
            || sound.start != old.start
            || sound.duration != old.duration
        {
            return Err(EditError::Invalid(
                "linked sound is not synchronized to the target picture",
            ));
        }
        targets.push((ati, partner));
    }
    let old_end = old.end();
    let new_end = replacement.end();
    let shifted_ids: Vec<ClipId> = targets
        .iter()
        .flat_map(|(t, _)| {
            p.tracks[*t]
                .clips
                .iter()
                .filter(|c| c.start >= old_end)
                .map(|c| c.id)
        })
        .collect();
    if old_end != new_end {
        for &id in &shifted_ids {
            editable(p, id)?;
            if p.linked_to(id)
                .iter()
                .any(|partner| !shifted_ids.contains(partner))
            {
                return Err(EditError::Invalid(
                    "ripple overwrite would separate a downstream linked clip; synchronize tracks or unlink first",
                ));
            }
        }
    }
    let mut q = p.clone();
    for &(ti, id) in &targets {
        q.tracks[ti].clips.retain(|c| c.id != id);
        for c in q.tracks[ti].clips.iter_mut().filter(|c| c.start >= old_end) {
            c.start = shifted(c.start, old_end, new_end)
                .filter(|s| s.checked_add(c.duration).is_some_and(|e| e <= MAX_FRAMES))
                .ok_or(EditError::OutOfRange)?;
        }
    }
    replacement.id = ClipId(q.fresh_id());
    let result = replacement.id;
    let replacement_sound = with_sound
        && kind == TrackKind::Video
        && q.media(media)
            .is_some_and(|m| matches!(m.source, MediaSource::Video { .. }));
    if replacement_sound && targets.len() == 2 {
        let link = q.fresh_id();
        replacement.link = Some(link);
        replacement.sound = false;
        let mut audio = replacement.clone();
        audio.id = ClipId(q.fresh_id());
        audio.sound = true;
        q.tracks[targets[1].0].clips.push(audio);
        sort_clips(&mut q.tracks[targets[1].0]);
    }
    q.tracks[ti].clips.push(replacement);
    sort_clips(&mut q.tracks[ti]);
    if replacement_sound && targets.len() == 1 {
        // Independent picture: put sound only into free space or a new sound track, never
        // move unrelated audio as an accidental side effect.
        add_sound(&mut q, result, SoundEdit::Place)?;
    }
    q.validate()?;
    *p = q;
    Ok(Outcome::Clip(result))
}

/// Marked-range append or smart insert. For insert, ripple both tracks when an existing
/// linked group determines the sound destination; never split an unrelated clip.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_range(
    p: &mut Project,
    track: TrackId,
    media: MediaId,
    start: u64,
    source_in: u64,
    duration: Option<u64>,
    insert: bool,
    with_sound: bool,
) -> Result<Outcome, EditError> {
    let mut clip = range_clip(p, track, media, start, source_in, duration)?;
    let ti = p
        .tracks
        .iter()
        .position(|t| t.id == track)
        .ok_or(EditError::NoSuchTrack)?;
    let kind = p.tracks[ti].kind;
    let sound = with_sound
        && kind == TrackKind::Video
        && p.media(media)
            .is_some_and(|m| matches!(m.source, MediaSource::Video { .. }));
    let mut q = p.clone();
    if !insert {
        if !q.can_place(track, start, clip.duration, None) {
            return Err(EditError::Overlap);
        }
        clip.id = ClipId(q.fresh_id());
        let id = clip.id;
        q.tracks[ti].clips.push(clip);
        sort_clips(&mut q.tracks[ti]);
        if sound {
            add_sound(&mut q, id, SoundEdit::Place)?;
        }
        *p = q;
        return Ok(Outcome::Clip(id));
    }
    let mut affected = vec![ti];
    // Find linked audio tracks of every later picture. They all must move together.
    if kind == TrackKind::Video {
        for c in p.tracks[ti].clips.iter().filter(|c| c.start >= start) {
            for id in p.linked_to(c.id) {
                let (partner, _) = p.locate(id).ok_or(EditError::NoSuchClip)?;
                if p.tracks[partner].kind != TrackKind::Audio {
                    return Err(EditError::Invalid(
                        "smart insert would split an editorial link",
                    ));
                }
                if !affected.contains(&partner) {
                    affected.push(partner);
                }
            }
        }
        if affected.len() > 2 {
            return Err(EditError::Invalid(
                "smart insert has multiple linked sound tracks",
            ));
        }
        if affected.len() == 1 && sound {
            // Use an available audio track at the same edit point, or allocate one only if
            // there is no suitable track. Do not cut an unrelated audio bed.
            let free = q
                .tracks
                .iter()
                .enumerate()
                .find(|(_, t)| {
                    t.kind == TrackKind::Audio
                        && !t.locked
                        && !t.clips.iter().any(|c| c.start < start && c.end() > start)
                })
                .map(|(i, _)| i);
            let audio = if let Some(i) = free {
                i
            } else {
                let Outcome::Track(id) = Command::AddTrack {
                    kind: TrackKind::Audio,
                }
                .apply(&mut q)?
                else {
                    return Err(EditError::NoSuchTrack);
                };
                q.tracks
                    .iter()
                    .position(|t| t.id == id)
                    .ok_or(EditError::NoSuchTrack)?
            };
            affected.push(audio);
        }
    }
    let mut shifted_ids = Vec::new();
    for &i in &affected {
        let t = &q.tracks[i];
        if t.locked {
            return Err(EditError::Locked);
        }
        if t.clips.iter().any(|c| c.start < start && c.end() > start) {
            return Err(EditError::Invalid(
                "smart insert requires a cut or free space on synchronized tracks",
            ));
        }
        for c in t.clips.iter().filter(|c| c.start >= start) {
            if c.locked {
                return Err(EditError::ClipLocked);
            }
            shifted_ids.push(c.id);
        }
    }
    for &id in &shifted_ids {
        if q.linked_to(id).iter().any(|p| !shifted_ids.contains(p)) {
            return Err(EditError::Invalid(
                "smart insert would separate linked downstream clips",
            ));
        }
    }
    for &i in &affected {
        for c in q.tracks[i].clips.iter_mut().filter(|c| c.start >= start) {
            c.start = c
                .start
                .checked_add(clip.duration)
                .filter(|s| s.checked_add(c.duration).is_some_and(|e| e <= MAX_FRAMES))
                .ok_or(EditError::OutOfRange)?;
        }
    }
    clip.id = ClipId(q.fresh_id());
    let id = clip.id;
    if sound {
        let link = q.fresh_id();
        clip.link = Some(link);
        clip.sound = false;
        let mut audio = clip.clone();
        audio.id = ClipId(q.fresh_id());
        audio.sound = true;
        q.tracks[affected[1]].clips.push(audio);
        sort_clips(&mut q.tracks[affected[1]]);
    }
    q.tracks[ti].clips.push(clip);
    sort_clips(&mut q.tracks[ti]);
    q.validate()?;
    *p = q;
    Ok(Outcome::Clip(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    fn video(s: &mut Session, name: &str, len: u64) -> MediaId {
        let Outcome::Media(id) = s
            .dispatch(Command::AddMedia {
                name: name.into(),
                source: MediaSource::Video {
                    path: format!("{name}.mov"),
                },
                length: Some(len),
                default_duration: len,
            })
            .unwrap()
        else {
            panic!()
        };
        id
    }
    fn place(s: &mut Session, media: MediaId, start: u64, duration: u64) -> ClipId {
        let track = s.project().tracks[0].id;
        let Outcome::Clip(id) = s
            .dispatch(Command::AddClip {
                track,
                media,
                start,
                duration: Some(duration),
                with_sound: true,
            })
            .unwrap()
        else {
            panic!()
        };
        id
    }
    #[test]
    fn synchronized_replace_and_downstream_sound_shift_persist_undo() {
        let mut s = Session::new(Project::new("Linked ripple"));
        let a = video(&mut s, "old", 40);
        let b = video(&mut s, "new", 60);
        let id = place(&mut s, a, 0, 20);
        let tail = place(&mut s, a, 24, 16);
        let tail_sound = s.project().linked_to(tail)[0];
        let original = s.project().to_json().unwrap();
        let Outcome::Clip(made) = s
            .dispatch(Command::RippleOverwrite {
                clip: id,
                media: b,
                source_in: 7,
                duration: Some(30),
                with_sound: true,
            })
            .unwrap()
        else {
            panic!()
        };
        let p = s.project();
        let sound = p.linked_to(made)[0];
        let (_, v) = p.clip(made).unwrap();
        let (_, a) = p.clip(sound).unwrap();
        assert_eq!(
            (v.start, v.duration, v.source_in, v.sound),
            (0, 30, 7, false)
        );
        assert_eq!(
            (a.start, a.duration, a.source_in, a.sound),
            (0, 30, 7, true)
        );
        assert_eq!(p.clip(tail).unwrap().1.start, 34);
        assert_eq!(p.clip(tail_sound).unwrap().1.start, 34);
        let saved = Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(saved.linked_to(made), vec![sound]);
        assert!(s.undo());
        assert_eq!(s.project().to_json().unwrap(), original);
        assert!(s.redo());
        let target = s.project().clip(made).unwrap().1.id;
        let Outcome::Clip(short) = s
            .dispatch(Command::RippleOverwrite {
                clip: target,
                media: b,
                source_in: 2,
                duration: Some(10),
                with_sound: true,
            })
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(s.project().clip(short).unwrap().1.duration, 10);
        assert_eq!(s.project().clip(tail).unwrap().1.start, 14);
        assert_eq!(s.project().clip(tail_sound).unwrap().1.start, 14);
    }
    #[test]
    fn marked_insert_preserves_picture_and_sound_source_ranges() {
        let mut s = Session::new(Project::new("Marked source"));
        let a = video(&mut s, "old", 40);
        let b = video(&mut s, "new", 60);
        let tail = place(&mut s, a, 10, 20);
        let tail_sound = s.project().linked_to(tail)[0];
        let track = s.project().tracks[0].id;
        let Outcome::Clip(made) = s
            .dispatch(Command::PlaceSourceRange {
                track,
                media: b,
                start: 10,
                source_in: 8,
                duration: Some(12),
                insert: true,
                with_sound: true,
            })
            .unwrap()
        else {
            panic!()
        };
        let sound = s.project().linked_to(made)[0];
        for id in [made, sound] {
            let c = s.project().clip(id).unwrap().1;
            assert_eq!((c.start, c.source_in, c.duration), (10, 8, 12));
        }
        for id in [tail, tail_sound] {
            assert_eq!(s.project().clip(id).unwrap().1.start, 22);
        }
        let loaded = Project::from_json(&s.project().to_json().unwrap()).unwrap();
        assert_eq!(loaded.linked_to(made), vec![sound]);
        assert!(s.undo());
        assert_eq!(s.project().clip(tail).unwrap().1.start, 10);
        let Outcome::Clip(made) = s
            .dispatch(Command::PlaceSourceRange {
                track,
                media: b,
                start: 30,
                source_in: 5,
                duration: Some(10),
                insert: false,
                with_sound: true,
            })
            .unwrap()
        else {
            panic!()
        };
        let sound = s.project().linked_to(made)[0];
        assert_eq!(s.project().clip(sound).unwrap().1.source_in, 5);
    }
    #[test]
    fn locked_or_cross_track_downstream_link_refuses_whole_edit() {
        let mut s = Session::new(Project::new("Refusal"));
        let a = video(&mut s, "old", 40);
        let b = video(&mut s, "new", 60);
        let id = place(&mut s, a, 0, 20);
        let tail = place(&mut s, a, 24, 16);
        let partner = s.project().linked_to(id)[0];
        let track = s.project().clip(partner).unwrap().0.id;
        s.dispatch(Command::SetTrackLocked {
            track,
            locked: true,
        })
        .unwrap();
        let before = s.project().to_json().unwrap();
        let edit = Command::RippleOverwrite {
            clip: id,
            media: b,
            source_in: 0,
            duration: Some(30),
            with_sound: true,
        };
        assert!(s.dispatch(edit.clone()).is_err());
        assert_eq!(s.project().to_json().unwrap(), before);
        s.dispatch(Command::SetTrackLocked {
            track,
            locked: false,
        })
        .unwrap();
        let displacement = s.project().linked_to(tail)[0];
        let Outcome::Track(extra) = s
            .dispatch(Command::AddTrack {
                kind: TrackKind::Audio,
            })
            .unwrap()
        else {
            panic!()
        };
        s.dispatch(Command::SetLinkedSelection { on: false })
            .unwrap();
        s.dispatch(Command::MoveClip {
            clip: displacement,
            track: extra,
            start: 24,
        })
        .unwrap();
        let before = s.project().to_json().unwrap();
        assert!(s.dispatch(edit).is_err());
        assert_eq!(s.project().to_json().unwrap(), before);
    }
}
