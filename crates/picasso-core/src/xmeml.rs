//! Final Cut Pro 7 XML (`xmeml`, version 5): the timeline as a sequence that Final Cut Pro 7,
//! Premiere Pro, DaVinci Resolve, Avid Media Composer (through its importers) and others read.
//! Premiere's "Final Cut Pro XML" import and export use the same format, so one writer serves
//! both presets. Written from Apple's published description of the interchange format (the
//! `xmeml` document type: `sequence`, `media`, `track`, `clipitem`, `file`, `transitionitem`).
//!
//! The sequence keeps the timeline's tracks, clips (by the files they come from), gaps, speed
//! changes, reverse, freeze frames, dissolves and markers. A clip of generated media (a title,
//! colour bars, a solid or a gradient), or a compound on an audio track or with retiming, is left
//! out; [`Written::skipped`] counts them. Normal-speed picture-track compounds use inline nested
//! sequences and subsequent ID references. Grades, effects and keyframes stay in Picasso Suite.
//!
//! [`read_xmeml`] reads such a sequence back, from this program or from Final Cut Pro 7,
//! Premiere or Resolve, into the timeline an OpenTimelineIO file is read into, so both are
//! imported the same way. The document is untrusted: its size and depth are capped and nothing
//! here panics.

use std::collections::{HashMap, HashSet};

use crate::otio::{OtioClip, OtioMedia, OtioTimeline, OtioTrack};
use crate::{Clip, MediaSource, Project, TrackKind, TransitionKind};

/// The timeline starts at this time of day (01:00:00:00), as on the timeline.
const START_SECONDS: u64 = 3600;

/// The document, and how many clips it could not carry.
pub struct Written {
    pub text: String,
    pub skipped: usize,
}

/// Escapes the five characters XML gives a meaning to.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Control characters other than tab and new line are not allowed in XML 1.0.
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// The `<rate>` of a frame rate: the whole frames of a second, and whether it is an NTSC rate
/// (29.97 is 30 with `ntsc` TRUE).
fn rate(project: &Project) -> String {
    let ntsc = project.fps.den == 1001;
    format!(
        "<rate><timebase>{}</timebase><ntsc>{}</ntsc></rate>",
        project.fps.nominal(),
        if ntsc { "TRUE" } else { "FALSE" }
    )
}

/// The `file://localhost/` address Final Cut Pro and Premiere both read.
fn path_url(path: &str) -> String {
    let url = crate::otio::file_url(path);
    match url.strip_prefix("file://") {
        Some(rest) => format!("file://localhost{rest}"),
        None => url,
    }
}

/// The path of a clip's media, when it has a file.
fn file_path<'a>(project: &'a Project, clip: &Clip) -> Option<&'a str> {
    match &project.media(clip.media)?.source {
        MediaSource::Video { path } | MediaSource::Audio { path } | MediaSource::Image { path } => {
            (!path.trim().is_empty() && !path.chars().any(char::is_control))
                .then_some(path.as_str())
        }
        _ => None,
    }
}

/// Writes the files a sequence uses: the first clip of a file describes it in full, later ones
/// only name it, as the format asks.
struct Files {
    seen: Vec<u64>,
}

impl Files {
    fn element(&mut self, project: &Project, clip: &Clip, path: &str) -> String {
        let id = clip.media.0;
        if self.seen.contains(&id) {
            return format!("<file id=\"file-{id}\"/>");
        }
        self.seen.push(id);
        let media = project.media(clip.media);
        let name = media.map_or(clip.name.as_str(), |m| m.name.as_str());
        let file_name = path.rsplit(['/', '\\']).next().unwrap_or(name);
        let length = media
            .and_then(|m| m.length)
            .unwrap_or(clip.source_in + clip.source_span());
        let (video, audio) = match media.map(|m| &m.source) {
            Some(MediaSource::Audio { .. }) => (false, true),
            Some(MediaSource::Image { .. }) => (true, false),
            _ => (true, true),
        };
        let mut kinds = String::new();
        if video {
            kinds.push_str(&format!(
                "<video><samplecharacteristics>{}<width>{}</width><height>{}</height></samplecharacteristics></video>",
                rate(project),
                project.width,
                project.height
            ));
        }
        if audio {
            kinds.push_str(
                "<audio><samplecharacteristics><depth>16</depth><samplerate>48000</samplerate></samplecharacteristics><channelcount>2</channelcount></audio>",
            );
        }
        format!(
            "<file id=\"file-{id}\"><name>{}</name><pathurl>{}</pathurl>{}<duration>{length}</duration><timecode>{}<string>00:00:00:00</string><frame>0</frame><displayformat>NDF</displayformat></timecode><media>{kinds}</media></file>",
            escape(file_name),
            escape(&path_url(path)),
            rate(project),
            rate(project),
        )
    }
}

/// The Time Remap filter that carries a clip's speed, direction or freeze.
fn speed_filter(clip: &Clip, video: bool) -> Option<String> {
    let speed = if clip.freeze {
        0.0
    } else {
        f64::from(clip.speed) * 100.0
    };
    if !clip.freeze && !clip.reverse && (speed - 100.0).abs() < 0.01 {
        return None;
    }
    Some(format!(
        "<filter><effect><name>Time Remap</name><effectid>timeremap</effectid><effectcategory>motion</effectcategory><effecttype>motion</effecttype><mediatype>{}</mediatype>\
<parameter><parameterid>variablespeed</parameterid><name>variablespeed</name><value>0</value></parameter>\
<parameter><parameterid>speed</parameterid><name>speed</name><value>{speed:.4}</value></parameter>\
<parameter><parameterid>reverse</parameterid><name>reverse</name><value>{}</value></parameter>\
<parameter><parameterid>frameblending</parameterid><name>frameblending</name><value>FALSE</value></parameter>\
</effect></filter>",
        if video { "video" } else { "audio" },
        if clip.reverse { "TRUE" } else { "FALSE" }
    ))
}

