//! Reading an AAF file's timeline: the composition an editor exported (Avid Media Composer, Pro
//! Tools, Premiere, Resolve, or this program), as the timeline an OpenTimelineIO file is read
//! into, so the two are imported the same way.
//!
//! Written from the same AMWA specifications as the writer. The objects are read from the
//! compound file's storages and `properties` streams; the timeline is the top-level composition
//! mob (or the one no other composition uses), each of its picture and sound slots a track, and
//! each source clip is followed through its master mob to the file source mob, whose locator
//! gives the file's address. A transition overlaps the clips on either side of it, as AAF lays
//! it out, and becomes a dissolve on the cut at its cut point.
//!
//! The file is untrusted: the objects read, how deep they nest and the size of a stream are
//! capped, and nothing here panics. Normal-speed picture-slot references to composition mobs
//! are reconstructed as editable nested timelines. Unsupported source/effect forms are skipped.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

use cfb::CompoundFile;
use picasso_core::otio::{MAX_ITEMS, OtioClip, OtioMedia, OtioTimeline, OtioTrack, path_of_url};
use picasso_core::{Fps, Marker, TrackKind, Transition, TransitionKind};
use uuid::Uuid;

use crate::{SF_DATA, SF_STRONG, SF_STRONG_SET, SF_STRONG_VECTOR, SF_WEAK, class, data, id, pid};

/// Objects read from one file at most, how deep they may nest, and the most bytes of one stream.
const MAX_OBJECTS: usize = 100_000;
const MAX_READ_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_STREAM: u64 = 16 * 1024 * 1024;

/// Classes read here besides the writer's.
const SELECTOR: Uuid = id("0d010101-0101-0e00-060e-2b3402060101");
const ESSENCE_GROUP: Uuid = id("0d010101-0101-0500-060e-2b3402060101");

/// Property ids read here besides the writer's.
const USAGE_CODE: u16 = 0x4408;
const SELECTED: u16 = 0x0f01;
const CHOICES: u16 = 0x0501;
const INPUT_SEGMENTS: u16 = 0x0b02;

/// A composition meant as an editor's timeline, rather than one used inside another.
const USAGE_TOP_LEVEL: Uuid = id("0d010102-0101-0300-060e-2b3404010105");
/// The data definitions of pictures and sound that older Avid files use.
const LEGACY_PICTURE: Uuid = id("6f3c8ce1-6cef-11d2-807d-006008143e6f");
const LEGACY_SOUND: Uuid = id("78e1ebe1-6cef-11d2-807d-006008143e6f");
const PICTURE_WITH_MATTE: Uuid = id("05cba731-1daa-11d3-80ad-006008143e6f");

/// A property as read: its bytes, the objects it holds, or the key of what it refers to.
enum Prop {
    Data(Vec<u8>),
    Strong(Box<Object>),
    /// A vector or a set of objects.
    List(Vec<Object>),
    Weak(Vec<u8>),
}

struct Object {
    class: Uuid,
    props: Vec<(u16, Prop)>,
}

impl Object {
    fn get(&self, pid: u16) -> Option<&Prop> {
        self.props.iter().find(|(p, _)| *p == pid).map(|(_, v)| v)
    }

    fn data(&self, pid: u16) -> Option<&[u8]> {
        match self.get(pid) {
            Some(Prop::Data(b)) => Some(b),
            _ => None,
        }
    }

    fn strong(&self, pid: u16) -> Option<&Object> {
        match self.get(pid) {
            Some(Prop::Strong(o)) => Some(o),
            _ => None,
        }
    }

    fn list(&self, pid: u16) -> &[Object] {
        match self.get(pid) {
            Some(Prop::List(items)) => items,
            _ => &[],
        }
    }

    /// The id a weak reference names (a definition's AUID).
    fn weak_auid(&self, pid: u16) -> Option<Uuid> {
        match self.get(pid) {
            Some(Prop::Weak(key)) => Uuid::from_slice_le(key).ok(),
            _ => None,
        }
    }

    fn i64(&self, pid: u16) -> Option<i64> {
        Some(i64::from_le_bytes(
            self.data(pid)?.get(..8)?.try_into().ok()?,
        ))
    }

    fn u32(&self, pid: u16) -> Option<u32> {
        Some(u32::from_le_bytes(
            self.data(pid)?.get(..4)?.try_into().ok()?,
        ))
    }

    fn auid(&self, pid: u16) -> Option<Uuid> {
        Uuid::from_slice_le(self.data(pid)?.get(..16)?).ok()
    }

    /// A rational (an edit or sample rate), numerator and denominator both above 0.
    fn rate(&self, pid: u16) -> Option<(i64, i64)> {
        let b = self.data(pid)?;
        let num = i32::from_le_bytes(b.get(..4)?.try_into().ok()?);
        let den = i32::from_le_bytes(b.get(4..8)?.try_into().ok()?);
        (num > 0 && den > 0).then_some((i64::from(num), i64::from(den)))
    }

    fn text(&self, pid: u16) -> Option<String> {
        utf16(self.data(pid)?)
    }
}

/// UTF-16 (little-endian) text up to its terminating zero.
fn utf16(bytes: &[u8]) -> Option<String> {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16(&units).ok()
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn join(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{parent}/{name}")
    }
}

/// The storage a strong reference names, inside `parent`: a plain name only, so that the file
/// cannot send the reader up or across the tree (`..`, `a/b`), round in a loop.
fn child(parent: &str, value: &[u8]) -> Result<(String, String), String> {
    let name = utf16(value).ok_or("the AAF file is damaged")?;
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        return Err("the AAF file names a storage outside the object".into());
    }
    let path = join(parent, &name);
    Ok((name, path))
}

