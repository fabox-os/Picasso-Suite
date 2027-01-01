//! Strict native Decibel editing schemas. These commands configure a project only; they
//! never activate a recording device, open media, load external plugins, or run code.
use super::{EditSpec, Result};
use picasso_core::{AudioEffectKind, Project, TrackFx, MAX_AUDIO_FX_KEYS, MAX_CHAIN, MAX_PARAMS};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

const MAX_SAMPLE: u64 = 1 << 60;
const MAX_LANES: usize = MAX_CHAIN * MAX_PARAMS;
const MAX_FRAME: u64 = picasso_core::project::MAX_FRAMES;

fn integer(min: u64, max: u64) -> Value {
    json!({"type":"integer","minimum":min,"maximum":max})
}
fn number(min: f32, max: f32) -> Value {
    json!({"type":"number","minimum":min,"maximum":max})
}
fn id() -> Value {
    json!({"type":"integer","minimum":1})
}
fn nullable(value: Value) -> Value {
    json!({"oneOf":[{"type":"null"},value]})
}
fn boolean() -> Value {
    json!({"type":"boolean"})
}
fn name() -> Value {
    json!({"type":"string","minLength":1,"maxLength":64})
}
fn kinds() -> Value {
    json!({"enum":AudioEffectKind::ALL})
}
fn object(fields: Vec<(&str, Value)>, required: Vec<&str>) -> Value {
    super::object(fields, required)
}

fn fx_schema() -> Value {
    let eq = object(
        vec![
            ("enabled", boolean()),
            ("low_freq", number(20., 1000.)),
            ("low_gain", number(-20., 20.)),
            ("mid_freq", number(100., 10000.)),
            ("mid_gain", number(-20., 20.)),
            ("mid_q", number(0.3, 8.)),
            ("high_freq", number(1000., 20000.)),
            ("high_gain", number(-20., 20.)),
        ],
        vec![],
    );
    let dynamics = object(
        vec![
            ("enabled", boolean()),
            ("threshold", number(-60., 0.)),
            ("ratio", number(1., 20.)),
            ("attack_ms", number(0.1, 200.)),
            ("release_ms", number(5., 2000.)),
            ("makeup", number(0., 24.)),
        ],
        vec![],
    );
    let effect = object(
        vec![
            ("kind", kinds()),
            ("enabled", boolean()),
            (
                "params",
                json!({"type":"array","description":"Exactly six slots in native knob order; use list_audio_effects for ranges/defaults. Unused slots must be zero.","minItems":MAX_PARAMS,"maxItems":MAX_PARAMS,"items":{"type":"number"}}),
            ),
        ],
        vec!["kind", "params"],
    );
    let key = object(
        vec![
            ("sample", integer(0, MAX_SAMPLE)),
            ("value", json!({"type":"number"})),
        ],
        vec!["sample", "value"],
    );
    let lane = object(
        vec![
            ("effect", integer(0, (MAX_CHAIN - 1) as u64)),
            ("knob", integer(0, (MAX_PARAMS - 1) as u64)),
            ("kind", kinds()),
            (
                "keys",
                json!({"type":"array","description":"Sorted unique absolute timeline samples at 48 kHz; values must match the native knob range.","minItems":1,"maxItems":MAX_AUDIO_FX_KEYS,"items":key}),
            ),
        ],
        vec!["effect", "knob", "kind", "keys"],
    );
    let mut fx = object(
        vec![
            ("eq", eq),
            ("dynamics", dynamics),
            (
                "chain",
                json!({"type":"array","maxItems":MAX_CHAIN,"items":effect}),
            ),
            ("ring_out", boolean()),
            (
                "automation",
                json!({"type":"array","maxItems":MAX_LANES,"items":lane}),
            ),
        ],
        vec![],
    );
    fx["description"] = json!(
        "Replace the complete native track/bus insert settings. Unspecified fields reset to neutral/defaults; use inspect_track_audio or list_audio_buses to preserve existing settings. No external plugins."
    );
    fx
}

pub(super) fn specs() -> Vec<EditSpec> {
    let bus = object(
        vec![
            ("id", id()),
            ("name", name()),
            ("gain_db", number(-60., 24.)),
            ("pan", number(-1., 1.)),
            ("muted", boolean()),
            ("parent", nullable(id())),
            ("fx", fx_schema()),
        ],
        vec!["id", "name", "gain_db", "pan", "muted", "parent", "fx"],
    );
    let input = nullable(json!({"oneOf":[
        object(vec![("mono",object(vec![("channel",integer(1,16))],vec!["channel"]))],vec!["mono"]),
        object(vec![("stereo",object(vec![("first",integer(1,15))],vec!["first"]))],vec!["stereo"])
    ]}));
    let mut audio = object(
        vec![
            ("gain_db", number(-60., 24.)),
            ("fade_in", integer(0, MAX_FRAME)),
            ("fade_out", integer(0, MAX_FRAME)),
            ("fade_curve", json!({"enum":picasso_core::FadeCurve::ALL})),
            ("compound_pitch_lock", boolean()),
        ],
        vec!["gain_db", "fade_in", "fade_out"],
    );
    audio["description"] = json!(
        "Replace clip sound settings. Fades are timeline frames and are fitted within clip duration. Omitted fade curve and pitch lock use legacy defaults."
    );
    let mut voice = object(
        vec![
            (
                "dips",
                json!({"type":"array","minItems":1,"maxItems":picasso_core::voice_dip::MAX_DIPS,"items":{"type":"array","minItems":2,"maxItems":2,"items":integer(0,MAX_FRAME)}}),
            ),
            ("reduce_db", number(-60., 0.)),
            ("attack", integer(0, 1 << 20)),
            ("release", integer(0, 1 << 20)),
        ],
        vec!["dips", "reduce_db", "attack", "release"],
    );
    voice["description"] = json!(
        "Manually specified voice-dip intervals in absolute timeline frames, not automatic speech detection. Sorted non-overlapping start/end pairs; adjacent ramps may merge. Null clears existing dips."
    );
    vec![
        (
            "set_clip_audio",
            vec![("clip", id()), ("audio", audio)],
            vec!["clip", "audio"],
        ),
        ("add_audio_bus", vec![("name", name())], vec!["name"]),
        ("set_audio_bus", vec![("bus", bus)], vec!["bus"]),
        ("remove_audio_bus", vec![("id", id())], vec!["id"]),
        (
            "set_track_output_bus",
            vec![("track", id()), ("bus", nullable(id()))],
            vec!["track", "bus"],
        ),
        (
            "set_track_recording_input",
            vec![("track", id()), ("input", input)],
            vec!["track", "input"],
        ),
        (
            "set_audio_link_group",
            vec![
                (
                    "tracks",
                    json!({"type":"array","minItems":1,"maxItems":64,"uniqueItems":true,"items":id()}),
                ),
                ("linked", boolean()),
            ],
            vec!["tracks", "linked"],
        ),
        (
            "set_track_fx",
            vec![("track", id()), ("fx", fx_schema())],
            vec!["track", "fx"],
        ),
        (
            "set_voice_dip",
            vec![("clip", id()), ("voice_dip", nullable(voice))],
            vec!["clip", "voice_dip"],
        ),
    ]
}