/// A dissolve centred on the cut at `cut`, `frames` long.
fn transition_item(
    project: &Project,
    kind: TransitionKind,
    cut: u64,
    frames: u64,
    video: bool,
) -> String {
    let start = cut - frames / 2;
    let end = cut + (frames - frames / 2);
    let (name, id, category, media) = match (video, kind) {
        (false, _) => ("Cross Fade (+3dB)", "KGAudioTransCrossFade3dB", "", "audio"),
        (true, TransitionKind::DipToBlack) => (
            "Dip to Color Dissolve",
            "Dip to Color Dissolve",
            "Dissolve",
            "video",
        ),
        // Other editors do not know the more transitions: they get a dissolve of the same length.
        (true, _) => ("Cross Dissolve", "Cross Dissolve", "Dissolve", "video"),
    };
    format!(
        "<transitionitem>{}<start>{start}</start><end>{end}</end><alignment>center</alignment><effect><name>{name}</name><effectid>{id}</effectid><effectcategory>{category}</effectcategory><effecttype>transition</effecttype><mediatype>{media}</mediatype></effect></transitionitem>",
        rate(project)
    )
}

/// One bounded export walk. Internal clip IDs are globally unique, so a sequence can be emitted
/// once and referenced any number of times without redefining those IDs.
struct XmlWrite {
    files: Files,
    active: HashSet<u64>,
    seen_sequences: HashSet<u64>,
    skipped: usize,
    remaining: usize,
}

impl XmlWrite {
    fn nested(
        &mut self,
        project: &Project,
        clip: &Clip,
        kind: TrackKind,
        depth: usize,
    ) -> Option<String> {
        let item = project.media(clip.media)?;
        let MediaSource::Compound { timeline, .. } = item.source else {
            return None;
        };
        if kind != item.source.track_kind()
            || !clip.speed.is_finite()
            || !(crate::MIN_SPEED..=crate::MAX_SPEED).contains(&clip.speed)
            || depth >= crate::otio::MAX_NESTING
            || self.active.contains(&timeline)
        {
            return None;
        }
        let sequence = project
            .timelines
            .iter()
            .find(|t| t.id == timeline && t.compound)?;
        let content_length = sequence
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(Clip::end)
            .max()
            .unwrap_or(0);
        let length = item.length.unwrap_or(content_length).max(content_length);
        if length == 0
            || clip
                .source_in
                .checked_add(clip.source_span())
                .is_none_or(|end| end > length)
        {
            return None;
        }
        let id = format!("nested-sequence-{timeline}");
        if self.seen_sequences.contains(&timeline) {
            return Some(format!("<sequence id=\"{id}\"/>"));
        }
        self.active.insert(timeline);
        let (xml, represented) = self.sequence(
            project,
            &id,
            &sequence.name,
            length,
            &sequence.tracks,
            &sequence.markers,
            depth + 1,
        );
        self.active.remove(&timeline);
        if represented == 0 {
            return None;
        }
        self.seen_sequences.insert(timeline);
        Some(xml)
    }

    fn track(&mut self, project: &Project, t: &crate::Track, depth: usize) -> (String, usize) {
        let video = t.kind == TrackKind::Video;
        let mut clips: Vec<&Clip> = t.clips.iter().collect();
        clips.sort_by_key(|c| c.start);
        let mut out = String::from("<track>");
        let mut previous: Option<&Clip> = None;
        let mut represented = 0;
        for clip in clips {
            if self.remaining == 0 {
                self.skipped += 1;
                continue;
            }
            self.remaining -= 1;
            let source = if let Some(path) = file_path(project, clip) {
                Some(self.files.element(project, clip, path))
            } else {
                self.nested(project, clip, t.kind, depth)
            };
            let Some(source) = source else {
                self.skipped += 1;
                continue;
            };
            let frames = previous.and_then(|left| crate::project::transition_frames(left, clip));
            if let (Some(frames), Some(trans)) = (frames, clip.transition) {
                out.push_str(&transition_item(
                    project, trans.kind, clip.start, frames, video,
                ));
            }
            let length = project
                .media(clip.media)
                .and_then(|m| m.length)
                .unwrap_or(clip.source_in + clip.source_span());
            let source_out = clip.source_in + clip.source_span();
            out.push_str(&format!(
                "<clipitem id=\"clipitem-{}\"><name>{}</name><enabled>{}</enabled><duration>{length}</duration>{}<start>{}</start><end>{}</end><in>{}</in><out>{source_out}</out>",
                clip.id.0, escape(&clip.name), if clip.enabled {"TRUE"} else {"FALSE"}, rate(project), clip.start, clip.end(), clip.source_in,
            ));
            out.push_str(&source);
            if !video {
                out.push_str("<sourcetrack><mediatype>audio</mediatype><trackindex>1</trackindex></sourcetrack>");
            }
            if let Some(filter) = speed_filter(clip, video) {
                out.push_str(&filter);
            }
            out.push_str("</clipitem>");
            previous = Some(clip);
            represented += 1;
        }
        out.push_str(&format!(
            "<enabled>{}</enabled><locked>{}</locked></track>",
            if t.muted || (video && !t.picture) {
                "FALSE"
            } else {
                "TRUE"
            },
            if t.locked { "TRUE" } else { "FALSE" }
        ));
        (out, represented)
    }