struct Reader<'a> {
    cf: CompoundFile<Cursor<&'a [u8]>>,
    objects: usize,
    read_bytes: u64,
}

impl Reader<'_> {
    fn stream(&mut self, path: &str) -> Result<Vec<u8>, String> {
        let mut s = self
            .cf
            .open_stream(path)
            .map_err(|e| format!("the AAF file is damaged ({e})"))?;
        self.read_bytes = self
            .read_bytes
            .checked_add(s.len())
            .ok_or("AAF metadata byte budget exceeded")?;
        if self.read_bytes > MAX_READ_BYTES {
            return Err("AAF metadata byte budget exceeded".into());
        }
        if s.len() > MAX_STREAM {
            return Err("the AAF file has a property stream too large to read".into());
        }
        let mut out = Vec::new();
        s.read_to_end(&mut out)
            .map_err(|e| format!("the AAF file could not be read ({e})"))?;
        Ok(out)
    }

    /// The property entries of the object at `path`: id, stored form and value.
    fn entries(&mut self, path: &str) -> Result<Vec<(u16, u16, Vec<u8>)>, String> {
        let b = self.stream(&join(path, "properties"))?;
        match b.first() {
            Some(0x4c) => {}
            Some(0x42) => return Err("this AAF file is big-endian, which is not read yet".into()),
            _ => return Err("this is not an AAF file (no property stream)".into()),
        }
        let count = usize::from(u16_at(&b, 2).ok_or("the AAF file is damaged")?);
        let mut value_at = 4 + count * 6;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let at = 4 + i * 6;
            let (Some(pid), Some(form), Some(len)) =
                (u16_at(&b, at), u16_at(&b, at + 2), u16_at(&b, at + 4))
            else {
                return Err("the AAF file is damaged".into());
            };
            let len = usize::from(len);
            let value = b
                .get(value_at..value_at + len)
                .ok_or("the AAF file is damaged")?
                .to_vec();
            value_at += len;
            out.push((pid, form, value));
        }
        Ok(out)
    }

    fn object(&mut self, path: &str, depth: usize) -> Result<Object, String> {
        self.objects += 1;
        if self.objects > MAX_OBJECTS {
            return Err("the AAF file holds too many objects".into());
        }
        if depth > MAX_DEPTH {
            return Err("the AAF file nests too deep".into());
        }
        let class = *self
            .cf
            .entry(path)
            .map_err(|e| format!("the AAF file is damaged ({e})"))?
            .clsid();
        let mut props = Vec::new();
        for (pid, form, value) in self.entries(path)? {
            if let Some(prop) = self.prop(path, form, &value, depth)? {
                props.push((pid, prop));
            }
        }
        Ok(Object { class, props })
    }

    fn prop(
        &mut self,
        path: &str,
        form: u16,
        value: &[u8],
        depth: usize,
    ) -> Result<Option<Prop>, String> {
        Ok(Some(match form {
            SF_DATA => Prop::Data(value.to_vec()),
            SF_STRONG => {
                let (_, at) = child(path, value)?;
                Prop::Strong(Box::new(self.object(&at, depth + 1)?))
            }
            SF_STRONG_VECTOR | SF_STRONG_SET => {
                let (name, _) = child(path, value)?;
                let index = self.stream(&join(path, &format!("{name} index")))?;
                let count = u32_at(&index, 0).ok_or("the AAF file is damaged")? as usize;
                // A vector's entries are local keys; a set's are a local key, a reference count
                // and the key, whose size the index gives after the key's property id.
                let (first, step) = if form == SF_STRONG_VECTOR {
                    (12, 4)
                } else {
                    let size = usize::from(*index.get(14).ok_or("the AAF file is damaged")?);
                    (15, 8 + size)
                };
                if count > MAX_OBJECTS
                    || count
                        .checked_mul(step)
                        .and_then(|n| n.checked_add(first))
                        .is_none_or(|n| n > index.len())
                {
                    return Err("Invalid or excessive AAF collection size".into());
                }
                let mut items = Vec::new();
                let mut locals = HashSet::new();
                for i in 0..count {
                    let Some(local) = u32_at(&index, first + i * step) else {
                        return Err("the AAF file is damaged".into());
                    };
                    if !locals.insert(local) {
                        return Err("Duplicate AAF collection reference".into());
                    }
                    let at = join(path, &format!("{name}{{{local:x}}}"));
                    items.push(self.object(&at, depth + 1)?);
                }
                Prop::List(items)
            }
            SF_WEAK => {
                let size = usize::from(*value.get(4).ok_or("the AAF file is damaged")?);
                Prop::Weak(
                    value
                        .get(5..5 + size)
                        .ok_or("the AAF file is damaged")?
                        .to_vec(),
                )
            }
            // Weak reference vectors and sets, and forms this reader has no use for.
            _ => return Ok(None),
        }))
    }
}

/// Every mob a component tree refers to.
fn referenced(obj: &Object, out: &mut Vec<Vec<u8>>) {
    if obj.class == class::SOURCE_CLIP {
        if let Some(id) = obj.data(pid::SOURCE_ID) {
            out.push(id.to_vec());
        }
    }
    for (_, p) in &obj.props {
        match p {
            Prop::Strong(o) => referenced(o, out),
            Prop::List(items) => items.iter().for_each(|o| referenced(o, out)),
            _ => {}
        }
    }
}