fn shape<'a>(
    v: &'a Value,
    allowed: &[&str],
    required: &[&str],
    label: &str,
) -> Result<&'a Map<String, Value>> {
    let o = v
        .as_object()
        .ok_or_else(|| format!("{label} must be an object"))?;
    if o.keys().any(|k| !allowed.contains(&k.as_str()))
        || required.iter().any(|k| !o.contains_key(*k))
    {
        return Err(format!("Unexpected or missing {label} property"));
    }
    Ok(o)
}
fn uint(v: &Value, min: u64, max: u64, label: &str) -> Result<u64> {
    v.as_u64()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{label} must be an integer in {min}..={max}"))
}
fn float(v: &Value, min: f32, max: f32, label: &str) -> Result<f32> {
    v.as_f64()
        .map(|n| n as f32)
        .filter(|n| n.is_finite() && (*n >= min && *n <= max))
        .ok_or_else(|| format!("{label} must be a finite number in {min}..={max}"))
}
fn actual_id(v: &Value) -> Result<u64> {
    uint(v, 1, u64::MAX, "ID")
}
fn optional_id(v: &Value) -> Result<()> {
    if !v.is_null() {
        actual_id(v)?;
    }
    Ok(())
}
fn checked_bool(v: &Value, label: &str) -> Result<()> {
    v.as_bool()
        .ok_or_else(|| format!("{label} must be boolean"))?;
    Ok(())
}
fn checked_name(v: &Value) -> Result<()> {
    let s = v.as_str().ok_or("Audio bus name must be a string")?;
    if s.trim().is_empty() || s.chars().count() > 64 || s.chars().any(|c| c.is_control()) {
        return Err("Audio bus name must contain 1–64 visible characters".into());
    }
    Ok(())
}
fn array<'a>(v: &'a Value, min: usize, max: usize, label: &str) -> Result<&'a Vec<Value>> {
    v.as_array()
        .filter(|v| (min..=max).contains(&v.len()))
        .ok_or_else(|| format!("{label} must have {min}–{max} entries"))
}