    // A sequence has its own identity, time span, content and bounded recursion depth.
    #[allow(clippy::too_many_arguments)]
    fn sequence(
        &mut self,
        project: &Project,
        id: &str,
        name: &str,
        duration: u64,
        tracks: &[crate::Track],
        markers: &[crate::Marker],
        depth: usize,
    ) -> (String, usize) {
        let start = START_SECONDS * project.fps.nominal();
        let mut video = String::new();
        let mut audio = String::new();
        let mut represented = 0;
        // Output order matches traversal order, so the first reference to a file or sequence
        // is the full definition even when audio/video tracks are interleaved in the project.
        for kind in [TrackKind::Video, TrackKind::Audio] {
            for track in tracks.iter().filter(|t| t.kind == kind) {
                let (xml, count) = self.track(project, track, depth);
                represented += count;
                match kind {
                    TrackKind::Video => video.push_str(&xml),
                    TrackKind::Audio => audio.push_str(&xml),
                }
            }
        }
        let markers: String = markers
            .iter()
            .map(|m| {
                format!(
                    "<marker><name>{}</name><comment></comment><in>{}</in><out>-1</out></marker>",
                    escape(&m.name),
                    m.frame
                )
            })
            .collect();
        (
            format!(
                "<sequence id=\"{id}\"><name>{}</name><duration>{duration}</duration>{}<timecode>{}<string>{}</string><frame>{start}</frame><displayformat>NDF</displayformat></timecode><media><video><format><samplecharacteristics>{}<width>{}</width><height>{}</height><pixelaspectratio>square</pixelaspectratio></samplecharacteristics></format>{video}</video><audio><numOutputChannels>2</numOutputChannels><format><samplecharacteristics><depth>16</depth><samplerate>48000</samplerate></samplecharacteristics></format>{audio}</audio></media>{markers}</sequence>",
                escape(name),
                rate(project),
                rate(project),
                project.fps.timecode(start),
                rate(project),
                project.width,
                project.height
            ),
            represented,
        )
    }
}

/// The timeline of `project` as a Final Cut Pro 7 / Premiere XML document.
pub fn to_xmeml(project: &Project) -> Written {
    let mut writer = XmlWrite {
        files: Files { seen: Vec::new() },
        active: HashSet::new(),
        seen_sequences: HashSet::new(),
        skipped: 0,
        remaining: crate::otio::MAX_ITEMS,
    };
    let (sequence, _) = writer.sequence(
        project,
        "sequence-1",
        &project.timeline_name,
        project.duration(),
        &project.tracks,
        &project.markers,
        0,
    );
    Written {
        text: format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n<xmeml version=\"5\">{sequence}</xmeml>\n"
        ),
        skipped: writer.skipped,
    }
}

// Reading: a Final Cut Pro 7 / Premiere / Resolve XML sequence as a timeline to import (the same
// form an OpenTimelineIO file is read into, so both go through one import).

/// The largest document read, the elements read from it at most, and how deep they may nest;
/// the document is untrusted, and past any of them it is refused. A feature-length edit is a
/// few megabytes and some hundred thousand elements.
const MAX_BYTES: usize = crate::otio::MAX_INTERCHANGE_BYTES;
const MAX_NODES: usize = 1_000_000;
const MAX_DEPTH: usize = 256;

/// An element of the document: its name, attributes, text and the elements inside it.
#[derive(Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// The trimmed text of the child `name`.
    fn text_of(&self, name: &str) -> Option<&str> {
        self.child(name).map(|c| c.text.trim())
    }

    /// The child `name` as a whole number (`-1` is one too: a clip edge in a transition).
    fn number(&self, name: &str) -> Option<i64> {
        let text = self.text_of(name)?;
        text.parse::<i64>().ok().or_else(|| {
            text.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| v.round() as i64)
        })
    }

    fn flag(&self, name: &str) -> Option<bool> {
        self.text_of(name).map(|t| t.eq_ignore_ascii_case("true"))
    }

    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The first element called `name` here or below, in document order.
    fn find(&self, name: &str) -> Option<&Node> {
        if self.name == name {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(name))
    }

    /// Every element called `name` here or below, outside the ones it is in.
    fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            }
            c.find_all(name, out);
        }
    }
}

/// The name without its namespace prefix.
fn local_name(name: &[u8]) -> String {
    let name = String::from_utf8_lossy(name);
    name.rsplit(':').next().unwrap_or(&name).to_string()
}

/// The document as a tree of elements.
fn parse(text: &str) -> Result<Node, String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(text);
    let mut stack = vec![Node::default()];
    let mut count = 0usize;
    let element = |e: &quick_xml::events::BytesStart| -> Result<Node, String> {
        let mut attrs = Vec::new();
        for a in e.attributes() {
            let a = a.map_err(|e| e.to_string())?;
            let value = a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_err(|e| e.to_string())?;
            attrs.push((local_name(a.key.local_name().as_ref()), value.into_owned()));
        }
        Ok(Node {
            name: local_name(e.local_name().as_ref()),
            attrs,
            ..Node::default()
        })
    };
    loop {
        let event = reader
            .read_event()
            .map_err(|e| format!("this is not a readable XML file ({e})"))?;
        if matches!(event, Event::Start(_) | Event::Empty(_)) {
            count += 1;
            if count > MAX_NODES {
                return Err("the XML file is too large".into());
            }
        }
        match event {
            Event::Start(e) => {
                stack.push(element(&e)?);
                if stack.len() > MAX_DEPTH {
                    return Err("the XML file nests too deep".into());
                }
            }
            Event::Empty(e) => {
                let node = element(&e)?;
                if let Some(top) = stack.last_mut() {
                    top.children.push(node);
                }
            }
            Event::End(_) => {
                if stack.len() > 1 {
                    if let Some(done) = stack.pop() {
                        if let Some(top) = stack.last_mut() {
                            top.children.push(done);
                        }
                    }
                }
            }
            // The space that indents the document is not kept: it is most of a large file.
            Event::Text(t) => {
                if let (Some(top), Ok(v)) = (stack.last_mut(), t.decode()) {
                    if !(top.text.is_empty() && v.trim().is_empty()) {
                        top.text.push_str(&v);
                    }
                }
            }
            Event::CData(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&String::from_utf8_lossy(&t));
                }
            }
            // `&amp;`, `&#233;`: quick-xml hands them over on their own.
            Event::GeneralRef(r) => {
                let resolved = match r.resolve_char_ref() {
                    Ok(Some(c)) => Some(c.to_string()),
                    _ => r.decode().ok().and_then(|name| {
                        quick_xml::escape::resolve_predefined_entity(&name).map(str::to_string)
                    }),
                };
                let text = resolved.ok_or("Unknown XML entity")?;
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&text);
                }
            }
            // Final Cut exports the harmless bare declaration. External/internal DTD
            // subsets, custom entities and processing instructions are not accepted.
            Event::DocType(t) if t.decode().map(|d| d.trim() == "xmeml").unwrap_or(false) => {}
            Event::DocType(_) | Event::PI(_) => {
                return Err(
                    "External XML definitions or processing instructions are not accepted".into(),
                );
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 || stack[0].children.len() != 1 || !stack[0].text.trim().is_empty() {
        return Err("XML must contain exactly one complete root element".into());
    }
    stack.pop().ok_or_else(|| "empty XML file".to_string())
}