/// Picture or sound, from a component's data definition.
fn kind_of(obj: &Object) -> Option<TrackKind> {
    match obj.weak_auid(pid::DATA_DEFINITION)? {
        k if k == data::PICTURE || k == LEGACY_PICTURE || k == PICTURE_WITH_MATTE => {
            Some(TrackKind::Video)
        }
        k if k == data::SOUND || k == LEGACY_SOUND => Some(TrackKind::Audio),
        _ => None,
    }
}

/// The source clip a segment plays: itself, or the one inside an effect, a selector or a group
/// of alternatives.
fn source_clip_of(seg: &Object) -> Option<&Object> {
    match seg.class {
        c if c == class::SOURCE_CLIP => Some(seg),
        c if c == class::OPERATION_GROUP => {
            seg.list(INPUT_SEGMENTS).first().and_then(source_clip_of)
        }
        c if c == SELECTOR => seg.strong(SELECTED).and_then(source_clip_of),
        c if c == ESSENCE_GROUP => seg.list(CHOICES).first().and_then(source_clip_of),
        c if c == class::SEQUENCE => seg.list(pid::COMPONENTS).iter().find_map(source_clip_of),
        _ => None,
    }
}

/// AMWA AS-01 §12.3–12.4: a constant SpeedRatio is output length / input length;
/// the negative value reverses that input span. Repeat is a separate one-frame effect.
/// Unsupported varying/invalid ratios must not silently become normal-speed clips.
fn video_retime(seg: &Object) -> Result<(f32, bool, bool), ()> {
    const SPEED: Uuid = super::id("9d2ea890-0968-11d3-8a38-0050040ef7d2");
    const REPEAT: Uuid = super::id("9d2ea891-0968-11d3-8a38-0050040ef7d2");
    const SPEED_RATIO: Uuid = super::id("72559a80-24d7-11d3-8a50-0050040ef7d2");
    const CONSTANT_VALUE: Uuid = super::id("0d010101-0101-3d00-060e-2b3402060101");
    const RATIONAL: Uuid = super::id("03010100-0000-0000-060e-2b3401040101");
    if seg.class != class::OPERATION_GROUP {
        return Ok((1.0, false, false));
    }
    let op = seg.weak_auid(pid::OPERATION);
    if op != Some(SPEED) && op != Some(REPEAT) {
        return Ok((1.0, false, false));
    }
    let [input] = seg.list(INPUT_SEGMENTS) else {
        return Err(());
    };
    if input.class != class::SOURCE_CLIP {
        return Err(());
    }
    if op == Some(REPEAT) {
        return if input.i64(pid::LENGTH) == Some(1) {
            Ok((1.0, false, true))
        } else {
            Err(())
        };
    }
    let parameter = seg
        .list(0x0b03)
        .iter()
        .find(|p| p.auid(0x4c01) == Some(SPEED_RATIO))
        .ok_or(())?;
    if parameter.class != CONSTANT_VALUE {
        return Err(());
    }
    let value = parameter.data(0x4d01).ok_or(())?;
    if value.len() != 25
        || value[0] != 0x4c
        || Uuid::from_slice_le(&value[1..17]).ok() != Some(RATIONAL)
    {
        return Err(());
    }
    let numerator = i32::from_le_bytes(value[17..21].try_into().map_err(|_| ())?);
    let denominator = i32::from_le_bytes(value[21..25].try_into().map_err(|_| ())?);
    if numerator == 0 || denominator == 0 {
        return Err(());
    }
    let ratio = denominator as f64 / numerator as f64;
    let speed = ratio.abs() as f32;
    if !(picasso_core::MIN_SPEED..=picasso_core::MAX_SPEED).contains(&speed) {
        return Err(());
    }
    Ok((speed, ratio < 0.0, false))
}

/// Constant mono/stereo AudioGain, normalized to the exact native gain domain. Zero is
/// native silence; negative, out-of-range, varying, malformed or extra parameters never guess.
fn audio_gain(seg: &Object) -> Result<Option<f32>, ()> {
    const MONO: Uuid = super::id("9d2ea894-0968-11d3-8a38-0050040ef7d2");
    const STEREO: Uuid = super::id("9d2ea895-0968-11d3-8a38-0050040ef7d2");
    const AMP: Uuid = super::id("e4962321-2267-11d3-8a4c-0050040ef7d2");
    const CONSTANT: Uuid = super::id("0d010101-0101-3d00-060e-2b3402060101");
    const RATIONAL: Uuid = super::id("03010100-0000-0000-060e-2b3401040101");
    if seg.class != class::OPERATION_GROUP {
        return Ok(None);
    }
    if !matches!(seg.weak_auid(pid::OPERATION), Some(MONO | STEREO)) {
        return Err(());
    }
    let [input] = seg.list(INPUT_SEGMENTS) else {
        return Err(());
    };
    if input.class != class::SOURCE_CLIP || input.i64(pid::LENGTH) != seg.i64(pid::LENGTH) {
        return Err(());
    }
    let [param] = seg.list(0x0b03) else {
        return Err(());
    };
    if param.class != CONSTANT || param.auid(0x4c01) != Some(AMP) {
        return Err(());
    }
    let value = param.data(0x4d01).ok_or(())?;
    if value.len() != 25
        || value[0] != 0x4c
        || Uuid::from_slice_le(&value[1..17]).ok() != Some(RATIONAL)
    {
        return Err(());
    }
    let n = i32::from_le_bytes(value[17..21].try_into().map_err(|_| ())?);
    let d = i32::from_le_bytes(value[21..25].try_into().map_err(|_| ())?);
    if d == 0 {
        return Err(());
    }
    let amplitude = f64::from(n) / f64::from(d);
    if amplitude == 0.0 {
        return Ok(Some(picasso_core::MIN_GAIN_DB));
    }
    if amplitude < 0.0 {
        return Err(());
    }
    let db = (20.0 * amplitude.log10()) as f32;
    if !(picasso_core::MIN_GAIN_DB < db && db <= picasso_core::MAX_GAIN_DB) {
        return Err(());
    }
    Ok(Some(db))
}