fn validate_fx(v: &Value) -> Result<()> {
    let o = shape(
        v,
        &["eq", "dynamics", "chain", "ring_out", "automation"],
        &[],
        "audio FX",
    )?;
    if let Some(eq) = o.get("eq") {
        shape(
            eq,
            &[
                "enabled",
                "low_freq",
                "low_gain",
                "mid_freq",
                "mid_gain",
                "mid_q",
                "high_freq",
                "high_gain",
            ],
            &[],
            "EQ",
        )?;
    }
    if let Some(d) = o.get("dynamics") {
        shape(
            d,
            &[
                "enabled",
                "threshold",
                "ratio",
                "attack_ms",
                "release_ms",
                "makeup",
            ],
            &[],
            "dynamics",
        )?;
    }
    if let Some(chain) = o.get("chain") {
        for effect in array(chain, 0, MAX_CHAIN, "native inserts")? {
            let item = shape(
                effect,
                &["kind", "enabled", "params"],
                &["kind", "params"],
                "native insert",
            )?;
            array(
                &item["params"],
                MAX_PARAMS,
                MAX_PARAMS,
                "insert parameter slots",
            )?;
        }
    }
    if let Some(automation) = o.get("automation") {
        for lane in array(automation, 0, MAX_LANES, "automation lanes")? {
            let lane = shape(
                lane,
                &["effect", "knob", "kind", "keys"],
                &["effect", "knob", "kind", "keys"],
                "automation lane",
            )?;
            for key in array(&lane["keys"], 1, MAX_AUDIO_FX_KEYS, "automation keys")? {
                shape(
                    key,
                    &["sample", "value"],
                    &["sample", "value"],
                    "automation key",
                )?;
            }
        }
    }
    let fx: TrackFx =
        serde_json::from_value(v.clone()).map_err(|e| format!("Invalid native audio FX: {e}"))?;
    if fx.eq != fx.eq.sanitized()
        || fx.dynamics != fx.dynamics.sanitized()
        || (fx.ring_out && fx.chain.is_empty())
    {
        return Err("EQ, dynamics or ring-out outside valid native settings".into());
    }
    for effect in &fx.chain {
        if *effect != effect.sanitized() {
            return Err(format!(
                "{} parameters outside native ranges or unused slots nonzero",
                effect.kind.label()
            ));
        }
    }
    let mut seen = BTreeSet::new();
    for lane in &fx.automation {
        let effect = fx
            .chain
            .get(lane.effect)
            .ok_or("Automation refers to a nonexistent insert")?;
        let spec = effect
            .kind
            .params()
            .get(lane.knob)
            .ok_or("Automation refers to a nonexistent knob")?;
        if lane.kind != effect.kind || !seen.insert((lane.effect, lane.knob)) {
            return Err(
                "Automation kind must match its insert; duplicate lanes are not allowed".into(),
            );
        }
        let mut previous = None;
        for key in &lane.keys {
            if key.sample > MAX_SAMPLE
                || previous.is_some_and(|p| p >= key.sample)
                || !key.value.is_finite()
                || !(spec.min..=spec.max).contains(&key.value)
            {
                return Err("Automation keys must increase by sample and stay inside their native knob range".into());
            }
            previous = Some(key.sample);
        }
    }
    Ok(())
}
pub(super) fn validate(kind: &str, obj: &Map<String, Value>) -> Result<()> {
    match kind {
        "set_clip_audio" => {
            actual_id(&obj["clip"])?;
            let audio = shape(
                &obj["audio"],
                &[
                    "gain_db",
                    "fade_in",
                    "fade_out",
                    "fade_curve",
                    "compound_pitch_lock",
                ],
                &["gain_db", "fade_in", "fade_out"],
                "clip audio",
            )?;
            float(&audio["gain_db"], -60., 24., "Clip gain")?;
            uint(&audio["fade_in"], 0, MAX_FRAME, "Fade in frames")?;
            uint(&audio["fade_out"], 0, MAX_FRAME, "Fade out frames")?;
            if let Some(curve) = audio.get("fade_curve") {
                serde_json::from_value::<picasso_core::FadeCurve>(curve.clone())
                    .map_err(|_| "Unknown fade curve")?;
            }
            if let Some(lock) = audio.get("compound_pitch_lock") {
                checked_bool(lock, "Pitch lock")?;
            }
        }
        "add_audio_bus" => checked_name(&obj["name"])?,
        "remove_audio_bus" => {
            actual_id(&obj["id"])?;
        }
        "set_audio_bus" => {
            let keys = ["id", "name", "gain_db", "pan", "muted", "parent", "fx"];
            let bus = shape(&obj["bus"], &keys, &keys, "audio bus")?;
            let key = actual_id(&bus["id"])?;
            checked_name(&bus["name"])?;
            float(&bus["gain_db"], -60., 24., "Bus gain")?;
            float(&bus["pan"], -1., 1., "Bus pan")?;
            checked_bool(&bus["muted"], "Bus mute")?;
            optional_id(&bus["parent"])?;
            if bus["parent"].as_u64() == Some(key) {
                return Err("Audio bus cannot route to itself".into());
            }
            validate_fx(&bus["fx"])?;
        }
        "set_track_output_bus" => {
            actual_id(&obj["track"])?;
            optional_id(&obj["bus"])?;
        }
        "set_track_recording_input" => {
            actual_id(&obj["track"])?;
            if !obj["input"].is_null() {
                let input = shape(&obj["input"], &["mono", "stereo"], &[], "recording input")?;
                if input.len() != 1 {
                    return Err("Select one mono or stereo channel route".into());
                }
                if let Some(mono) = input.get("mono") {
                    uint(
                        &shape(mono, &["channel"], &["channel"], "mono input")?["channel"],
                        1,
                        16,
                        "Mono channel",
                    )?;
                } else if let Some(stereo) = input.get("stereo") {
                    uint(
                        &shape(stereo, &["first"], &["first"], "stereo input")?["first"],
                        1,
                        15,
                        "Stereo first channel",
                    )?;
                }
            }
        }
        "set_audio_link_group" => {
            checked_bool(&obj["linked"], "Link group state")?;
            let tracks = array(
                &obj["tracks"],
                if obj["linked"].as_bool() == Some(true) {
                    2
                } else {
                    1
                },
                64,
                "audio tracks",
            )?;
            let mut ids = BTreeSet::new();
            for track in tracks {
                if !ids.insert(actual_id(track)?) {
                    return Err("Duplicate link group track".into());
                }
            }
        }
        "set_track_fx" => {
            actual_id(&obj["track"])?;
            validate_fx(&obj["fx"])?;
        }
        "set_voice_dip" => {
            actual_id(&obj["clip"])?;
            if !obj["voice_dip"].is_null() {
                let keys = ["dips", "reduce_db", "attack", "release"];
                let dip = shape(&obj["voice_dip"], &keys, &keys, "voice dip")?;
                float(&dip["reduce_db"], -60., 0., "Voice dip gain")?;
                uint(&dip["attack"], 0, 1 << 20, "Voice dip attack")?;
                uint(&dip["release"], 0, 1 << 20, "Voice dip release")?;
                let mut end = 0;
                for pair in array(
                    &dip["dips"],
                    1,
                    picasso_core::voice_dip::MAX_DIPS,
                    "voice dip intervals",
                )? {
                    let pair = array(pair, 2, 2, "voice dip frame pair")?;
                    let first = uint(&pair[0], 0, MAX_FRAME - 1, "Voice dip start")?;
                    let to = uint(&pair[1], 1, MAX_FRAME, "Voice dip end")?;
                    if first < end || to <= first {
                        return Err(
                            "Voice dip intervals must be ordered, positive and non-overlapping"
                                .into(),
                        );
                    }
                    end = to;
                }
            }
        }
        "set_track_mix" => {
            actual_id(&obj["track"])?;
            float(&obj["gain_db"], -60., 24., "Track gain")?;
            float(&obj["pan"], -1., 1., "Track pan")?;
        }
        _ => {}
    }
    Ok(())
}

