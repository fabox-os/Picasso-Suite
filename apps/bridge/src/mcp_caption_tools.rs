//! Explicit user/AI-supplied subtitle cues, no transcription hallucination. Native editable title
//! tracks, strict SRT/WebVTT exchange and physical timeline-gap inspection.
use super::{object, page, short, size, string, tool, Result, Workspace, MAX_HISTORY_BYTES};
use picasso_core::{Command, Fps, MediaSource, Outcome, TitleText, TrackKind};
use serde_json::{json, Value};
use std::io::Read;
const MAX_CUES: usize = 128;
const MAX_CAPTION_BYTES: u64 = 512 * 1024;
#[derive(Debug, Clone, PartialEq, Eq)]
struct Cue {
    start: u64,
    end: u64,
    text: String,
}
fn validate(cues: &[Cue]) -> Result<()> {
    if cues.is_empty() || cues.len() > MAX_CUES {
        return Err("Choose 1–128 subtitle cues".into());
    }
    let mut previous = 0;
    for c in cues {
        if c.start < previous
            || c.end <= c.start
            || c.end > picasso_core::project::MAX_FRAMES
            || c.text.trim().is_empty()
            || c.text.lines().any(|line| line.trim().is_empty())
            || c.text.chars().count() > picasso_core::MAX_TITLE_CHARS
            || c.text
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
        {
            return Err("Subtitle cues must be ordered, non-overlapping, positive-length and contain bounded plain text".into());
        }
        previous = c.end;
    }
    Ok(())
}
fn create(w: &mut Workspace, cues: Vec<Cue>, dry_run: bool) -> Result<Value> {
    validate(&cues)?;
    let mut draft = w.session()?.project().clone();
    let before = size(&draft)?;
    let mut commands = Vec::new();
    let cmd = Command::AddTrack {
        kind: TrackKind::Video,
    };
    let Outcome::Track(track) = cmd.clone().apply(&mut draft).map_err(|e| e.to_string())? else {
        return Err("Could not create native caption track".into());
    };
    commands.push(cmd);
    let mut results = Vec::new();
    for (i, cue) in cues.iter().enumerate() {
        let cmd = Command::AddMedia {
            name: format!("Subtitle {}", i + 1),
            source: MediaSource::Title(TitleText {
                text: cue.text.clone(),
                size: 55,
                y: 880,
                ..Default::default()
            }),
            length: None,
            default_duration: cue.end - cue.start,
        };
        let Outcome::Media(media) = cmd.clone().apply(&mut draft).map_err(|e| e.to_string())?
        else {
            return Err("Could not create native title".into());
        };
        commands.push(cmd);
        let cmd = Command::AddClip {
            track,
            media,
            start: cue.start,
            duration: Some(cue.end - cue.start),
            with_sound: false,
        };
        let Outcome::Clip(clip) = cmd.clone().apply(&mut draft).map_err(|e| e.to_string())? else {
            return Err("Could not place subtitle".into());
        };
        commands.push(cmd);
        results.push(json!({"media":media.0,"clip":clip.0,"start":cue.start,"end":cue.end}));
    }
    draft.validate().map_err(|e| e.to_string())?;
    size(&draft)?;
    if !dry_run {
        if w.history_bytes.saturating_add(before) > MAX_HISTORY_BYTES {
            return Err("Session undo memory limit reached; save a snapshot and reopen".into());
        }
        w.session
            .as_mut()
            .ok_or("No project")?
            .dispatch_all(commands)
            .map_err(|e| e.to_string())?;
        w.history_bytes += before;
        w.revision += 1;
    }
    Ok(
        json!({"revision":w.revision,"dry_run":dry_run,"track":track.0,"cues":results,"caption_count":cues.len(),"source":"explicit provided text and frame intervals, not transcription"}),
    )
}
fn parse_clock(text: &str) -> Result<u64> {
    let (main, fraction) = text
        .trim()
        .split_once([',', '.'])
        .ok_or("Invalid subtitle timestamp")?;
    if fraction.len() != 3 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Subtitle timestamp needs milliseconds".into());
    }
    let parts = main
        .split(':')
        .map(|p| p.parse::<u64>().map_err(|_| "Invalid subtitle clock"))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let (h, m, s) = match parts.as_slice() {
        [h, m, s] => (*h, *m, *s),
        [m, s] => (0, *m, *s),
        _ => return Err("Invalid subtitle clock".into()),
    };
    if h > 24 || m >= 60 || s >= 60 {
        return Err("Subtitle clock outside supported bounds".into());
    }
    let ms = fraction
        .parse::<u64>()
        .map_err(|_| "Invalid subtitle milliseconds")?;
    Ok((h * 3600 + m * 60 + s) * 1000 + ms)
}
fn from_ms(ms: u64, fps: Fps) -> u64 {
    {
        let divisor = 1000 * u128::from(fps.den.max(1));
        ((u128::from(ms) * u128::from(fps.num) + divisor / 2) / divisor) as u64
    }
}
fn to_ms(frame: u64, fps: Fps) -> u64 {
    (u128::from(frame) * 1000 * u128::from(fps.den) / u128::from(fps.num.max(1)))
        .min(u128::from(u64::MAX)) as u64
}
fn clock(ms: u64, sep: char) -> String {
    format!(
        "{:02}:{:02}:{:02}{sep}{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
fn plain_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn plain_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}
fn parse_file(text: &str, vtt: bool, fps: Fps) -> Result<Vec<Cue>> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut lines = text.lines().peekable();
    if vtt && lines.next().map(str::trim) != Some("WEBVTT") {
        return Err("Expected plain WEBVTT header".into());
    }
    let mut cues = Vec::new();
    while let Some(line) = lines.next() {
        if line.trim().is_empty() {
            continue;
        }
        let times = if line.contains("-->") {
            line
        } else {
            if !vtt && line.trim().parse::<u64>().is_err() {
                return Err("Invalid SRT cue number".into());
            }
            lines.next().ok_or("Missing cue timestamp")?
        };
        let (a, b) = times.split_once("-->").ok_or("Missing cue time arrow")?;
        if b.split_whitespace().count() != 1 {
            return Err("Only plain SRT/WebVTT timestamps are supported (no cue settings)".into());
        }
        let (start, end) = (from_ms(parse_clock(a)?, fps), from_ms(parse_clock(b)?, fps));
        let mut words = Vec::new();
        while lines.peek().is_some_and(|l| !l.trim().is_empty()) {
            let word = lines.next().ok_or("Missing cue text")?;
            if word.contains('<') || word.contains('>') {
                return Err(
                    "Use plain cue text; styled HTML/positioning is not imported by this MCP tool"
                        .into(),
                );
            }
            words.push(word);
        }
        cues.push(Cue {
            start,
            end,
            text: plain_unescape(&words.join("\n")),
        });
        if cues.len() > MAX_CUES {
            return Err("Subtitle file exceeds 128 cues".into());
        }
    }
    validate(&cues)?;
    Ok(cues)
}
fn run(w: &mut Workspace, name: &str, a: &Value) -> Result<Value> {
    match name {
        "create_caption_track" => {
            w.check_revision(a)?;
            let dry = a["dry_run"]
                .as_bool()
                .ok_or("Explicit dry_run is required")?;
            let rows = a["cues"]
                .as_array()
                .filter(|v| !v.is_empty() && v.len() <= MAX_CUES)
                .ok_or("Choose 1–128 cues")?;
            let cues = rows
                .iter()
                .map(|r| {
                    Ok(Cue {
                        start: r["start"].as_u64().ok_or("Missing cue start")?,
                        end: r["end"].as_u64().ok_or("Missing cue end")?,
                        text: string(r, "text")?.to_owned(),
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            create(w, cues, dry)
        }
        "import_caption_file" => {
            w.check_revision(a)?;
            let dry = a["dry_run"]
                .as_bool()
                .ok_or("Explicit dry_run is required")?;
            let path = string(a, "path")?;
            let ext = std::path::Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .ok_or("Choose SRT or VTT")?;
            if !matches!(ext, "srt" | "vtt") {
                return Err("Choose plain SRT or VTT".into());
            }
            let file = w.open_scoped_read(&w.path(path, ext, true)?)?;
            let mut bytes = Vec::new();
            file.take(MAX_CAPTION_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() as u64 > MAX_CAPTION_BYTES {
                return Err("Subtitle file exceeds 512 KiB".into());
            }
            let text = std::str::from_utf8(&bytes).map_err(|_| "Subtitles must be UTF-8")?;
            let cues = parse_file(text, ext == "vtt", w.session()?.project().fps)?;
            create(w, cues, dry)
        }
        "export_caption_file" => {
            w.check_revision(a)?;
            let p = w.session()?.project();
            let tid = a["track"].as_u64().ok_or("Choose caption track ID")?;
            let track = p
                .tracks
                .iter()
                .find(|t| t.id.0 == tid && t.kind == TrackKind::Video)
                .ok_or("Choose video caption track")?;
            let start = a["start"].as_u64().unwrap_or(0);
            let end = a["end"].as_u64().unwrap_or(p.duration());
            if start >= end || end > p.duration() {
                return Err("Choose an export range within the timeline".into());
            }
            let requested = string(a, "path")?;
            let ext = std::path::Path::new(requested)
                .extension()
                .and_then(|v| v.to_str())
                .ok_or("Choose .srt or .vtt")?;
            if !matches!(ext, "srt" | "vtt") {
                return Err("Choose .srt or .vtt".into());
            }
            let path = w.path(requested, ext, false)?;
            let vtt = ext == "vtt";
            let mut cues = Vec::new();
            for c in track
                .clips
                .iter()
                .filter(|c| c.enabled && c.start < end && c.end() > start)
            {
                let Some(m) = p.media(c.media) else { continue };
                if let MediaSource::Title(t) = &m.source {
                    cues.push(Cue {
                        start: c.start.max(start) - start,
                        end: c.end().min(end) - start,
                        text: t.text.clone(),
                    });
                }
            }
            validate(&cues)?;
            let mut text = if vtt {
                "WEBVTT\n\n".to_owned()
            } else {
                String::new()
            };
            for (i, cue) in cues.iter().enumerate() {
                if !vtt {
                    text.push_str(&format!("{}\n", i + 1));
                }
                let sep = if vtt { '.' } else { ',' };
                text.push_str(&format!(
                    "{} --> {}\n{}\n\n",
                    clock(to_ms(cue.start, p.fps), sep),
                    clock(to_ms(cue.end, p.fps), sep),
                    plain_escape(&cue.text)
                ));
            }
            if text.len() as u64 > MAX_CAPTION_BYTES {
                return Err("Subtitle output exceeds 512 KiB".into());
            }
            w.write_scoped_new(&path, text.as_bytes())?;
            Ok(
                json!({"revision":w.revision,"path":requested,"cue_count":cues.len(),"range_start_relative":true,"format":ext}),
            )
        }
        "list_timeline_gaps" => {
            let p = w.session()?.project();
            let filter = a["track"].as_u64();
            let (skip, limit) = page(a);
            let end = p.duration();
            let mut gaps = Vec::new();
            for t in p
                .tracks
                .iter()
                .filter(|t| filter.is_none_or(|id| t.id.0 == id))
            {
                let mut prev = 0;
                for c in &t.clips {
                    if c.start > prev {
                        gaps.push(json!({"track":t.id.0,"track_name":short(&t.name),"start":prev,"end":c.start,"duration":c.start-prev}));
                    }
                    prev = prev.max(c.end());
                }
                if prev < end {
                    gaps.push(json!({"track":t.id.0,"track_name":short(&t.name),"start":prev,"end":end,"duration":end-prev}));
                }
            }
            let total = gaps.len();
            Ok(
                json!({"revision":w.revision,"total":total,"offset":skip,"items":gaps.into_iter().skip(skip).take(limit).collect::<Vec<_>>(),"note":"Physical record gaps include disabled clip occupancy; no media decoding."}),
            )
        }
        _ => Err("Unknown caption tool".into()),
    }
}
pub(super) fn call(w: &mut Workspace, name: &str, a: &Value) -> Option<Result<Value>> {
    matches!(
        name,
        "create_caption_track"
            | "import_caption_file"
            | "export_caption_file"
            | "list_timeline_gaps"
    )
    .then(|| run(w, name, a))
}
pub(super) fn tools() -> Vec<Value> {
    let rev = json!({"type":"integer","minimum":0});
    let path = json!({"type":"string","maxLength":4096});
    let frame = json!({"type":"integer","minimum":0});
    let dry = json!({"type":"boolean"});
    vec![
    tool("create_caption_track","Create actual editable native subtitle-title clips from explicitly supplied plain text and ordered non-overlapping frame intervals, on a dedicated video track. Dry run or one Undo transaction; no speech recognition claim.",object(vec![("revision",rev.clone()),("dry_run",dry.clone()),("cues",json!({"type":"array","minItems":1,"maxItems":128,"items":object(vec![("start",frame.clone()),("end",frame.clone()),("text",json!({"type":"string","minLength":1,"maxLength":2000}))],vec!["start","end","text"])}))],vec!["revision","dry_run","cues"]),false),
    tool("import_caption_file","Import scoped plain UTF-8 SRT or WebVTT cues into a native editable subtitle track; explicit dry run, no styled markup or positioning, no overwrite.",object(vec![("revision",rev.clone()),("dry_run",dry),("path",path.clone())],vec!["revision","dry_run","path"]),false),
    tool("export_caption_file","Export actual title clips from a selected video caption track as plain SRT or WebVTT, optionally clipped to a frame range. New file only; times relative to range start.",object(vec![("revision",rev),("track",json!({"type":"integer","minimum":1})),("start",frame.clone()),("end",frame),("path",path)],vec!["revision","track","path"]),false),
    tool("list_timeline_gaps","Find real unoccupied record intervals in active timeline tracks, useful for editorial review. Includes disabled clips as occupied.",object(vec![("track",json!({"type":"integer","minimum":1})),("offset",json!({"type":"integer","minimum":0})),("limit",json!({"type":"integer","minimum":1,"maximum":100}))],vec![]),true)]
}