/// Frames of the project in `value` units of `rate` (numerator, denominator).
fn frames(value: i64, rate: (i64, i64), fps: f64) -> u64 {
    let f = (value as f64 * rate.1 as f64 / rate.0 as f64 * fps).round();
    if f.is_finite() && f > 0.0 {
        (f as u64).min(picasso_core::project::MAX_FRAMES)
    } else {
        0
    }
}

/// A file of the timeline: where it is, its name and its length (frames of the project).
struct Source {
    media: OtioMedia,
    name: String,
    clip_name: String,
    available: Option<u64>,
    /// Where the file's first frame is in the source clip's time, and that time's rate.
    offset: i64,
    rate: Option<(i64, i64)>,
}

/// The address of a file source mob's media, from its descriptor's (or a sub-descriptor's)
/// network locator.
fn locator_of(descriptor: &Object) -> Option<String> {
    descriptor
        .list(pid::LOCATOR)
        .iter()
        .find_map(|l| l.text(pid::URL_STRING))
        .or_else(|| {
            descriptor
                .list(pid::FILE_DESCRIPTORS)
                .iter()
                .find_map(locator_of)
        })
}

/// The length of a descriptor's essence in frames of the project.
fn length_of(descriptor: &Object, fps: f64) -> Option<u64> {
    let own = descriptor
        .i64(pid::FILE_LENGTH)
        .zip(descriptor.rate(pid::SAMPLE_RATE))
        .map(|(l, r)| frames(l, r, fps))
        .filter(|l| *l > 0);
    own.or_else(|| {
        descriptor
            .list(pid::FILE_DESCRIPTORS)
            .iter()
            .filter_map(|d| length_of(d, fps))
            .max()
    })
}

struct Timeline<'a> {
    /// The mobs by id: a large project holds tens of thousands, and every clip looks some up.
    mobs: HashMap<&'a [u8], &'a Object>,
    fps: f64,
}