/// Project-only metadata: no files, hardware or decoded audio.
pub(super) fn buses(project: &Project) -> Value {
    // All named stereo submix buses are bounded by the core to sixteen. Return summaries
    // rather than duplicating potentially large automation arrays across all buses.
    let items:Vec<_>=project.audio_buses.iter().map(|b|json!({
        "id":b.id,"name":b.name,"gain_db":b.gain_db,"pan":b.pan,"muted":b.muted,
        "parent":b.parent,"insert_count":b.fx.chain.len(),"automation_lanes":b.fx.automation.len(),
        "ring_out":b.fx.ring_out,
    })).collect();
    json!({"routing":"logical stereo submixes, null parent means Main","items":items})
}
fn bounded_metadata(value: Value) -> Result<Value> {
    // Do not truncate settings that may be replaced by an MCP edit. The client must be told
    // explicitly if a pathological fully-keyed record cannot fit into one safe response.
    if value.to_string().len() > 480 * 1024 {
        Err("Audio mixer settings exceed the safe single-record limit; inspect or edit this heavily automated record in Picasso Suite".into())
    } else {
        Ok(value)
    }
}
pub(super) fn inspect_bus(project: &Project, id: u64) -> Result<Value> {
    let bus = project.audio_bus(id).ok_or("Audio bus not found")?;
    bounded_metadata(json!({
        "id":bus.id,"name":bus.name,"gain_db":bus.gain_db,"pan":bus.pan,"muted":bus.muted,
        "parent":bus.parent,"fx":bus.fx,
    }))
}
pub(super) fn inspect_track(project: &Project, track: u64) -> Result<Value> {
    let t = project
        .track(picasso_core::TrackId(track))
        .ok_or("Track not on the active timeline")?;
    bounded_metadata(
        json!({"id":t.id,"name":t.name,"kind":t.kind,"gain_db":t.gain_db,"pan":t.pan,"muted":t.muted,"solo":t.solo,"locked":t.locked,"recording_input":t.audio_input,"output_bus":t.audio_output,"audio_link":t.audio_link,"fx":t.fx,"sample_rate":48000,"recording_input_note":"Configuration only; physical device availability is not checked."}),
    )
}
pub(super) fn effect_catalog() -> Value {
    let effects:Vec<_>=AudioEffectKind::ALL.iter().copied().map(|kind|json!({
        "kind":kind,"label":kind.label(),"default_params":picasso_core::AudioEffect::new(kind).params,
        "knobs":kind.params().iter().enumerate().map(|(index,p)|json!({
            "index":index,"label":p.label,"unit":p.unit,"min":p.min,"max":p.max,"default":p.default,
        })).collect::<Vec<_>>(),
    })).collect();
    json!({"native_effects":effects,"max_inserts":MAX_CHAIN,"parameter_slots":MAX_PARAMS,"automation_sample_rate":48000})
}

// Read-only audio analysis has no general-purpose media decoder. Only strict, bounded
// PCM WAV data from the caller's workspace resolver enter the actual native mixer.
const PCM_BUDGET: usize = 64 * 1024 * 1024;

fn parse_pcm_layout(data: &[u8]) -> Result<(u16, usize, &[u8])> {
    if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("Analysis requires ordinary little-endian RIFF WAV".into());
    }
    let le16 = |b: &[u8]| -> Result<u16> {
        Ok(u16::from_le_bytes(
            b.try_into().map_err(|_| "Invalid WAV 16-bit field")?,
        ))
    };
    let le32 = |b: &[u8]| -> Result<u32> {
        Ok(u32::from_le_bytes(
            b.try_into().map_err(|_| "Invalid WAV 32-bit field")?,
        ))
    };
    if le32(&data[4..8])? as usize != data.len() - 8 {
        return Err("Invalid RIFF length".into());
    }
    let mut at = 12usize;
    let mut format = None;
    let mut samples = None;
    let mut chunks = 0;
    while at < data.len() {
        chunks += 1;
        if chunks > 64 || data.len() - at < 8 {
            return Err("Invalid or excessive WAV chunks".into());
        }
        let kind = &data[at..at + 4];
        let len = le32(&data[at + 4..at + 8])? as usize;
        let start = at + 8;
        let end = start
            .checked_add(len)
            .filter(|e| *e <= data.len())
            .ok_or("Truncated WAV chunk")?;
        let body = &data[start..end];
        match kind {
            b"fmt " => {
                if format.is_some()
                    || !matches!(len, 16 | 18)
                    || (len == 18 && le16(&body[16..18])? != 0)
                {
                    return Err("Unsupported WAV format chunk".into());
                }
                let bits = le16(&body[14..16])?;
                let align = (bits / 8) * 2;
                if le16(&body[..2])? != 1
                    || le16(&body[2..4])? != 2
                    || le32(&body[4..8])? != 48000
                    || !matches!(bits, 16 | 24)
                    || le16(&body[12..14])? != align
                    || le32(&body[8..12])? != 48000 * u32::from(align)
                {
                    return Err(
                        "Only uncompressed stereo PCM16/24 WAV at 48 kHz is accepted".into(),
                    );
                }
                format = Some((bits, usize::from(align)));
            }
            b"data" if samples.is_some() => {
                return Err("Multiple WAV data chunks are not accepted".into());
            }
            b"data" => samples = Some(body),
            _ => {}
        }
        at = end
            .checked_add(len % 2)
            .filter(|n| *n <= data.len())
            .ok_or("Invalid WAV padding")?;
    }
    let (bits, align) = format.ok_or("Missing WAV format chunk")?;
    let samples = samples.ok_or("Missing WAV data chunk")?;
    if samples.is_empty() || !samples.len().is_multiple_of(align) {
        return Err("Empty or misaligned PCM data".into());
    }
    Ok((bits, align, samples))
}
fn parse_pcm_wave(data: &[u8], decoded_limit: usize) -> Result<Vec<f32>> {
    let (bits, _, samples) = parse_pcm_layout(data)?;
    let count = samples.len() / (usize::from(bits) / 8);
    if count.checked_mul(4).is_none_or(|n| n > decoded_limit) {
        return Err("Audio analysis decoded PCM budget exceeded".into());
    }
    let mut out = Vec::with_capacity(count);
    if bits == 16 {
        for b in samples.chunks_exact(2) {
            out.push(f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0);
        }
    } else {
        for b in samples.chunks_exact(3) {
            out.push(i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2147483648.0);
        }
    }
    Ok(out)
}