/// The frames a second of a `<rate>`: `timebase`, times 1000/1001 when `ntsc` is TRUE.
fn rate_of(node: Option<&Node>) -> Option<f64> {
    let rate = node?.child("rate")?;
    let base = rate.number("timebase").filter(|b| (1..=1000).contains(b))? as f64;
    Some(if rate.flag("ntsc") == Some(true) {
        base * 1000.0 / 1001.0
    } else {
        base
    })
}

/// Frames at `from` frames a second as frames of the project; a negative number is none.
fn frames_at(value: i64, from: f64, to: f64) -> Option<u64> {
    if value < 0 {
        return None;
    }
    let frames = (value as f64 / from * to).round();
    (frames.is_finite() && frames <= crate::project::MAX_FRAMES as f64).then_some(frames as u64)
}

/// A file a sequence uses, from its first, full `<file>` element.
#[derive(Clone)]
struct XmlFile {
    path: Option<String>,
    name: String,
    /// Its length, in frames of the project.
    length: Option<u64>,
}

/// The file a `<file>` element describes, when it describes one (rather than only naming it).
fn file_of(f: &Node, seq_rate: f64, fps: f64) -> Option<XmlFile> {
    if f.child("pathurl").is_none() && f.child("name").is_none() {
        return None;
    }
    let path = f.text_of("pathurl").and_then(crate::otio::path_of_url);
    let name = f
        .text_of("name")
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .or_else(|| {
            path.as_deref()
                .map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string())
        })
        .unwrap_or_default();
    let rate = rate_of(Some(f)).unwrap_or(seq_rate);
    let length = f.number("duration").and_then(|d| frames_at(d, rate, fps));
    Some(XmlFile { path, name, length })
}

/// Every file described in the document, by its id (later `<file id="..."/>` only name it); the
/// first description of an id is the one kept.
fn files_of(root: &Node, seq_rate: f64, fps: f64) -> HashMap<String, XmlFile> {
    let mut nodes = Vec::new();
    root.find_all("file", &mut nodes);
    let mut out = HashMap::new();
    for f in nodes {
        let Some(id) = f.attr("id").filter(|i| !i.is_empty()) else {
            continue;
        };
        if !out.contains_key(id) {
            if let Some(file) = file_of(f, seq_rate, fps) {
                out.insert(id.to_string(), file);
            }
        }
    }
    out
}

/// The speed, direction and freeze of a clip's Time Remap filter.
fn time_remap(clip: &Node) -> (f32, bool, bool) {
    for effect in clip.all("filter").filter_map(|f| f.child("effect")) {
        let id = effect.text_of("effectid").unwrap_or("");
        let name = effect.text_of("name").unwrap_or("");
        if !id.eq_ignore_ascii_case("timeremap") && !name.eq_ignore_ascii_case("time remap") {
            continue;
        }
        let param = |key: &str| {
            effect.all("parameter").find(|p| {
                p.text_of("parameterid")
                    .or_else(|| p.text_of("name"))
                    .is_some_and(|k| k.eq_ignore_ascii_case(key))
            })
        };
        let speed = param("speed")
            .and_then(|p| p.text_of("value"))
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(100.0);
        let reverse = param("reverse")
            .and_then(|p| p.text_of("value"))
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            ^ (speed < 0.0);
        if speed == 0.0 {
            return (1.0, reverse, true);
        }
        return ((speed.abs() / 100.0) as f32, reverse, false);
    }
    (1.0, false, false)
}

/// What a track's item is, in the order the track lists them.
enum Item<'a> {
    Clip(&'a Node),
    /// A transition: where it starts and ends, where its cut is, and its kind.
    Transition {
        start: i64,
        end: i64,
        kind: TransitionKind,
    },
    Other,
}

fn items_of(track: &Node) -> Vec<Item<'_>> {
    track
        .children
        .iter()
        .filter_map(|n| match n.name.as_str() {
            "clipitem" => Some(Item::Clip(n)),
            "transitionitem" => {
                let name = n
                    .child("effect")
                    .and_then(|e| e.text_of("name"))
                    .unwrap_or("");
                Some(Item::Transition {
                    start: n.number("start").unwrap_or(-1),
                    end: n.number("end").unwrap_or(-1),
                    kind: if name.to_ascii_lowercase().contains("dip") {
                        TransitionKind::DipToBlack
                    } else {
                        TransitionKind::CrossDissolve
                    },
                })
            }
            "generatoritem" => Some(Item::Other),
            _ => None,
        })
        .collect()
}

/// The cut of a transition: its middle (the format's `center` alignment, the usual one).
fn cut_of(item: Option<&Item>) -> Option<i64> {
    match item {
        Some(Item::Transition { start, end, .. }) if *start >= 0 && *end >= *start => {
            Some(start + (end - start) / 2)
        }
        _ => None,
    }
}

/// A single bounded traversal for all nested definitions and repeated references.
struct XmlContext<'a> {
    fps: f64,
    files: HashMap<String, XmlFile>,
    sequences: HashMap<String, &'a Node>,
    active: HashSet<String>,
    items: usize,
    skipped: usize,
}