impl<'a> Timeline<'a> {
    fn mob(&self, id: &[u8]) -> Option<&'a Object> {
        self.mobs.get(id).copied()
    }

    /// What a composition's source clip plays, following master mobs to the file source mob.
    /// `None` for a nested composition (a compound clip), which is not read.
    fn source(&self, clip: &Object, kind: TrackKind) -> Option<Source> {
        let mut mob = self.mob(clip.data(pid::SOURCE_ID)?)?;
        let mut slot_id = clip.u32(pid::SOURCE_MOB_SLOT_ID);
        let mut clip_name = String::new();
        let (mut offset, mut rate) = (0_i64, None);
        for _ in 0..8 {
            if mob.class == class::COMPOSITION_MOB {
                return None;
            }
            if clip_name.is_empty() {
                clip_name = mob.text(pid::MOB_NAME).unwrap_or_default();
            }
            // A SourceClip names a particular media slot; never substitute the first slot
            // when an explicit slot ID is invalid or names picture instead of sound.
            let slots = mob.list(pid::SLOTS);
            let chosen = match slot_id {
                Some(id) => slots.iter().find(|s| s.u32(pid::SLOT_ID) == Some(id)),
                None => None,
            };
            if !slots.is_empty()
                && chosen
                    .and_then(|s| s.strong(pid::SEGMENT))
                    .and_then(kind_of)
                    != Some(kind)
            {
                return None;
            }
            if mob.class == class::SOURCE_MOB {
                let descriptor = mob.strong(pid::ESSENCE_DESCRIPTION);
                let path = descriptor
                    .and_then(locator_of)
                    .and_then(|u| path_of_url(&u));
                let name = path
                    .as_deref()
                    .map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string())
                    .unwrap_or_else(|| clip_name.clone());
                // A file mob without a locator may still lead to its tape or another file.
                if path.is_some() || mob.list(pid::SLOTS).is_empty() {
                    return Some(Source {
                        media: path.map_or(OtioMedia::Missing, |path| OtioMedia::File { path }),
                        name,
                        clip_name,
                        available: descriptor.and_then(|d| length_of(d, self.fps)),
                        offset,
                        rate,
                    });
                }
            }
            // A master (or a source without a locator): through the slot the clip names.
            let slot = chosen?;
            rate = rate.or_else(|| slot.rate(pid::EDIT_RATE));
            let next = slot.strong(pid::SEGMENT).and_then(source_clip_of)?;
            offset = offset.saturating_add(next.i64(pid::START_TIME).unwrap_or(0));
            let next_id = next.data(pid::SOURCE_ID)?;
            if next_id.iter().all(|b| *b == 0) {
                // The end of the chain: the mob itself holds the media.
                return Some(Source {
                    media: OtioMedia::Missing,
                    name: clip_name.clone(),
                    clip_name,
                    available: None,
                    offset,
                    rate,
                });
            }
            slot_id = next.u32(pid::SOURCE_MOB_SLOT_ID);
            mob = self.mob(next_id)?;
        }
        None
    }

    /// A SourceClip names *one slot* of a composition. Import only that referenced picture
    /// track, not unrelated slots; combining multiple source slots would change AAF semantics.
    fn nested_source(
        &self,
        clip: &Object,
        kind: TrackKind,
        depth: usize,
        active: &mut Vec<Vec<u8>>,
        budget: &mut usize,
        skipped: &mut usize,
    ) -> Option<Source> {
        if depth >= picasso_core::otio::MAX_NESTING || *budget == 0 {
            return None;
        }
        let id = clip.data(pid::SOURCE_ID)?;
        let mob = self.mob(id)?;
        if mob.class != class::COMPOSITION_MOB || active.iter().any(|a| a.as_slice() == id) {
            return None;
        }
        let slot_id = clip.u32(pid::SOURCE_MOB_SLOT_ID)?;
        let slot = mob.list(pid::SLOTS).iter().find(|s| {
            s.class == class::TIMELINE_MOB_SLOT && s.u32(pid::SLOT_ID) == Some(slot_id)
        })?;
        let segment = slot.strong(pid::SEGMENT)?;
        if kind_of(segment) != Some(kind) || slot.i64(pid::ORIGIN).unwrap_or(0) != 0 {
            return None;
        }
        let rate = slot.rate(pid::EDIT_RATE)?;
        // Some real AAF producers leave Sequence.Length at zero while writing all components.
        // Reconstruct its duration, including fillers and transition overlap, as AAF defines it.
        let declared = segment.i64(pid::LENGTH).unwrap_or(0);
        let computed = if segment.class == class::SEQUENCE {
            segment.list(pid::COMPONENTS).iter().fold(0i64, |acc, c| {
                let n = c.i64(pid::LENGTH).unwrap_or(0).max(0);
                if c.class == class::TRANSITION {
                    acc.saturating_sub(n)
                } else {
                    acc.saturating_add(n)
                }
            })
        } else {
            0
        };
        let length = frames(declared.max(computed), rate, self.fps);
        if length == 0 {
            return None;
        }
        active.push(id.to_vec());
        let result = self.track(slot, skipped, depth + 1, active, budget);
        active.pop();
        let (_, _, track) = result?;
        if track.clips.is_empty()
            || track
                .clips
                .iter()
                .any(|c| c.record.saturating_add(c.duration) > length)
        {
            return None;
        }
        let name = mob
            .text(pid::MOB_NAME)
            .unwrap_or_else(|| "Nested AAF".into());
        let nested = OtioTimeline {
            name: name.clone(),
            tracks: vec![track],
            markers: markers_of(mob, self.fps)
                .into_iter()
                .filter(|m| m.frame < length)
                .collect(),
            skipped: 0,
        };
        Some(Source {
            media: OtioMedia::Nested(Box::new(nested)),
            name: name.clone(),
            clip_name: name,
            available: Some(length),
            offset: 0,
            rate: Some(rate),
        })
    }

    fn track(
        &self,
        slot: &Object,
        skipped: &mut usize,
        depth: usize,
        active: &mut Vec<Vec<u8>>,
        budget: &mut usize,
    ) -> Option<(TrackKind, u32, OtioTrack)> {
        let rate = slot.rate(pid::EDIT_RATE)?;
        let segment = slot.strong(pid::SEGMENT)?;
        let kind = kind_of(segment)?;
        let components: Vec<&Object> = if segment.class == class::SEQUENCE {
            segment.list(pid::COMPONENTS).iter().collect()
        } else {
            vec![segment]
        };
        // The slot's pieces in its own units: clips (start, length), and transitions (start,
        // length, cut point), which overlap the clips on either side.
        enum Piece<'o> {
            Clip(i64, i64, &'o Object, (f32, bool, bool), Option<f32>),
            Transition(i64, i64, i64, bool),
            Gap,
        }
        let mut pieces = Vec::new();
        let mut cursor = 0_i64;
        for c in components.iter().take(MAX_ITEMS) {
            if *budget == 0 {
                *skipped += 1;
                break;
            }
            *budget -= 1;
            let length = c.i64(pid::LENGTH).unwrap_or(0).max(0);
            if c.class == class::TRANSITION {
                let cut = c.i64(pid::CUT_POINT).unwrap_or(length / 2).clamp(0, length);
                cursor = cursor.saturating_sub(length);
                let operation = c
                    .strong(pid::OPERATION_GROUP)
                    .and_then(|g| g.weak_auid(pid::OPERATION));
                // No unknown transform or custom level curve is converted to a generic dissolve.
                let supported = c
                    .strong(pid::OPERATION_GROUP)
                    .is_some_and(|g| g.list(0x0b03).is_empty())
                    && if kind == TrackKind::Video {
                        operation == Some(super::VIDEO_DISSOLVE)
                    } else {
                        operation == Some(super::AUDIO_DISSOLVE)
                            || operation == Some(super::id("0c3bea42-fc05-11d2-8a29-0050040ef7d2"))
                    };
                if !supported {
                    *skipped += 1;
                }
                pieces.push(Piece::Transition(cursor, length, cut, supported));
                continue;
            }
            match source_clip_of(c) {
                Some(clip) if c.class != class::SEQUENCE => {
                    let retime = if kind == TrackKind::Video {
                        video_retime(c).map(|r| (r, None))
                    } else {
                        audio_gain(c).map(|gain| ((1.0, false, false), gain))
                    };
                    match retime {
                        Ok((retime, gain)) => {
                            pieces.push(Piece::Clip(cursor, length, clip, retime, gain))
                        }
                        Err(()) => {
                            *skipped += 1;
                            pieces.push(Piece::Gap);
                        }
                    }
                }
                _ => {
                    if c.class != class::FILLER {
                        *skipped += 1;
                    }
                    pieces.push(Piece::Gap);
                }
            }
            cursor = cursor.saturating_add(length);
        }
        let mut clips = Vec::new();
        for (i, piece) in pieces.iter().enumerate() {
            let Piece::Clip(start, length, clip, (speed, reverse, freeze), gain) = piece else {
                continue;
            };
            let nonstandard = *speed != 1.0 || *reverse || *freeze;
            if nonstandard
                && (i
                    .checked_sub(1)
                    .and_then(|j| pieces.get(j))
                    .is_some_and(|p| matches!(p, Piece::Transition(..)))
                    || pieces
                        .get(i + 1)
                        .is_some_and(|p| matches!(p, Piece::Transition(..))))
            {
                // The input handles of a transition adjoining a retimed effect have different
                // timing; only simple isolated time-warps are currently representable.
                *skipped += 1;
                continue;
            }
            let nested = clip
                .data(pid::SOURCE_ID)
                .and_then(|id| self.mob(id))
                .is_some_and(|m| m.class == class::COMPOSITION_MOB);
            let source = if nested {
                if nonstandard && kind == TrackKind::Audio {
                    None
                } else {
                    self.nested_source(clip, kind, depth, active, budget, skipped)
                }
            } else {
                self.source(clip, kind)
            };
            let Some(source) = source else {
                *skipped += 1;
                continue;
            };
            let (mut start, mut length) = (*start, *length);
            let mut source_in = clip.i64(pid::START_TIME).unwrap_or(0);
            // A transition before: the clip starts at its cut, the frames before are handles.
            let before = i.checked_sub(1).and_then(|j| pieces.get(j));
            let transition = match before {
                Some(Piece::Transition(t, len, cut, supported)) if *len > 0 => {
                    let into = (t + cut).saturating_sub(start).max(0);
                    start += into;
                    length -= into;
                    source_in += into;
                    supported.then_some(Transition {
                        kind: TransitionKind::CrossDissolve,
                        frames: frames(*len, rate, self.fps),
                        settings: Default::default(),
                    })
                }
                _ => None,
            };
            // A transition after: the clip ends at that one's cut.
            if let Some(Piece::Transition(t, len, cut, _)) = pieces.get(i + 1) {
                if *len > 0 {
                    length = length.min((t + cut).saturating_sub(start));
                }
            }
            if length <= 0 {
                continue;
            }
            // The source clip's start is in the master's rate when it has one.
            let source_rate = source.rate.unwrap_or(rate);
            let in_source = source_in.saturating_add(source.offset);
            let source_in = frames(in_source, source_rate, self.fps);
            let duration = frames(length, rate, self.fps).max(1);
            let span = if *freeze {
                1
            } else {
                (duration as f64 * f64::from(*speed)).ceil() as u64
            };
            if nested
                && source
                    .available
                    .is_none_or(|n| source_in.checked_add(span).is_none_or(|end| end > n))
            {
                *skipped += 1;
                continue;
            }
            clips.push(OtioClip {
                name: source.clip_name.clone(),
                media_name: source.name,
                media: source.media,
                available: source.available,
                record: frames(start, rate, self.fps),
                source_in,
                duration,
                speed: *speed,
                reverse: *reverse,
                freeze: *freeze,
                enabled: true,
                picture_only: kind == TrackKind::Video,
                audio_gain_db: *gain,
                transition: transition.filter(|t| t.frames > 0),
            });
        }
        let number = slot.u32(pid::PHYSICAL_TRACK_NUMBER).unwrap_or(u32::MAX);
        Some((
            kind,
            number,
            OtioTrack {
                kind,
                enabled: true,
                clips,
            },
        ))
    }
}