fn read_pcm_file(file: std::fs::File, remaining: usize) -> Result<Vec<u8>> {
    use std::io::Read;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > remaining as u64 {
        return Err(
            "Source is not a regular bounded WAV file or exceeds cumulative PCM budget".into(),
        );
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(remaining as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > remaining || data.len() as u64 != meta.len() {
        return Err("WAV changed or exceeded its read budget".into());
    }
    Ok(data)
}
/// Read a workspace-approved complete PCM WAV, validate its container and exact sample count.
pub(super) fn probe_pcm_wav(file: std::fs::File) -> Result<(u64, u32)> {
    let data = read_pcm_file(file, PCM_BUDGET)?;
    let (bits, align, samples) = parse_pcm_layout(&data)?;
    Ok(((samples.len() / align) as u64, u32::from(bits)))
}

struct PcmSources(std::collections::BTreeMap<picasso_core::MediaId, Vec<f32>>);
impl picasso_audio::SampleSource for PcmSources {
    fn add_samples(
        &self,
        media: picasso_core::MediaId,
        _path: &str,
        source_sample: u64,
        gain: f32,
        out: &mut [f32],
    ) -> bool {
        let Some(pcm) = self.0.get(&media) else {
            return false;
        };
        let Some(offset) = usize::try_from(source_sample)
            .ok()
            .and_then(|n| n.checked_mul(2))
        else {
            return false;
        };
        // Reading beyond the end of a verified file gives digital silence, just like
        // the app's offline decoder (e.g. interpolation's final sample lookahead).
        if let Some(tail) = pcm.get(offset..) {
            for (dst, src) in out.iter_mut().zip(tail) {
                *dst += src * gain;
            }
        }
        true
    }
}

struct ScopedMix {
    first: u64,
    last: u64,
    sources: usize,
}

/// Shared bounded native mixer traversal. PCM comes only from the caller's validated
/// workspace paths; each selected block is delivered exactly once to either consumer.
fn visit_scoped_mix(
    project: &Project,
    start: u64,
    end: u64,
    resolve: &mut dyn FnMut(&str) -> Result<std::fs::File>,
    visit: &mut dyn FnMut(&[f32]),
    converted: bool,
) -> Result<ScopedMix> {
    use picasso_audio::{frames_to_samples, Mixer, LOUDNESS_BLOCK, SAMPLE_RATE};
    use std::time::{Duration, Instant};
    if start >= end || end > project.duration() {
        return Err("Choose a nonempty frame interval within the active timeline".into());
    }
    let first = frames_to_samples(project, start);
    let last = frames_to_samples(project, end);
    let rate = u64::from(SAMPLE_RATE);
    if first > 60 * rate || last <= first || last - first > 15 * rate {
        return Err("Process up to 15 seconds per call, starting within the first 60 seconds of the timeline".into());
    }
    // Bound the project before any expensive media load or mixer processing.
    if project.tracks.len() > 64 {
        return Err("Audio mix supports at most 64 active timeline tracks".into());
    }
    let plan = picasso_audio::plan(project);
    let stages = plan
        .tracks
        .iter()
        .chain(plan.buses.iter().map(|b| &b.fx))
        .filter(|fx| !fx.is_plain())
        .count();
    if plan.clips.len() > 128
        || plan.buses.len() > 32
        || stages > 32
        || plan
            .clips
            .iter()
            .any(|clip| !clip.speed.is_finite() || clip.speed > picasso_core::MAX_SPEED)
    {
        return Err("Timeline exceeds the bounded native mixer complexity".into());
    }
    let now = Instant::now();
    let mut sources = PcmSources(Default::default());
    let mut encoded = 0usize;
    let mut decoded = 0usize;
    for clip in plan.clips.iter().filter(|c| c.start < last && c.len > 0) {
        if sources.0.contains_key(&clip.media) {
            continue;
        }
        if sources.0.len() >= 16 {
            return Err("Audio mix supports at most 16 needed PCM sources".into());
        }
        if !converted && std::path::Path::new(&clip.path)
            .extension()
            .and_then(|e| e.to_str())
            .is_none_or(|e| !e.eq_ignore_ascii_case("wav"))
        {
            return Err("A sounding source is not a supported 48 kHz PCM WAV; no unsupported source was silently ignored".into());
        }
        // The resolver returns an already opened descriptor, not a path that
        // could be swapped between scope validation and the PCM read.
        let file = resolve(&clip.path)?;
        let data = read_pcm_file(file, PCM_BUDGET - encoded)?;
        encoded += data.len();
        let pcm = parse_pcm_wave(&data, PCM_BUDGET - decoded)?;
        decoded += pcm.len() * 4;
        sources.0.insert(clip.media, pcm);
    }
    let mut mixer = Mixer::new();
    let mut scratch = vec![0.0f32; LOUDNESS_BLOCK * 2];
    let mut at = 0u64;
    // Process from timeline origin to preserve all real insert/routing/automation history.
    // Forward only the requested interval, with the original 48 kHz sample boundaries.
    while at < last {
        if now.elapsed() > Duration::from_secs(20) {
            return Err("Audio mix exceeded its 20-second processing budget".into());
        }
        let count = (last - at).min(LOUDNESS_BLOCK as u64) as usize;
        let block = &mut scratch[..count * 2];
        if !mixer.mix(&plan, &sources, at, block) {
            return Err("A required PCM source could not be read completely".into());
        }
        if block.iter().any(|s| !s.is_finite()) {
            return Err("Native mixer produced a non-finite sample".into());
        }
        let selected = &block[first.saturating_sub(at).min(count as u64) as usize * 2..];
        if !selected.is_empty() {
            visit(selected);
        }
        at += count as u64;
    }
    Ok(ScopedMix {
        first,
        last,
        sources: sources.0.len(),
    })
}

/// Exact native playback-time mixer analysis of a deliberately limited source format.
/// The resolver must enforce the same workspace path checks as other MCP media tools.
pub(super) fn analyze_mix(
    project: &Project,
    start: u64,
    end: u64,
    resolve: &mut dyn FnMut(&str) -> Result<std::fs::File>,
) -> Result<Value> {
    use picasso_audio::{KWeighting, Loudness, TruePeak, SAMPLE_RATE};
    let mut meter = Loudness::new();
    let mut weighting = KWeighting::new();
    let mut true_peak = TruePeak::default();
    let mut peak = [0.0f64; 2];
    let mut energy = [0.0f64; 2];
    let mut clipped = [0u64; 2];
    let summary = visit_scoped_mix(project, start, end, resolve, &mut |samples| {
        for frame in samples.chunks_exact(2) {
            for (c, &s) in frame.iter().enumerate() {
                let f = f64::from(s);
                peak[c] = peak[c].max(f.abs());
                energy[c] += f * f;
                clipped[c] += u64::from(f.abs() >= 1.0);
            }
            if let Some(power) = weighting.push(frame[0], frame[1]) {
                meter.push_block(power);
            }
            true_peak.push(frame[0], frame[1]);
        }
    }, false)?;
    meter.push_peak(true_peak.peak);
    let measured = summary.last - summary.first;
    let rate = u64::from(SAMPLE_RATE);
    let db = |v: f64| {
        if v > 0.0 {
            Some(20.0 * v.log10())
        } else {
            None
        }
    };
    let rms = energy.map(|sum| (sum / measured as f64).sqrt());
    Ok(json!({
        "start_frame":start,"end_frame":end,"sample_rate":SAMPLE_RATE,"stereo_frames":measured,
        "duration_seconds":measured as f64/rate as f64,"pre_roll_seconds":summary.first as f64/rate as f64,
        "source_count":summary.sources,"sample_peak_linear":peak,"sample_peak_dbfs":peak.map(db),
        "rms_dbfs":rms.map(db),"clipped_samples_by_channel":clipped,
        "integrated_lufs":meter.integrated(),"estimated_true_peak_dbtp":meter.true_peak_db(),
        "method":"Native timeline mixer, real stereo 48 kHz PCM16/24 WAV only; state processed from timeline origin. Full-scale counts are pre-export sample clipping; true peak is a cubic interpolation estimate; LUFS can be null for silence or ranges shorter than 400 ms."
    }))
}

/// Render the actual native stereo timeline mix as a bounded PCM24 WAV. The caller
/// handles the final no-clobber workspace write; nothing is written here.
pub(super) fn render_mix_wav(
    project: &Project,
    start: u64,
    end: u64,
    resolve: &mut dyn FnMut(&str) -> Result<std::fs::File>,
) -> Result<Vec<u8>> {
    render_mix_wav_inner(project,start,end,resolve,false)
}
/// Explicit conversion path, called only after isolated delivery validates the original
/// source timestamps, decodes and writes a private canonical PCM WAV snapshot.
pub(super) fn render_mix_wav_converted(project:&Project,start:u64,end:u64,resolve:&mut dyn FnMut(&str)->Result<std::fs::File>)->Result<Vec<u8>> {
    render_mix_wav_inner(project,start,end,resolve,true)
}
fn render_mix_wav_inner(project:&Project,start:u64,end:u64,resolve:&mut dyn FnMut(&str)->Result<std::fs::File>,converted:bool)->Result<Vec<u8>> {
    use picasso_audio::{encode_wav, wav_header, WavFormat, SAMPLE_RATE};
    let format = WavFormat::Pcm24;
    let mut bytes = vec![0u8; 44];
    let summary = visit_scoped_mix(project, start, end, resolve, &mut |samples| {
        encode_wav(format, samples, &mut bytes);
    },converted)?;
    let frames = summary.last - summary.first;
    let header =
        wav_header(format, SAMPLE_RATE, frames).ok_or("WAV header exceeded its format limits")?;
    if bytes.len() != header.len() + frames as usize * 6 {
        return Err("Native mixer returned an unexpected WAV sample count".into());
    }
    bytes[..header.len()].copy_from_slice(&header);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::{Command, MediaSource, Outcome, TrackKind};
    fn command(value: Value) -> Result<Command> {
        let kind = value["command"].as_str().ok_or("command")?;
        validate(kind, value.as_object().ok_or("edit object")?)?;
        serde_json::from_value(value).map_err(|e| e.to_string())
    }
    fn limiter() -> Value {
        let mut fx = picasso_core::AudioEffect::new(AudioEffectKind::Limiter);
        fx.params[0] = 6.0;
        fx.params[1] = -6.0;
        json!(fx)
    }
    fn test_wave(seconds: usize) -> Vec<u8> {
        let frames = 48000 * seconds;
        let size = (frames * 4) as u32;
        let mut bytes = Vec::with_capacity(size as usize + 44);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(size + 36).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&48000u32.to_le_bytes());
        bytes.extend_from_slice(&192000u32.to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&size.to_le_bytes());
        for i in 0..frames {
            let value = (0.8 * 32767.0 * (i as f64 * std::f64::consts::TAU * 440.0 / 48000.0).sin())
                .round() as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }
    #[test]
    fn wav_parser_rejects_malformed_non_pcm_and_excessive_sources() {
        let mut wave = test_wave(1);
        assert_eq!(parse_pcm_wave(&wave, PCM_BUDGET).unwrap().len(), 96000);
        assert!(parse_pcm_wave(&wave[..wave.len() - 1], PCM_BUDGET).is_err());
        assert!(parse_pcm_wave(&wave, 1000).is_err());
        wave[24..28].copy_from_slice(&44100u32.to_le_bytes());
        assert!(parse_pcm_wave(&wave, PCM_BUDGET).is_err());
        assert!(parse_pcm_wave(b"not audio", PCM_BUDGET).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn opened_pcm_descriptor_cannot_follow_replaced_path() {
        let dir = std::env::temp_dir().join(format!("picasso-mcp-pcm-pin-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("original.wav");
        let replacement = dir.join("other.wav");
        let intended = test_wave(1);
        std::fs::write(&path, &intended).unwrap();
        std::fs::write(&replacement, test_wave(2)).unwrap();
        let approved = std::fs::File::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&replacement, &path).unwrap();
        let actual = read_pcm_file(approved, PCM_BUDGET).unwrap();
        assert_eq!(actual, intended);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn bounded_actual_native_mix_metrics_match_exported_pcm() {
        use picasso_export::{render, Options, Preset, Settings};
        let dir =
            std::env::temp_dir().join(format!("picasso-mcp-audio-mix-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let input = dir.join("tone.wav");
        let output = dir.join("render.wav");
        std::fs::write(&input, test_wave(2)).unwrap();
        assert_eq!(probe_pcm_wav(std::fs::File::open(&input).unwrap()).unwrap(), (96000, 16));
        let mut p = Project::start("MCP native mixing");
        let frame = p.fps.nominal();
        let a = p
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .id;
        let Outcome::Media(src) = Command::AddMedia {
            name: "Tone".into(),
            source: MediaSource::Audio {
                path: input.to_string_lossy().into_owned(),
            },
            length: Some(frame * 2),
            default_duration: frame * 2,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!("media")
        };
        Command::AddClip {
            track: a,
            media: src,
            start: 0,
            duration: Some(frame * 2),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap();
        command(json!({"command":"add_audio_bus","name":"Real limiter"}))
            .unwrap()
            .apply(&mut p)
            .unwrap();
        let id = p.audio_buses[0].id;
        command(json!({"command":"set_audio_bus","bus":{"id":id,"name":"Real limiter","gain_db":0,"pan":0,"muted":false,"parent":null,"fx":{"chain":[limiter()],"automation":[{"effect":0,"knob":1,"kind":"limiter","keys":[{"sample":0,"value":-6},{"sample":96000,"value":-3}]}]}}})).unwrap().apply(&mut p).unwrap();
        command(json!({"command":"set_track_output_bus","track":a,"bus":id}))
            .unwrap()
            .apply(&mut p)
            .unwrap();
        let before = p.to_json().unwrap();
        let mut calls = 0;
        let result = analyze_mix(&p, frame, frame * 2, &mut |path| {
            assert_eq!(path, input.to_str().unwrap());
            calls += 1;
            std::fs::File::open(&input).map_err(|e|e.to_string())
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(result["stereo_frames"], 48000);
        assert_eq!(result["pre_roll_seconds"], 1.0);
        assert_eq!(result["clipped_samples_by_channel"], json!([0, 0]));
        assert!(result["integrated_lufs"].is_number());
        assert!(result["estimated_true_peak_dbtp"].is_number());
        assert_eq!(p.to_json().unwrap(), before);
        render(
            &p,
            &picasso_render::MediaCache::new(),
            &Settings {
                preset: Preset::Wav,
                path: output.clone(),
                start: 0,
                end: frame * 2,
                options: Options::default(),
            },
            &mut |_, _| true,
        )
        .unwrap();
        assert_eq!(probe_pcm_wav(std::fs::File::open(&output).unwrap()).unwrap(), (96000, 24));
        let mix = parse_pcm_wave(&std::fs::read(&output).unwrap(), PCM_BUDGET).unwrap();
        let measured = &mix[96000..192000];
        let peak = measured
            .iter()
            .map(|x| f64::from(x.abs()))
            .fold(0.0f64, f64::max);
        let rms = (measured.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>()
            / measured.len() as f64)
            .sqrt();
        let reported = result["sample_peak_linear"][0].as_f64().unwrap();
        assert!(
            (reported - peak).abs() < 2e-6,
            "reported {reported}, exported {peak}"
        );
        assert!((result["rms_dbfs"][0].as_f64().unwrap() - 20.0 * rms.log10()).abs() < 2e-5);
        assert!(
            peak > 0.5 && peak < 0.72,
            "routed automated limiter is active"
        );
        assert!(analyze_mix(&p, 0, frame * 3, &mut |_| panic!(
            "invalid range resolved a file"
        ))
        .is_err());
        assert!(analyze_mix(&p, 0, frame, &mut |_| Err("outside workspace".into())).is_err());
        // A non-block-aligned selected interval must be sample-exact, with the same
        // routing, limiter automation and preceding playback state as native export.
        let selected_start = frame + 1;
        let selected_end = frame * 2 - 1;
        let first = picasso_audio::frames_to_samples(&p, selected_start) as usize;
        let last = picasso_audio::frames_to_samples(&p, selected_end) as usize;
        let mut render_calls = 0;
        let encoded = render_mix_wav(&p, selected_start, selected_end, &mut |path| {
            assert_eq!(path, input.to_str().unwrap());
            render_calls += 1;
            std::fs::File::open(&input).map_err(|e|e.to_string())
        })
        .unwrap();
        assert_eq!(render_calls, 1);
        let (bits, align, wav_pcm) = parse_pcm_layout(&encoded).unwrap();
        assert_eq!((bits, align), (24, 6));
        assert_eq!(wav_pcm.len(), (last - first) * 6);
        let native_full = std::fs::read(&output).unwrap();
        let (_, _, full_pcm) = parse_pcm_layout(&native_full).unwrap();
        assert_eq!(wav_pcm, &full_pcm[first * 6..last * 6]);
        let trimmed = dir.join("trimmed.wav");
        render(
            &p,
            &picasso_render::MediaCache::new(),
            &Settings {
                preset: Preset::Wav,
                path: trimmed.clone(),
                start: selected_start,
                end: selected_end,
                options: Options::default(),
            },
            &mut |_, _| true,
        )
        .unwrap();
        let native_trim = std::fs::read(&trimmed).unwrap();
        // Compare decoded samples as well as encoded PCM, without relying on headers.
        assert_eq!(
            parse_pcm_wave(&encoded, PCM_BUDGET).unwrap(),
            parse_pcm_wave(&native_trim, PCM_BUDGET).unwrap()
        );
        assert_eq!(parse_pcm_layout(&native_trim).unwrap().2, wav_pcm);
        assert!(render_mix_wav(&p, 0, frame, &mut |_| Err("outside workspace".into())).is_err());
        assert!(render_mix_wav(&p, 0, frame * 3, &mut |_| panic!(
            "invalid range resolved a file"
        ))
        .is_err());
        assert_eq!(p.to_json().unwrap(), before);
        std::fs::remove_file(trimmed).unwrap();
        std::fs::remove_file(input).unwrap();
        std::fs::remove_file(output).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn audio_edit_validates_native_bounds_nested_shapes_and_no_external_execution() {
        let catalog = effect_catalog();
        assert_eq!(catalog["native_effects"].as_array().unwrap().len(), 29);
        for kind in AudioEffectKind::ALL {
            let fx = json!({"command":"set_track_fx","track":1,"fx":{"chain":[picasso_core::AudioEffect::new(kind)]}});
            assert!(command(fx).is_ok(), "{kind:?}");
        }
        let good = json!({"command":"set_track_fx","track":1,"fx":{"chain":[limiter()],"automation":[{"effect":0,"knob":1,"kind":"limiter","keys":[{"sample":0,"value":-6.0},{"sample":48000,"value":-3.0}]}]}});
        assert!(command(good.clone()).is_ok());
        let mut bad = good.clone();
        bad["fx"]["chain"][0]["params"][0] = json!(1000);
        assert!(command(bad).is_err());
        let mut bad = good.clone();
        bad["fx"]["chain"][0]["plugin_path"] = json!("/tmp/private.so");
        assert!(command(bad).is_err());
        let mut bad = good.clone();
        bad["fx"]["automation"][0]["keys"][1]["sample"] = json!(0);
        assert!(command(bad).is_err());
        let mut bad = good.clone();
        bad["fx"]["automation"][0]["kind"] = json!("echo");
        assert!(command(bad).is_err());
        let mut bad = good;
        bad["fx"]["eq"] = json!({"low_freq":2});
        assert!(command(bad).is_err());
        assert!(command(
            json!({"command":"set_track_recording_input","track":1,"input":{"stereo":{"first":16}}})
        )
        .is_err());
        assert!(
            command(json!({"command":"set_audio_link_group","tracks":[1,1],"linked":true}))
                .is_err()
        );
        assert!(command(json!({"command":"set_voice_dip","clip":1,"voice_dip":{"dips":[[10,20],[15,30]],"reduce_db":-12,"attack":1,"release":1}})).is_err());
        assert!(command(json!({"command":"set_clip_audio","clip":1,"audio":{"gain_db":-6,"fade_in":4,"fade_out":4,"fade_curve":"Silk","compound_pitch_lock":true}})).is_ok());
    }
    #[test]
    fn native_audio_commands_route_group_edit_save_and_undo() {
        let mut p = Project::start("MCP audio");
        let a = p
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .id;
        let Outcome::Track(b) = Command::AddTrack {
            kind: TrackKind::Audio,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!("track")
        };
        let frames = p.fps.nominal();
        let Outcome::Media(src) = Command::AddMedia {
            name: "Test sound".into(),
            source: MediaSource::Audio {
                path: "test.wav".into(),
            },
            length: Some(frames * 2),
            default_duration: frames,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!("media")
        };
        let Outcome::Clip(clip) = Command::AddClip {
            track: a,
            media: src,
            start: 0,
            duration: Some(frames),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap() else {
            panic!("clip")
        };
        command(json!({"command":"add_audio_bus","name":"Dialogue"}))
            .unwrap()
            .apply(&mut p)
            .unwrap();
        let id = p.audio_buses[0].id;
        let before = p.to_json().unwrap();
        let mut session = picasso_core::Session::new(p);
        let edits=[
            json!({"command":"set_audio_bus","bus":{"id":id,"name":"Dialogue","gain_db":-6,"pan":0,"muted":false,"parent":null,"fx":{"chain":[limiter()]}}}),
            json!({"command":"set_track_output_bus","track":a,"bus":id}),
            json!({"command":"set_track_recording_input","track":a,"input":{"mono":{"channel":2}}}),
            json!({"command":"set_audio_link_group","tracks":[a,b],"linked":true}),
            json!({"command":"set_clip_audio","clip":clip,"audio":{"gain_db":-6,"fade_in":4,"fade_out":4,"fade_curve":"Silk","compound_pitch_lock":true}}),
            json!({"command":"set_voice_dip","clip":clip,"voice_dip":{"dips":[[10,20]],"reduce_db":-12,"attack":1,"release":1}}),
            json!({"command":"set_track_fx","track":a,"fx":{"chain":[limiter()],"automation":[{"effect":0,"knob":1,"kind":"limiter","keys":[{"sample":0,"value":-6},{"sample":48000,"value":-3}]}]}}),
        ].into_iter().map(command).collect::<Result<Vec<_>>>().unwrap();
        session.dispatch_all(edits).unwrap();
        let p = session.project();
        let track = inspect_track(p, a.0).unwrap();
        assert_eq!(track["output_bus"], id);
        assert_eq!(track["recording_input"], json!({"mono":{"channel":2}}));
        assert_eq!(track["fx"]["automation"].as_array().unwrap().len(), 1);
        assert_eq!(
            p.track(a).unwrap().audio_link,
            p.track(b).unwrap().audio_link
        );
        assert_eq!(
            p.clip(clip).unwrap().1.audio.fade_curve,
            picasso_core::FadeCurve::Silk
        );
        assert!(p.clip(clip).unwrap().1.voice_dip.is_some());
        assert_eq!(buses(p)["items"].as_array().unwrap().len(), 1);
        assert_eq!(
            inspect_bus(p, id).unwrap()["fx"]["chain"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(!buses(p)["items"][0].as_object().unwrap().contains_key("fx"));
        assert!(bounded_metadata(json!({"oversized":"x".repeat(480*1024)})).is_err());
        let reopened = Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(reopened.audio_buses, p.audio_buses);
        let cycle = command(
            json!({"command":"set_audio_bus","bus":{"id":id,"name":"Dialogue","gain_db":-6,"pan":0,"muted":false,"parent":id,"fx":{}}}),
        );
        assert!(cycle.is_err());
        assert!(session.undo());
        assert_eq!(session.project().to_json().unwrap(), before);
        assert!(session.redo());
        assert_eq!(session.project().track(a).unwrap().audio_output, Some(id));
    }
}