fn read_xml_sequence<'a>(
    sequence: &'a Node,
    ctx: &mut XmlContext<'a>,
    depth: usize,
    fallback_rate: f64,
) -> Option<(OtioTimeline, u64)> {
    let media = sequence.child("media")?;
    if let Some(id) = sequence.attr("id") {
        ctx.active.insert(id.to_string());
    }
    let fps = ctx.fps;
    let seq_rate = rate_of(Some(sequence)).unwrap_or(fallback_rate);
    let mut taken = HashSet::new();
    let mut tracks = Vec::new();
    for (kind, part) in [(TrackKind::Video, "video"), (TrackKind::Audio, "audio")] {
        for track in media.child(part).into_iter().flat_map(|m| m.all("track")) {
            if tracks.len() >= 64 || ctx.items >= crate::otio::MAX_ITEMS {
                ctx.skipped += 1;
                break;
            }
            tracks.push(read_xml_track(
                track, kind, seq_rate, ctx, &mut taken, depth,
            ));
        }
    }
    let markers = sequence
        .all("marker")
        .filter_map(|m| {
            Some(crate::Marker {
                frame: m.number("in").and_then(|v| frames_at(v, seq_rate, fps))?,
                name: m.text_of("name").unwrap_or("").to_string(),
                color: 0,
            })
        })
        .take(crate::project::MAX_MARKERS)
        .collect();
    let duration = sequence
        .number("duration")
        .and_then(|v| frames_at(v, seq_rate, fps))
        .unwrap_or(0)
        .max(
            tracks
                .iter()
                .flat_map(|t| &t.clips)
                .map(|c| c.record.saturating_add(c.duration))
                .max()
                .unwrap_or(0),
        );
    if let Some(id) = sequence.attr("id") {
        ctx.active.remove(id);
    }
    Some((
        OtioTimeline {
            name: sequence.text_of("name").unwrap_or("").to_string(),
            tracks,
            markers,
            skipped: 0,
        },
        duration,
    ))
}

fn read_xml_track<'a>(
    track: &'a Node,
    kind: TrackKind,
    seq_rate: f64,
    ctx: &mut XmlContext<'a>,
    taken: &mut HashSet<(String, u64, u64, u64)>,
    depth: usize,
) -> OtioTrack {
    let fps = ctx.fps;
    let items = items_of(track);
    let mut clips = Vec::new();
    for (i, item) in items.iter().enumerate() {
        ctx.items += 1;
        if ctx.items > crate::otio::MAX_ITEMS {
            ctx.skipped += 1;
            break;
        }
        let node = match item {
            Item::Clip(node) => *node,
            Item::Transition { .. } => continue,
            Item::Other => {
                ctx.skipped += 1;
                continue;
            }
        };
        let clip_rate = rate_of(Some(node)).unwrap_or(seq_rate);
        let (speed, reverse, freeze) = time_remap(node);
        let source_in = node.number("in").and_then(|v| frames_at(v, clip_rate, fps));
        let source_out = node
            .number("out")
            .and_then(|v| frames_at(v, clip_rate, fps));
        let span = match (source_in, source_out) {
            (Some(a), Some(b)) if b > a => Some(b - a),
            _ => None,
        };
        // A clip edge inside a transition is -1: the transition's cut is the edge.
        let before = i.checked_sub(1).and_then(|j| items.get(j));
        let start = node
            .number("start")
            .and_then(|v| frames_at(v, seq_rate, fps))
            .or_else(|| cut_of(before).and_then(|c| frames_at(c, seq_rate, fps)));
        let end = node
            .number("end")
            .and_then(|v| frames_at(v, seq_rate, fps))
            .or_else(|| cut_of(items.get(i + 1)).and_then(|c| frames_at(c, seq_rate, fps)));
        let on_timeline = |span: u64| {
            if freeze {
                span
            } else {
                (span as f64 / f64::from(speed.max(f32::MIN_POSITIVE))).round() as u64
            }
        };
        let (start, duration) = match (start, end, span) {
            (Some(s), Some(e), _) if e > s => (s, e - s),
            (Some(s), _, Some(span)) => (s, on_timeline(span)),
            (None, Some(e), Some(span)) => (e.saturating_sub(on_timeline(span)), on_timeline(span)),
            _ => {
                ctx.skipped += 1;
                continue;
            }
        };
        if duration == 0 {
            continue;
        }
        let source_in = source_in.unwrap_or(0);
        let transition = match before {
            Some(Item::Transition {
                start: s,
                end: e,
                kind,
            }) if *e > *s => frames_at(e - s, seq_rate, fps).map(|frames| crate::Transition {
                kind: *kind,
                frames,
                settings: Default::default(),
            }),
            _ => None,
        };
        let (media, media_name, available) = if let Some(sequence_ref) = node.child("sequence") {
            // Forward and repeated ID references are common in Premiere's nested sequences.
            // Resolve them only when we have a local definition. Prevent cyclic expansion.
            let sequence = if sequence_ref.child("media").is_some() {
                Some(sequence_ref)
            } else {
                sequence_ref
                    .attr("id")
                    .and_then(|id| ctx.sequences.get(id).copied())
            };
            if !speed.is_finite()
                || !(crate::MIN_SPEED..=crate::MAX_SPEED).contains(&speed)
                || depth >= crate::otio::MAX_NESTING
            {
                ctx.skipped += 1;
                continue;
            }
            let Some(sequence) = sequence else {
                ctx.skipped += 1;
                continue;
            };
            let ident = sequence.attr("id").map(str::to_string);
            if ident.as_ref().is_some_and(|id| ctx.active.contains(id)) {
                ctx.skipped += 1;
                continue;
            }
            let Some((nested, length)) = read_xml_sequence(sequence, ctx, depth + 1, seq_rate)
            else {
                ctx.skipped += 1;
                continue;
            };
            let audio_only = nested
                .tracks
                .iter()
                .all(|t| t.kind != TrackKind::Video || t.clips.is_empty());
            let nested_span = if freeze {
                1
            } else {
                (duration as f64 * f64::from(speed)).ceil() as u64
            };
            if (kind == TrackKind::Audio) != audio_only
                || source_in.saturating_add(nested_span) > length
                || nested.tracks.iter().all(|t| t.clips.is_empty())
            {
                ctx.skipped += 1;
                continue;
            }
            let name = nested.name.clone();
            (OtioMedia::Nested(Box::new(nested)), name, Some(length))
        } else {
            let Some(file_node) = node.child("file") else {
                ctx.skipped += 1;
                continue;
            };
            let Some(file) = file_node
                .attr("id")
                .and_then(|id| ctx.files.get(id))
                .cloned()
                .or_else(|| file_of(file_node, seq_rate, fps))
            else {
                ctx.skipped += 1;
                continue;
            };
            // A stereo pair is the same file on two sound tracks: it is heard once.
            let key = (
                file.path.clone().unwrap_or_else(|| file.name.clone()),
                start,
                duration,
                source_in,
            );
            if kind == TrackKind::Audio && !taken.insert(key) {
                continue;
            }
            let media = match file.path {
                Some(path) => OtioMedia::File { path },
                None => OtioMedia::Missing,
            };
            (media, file.name, file.length)
        };
        clips.push(OtioClip {
            name: node.text_of("name").unwrap_or("").to_string(),
            media_name,
            media,
            available,
            record: start,
            source_in,
            duration,
            speed,
            reverse,
            freeze,
            enabled: node.flag("enabled") != Some(false),
            picture_only: false,
            audio_gain_db: None,
            transition,
        });
        if clips.len() >= crate::otio::MAX_ITEMS {
            break;
        }
    }
    OtioTrack {
        kind,
        enabled: track.flag("enabled") != Some(false),
        clips,
    }
}