fn marker_color(event: &Object) -> u8 {
    event
        .list(0x0204)
        .iter()
        .find_map(|tag| {
            if tag.class != class::TAGGED_VALUE
                || tag.text(0x5001).as_deref() != Some(super::MARKER_COLOR_TAG)
            {
                return None;
            }
            let value = tag.data(0x5003)?;
            if value.len() != 21
                || value[0] != 0x4c
                || Uuid::from_slice_le(&value[1..17]).ok() != Some(super::INT32_TYPE)
            {
                return None;
            }
            let index = u8::try_from(i32::from_le_bytes(value[17..21].try_into().ok()?)).ok()?;
            (index < picasso_core::project::MARKER_COLORS).then_some(index)
        })
        .unwrap_or(0)
}

/// Timeline events are not picture or sound tracks. Their position is in the event slot's own
/// edit units, so a marker copied from a 25 fps AAF also lands correctly in a 24 fps project.
fn markers_of(composition: &Object, fps: f64) -> Vec<Marker> {
    let mut result = Vec::new();
    for slot in composition
        .list(pid::SLOTS)
        .iter()
        .filter(|s| s.class == class::EVENT_MOB_SLOT)
    {
        let Some(rate) = slot.rate(pid::EVENT_EDIT_RATE) else {
            continue;
        };
        let Some(segment) = slot.strong(pid::SEGMENT) else {
            continue;
        };
        let events: Vec<&Object> = if segment.class == class::SEQUENCE {
            segment.list(pid::COMPONENTS).iter().collect()
        } else {
            vec![segment]
        };
        let origin = slot.i64(pid::EVENT_ORIGIN).unwrap_or(0);
        for event in events {
            if !matches!(
                event.class,
                class::COMMENT_MARKER | class::DESCRIPTIVE_MARKER
            ) {
                continue;
            }
            let Some(position) = event
                .i64(pid::EVENT_POSITION)
                .and_then(|p| p.checked_sub(origin))
                .filter(|&p| p >= 0)
            else {
                continue;
            };
            let name = event.text(pid::EVENT_COMMENT).unwrap_or_default();
            if result.len() >= picasso_core::project::MAX_MARKERS {
                break;
            }
            let frame = frames(position, rate, fps);
            if frame < picasso_core::project::MAX_FRAMES {
                result.push(Marker {
                    frame,
                    name,
                    color: marker_color(event),
                });
            }
        }
        if result.len() >= picasso_core::project::MAX_MARKERS {
            break;
        }
    }
    result.sort_by_key(|m| m.frame);
    result.dedup_by_key(|m| m.frame);
    result
}

