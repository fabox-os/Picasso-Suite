//! Bounded, native editor automation. No external files, plugin loading or code execution.
use super::{object, page, short, tool, EditSpec, Result};
use picasso_core::{MediaId, MediaSource, Project};
use serde_json::{json, Map, Value};

fn id() -> Value {
    json!({"type":"integer","minimum":1})
}
fn frame() -> Value {
    json!({"type":"integer","minimum":0,"maximum":picasso_core::project::MAX_FRAMES})
}
fn duration() -> Value {
    json!({"type":"integer","minimum":1,"maximum":picasso_core::project::MAX_FRAMES})
}
fn name() -> Value {
    json!({"type":"string","minLength":1,"maxLength":120})
}
fn angle() -> Value {
    json!({"type":"integer","minimum":0,"maximum":picasso_core::MAX_ANGLES-1})
}
fn offset() -> Value {
    json!({"type":"integer","minimum":-picasso_core::multicam::MAX_ANGLE_OFFSET,"maximum":picasso_core::multicam::MAX_ANGLE_OFFSET})
}
fn id_list(min: usize, max: usize) -> Value {
    json!({"type":"array","minItems":min,"maxItems":max,"uniqueItems":true,"items":id()})
}
fn pair_list(second: Value, min: usize, max: usize) -> Value {
    json!({"type":"array","minItems":min,"maxItems":max,"items":{"type":"array","minItems":2,"maxItems":2,"prefixItems":[id(),second],"items":false}})
}
pub(super) fn specs() -> Vec<EditSpec> {
    let mut out = vec![
        (
            "create_multicam",
            vec![
                ("name", name()),
                ("angles", pair_list(offset(), 2, picasso_core::MAX_ANGLES)),
            ],
            vec!["name", "angles"],
        ),
        ("delete_multicam", vec![("id", id())], vec!["id"]),
        (
            "set_angle_offset",
            vec![("multicam", id()), ("angle", angle()), ("offset", offset())],
            vec!["multicam", "angle", "offset"],
        ),
        (
            "place_multicam",
            vec![("multicam", id()), ("track", id()), ("start", frame())],
            vec!["multicam", "track", "start"],
        ),
        (
            "create_compound",
            vec![("name", name()), ("clips", id_list(1, 64))],
            vec!["name", "clips"],
        ),
        ("decompose_compound", vec![("clip", id())], vec!["clip"]),
        (
            "create_effects_clip",
            vec![("name", name()), ("start", frame())],
            vec!["name", "start"],
        ),
        ("delete_timeline", vec![("id", frame())], vec!["id"]),
        ("remove_track", vec![("track", id())], vec!["track"]),
        ("remove_media", vec![("media", id())], vec!["media"]),
        (
            "insert_gap",
            vec![("track", id()), ("at", frame()), ("frames", duration())],
            vec!["track", "at", "frames"],
        ),
        (
            "align_clips",
            vec![("clips", id_list(2, 64))],
            vec!["clips"],
        ),
        (
            "place_clips",
            vec![("starts", pair_list(frame(), 1, 64))],
            vec!["starts"],
        ),
        (
            "set_media_timecode",
            vec![
                ("media", id()),
                (
                    "timecode",
                    json!({"type":["string","null"],"maxLength":20,"description":"Source start timecode in project FPS, HH:MM:SS:FF or drop-frame HH:MM:SS;FF; null clears"}),
                ),
            ],
            vec!["media", "timecode"],
        ),
        (
            "set_clip_color",
            vec![
                ("clip", id()),
                (
                    "color",
                    json!({"type":["integer","null"],"minimum":0,"maximum":picasso_core::project::CLIP_COLORS.len()-1}),
                ),
            ],
            vec!["clip", "color"],
        ),
        ("clear_markers", vec![], vec![]),
        ("add_bin", vec![("name", name())], vec!["name"]),
        (
            "rename_bin",
            vec![("id", id()), ("name", name())],
            vec!["id", "name"],
        ),
        ("delete_bin", vec![("id", id())], vec!["id"]),
        (
            "set_media_bin",
            vec![
                ("media", id()),
                ("bin", json!({"type":["integer","null"],"minimum":1})),
            ],
            vec!["media", "bin"],
        ),
        (
            "add_smart_bin",
            vec![
                ("name", name()),
                ("contains", json!({"type":"string","maxLength":120})),
                (
                    "kind",
                    json!({"enum":[null,"Video","Audio","Still","Title","Compound Clip","Effects Clip","Generator"]}),
                ),
            ],
            vec!["name", "contains"],
        ),
        ("delete_smart_bin", vec![("id", id())], vec!["id"]),
    ];
    for kind in ["switch_angle", "switch_angle_with_sound"] {
        out.push((
            kind,
            vec![("multicam", id()), ("angle", angle()), ("at", frame())],
            vec!["multicam", "angle", "at"],
        ));
    }
    out
}
// Schema validation explicitly checks nested objects, tuple fields, integer bounds and array lengths.
// Serde's native command decoder then checks command types again before transactional application.
fn conforms(v: &Value, s: &Value) -> bool {
    if s == &Value::Bool(false) {
        return false;
    }
    if let Some(values) = s["enum"].as_array() {
        return values.contains(v);
    }
    let type_ok = |t: &str| match t {
        "integer" => v.as_i64().is_some() || v.as_u64().is_some(),
        "number" => v.is_number(),
        "string" => v.is_string(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        _ => false,
    };
    if let Some(t) = s["type"].as_str() {
        if !type_ok(t) {
            return false;
        }
    }
    if let Some(types) = s["type"].as_array() {
        if !types.iter().any(|t| t.as_str().is_some_and(type_ok)) {
            return false;
        }
    }
    if let Some(n) = v.as_f64() {
        if s["minimum"].as_f64().is_some_and(|min| n < min)
            || s["maximum"].as_f64().is_some_and(|max| n > max)
        {
            return false;
        }
    }
    if let Some(t) = v.as_str() {
        let n = t.chars().count() as u64;
        if s["minLength"].as_u64().is_some_and(|m| n < m)
            || s["maxLength"].as_u64().is_some_and(|m| n > m)
        {
            return false;
        }
    }
    if let Some(a) = v.as_array() {
        let n = a.len() as u64;
        if s["minItems"].as_u64().is_some_and(|m| n < m)
            || s["maxItems"].as_u64().is_some_and(|m| n > m)
        {
            return false;
        }
        if s["uniqueItems"].as_bool() == Some(true)
            && a.iter().enumerate().any(|(i, x)| a[..i].contains(x))
        {
            return false;
        }
        let prefix = s["prefixItems"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if a.iter()
            .enumerate()
            .any(|(i, x)| !conforms(x, prefix.get(i).unwrap_or(&s["items"])))
        {
            return false;
        }
    }
    if let Some(o) = v.as_object() {
        let props = s["properties"].as_object();
        if s["required"].as_array().is_some_and(|keys| {
            keys.iter()
                .any(|k| k.as_str().is_none_or(|k| !o.contains_key(k)))
        }) {
            return false;
        }
        for (k, v) in o {
            if let Some(rule) = props.and_then(|p| p.get(k)) {
                if !conforms(v, rule) {
                    return false;
                }
            } else if s["additionalProperties"].as_bool() == Some(false) {
                return false;
            }
        }
    }
    true
}
pub(super) fn validate(kind: &str, obj: &Map<String, Value>) -> Result<()> {
    let Some((_, fields, required)) = specs().into_iter().find(|(k, _, _)| *k == kind) else {
        return Ok(());
    };
    if required.iter().any(|k| !obj.contains_key(*k))
        || obj.iter().any(|(k, v)| {
            k != "command"
                && fields
                    .iter()
                    .find(|(f, _)| *f == k)
                    .is_none_or(|(_, s)| !conforms(v, s))
        })
    {
        return Err(format!("Invalid or out-of-range {kind} property"));
    }
    if matches!(kind, "create_multicam" | "place_clips") {
        let key = if kind == "create_multicam" {
            "angles"
        } else {
            "starts"
        };
        let a = obj[key].as_array().ok_or("Missing pairs")?;
        if a.iter()
            .enumerate()
            .any(|(i, p)| a[..i].iter().any(|q| q[0] == p[0]))
        {
            return Err("Do not repeat a source or clip ID".into());
        }
    }
    if kind == "set_media_timecode" {
        if let Some(t) = obj["timecode"].as_str() {
            if !t
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b':' | b';'))
                || !matches!(t.len(), 11..=14)
                || (picasso_core::Fps { num: 1000, den: 1 })
                    .parse_timecode(t)
                    .is_none()
            {
                return Err("Invalid timecode syntax".into());
            }
        }
    }
    Ok(())
}
pub(super) fn read_specs() -> Vec<Value> {
    let pages = || {
        vec![
            ("offset", json!({"type":"integer","minimum":0})),
            ("limit", json!({"type":"integer","minimum":1,"maximum":100})),
        ]
    };
    vec![
        tool(
            "inspect_timeline",
            "Inspect an active, stored or compound timeline, with paginated tracks and marks.",
            object(
                {
                    let mut x = pages();
                    x.push(("timeline", frame()));
                    x
                },
                vec!["timeline"],
            ),
            true,
        ),
        tool(
            "list_compounds",
            "List editable compound media with timeline IDs (no source paths).",
            object(pages(), vec![]),
            true,
        ),
        tool(
            "list_bins",
            "List media-pool bins and smart-bin filters.",
            object(pages(), vec![]),
            true,
        ),
        tool(
            "list_multicams",
            "List multicam angle IDs, source sync offsets and verified common range.",
            object(pages(), vec![]),
            true,
        ),
        tool(
            "resolve_timecode_sync",
            "Compute genuine native multicam offsets from stored source timecodes. Requires compatible video media with overlapping timecode range.",
            object(
                vec![("media", id_list(2, picasso_core::MAX_ANGLES))],
                vec!["media"],
            ),
            true,
        ),
        tool(
            "list_titles",
            "List title/caption media and editable text/style. Titles are timeline-native editable overlay media, not a separate subtitle track.",
            object(pages(), vec![]),
            true,
        ),
    ]
}
pub(super) fn read(name: &str, p: &Project, a: &Value) -> Option<Result<Value>> {
    let (skip, limit) = page(a);
    let response =
        |items: Vec<Value>, total: usize| json!({"offset":skip,"total":total,"items":items});
    Some(match name {
        "inspect_timeline" => {
            let Some(id) = a["timeline"].as_u64() else {
                return Some(Err("Missing timeline ID".into()));
            };
            let Some(tracks) = p.timeline_tracks(id) else {
                return Some(Err("Unknown timeline".into()));
            };
            let (title, active, compound, mark_in, mark_out, markers) = if id == p.timeline_id {
                (
                    p.timeline_name.as_str(),
                    true,
                    false,
                    p.mark_in,
                    p.mark_out,
                    p.markers.len(),
                )
            } else if let Some(t) = p.timelines.iter().find(|t| t.id == id) {
                (
                    t.name.as_str(),
                    false,
                    t.compound,
                    t.mark_in,
                    t.mark_out,
                    t.markers.len(),
                )
            } else {
                return Some(Err("Unknown timeline".into()));
            };
            let rows:Vec<_>=tracks.iter().skip(skip).take(limit).map(|t|json!({"id":t.id.0,"name":short(&t.name),"kind":t.kind,"clip_count":t.clips.len(),"locked":t.locked,"muted":t.muted})).collect();
            let duration = tracks
                .iter()
                .flat_map(|t| &t.clips)
                .map(|c| c.end())
                .max()
                .unwrap_or(0);
            Ok(
                json!({"timeline":id,"name":short(title),"active":active,"compound":compound,"duration_frames":duration,"mark_in":mark_in,"mark_out":mark_out,"marker_count":markers,"tracks":response(rows,tracks.len())}),
            )
        }
        "list_compounds" => {
            let iter=p.media.iter().filter_map(|m|if let MediaSource::Compound{timeline,..}=&m.source{Some(json!({"media":m.id.0,"name":short(&m.name),"timeline":timeline,"length":m.length,"tracks":p.timeline_tracks(*timeline).map(|t|t.len())}))}else{None});
            // Build only the requested page.
            let total = p
                .media
                .iter()
                .filter(|m| matches!(m.source, MediaSource::Compound { .. }))
                .count();
            Ok(response(iter.skip(skip).take(limit).collect(), total))
        }
        "list_bins" => {
            let bins=p.bins.iter().map(|b|json!({"id":b.id,"name":short(&b.name),"smart":false,"media_count":p.media.iter().filter(|m|m.bin==Some(b.id)).count()}));
            let smart=p.smart_bins.iter().map(|b|json!({"id":b.id,"name":short(&b.name),"smart":true,"contains":short(&b.contains),"kind":b.kind.as_deref().map(short)}));
            Ok(response(
                bins.chain(smart).skip(skip).take(limit).collect(),
                p.bins.len() + p.smart_bins.len(),
            ))
        }
        "list_multicams" => {
            let rows=p.multicams.iter().skip(skip).take(limit).map(|m|{
                let range=m.common_range(p).map(|(start,duration)|json!({"sync_start":start,"duration_frames":duration}));
                json!({"id":m.id,"name":short(&m.name),"common_range":range,"angles":m.angles.iter().enumerate().map(|(i,a)|json!({"index":i,"media":a.media.0,"offset":a.offset,"media_name":p.media(a.media).map(|m|short(&m.name)),"timecode":p.media(a.media).and_then(|m|m.timecode.as_deref()).map(short)})).collect::<Vec<_>>()})
            }).collect();
            Ok(response(rows, p.multicams.len()))
        }
        "resolve_timecode_sync" => {
            if !conforms(&a["media"], &id_list(2, picasso_core::MAX_ANGLES)) {
                return Some(Err("Choose 2–16 distinct video media IDs".into()));
            }
            let ids: Vec<_> = a["media"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .map(MediaId)
                .collect();
            if ids.iter().any(|&id| {
                !p.media(id)
                    .is_some_and(|m| matches!(m.source, MediaSource::Video { .. }))
            }) {
                return Some(Err("Every angle must be video media".into()));
            }
            match picasso_core::multicam::timecode_offsets(p, &ids) {
                Some(offsets) => Ok(
                    json!({"angles":ids.iter().zip(offsets).map(|(id,offset)|json!([id.0,offset])).collect::<Vec<_>>(),"units":"project frames","method":"stored source timecode"}),
                ),
                None => Err("Missing/invalid source timecodes or no common range".into()),
            }
        }
        "list_titles" => {
            let total = p
                .media
                .iter()
                .filter(|m| matches!(m.source, MediaSource::Title(_)))
                .count();
            let rows=p.media.iter().filter_map(|m|if let MediaSource::Title(t)=&m.source{Some((m,t))}else{None}).skip(skip).take(limit.min(20)).map(|(m,t)|json!({"media":m.id.0,"name":short(&m.name),"title":t,"duration":m.default_duration})).collect();
            Ok(response(rows, total))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::{Command, Outcome, Session};

    #[test]
    fn rejects_bad_arrays_offsets_extra_properties_and_paths() {
        for edit in [
            json!({"command":"create_multicam","name":"MC","angles":[[1,0],[1,2]]}),
            json!({"command":"create_multicam","name":"MC","angles":[[1,0],[2,10000001]]}),
            json!({"command":"create_multicam","name":"MC","angles":[[1,0,9],[2,1]]}),
            json!({"command":"place_clips","starts":[[1,0],[1,2]]}),
            json!({"command":"place_clips","starts":[[1,-1]]}),
            json!({"command":"align_clips","clips":[1,1]}),
            json!({"command":"add_bin","name":"Bin","path":"/tmp/hidden"}),
            json!({"command":"set_media_timecode","media":1,"timecode":"/tmp/private"}),
        ] {
            assert!(
                validate(edit["command"].as_str().unwrap(), edit.as_object().unwrap()).is_err(),
                "{edit}"
            );
        }
        let edit = json!({"command":"create_multicam","name":"MC","angles":[[1,0],[2,-10]]});
        validate("create_multicam", edit.as_object().unwrap()).unwrap();
        assert!(matches!(
            serde_json::from_value::<Command>(edit).unwrap(),
            Command::CreateMulticam { .. }
        ));
    }
    #[test]
    fn real_timecode_multicam_sound_switch_and_undo() {
        let mut s = Session::new(Project::new("Multicam test"));
        let add_camera = |s: &mut Session, name: &str, tc: &str| {
            let Outcome::Media(media) = s
                .dispatch(Command::AddMedia {
                    name: name.into(),
                    source: MediaSource::Video {
                        path: "unopened.mov".into(),
                    },
                    length: Some(120),
                    default_duration: 120,
                })
                .unwrap()
            else {
                panic!()
            };
            s.dispatch(Command::SetMediaTimecode {
                media,
                timecode: Some(tc.into()),
            })
            .unwrap();
            media
        };
        let a = add_camera(&mut s, "A", "00:00:00:00");
        let b = add_camera(&mut s, "B", "00:00:00:10");
        let result = read(
            "resolve_timecode_sync",
            s.project(),
            &json!({"media":[a.0,b.0]}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(result["angles"], json!([[a.0, 10], [b.0, 0]]));
        let run = |s: &mut Session, v: Value| {
            let kind = v["command"].as_str().unwrap();
            validate(kind, v.as_object().unwrap()).unwrap();
            s.dispatch(serde_json::from_value(v).unwrap()).unwrap()
        };
        run(
            &mut s,
            json!({"command":"create_multicam","name":"MC","angles":result["angles"]}),
        );
        let list = read("list_multicams", s.project(), &json!({}))
            .unwrap()
            .unwrap();
        let m = list["items"][0]["id"].as_u64().unwrap();
        assert_eq!(list["items"][0]["common_range"]["duration_frames"], 110);
        let track = s.project().tracks[0].id.0;
        run(
            &mut s,
            json!({"command":"place_multicam","multicam":m,"track":track,"start":5}),
        );
        run(
            &mut s,
            json!({"command":"switch_angle_with_sound","multicam":m,"angle":1,"at":25}),
        );
        let clips = &s.project().tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[1].media, b);
        assert_eq!(clips[1].start, 25);
        assert!(s.undo());
        assert_eq!(s.project().tracks[0].clips.len(), 1);
    }
    #[test]
    fn bins_compounds_timeline_and_read_metadata() {
        let mut s = Session::new(Project::new("Bins"));
        let run = |s: &mut Session, v: Value| {
            validate(v["command"].as_str().unwrap(), v.as_object().unwrap()).unwrap();
            s.dispatch(serde_json::from_value(v).unwrap()).unwrap()
        };
        run(&mut s, json!({"command":"add_bin","name":"Footage"}));
        run(
            &mut s,
            json!({"command":"add_smart_bin","name":"Titles","contains":"","kind":"Title"}),
        );
        let list = read("list_bins", s.project(), &json!({})).unwrap().unwrap();
        assert_eq!(list["total"], 2);
        let Outcome::Media(media) = s
            .dispatch(Command::AddMedia {
                name: "Slate".into(),
                source: MediaSource::Solid { rgb: [20, 40, 60] },
                length: None,
                default_duration: 20,
            })
            .unwrap()
        else {
            panic!()
        };
        run(
            &mut s,
            json!({"command":"set_media_bin","media":media.0,"bin":list["items"][0]["id"]}),
        );
        assert_eq!(
            read("list_bins", s.project(), &json!({})).unwrap().unwrap()["items"][0]["media_count"],
            1
        );
        let track = s.project().tracks[0].id;
        let Outcome::Clip(clip) = s
            .dispatch(Command::AddClip {
                track,
                media,
                start: 0,
                duration: Some(20),
                with_sound: false,
            })
            .unwrap()
        else {
            panic!()
        };
        run(
            &mut s,
            json!({"command":"create_compound","name":"Nested","clips":[clip.0]}),
        );
        let compounds = read("list_compounds", s.project(), &json!({}))
            .unwrap()
            .unwrap();
        assert_eq!(compounds["total"], 1);
        let id = compounds["items"][0]["timeline"].as_u64().unwrap();
        let timeline = read("inspect_timeline", s.project(), &json!({"timeline":id}))
            .unwrap()
            .unwrap();
        assert_eq!(timeline["compound"], true);
        assert_eq!(timeline["duration_frames"], 20);
        assert!(s.undo());
        assert_eq!(
            read("list_compounds", s.project(), &json!({}))
                .unwrap()
                .unwrap()["total"],
            0
        );
    }
}