/// Whether `text` looks like a Final Cut Pro 7 / Premiere XML sequence with clips (rather than
/// another XML file), without reading all of it.
pub fn is_xmeml_timeline(text: &str) -> bool {
    let head: String = text.chars().take(4096).collect();
    head.contains("<xmeml") && text.contains("<clipitem")
}

/// Reads the first sequence of a Final Cut Pro 7 / Premiere XML file (the format Resolve and
/// Premiere also export), with every time in frames of `fps`: its tracks of clips (by the files
/// they come from), dissolves, speed changes, reverse, freeze frames, disabled clips, turned
/// off tracks and markers. Simple, normal-speed video-track nested sequences become compound clips. Unsupported nested sequences, multicam clips and generators are left out
/// (counted in `skipped`).
pub fn read_xmeml(text: &str, fps: crate::Fps) -> Result<OtioTimeline, String> {
    if !fps.is_valid() {
        return Err("Invalid target frame rate".into());
    }
    if text.len() > MAX_BYTES {
        return Err("the XML file is too large to import".into());
    }
    let root = parse(text)?;
    let xmeml = root
        .find("xmeml")
        .ok_or("this is not a Final Cut Pro XML file")?;
    let sequence = xmeml
        .find("sequence")
        .ok_or("the XML file holds no sequence")?;
    let fps = fps.as_f64();
    let seq_rate = rate_of(Some(sequence)).unwrap_or(fps);
    let mut definitions = Vec::new();
    xmeml.find_all("sequence", &mut definitions);
    let mut sequences = HashMap::new();
    for definition in definitions {
        if let Some(id) = definition
            .attr("id")
            .filter(|_| definition.child("media").is_some())
        {
            sequences.entry(id.to_string()).or_insert(definition);
        }
    }
    let mut ctx = XmlContext {
        fps,
        files: files_of(xmeml, seq_rate, fps),
        sequences,
        active: HashSet::new(),
        items: 0,
        skipped: 0,
    };
    let (mut timeline, _) =
        read_xml_sequence(sequence, &mut ctx, 0, seq_rate).ok_or("the sequence has no tracks")?;
    timeline.skipped = ctx.skipped;
    Ok(timeline)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Outcome, Transition};

    fn project() -> Project {
        let mut p = Project::new("xml test");
        let v1 = p.tracks[0].id;
        let add = |p: &mut Project, name: &str, path: &str, start: u64| {
            let Ok(Outcome::Media(m)) = (Command::AddMedia {
                name: name.into(),
                source: MediaSource::Video { path: path.into() },
                length: Some(240),
                default_duration: 48,
            })
            .apply(p) else {
                panic!("media");
            };
            Command::AddClip {
                track: v1,
                media: m,
                start,
                duration: Some(48),
                with_sound: false,
            }
            .apply(p)
            .unwrap_or_else(|e| panic!("{e}"));
        };
        add(&mut p, "a & b", r"C:\Media\a b.mov", 0);
        add(&mut p, "c", "/home/me/c.mov", 48);
        p
    }

    #[test]
    fn nested_sequences_by_id_keep_content_and_parent_trim() {
        let xml = r#"<xmeml version="5"><sequence id="parent"><name>Parent</name><rate><timebase>24</timebase></rate><media><video><track>
          <clipitem><name>Inner edit</name><start>10</start><end>30</end><in>5</in><out>25</out><sequence id="nested"/></clipitem>
          <clipitem><name>Later</name><start>30</start><end>40</end><in>0</in><out>10</out><file id="media"/></clipitem>
        </track></video></media></sequence><sequence id="nested"><name>Nested</name><duration>30</duration><media><video><track>
          <clipitem><name>Shot</name><start>0</start><end>30</end><in>10</in><out>40</out><file id="media"><name>clip.mov</name><pathurl>file:///media/clip.mov</pathurl><duration>100</duration></file></clipitem>
          </track></video></media><marker><in>8</in><name>Inner mark</name></marker></sequence></xmeml>"#;
        let imported = read_xmeml(xml, crate::Fps::FPS_24).unwrap();
        assert_eq!(imported.skipped, 0);
        let outer = &imported.tracks[0].clips[0];
        assert_eq!(
            (
                outer.record,
                outer.source_in,
                outer.duration,
                outer.available
            ),
            (10, 5, 20, Some(30))
        );
        let OtioMedia::Nested(nested) = &outer.media else {
            panic!("nested")
        };
        assert_eq!(nested.markers[0].frame, 8);
        let inner = &nested.tracks[0].clips[0];
        assert_eq!(
            inner.media,
            OtioMedia::File {
                path: "/media/clip.mov".into()
            }
        );
        assert_eq!((inner.record, inner.source_in, inner.duration), (0, 10, 30));
        assert_eq!(imported.tracks[0].clips[1].record, 30);
    }

    #[test]
    fn nested_sequence_reference_cycle_does_not_expand() {
        let xml = r#"<xmeml><sequence id="self"><media><video><track><clipitem><start>0</start><end>10</end><in>0</in><out>10</out><sequence id="self"/></clipitem></track></video></media></sequence></xmeml>"#;
        let imported = read_xmeml(xml, crate::Fps::FPS_24).unwrap();
        assert_eq!(imported.skipped, 1);
        assert!(imported.tracks[0].clips.is_empty());
    }

    #[test]
    fn clips_files_and_dissolves_are_written() {
        let mut p = project();
        p.tracks[0].clips[1].transition = Some(Transition {
            kind: TransitionKind::CrossDissolve,
            frames: 12,
            settings: Default::default(),
        });
        p.tracks[0].clips[1].speed = 2.0;
        p.markers.push(crate::Marker {
            frame: 5,
            name: "Here".into(),
            color: 0,
        });
        let w = to_xmeml(&p);
        assert_eq!(w.skipped, 0);
        let t = &w.text;
        assert!(t.starts_with("<?xml version=\"1.0\""), "{t}");
        assert!(t.contains("<xmeml version=\"5\">"));
        assert!(t.contains("<name>a &amp; b</name>"));
        assert!(
            t.contains("<pathurl>file://localhost/C:/Media/a%20b.mov</pathurl>"),
            "{t}"
        );
        assert!(t.contains("<pathurl>file://localhost/home/me/c.mov</pathurl>"));
        assert!(
            t.contains("<start>42</start><end>54</end><alignment>center</alignment>"),
            "{t}"
        );
        assert!(t.contains("<value>200.0000</value>"));
        assert!(t.contains("<marker><name>Here</name><comment></comment><in>5</in>"));
        assert!(t.contains("<timebase>24</timebase><ntsc>FALSE</ntsc>"));
        assert!(t.contains("<string>01:00:00:00</string><frame>86400</frame>"));
        assert_well_formed(t);
    }

    /// Every element that opens is closed, in order.
    fn assert_well_formed(text: &str) {
        let mut open: Vec<&str> = Vec::new();
        let body = text.split_once("<xmeml").map_or(text, |(_, b)| b);
        let doc = format!("<xmeml{body}");
        for piece in doc.split('<').skip(1) {
            let tag = piece.split_once('>').map_or(piece, |(t, _)| t);
            if let Some(name) = tag.strip_prefix('/') {
                assert_eq!(open.pop(), Some(name), "closing {name}");
            } else if !tag.ends_with('/') {
                open.push(tag.split(' ').next().unwrap_or(tag));
            }
        }
        assert!(open.is_empty(), "left open: {open:?}");
    }

    #[test]
    fn a_file_is_described_once_and_generated_media_is_skipped() {
        let mut p = project();
        let media = p.tracks[0].clips[0].media;
        let v1 = p.tracks[0].id;
        Command::AddClip {
            track: v1,
            media,
            start: 200,
            duration: Some(10),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap();
        let w = to_xmeml(&p);
        assert_well_formed(&w.text);
        assert_eq!(
            w.text
                .matches(&format!("<file id=\"file-{}\">", media.0))
                .count(),
            1
        );
        assert_eq!(
            w.text
                .matches(&format!("<file id=\"file-{}\"/>", media.0))
                .count(),
            1
        );
        let generated = to_xmeml(&Project::demo());
        assert_eq!(generated.skipped, 3);
        assert!(!generated.text.contains("<clipitem"));
    }

    /// Writes the test sequence to `PICASSO_XML_SAMPLE`, for checking with other readers
    /// (`scripts/check_interchange.py`, in CI).
    #[test]
    fn sample_for_other_readers() {
        if let Ok(path) = std::env::var("PICASSO_XML_SAMPLE") {
            let mut p = project();
            p.tracks[0].clips[1].transition = Some(Transition {
                kind: TransitionKind::CrossDissolve,
                frames: 12,
                settings: Default::default(),
            });
            std::fs::write(path, to_xmeml(&p).text).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    #[test]
    fn a_written_sequence_reads_back_as_it_was() {
        let mut p = project();
        {
            let second = &mut p.tracks[0].clips[1];
            second.transition = Some(Transition {
                kind: TransitionKind::DipToBlack,
                frames: 12,
                settings: Default::default(),
            });
            second.speed = 2.0;
            second.reverse = true;
            second.duration = 24;
        }
        p.tracks[0].clips[0].enabled = false;
        p.markers.push(crate::Marker {
            frame: 30,
            name: "Look".into(),
            color: 2,
        });
        let text = to_xmeml(&p).text;
        assert!(is_xmeml_timeline(&text));
        let t = read_xmeml(&text, p.fps).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(t.name, p.timeline_name);
        assert_eq!(t.skipped, 0);
        let v1 = &t.tracks[0];
        assert_eq!(v1.kind, TrackKind::Video);
        let (a, c) = (&v1.clips[0], &v1.clips[1]);
        assert_eq!(a.name, "a & b");
        assert_eq!(
            a.media,
            OtioMedia::File {
                path: "C:/Media/a b.mov".into()
            }
        );
        assert_eq!(a.media_name, "a b.mov");
        assert_eq!((a.record, a.duration, a.source_in), (0, 48, 0));
        assert!(!a.enabled);
        assert_eq!(a.available, Some(240));
        assert_eq!((c.record, c.duration), (48, 24));
        assert_eq!((c.speed, c.reverse, c.freeze), (2.0, true, false));
        assert_eq!(
            c.transition,
            Some(Transition {
                kind: TransitionKind::DipToBlack,
                frames: 12,
                settings: Default::default()
            })
        );
        assert_eq!(t.markers.len(), 1);
        assert_eq!(
            (t.markers[0].frame, t.markers[0].name.as_str()),
            (30, "Look")
        );
    }

    /// A sequence as Final Cut Pro 7 and Premiere write it: 29.97 fps, clip edges of -1 inside
    /// a transition, files named by id after the first, a stereo pair on two sound tracks, a
    /// nested sequence and a generator.
    const FOREIGN: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE xmeml>
<xmeml version="4"><project><name>P</name><children>
<sequence id="sequence-1"><name>Edit &amp; Mix</name><rate><timebase>30</timebase><ntsc>TRUE</ntsc></rate>
<media><video><track>
  <clipitem id="clipitem-1"><name>Interview</name><start>0</start><end>-1</end><in>100</in><out>190</out>
    <file id="file-1"><name>A&amp;B.mov</name><pathurl>file://localhost/Volumes/Media/A%26B.mov</pathurl>
      <rate><timebase>30</timebase><ntsc>TRUE</ntsc></rate><duration>900</duration></file></clipitem>
  <transitionitem><start>80</start><end>100</end><alignment>center</alignment>
    <effect><name>Cross Dissolve</name></effect></transitionitem>
  <clipitem id="clipitem-2"><name>Wide</name><start>-1</start><end>150</end><in>20</in><out>80</out>
    <file id="file-2"><name>wide.mov</name><pathurl>file:///C:/Media/wide.mov</pathurl><duration>600</duration></file>
    <filter><effect><name>Time Remap</name><effectid>timeremap</effectid>
      <parameter><parameterid>speed</parameterid><value>100</value></parameter></effect></filter></clipitem>
  <clipitem id="clipitem-3"><name>Nest</name><start>150</start><end>200</end><in>0</in><out>50</out>
    <sequence id="sequence-2"><name>Nested</name><media/></sequence></clipitem>
  <generatoritem id="gen-1"><name>Slug</name><start>200</start><end>230</end></generatoritem>
  <enabled>TRUE</enabled></track></video>
<audio>
  <track><clipitem id="clipitem-4"><name>Interview</name><start>0</start><end>90</end><in>100</in><out>190</out>
    <file id="file-1"/><sourcetrack><mediatype>audio</mediatype><trackindex>1</trackindex></sourcetrack></clipitem>
    <enabled>FALSE</enabled></track>
  <track><clipitem id="clipitem-5"><name>Interview</name><start>0</start><end>90</end><in>100</in><out>190</out>
    <file id="file-1"/><sourcetrack><mediatype>audio</mediatype><trackindex>2</trackindex></sourcetrack></clipitem></track>
</audio></media>
<marker><name>Chapter</name><in>45</in><out>-1</out></marker>
</sequence></children></project></xmeml>"#;

    #[test]
    fn a_sequence_from_another_editor_is_read() {
        let fps = crate::Fps {
            num: 30000,
            den: 1001,
        };
        let t = read_xmeml(FOREIGN, fps).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(t.name, "Edit & Mix");
        // The nested sequence and the generator are left out.
        assert_eq!(t.skipped, 2);
        let v1 = &t.tracks[0];
        assert_eq!(v1.clips.len(), 2);
        let (a, b) = (&v1.clips[0], &v1.clips[1]);
        // `&amp;` and `%26` are both an ampersand; a file named by id is the one described.
        assert_eq!(
            a.media,
            OtioMedia::File {
                path: "/Volumes/Media/A&B.mov".into()
            }
        );
        assert_eq!(a.media_name, "A&B.mov");
        // The clip's end inside the transition is the transition's middle.
        assert_eq!((a.record, a.duration, a.source_in), (0, 90, 100));
        assert_eq!((b.record, b.duration, b.source_in), (90, 60, 20));
        assert_eq!(
            b.transition,
            Some(Transition {
                kind: TransitionKind::CrossDissolve,
                frames: 20,
                settings: Default::default()
            })
        );
        assert_eq!(a.available, Some(900));
        // The stereo pair is one sound clip, and a turned off track is read as such.
        let sounds: Vec<&OtioTrack> = t
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .collect();
        assert_eq!(sounds.len(), 2);
        assert!(!sounds[0].enabled);
        assert_eq!(sounds[0].clips.len(), 1);
        assert!(
            sounds[1].clips.is_empty(),
            "the second channel is not a second clip"
        );
        assert_eq!(t.markers[0].frame, 45);
    }

    #[test]
    fn other_times_are_converted_and_broken_files_refused() {
        // A 30 fps sequence read into a 60 fps project: twice the frames.
        let t = read_xmeml(
            FOREIGN,
            crate::Fps {
                num: 60000,
                den: 1001,
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            (t.tracks[0].clips[0].record, t.tracks[0].clips[0].duration),
            (0, 180)
        );
        let fps = crate::Fps { num: 24, den: 1 };
        assert!(read_xmeml("<html><body/></html>", fps).is_err());
        assert!(read_xmeml("not xml at all <<<", fps).is_err());
        assert!(read_xmeml("<xmeml><project/></xmeml>", fps).is_err());
        let deep = "<a>".repeat(MAX_DEPTH + 10);
        assert!(read_xmeml(&deep, fps).is_err());
        assert!(!is_xmeml_timeline(
            "<?xml version=\"1.0\"?><resolve><project/></resolve>"
        ));
    }
}

#[cfg(test)]
mod security_tests {
    use super::*;
    #[test]
    fn external_entities_and_truncated_xml_are_refused_but_bare_doctype_is_allowed() {
        let plain = "<xmeml><sequence><name>Test</name></sequence></xmeml>";
        assert!(parse(&format!("<!DOCTYPE xmeml>{plain}")).is_ok());
        for text in [
            format!("<!DOCTYPE xmeml SYSTEM 'file:///local/fixture'>{plain}"),
            "<!DOCTYPE xmeml [<!ENTITY x 'expanded'>]><xmeml>&x;</xmeml>".into(),
            "<xmeml>&unknown;</xmeml>".into(),
            "<xmeml><sequence>".into(),
            "<xmeml/><xmeml/>".into(),
        ] {
            assert!(parse(&text).is_err(), "{text}");
        }
    }
}