/// Reads the timeline of an AAF file (its top-level composition), with every time in frames of
/// `fps`. Errors when the bytes are not an AAF file or hold no composition.
pub fn read_aaf(bytes: &[u8], fps: Fps) -> Result<OtioTimeline, String> {
    if !fps.is_valid() {
        return Err("Invalid target frame rate".into());
    }
    if bytes.len() > picasso_core::otio::MAX_INTERCHANGE_BYTES || bytes.len() < 512 {
        return Err("AAF metadata length outside supported bounds".into());
    }
    // CFB storage header counts must fit inside the bounded actual file before the library
    // allocates or follows sector chains. The general CFB reader still validates structure.
    let shift = u16_at(bytes, 30).ok_or("Missing CFB sector size")?;
    if !matches!(shift, 9 | 12) {
        return Err("Invalid CFB sector size".into());
    }
    let sector = 1usize << shift;
    if bytes.len() < sector || !bytes.len().is_multiple_of(sector) {
        return Err("Truncated CFB storage".into());
    }
    let sectors = bytes.len() / sector - 1;
    for offset in [40, 44, 64, 72] {
        if u32_at(bytes, offset).is_none_or(|n| n as usize > sectors) {
            return Err("Invalid CFB sector count".into());
        }
    }
    let cf = CompoundFile::open(Cursor::new(bytes))
        .map_err(|e| format!("this is not an AAF file ({e})"))?;
    let mut reader = Reader {
        cf,
        objects: 0,
        read_bytes: 0,
    };
    // Only the header is read from the root: the meta-dictionary describes classes, which the
    // baseline ones read here do not need.
    let header_entry = reader
        .entries("/")?
        .into_iter()
        .find(|(p, _, _)| *p == pid::HEADER)
        .ok_or("this AAF file has no header")?;
    let header = match reader.prop("/", header_entry.1, &header_entry.2, 0)? {
        Some(Prop::Strong(h)) => h,
        _ => return Err("this AAF file has no header".into()),
    };
    let content = header
        .strong(pid::CONTENT)
        .ok_or("this AAF file has no content")?;
    let all = content.list(pid::MOBS);
    let mut mobs = HashMap::with_capacity(all.len());
    for m in all {
        if let Some(id) = m.data(pid::MOB_ID) {
            mobs.entry(id).or_insert(m);
        }
    }
    let compositions: Vec<&Object> = all
        .iter()
        .filter(|m| m.class == class::COMPOSITION_MOB)
        .collect();
    // The timeline: the top-level composition, or the first one no other composition uses.
    let mut refs = Vec::new();
    for c in &compositions {
        referenced(c, &mut refs);
    }
    let used: HashSet<Vec<u8>> = refs.into_iter().collect();
    let top = compositions
        .iter()
        .find(|c| c.auid(USAGE_CODE) == Some(USAGE_TOP_LEVEL))
        .or_else(|| {
            compositions
                .iter()
                .find(|c| c.data(pid::MOB_ID).is_some_and(|id| !used.contains(id)))
        })
        .or_else(|| compositions.first())
        .ok_or("this AAF file holds no timeline (composition)")?;
    let timeline = Timeline {
        mobs,
        fps: fps.as_f64(),
    };
    let mut skipped = 0;
    let mut budget = MAX_ITEMS;
    let mut active = top
        .data(pid::MOB_ID)
        .map(|id| vec![id.to_vec()])
        .unwrap_or_default();
    let mut tracks: Vec<(TrackKind, u32, usize, OtioTrack)> = top
        .list(pid::SLOTS)
        .iter()
        .filter(|s| s.class == class::TIMELINE_MOB_SLOT)
        .enumerate()
        .filter_map(|(i, s)| {
            let (kind, number, track) =
                timeline.track(s, &mut skipped, 0, &mut active, &mut budget)?;
            Some((kind, number, i, track))
        })
        .collect();
    // Pictures first, then sound, each in the order of their track numbers.
    tracks.sort_by_key(|(kind, number, i, _)| (*kind == TrackKind::Audio, *number, *i));
    Ok(OtioTimeline {
        name: top
            .text(pid::MOB_NAME)
            .unwrap_or_default()
            .trim()
            .to_string(),
        tracks: tracks.into_iter().map(|(_, _, _, t)| t).collect(),
        markers: markers_of(top, fps.as_f64()),
        skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::{Command, MediaSource, Outcome, Project};

    /// V1: two clips with a dissolve between them; A1: music, a gap, and the first video's sound.
    fn project() -> Project {
        let mut p = Project::new("aaf read");
        let v1 = p.tracks[0].id;
        let Ok(Outcome::Track(a1)) = (Command::AddTrack {
            kind: TrackKind::Audio,
        })
        .apply(&mut p) else {
            panic!("track");
        };
        let mut add = |source: MediaSource, track, start, length, source_in| {
            let Ok(Outcome::Media(m)) = (Command::AddMedia {
                name: "m".into(),
                source,
                length: Some(240),
                default_duration: 48,
            })
            .apply(&mut p) else {
                panic!("media");
            };
            let Ok(Outcome::Clip(c)) = (Command::AddClip {
                track,
                media: m,
                start,
                duration: Some(length),
                with_sound: false,
            })
            .apply(&mut p) else {
                panic!("clip");
            };
            Command::SlipClip { clip: c, source_in }.apply(&mut p).ok();
            m
        };
        let video = |path: &str| MediaSource::Video { path: path.into() };
        let a = add(video(r"C:\Media\a.mov"), v1, 0, 48, 24);
        add(video("/media/b & c.mov"), v1, 48, 48, 30);
        add(
            MediaSource::Audio {
                path: "/media/m.wav".into(),
            },
            a1,
            12,
            36,
            0,
        );
        Command::AddClip {
            track: a1,
            media: a,
            start: 60,
            duration: Some(24),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap_or_else(|e| panic!("{e}"));
        p.tracks[0].clips[1].transition = Some(Transition {
            kind: TransitionKind::CrossDissolve,
            frames: 12,
            settings: Default::default(),
        });
        p
    }

    fn places(track: &OtioTrack) -> Vec<(u64, u64, u64)> {
        track
            .clips
            .iter()
            .map(|c| (c.record, c.duration, c.source_in))
            .collect()
    }

    #[test]
    fn markers_keep_comment_and_time_across_frame_rates() {
        let mut p = project();
        p.fps = Fps { num: 25, den: 1 };
        p.markers = vec![
            Marker {
                frame: 75,
                name: "Cut & check — café".into(),
                color: 2,
            },
            Marker {
                frame: 0,
                name: "Start".into(),
                color: 0,
            },
        ];
        let written = crate::to_aaf(&p).unwrap();
        let imported = read_aaf(&written.bytes, Fps::FPS_24).unwrap();
        assert_eq!(
            imported.markers,
            [
                Marker {
                    frame: 0,
                    name: "Start".into(),
                    color: 0
                },
                Marker {
                    frame: 72,
                    name: "Cut & check — café".into(),
                    color: 2
                }
            ]
        );
    }

    #[test]
    fn a_written_timeline_reads_back_as_it_was() {
        let p = project();
        let written = crate::to_aaf_at(&p, crate::Stamp::from_unix(1_798_000_000))
            .unwrap_or_else(|e| panic!("{e}"));
        let t = read_aaf(&written.bytes, p.fps).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(t.name, p.timeline_name);
        assert_eq!(t.skipped, 0);
        // A track for each of the timeline's, empty ones too, pictures first.
        let kinds: Vec<TrackKind> = t.tracks.iter().map(|t| t.kind).collect();
        let want: Vec<TrackKind> = p.tracks.iter().map(|t| t.kind).collect();
        assert_eq!(kinds, want);
        let first = |kind| t.tracks.iter().find(|t| t.kind == kind);
        let (Some(v1), Some(a1)) = (first(TrackKind::Video), first(TrackKind::Audio)) else {
            panic!("tracks");
        };
        // The dissolve's overlap is given back to the cut it is centred on.
        assert_eq!(places(v1), [(0, 48, 24), (48, 48, 30)]);
        assert_eq!(
            v1.clips[1].transition,
            Some(Transition {
                kind: TransitionKind::CrossDissolve,
                frames: 12,
                settings: Default::default()
            })
        );
        assert_eq!(v1.clips[0].transition, None);
        assert_eq!(
            v1.clips[0].media,
            OtioMedia::File {
                path: "C:/Media/a.mov".into()
            }
        );
        assert_eq!(
            v1.clips[1].media,
            OtioMedia::File {
                path: "/media/b & c.mov".into()
            }
        );
        assert_eq!(v1.clips[0].media_name, "a.mov");
        assert_eq!(v1.clips[0].available, Some(240));
        // The gap on A1 between the music and the sound is kept.
        assert_eq!(places(a1), [(12, 36, 0), (60, 24, 0)]);
        assert_eq!(
            a1.clips[1].media,
            OtioMedia::File {
                path: "C:/Media/a.mov".into()
            },
            "a video's sound points at the same file"
        );
    }

    #[test]
    fn other_rates_are_converted_and_other_files_refused() {
        let p = project();
        let written =
            crate::to_aaf_at(&p, crate::Stamp::from_unix(0)).unwrap_or_else(|e| panic!("{e}"));
        // A 24 fps timeline read into a 48 fps project: twice the frames.
        let t = read_aaf(&written.bytes, Fps { num: 48, den: 1 }).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(places(&t.tracks[0])[0], (0, 96, 48));
        let fps = Fps { num: 24, den: 1 };
        assert!(read_aaf(b"not a compound file", fps).is_err());
        assert!(read_aaf(&[], fps).is_err());
        // A compound file that is not an AAF file.
        let mut cf =
            CompoundFile::create(Cursor::new(Vec::new())).unwrap_or_else(|e| panic!("{e}"));
        cf.create_stream("/other").unwrap_or_else(|e| panic!("{e}"));
        let bytes = cf.into_inner().into_inner();
        assert!(read_aaf(&bytes, fps).is_err());
    }
}
