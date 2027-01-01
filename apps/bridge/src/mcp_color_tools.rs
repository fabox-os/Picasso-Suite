//! Bounded, native-only Color, effects, title and animation editing exposed to MCP.
//! Every nested property is allowlisted and validated before deserializing a Command;
//! no LUT bytes, raster/depth/semantic tracking data, paths, plugin IDs or code are accepted.
use super::{EditSpec, Result};
use picasso_core::{
    Command, Effect, EffectKind, EffectProperty, GeneratorParam, KeyParam, TitleAnimation,
    TitleLook, TitleParam, TransitionKind, MAX_EFFECTS, MAX_NODES, MAX_TRANSITION,
};
use serde_json::{json, Map, Value};

fn integer(lo: i64, hi: i64) -> Value {
    json!({"type":"integer","minimum":lo,"maximum":hi})
}
fn num(lo: f64, hi: f64) -> Value {
    json!({"type":"number","minimum":lo,"maximum":hi})
}
fn text(max: usize) -> Value {
    json!({"type":"string","maxLength":max})
}
fn flag() -> Value {
    json!({"type":"boolean"})
}
fn id() -> Value {
    integer(1, 9_007_199_254_740_991)
}
fn frame() -> Value {
    integer(0, 1 << 40)
}
fn node() -> Value {
    integer(0, MAX_NODES as i64 - 1)
}
fn effect_index() -> Value {
    integer(0, MAX_EFFECTS as i64 - 1)
}
fn enumeration(values: &[&str]) -> Value {
    json!({"enum":values})
}
fn nullable(value: Value) -> Value {
    json!({"oneOf":[{"type":"null"},value]})
}
fn array(item: Value, min: usize, max: usize) -> Value {
    json!({"type":"array","items":item,"minItems":min,"maxItems":max})
}
fn fixed(item: Value, n: usize) -> Value {
    array(item, n, n)
}
fn rgb() -> Value {
    fixed(integer(0, 255), 3)
}
fn vec3(lo: f64, hi: f64) -> Value {
    fixed(num(lo, hi), 3)
}
fn object(fields: Vec<(&str, Value)>, required: &[&str]) -> Value {
    json!({"type":"object","properties":fields.into_iter().map(|(k,v)|(k.into(),v)).collect::<Map<String,Value>>(),"required":required,"additionalProperties":false})
}
fn kinds() -> Value {
    json!({"enum":EffectKind::ALL.iter().map(|k|json!(k)).collect::<Vec<_>>()})
}
fn curves() -> Value {
    let line = array(fixed(num(0., 1.), 2), 2, 32);
    object(
        vec![
            ("points", fixed(line.clone(), 4)),
            ("intensity", fixed(num(0., 100.), 4)),
            ("soft_clip", fixed(num(0., 1.), 4)),
            ("hue_points", fixed(line, 6)),
            ("hue_intensity", fixed(num(0., 100.), 6)),
        ],
        &[],
    )
}
fn qualifier() -> Value {
    object(
        vec![
            ("enabled", flag()),
            ("hue_center", num(0., 360.)),
            ("hue_width", num(0., 360.)),
            ("hue_soft", num(0., 180.)),
            ("sat_low", num(0., 1.)),
            ("sat_high", num(0., 1.)),
            ("sat_soft", num(0., 1.)),
            ("lum_low", num(0., 1.)),
            ("lum_high", num(0., 1.)),
            ("lum_soft", num(0., 1.)),
            ("invert", flag()),
            ("blur", num(0., 100.)),
            ("clean_black", num(0., 0.99)),
            ("clean_white", num(0., 0.99)),
        ],
        &[],
    )
}
fn window() -> Value {
    object(
        vec![
            ("enabled", flag()),
            (
                "shape",
                enumeration(&[
                    "Circle", "Linear", "Gradient", "Polygon", "BSpline", "Brush",
                ]),
            ),
            ("center", fixed(num(-1., 2.), 2)),
            ("size", fixed(num(0.005, 4.), 2)),
            ("rotation", num(-360., 360.)),
            ("softness", num(0., 1.)),
            ("invert", flag()),
            ("points", array(fixed(num(-2., 2.), 2), 0, 512)),
        ],
        &[],
    )
}
fn color_space() -> Value {
    let gamut = enumeration(&["rec709", "display_p3", "rec2020"]);
    let transfer = enumeration(&["linear", "srgb", "rec709_oetf", "rec2020_oetf", "gamma24"]);
    object(
        vec![
            ("enabled", flag()),
            ("input_primaries", gamut.clone()),
            ("output_primaries", gamut),
            ("input_transfer", transfer.clone()),
            ("output_transfer", transfer),
            ("gamut_mapping", enumeration(&["clip", "compress"])),
        ],
        &[],
    )
}
fn grade_schema() -> Value {
    let tone = object(
        vec![
            ("exposure", num(-4., 4.)),
            ("saturation", num(0., 2.)),
            ("color", vec3(-2., 2.)),
        ],
        &[],
    );
    let log = object(
        vec![
            ("shadows", vec3(-2., 2.)),
            ("midtones", vec3(-2., 2.)),
            ("highlights", vec3(-2., 2.)),
            ("low_range", num(0.01, 0.95)),
            ("high_range", num(0.05, 0.99)),
            ("softness", num(0.001, 0.5)),
        ],
        &[],
    );
    let mut schema = object(
        vec![
            ("label", text(64)),
            ("enabled", flag()),
            (
                "mode",
                enumeration(&[
                    "Serial",
                    "Parallel",
                    "Layer",
                    "RedChannel",
                    "GreenChannel",
                    "BlueChannel",
                ]),
            ),
            ("mix", num(0., 100.)),
            ("lift", vec3(-2., 2.)),
            ("gamma", vec3(0.05, 10.)),
            ("gain", vec3(0., 10.)),
            ("offset", vec3(-2., 2.)),
            ("contrast", num(0., 10.)),
            ("pivot", num(0.01, 0.99)),
            ("saturation", num(0., 10.)),
            ("temperature", num(-4000., 4000.)),
            ("tint", num(-100., 100.)),
            ("midtone_detail", num(-100., 100.)),
            ("color_boost", num(-100., 100.)),
            ("shadows", num(-100., 100.)),
            ("highlights", num(-100., 100.)),
            ("hue", num(0., 100.)),
            ("luma_mix", num(0., 100.)),
            ("color_space", color_space()),
            ("log", log),
            (
                "tonal",
                object(
                    vec![
                        ("exposure", num(-4., 4.)),
                        ("saturation", num(0., 2.)),
                        ("zones", fixed(tone, 6)),
                    ],
                    &[],
                ),
            ),
            (
                "mixer",
                object(
                    vec![
                        ("matrix", fixed(vec3(-2., 2.), 3)),
                        ("preserve_luma", flag()),
                        ("monochrome", flag()),
                    ],
                    &[],
                ),
            ),
            (
                "hue_warp",
                object(
                    vec![
                        ("offsets", fixed(fixed(fixed(num(-90., 90.), 2), 6), 3)),
                        ("preserve_luma", flag()),
                    ],
                    &[],
                ),
            ),
            ("curves", curves()),
            ("qualifier", nullable(qualifier())),
            ("windows", array(window(), 0, 8)),
            (
                "key_output",
                object(
                    vec![
                        ("gain", num(0., 100.)),
                        ("offset", num(-100., 100.)),
                        ("invert", flag()),
                    ],
                    &[],
                ),
            ),
            ("matte_alpha", flag()),
        ],
        &[],
    );
    schema["description"]=json!("Full replacement of the grade node: omitted fields reset to neutral/default and existing animation, LUT, depth or generated raster data are not carried forward. RGB arrays are R,G,B. Curves arrays Y,R,G,B; points [input,output] sorted from input 0 to 1; hue curves are Hue/Hue, Hue/Sat, Hue/Lum, Lum/Sat, Sat/Sat, Sat/Lum. Polygon/B-spline points are local; brush points are image fractions with [-2,-2] separators. Color-space and tonal tools operate in the SDR working space.");
    schema
}
fn effect_schema() -> Value {
    let mut schema = object(
        vec![
            ("kind", kinds()),
            ("amount", num(0., 100.)),
            ("enabled", flag()),
            ("params", fixed(num(-1500., 1500.), 9)),
            ("warp_points", fixed(num(-2., 2.), 18)),
        ],
        &["kind", "amount"],
    );
    schema["description"]=json!("Full replacement of one native effect. Query list_video_effects for default params, actual parameter properties, ranges and opt-in marker. The ninth numeric slot is reserved as the marker for expanded controls when indicated; otherwise it is a normal parameter only if listed. Unused slots must be zero. No plugin or file parameters.");
    schema
}
fn key_param() -> Value {
    let transform = json!({"enum":KeyParam::ALL.iter().map(|k|json!(k)).collect::<Vec<_>>()});
    let generator = json!({"enum":GeneratorParam::ALL.iter().map(|k|json!(KeyParam::Generator(*k))).collect::<Vec<_>>()});
    let title = json!({"enum":TitleParam::ALL.iter().map(|k|json!(KeyParam::Title(*k))).collect::<Vec<_>>()});
    let property =
        json!({"oneOf":[{"const":"Amount"},object(vec![("Param",integer(0,8))],&["Param"])]});
    let effect = object(
        vec![(
            "Effect",
            object(
                vec![("index", effect_index()), ("property", property)],
                &["index", "property"],
            ),
        )],
        &["Effect"],
    );
    json!({"oneOf":[transform,generator,title,effect]})
}
fn key_curve() -> Value {
    // Bezier handles: x must be [0,1], y may overshoot but is bounded. Section is internal
    // trim state, never accepted as arbitrary input.
    let bezier = object(vec![("Bezier", fixed(num(-4., 4.), 4))], &["Bezier"]);
    json!({"oneOf":[enumeration(&["Linear","Hold","Smooth","ElasticIn","ElasticOut","ElasticInOut","BounceIn","BounceOut","BounceInOut"]),bezier]})
}
fn title() -> Value {
    let style = object(
        vec![
            ("outline", integer(0, 100)),
            ("outline_color", rgb()),
            ("shadow", integer(0, 200)),
            ("shadow_color", rgb()),
            ("shadow_opacity", integer(0, 100)),
            ("shadow_blur", integer(0, 100)),
            ("background", flag()),
            ("background_color", rgb()),
            ("background_opacity", integer(0, 100)),
            ("padding", integer(0, 300)),
            ("tracking", integer(-300, 1000)),
            ("line_spacing", integer(20, 300)),
            ("align", enumeration(&["Left", "Center", "Right"])),
            ("opacity", integer(0, 100)),
            (
                "animation",
                json!({"enum":TitleAnimation::ALL.iter().map(|k|json!(k)).collect::<Vec<_>>()}),
            ),
            ("animation_ms", integer(100, 5000)),
            (
                "animation_out",
                json!({"enum":TitleAnimation::ALL.iter().map(|k|json!(k)).collect::<Vec<_>>()}),
            ),
            ("animation_out_ms", integer(100, 5000)),
            (
                "look",
                json!({"enum":TitleLook::ALL.iter().map(|k|json!(k)).collect::<Vec<_>>()}),
            ),
            ("accent", rgb()),
        ],
        &[],
    );
    object(
        vec![
            ("text", text(2000)),
            ("size", integer(10, 500)),
            ("color", rgb()),
            ("x", integer(0, 1000)),
            ("y", integer(0, 1000)),
            ("bold", flag()),
            ("style", style),
        ],
        &["text"],
    )
}
fn transition() -> Value {
    let settings = object(
        vec![
            ("reverse", flag()),
            (
                "direction",
                nullable(enumeration(&["Left", "Right", "Up", "Down"])),
            ),
            ("zoom", nullable(integer(0, 200))),
            ("strength", nullable(integer(0, 100))),
            ("elements", nullable(integer(2, 64))),
            ("angle", nullable(integer(-360, 360))),
            ("effect_color", nullable(rgb())),
            ("motion_blur", integer(0, 100)),
            ("border", integer(0, 20)),
            ("border_color", rgb()),
            ("dip_color", nullable(rgb())),
            ("feather", integer(0, 25)),
        ],
        &[],
    );
    nullable(object(
        vec![
            (
                "kind",
                json!({"enum":TransitionKind::ALL.iter().map(|k|json!(k)).collect::<Vec<_>>()}),
            ),
            ("frames", integer(2, MAX_TRANSITION as i64)),
            ("settings", settings),
        ],
        &["kind", "frames"],
    ))
}
fn spectra() -> Value {
    nullable(object(
        vec![
            ("start", effect_index()),
            ("split", integer(0, MAX_EFFECTS as i64)),
            ("end", integer(1, MAX_EFFECTS as i64)),
            (
                "mode",
                enumeration(&[
                    "crossfade",
                    "over",
                    "add",
                    "multiply",
                    "screen",
                    "difference",
                ]),
            ),
            ("mix", num(0., 100.)),
        ],
        &["start", "split", "end", "mode", "mix"],
    ))
}

pub(super) fn specs() -> Vec<EditSpec> {
    vec![
        (
            "set_grade",
            vec![("clip", id()), ("node", node()), ("grade", grade_schema())],
            vec!["clip", "grade"],
        ),
        ("set_hdr_grade",vec![("clip",id()),("grade",object(vec![("exposure",integer(-400,400)),("balance",fixed(integer(-200,200),3)),("saturation",integer(0,200))],&["exposure","balance","saturation"]))],vec!["clip","grade"]),
        (
            "delete_node",
            vec![("clip", id()), ("node", node())],
            vec!["clip", "node"],
        ),
        ("reset_nodes", vec![("clip", id())], vec!["clip"]),
        (
            "add_effect",
            vec![("clip", id()), ("kind", kinds())],
            vec!["clip", "kind"],
        ),
        (
            "insert_effect",
            vec![
                ("clip", id()),
                ("index", integer(0, MAX_EFFECTS as i64)),
                ("kind", kinds()),
            ],
            vec!["clip", "index", "kind"],
        ),
        (
            "set_effect",
            vec![
                ("clip", id()),
                ("index", effect_index()),
                ("effect", effect_schema()),
            ],
            vec!["clip", "index", "effect"],
        ),
        (
            "swap_effects",
            vec![
                ("clip", id()),
                ("first", effect_index()),
                ("second", effect_index()),
            ],
            vec!["clip", "first", "second"],
        ),
        (
            "set_spectra_branch",
            vec![("clip", id()), ("branch", spectra())],
            vec!["clip", "branch"],
        ),
        (
            "set_title",
            vec![("media", id()), ("title", title())],
            vec!["media", "title"],
        ),
        (
            "set_transition",
            vec![("clip", id()), ("transition", transition())],
            vec!["clip", "transition"],
        ),
        (
            "set_keyframe",
            vec![
                ("clip", id()),
                ("param", key_param()),
                ("at", frame()),
                ("value", nullable(num(-4000., 4000.))),
                ("ease", flag()),
            ],
            vec!["clip", "param", "at", "value"],
        ),
        (
            "set_key_curve",
            vec![
                ("clip", id()),
                ("param", key_param()),
                ("at", frame()),
                ("curve", key_curve()),
            ],
            vec!["clip", "param", "at", "curve"],
        ),
        (
            "clear_keyframes",
            vec![("clip", id()), ("param", key_param())],
            vec!["clip", "param"],
        ),
        (
            "set_blend",
            vec![
                ("clip", id()),
                (
                    "blend",
                    enumeration(&[
                        "normal",
                        "add",
                        "multiply",
                        "screen",
                        "overlay",
                        "darken",
                        "lighten",
                        "difference",
                    ]),
                ),
            ],
            vec!["clip", "blend"],
        ),
    ]
}

/// The exact native effect metadata, not guessed knob names. The bridge pages this array.
pub(super) fn effects_catalog() -> Value {
    Value::Array(EffectKind::ALL.iter().map(|&kind| {
        let effect=Effect::new(kind);
        let controls=EffectProperty::ALL.iter().copied().filter_map(|property|{
            let (label,min,max)=property.descriptor(kind)?;
            Some(json!({"property":property,"label":label,"minimum":min,"maximum":max,"default":property.get(effect)}))
        }).collect::<Vec<_>>();
        let expanded=effect.expanded_params().or_else(||effect.collage_params());
        let editable=expanded.map_or(effect.params,|mut p|{p[8]=1.0;p});
        json!({"kind":kind,"label":kind.label(),"default":effect,"editable_params":editable,"controls":controls,"expanded_parameter_marker":if expanded.is_some(){json!(8)}else{Value::Null},"warp_vertices":effect.warp_vertex_count(),"temporal":kind.is_temporal(),"spectra_branch_compatible":picasso_core::SpectraBranch::supports(kind)})
    }).collect())
}

/// Bounded, round-trippable grade data for a single inspected node. No binary/raster/LUT or
/// inference payloads are ever serialized here. Full SetGrade replacement is explicitly marked
/// incomplete when the source has native information this safe API cannot faithfully carry.
pub(super) fn safe_grade_details(g: &picasso_core::ColorGrade) -> Value {
    let mut omitted = Vec::new();
    if g.lut.is_some() {
        omitted.push("LUT");
    }
    if g.depth.is_some() {
        omitted.push("depth map");
    }
    if g.highlight {
        omitted.push("transient highlight preview");
    }
    if !g.animation.is_empty() {
        omitted.push("grade animation (inspect/reapply keys separately)");
    }
    let mut windows = Vec::new();
    for w in &g.windows {
        if json!(w.shape) == "Raster"
            || !w.raster.is_empty()
            || w.raster_motion.is_some()
            || w.raster_sequence.is_some()
            || w.raster_reference_frame.is_some()
        {
            omitted.push("generated/tracked raster window");
            continue;
        }
        windows.push(json!({"enabled":w.enabled,"shape":w.shape,"center":w.center,"size":w.size,"rotation":w.rotation,"softness":w.softness,"invert":w.invert,"points":w.points}));
    }
    let grade = json!({"label":g.label,"enabled":g.enabled,"mode":g.mode,"mix":g.mix,
        "lift":g.lift,"gamma":g.gamma,"gain":g.gain,"offset":g.offset,"contrast":g.contrast,
        "pivot":g.pivot,"saturation":g.saturation,"temperature":g.temperature,"tint":g.tint,
        "midtone_detail":g.midtone_detail,"color_boost":g.color_boost,"shadows":g.shadows,"highlights":g.highlights,"hue":g.hue,"luma_mix":g.luma_mix,
        "color_space":g.color_space,"log":g.log,"tonal":g.tonal,"mixer":g.mixer,"hue_warp":g.hue_warp,"curves":g.curves,
        "qualifier":g.qualifier,"windows":windows,"key_output":g.key_output,"matte_alpha":g.matte_alpha});
    if check(&grade, &grade_schema(), "grade").is_err() {
        omitted.push("one or more legacy values outside the safe input schema");
    }
    json!({"grade":grade,"replacement_complete":omitted.is_empty(),"omitted_features":omitted,"note":"set_grade replaces a complete node. If replacement_complete is false, do not overwrite unsupported features without explicit user intent."})
}

// A deliberately small validator for the JSON Schema subset we generate. It is not a general
// schema engine, and cannot follow caller-controlled references or schemas.
fn check(value: &Value, schema: &Value, at: &str) -> Result<()> {
    let invalid = || format!("Invalid or out-of-range MCP color/effect property: {at}");
    if let Some(constant) = schema.get("const") {
        if value != constant {
            return Err(invalid());
        }
    }
    if let Some(choices) = schema.get("enum").and_then(Value::as_array) {
        if !choices.contains(value) {
            return Err(invalid());
        }
    }
    if let Some(choices) = schema.get("oneOf").and_then(Value::as_array) {
        if choices
            .iter()
            .filter(|s| check(value, s, at).is_ok())
            .count()
            != 1
        {
            return Err(invalid());
        }
        return Ok(());
    }
    match schema.get("type").and_then(Value::as_str) {
        Some("null") if !value.is_null() => return Err(invalid()),
        Some("boolean") if !value.is_boolean() => return Err(invalid()),
        Some("integer" | "number") => {
            if schema["type"] == "integer" && value.as_i64().is_none() && value.as_u64().is_none() {
                return Err(invalid());
            }
            let v = value
                .as_f64()
                .filter(|v| v.is_finite())
                .ok_or_else(invalid)?;
            if schema["minimum"].as_f64().is_some_and(|min| v < min)
                || schema["maximum"].as_f64().is_some_and(|max| v > max)
            {
                return Err(invalid());
            }
        }
        Some("string") => {
            let v = value.as_str().ok_or_else(invalid)?;
            if schema["maxLength"]
                .as_u64()
                .is_some_and(|n| v.chars().count() as u64 > n)
                || v.len() > 8192
            {
                return Err(invalid());
            }
        }
        Some("array") => {
            let a = value.as_array().ok_or_else(invalid)?;
            if schema["minItems"]
                .as_u64()
                .is_some_and(|n| (a.len() as u64) < n)
                || schema["maxItems"]
                    .as_u64()
                    .is_some_and(|n| a.len() as u64 > n)
            {
                return Err(invalid());
            }
            for (i, item) in a.iter().enumerate() {
                check(item, &schema["items"], &format!("{at}[{i}]"))?;
            }
        }
        Some("object") => {
            let o = value.as_object().ok_or_else(invalid)?;
            let properties = schema["properties"].as_object().ok_or_else(invalid)?;
            for k in schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !o.contains_key(k) {
                    return Err(format!("Missing {at}.{k}"));
                }
            }
            for (k, v) in o {
                let child = properties
                    .get(k)
                    .ok_or_else(|| format!("Unsupported {at}.{k}"))?;
                check(v, child, &format!("{at}.{k}"))?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn validate(kind: &str, obj: &Map<String, Value>) -> Result<()> {
    if let Some((_, fields, required)) = specs().into_iter().find(|(k, _, _)| *k == kind) {
        let fields = fields
            .into_iter()
            .collect::<std::collections::BTreeMap<_, _>>();
        for k in &required {
            if !obj.contains_key(*k) {
                return Err(format!("Missing {kind}.{k}"));
            }
        }
        for (k, v) in obj {
            if k == "command" {
                continue;
            }
            check(
                v,
                fields
                    .get(k.as_str())
                    .ok_or_else(|| format!("Unsupported {kind}.{k}"))?,
                &format!("{kind}.{k}"),
            )?;
        }
    } else if kind != "set_grade_key" {
        return Ok(());
    }
    // Native semantics beyond JSON shapes. The core command validates clip/effect existence,
    // tracks and timeline constraints transactionally (including dynamic animated effect ranges).
    let command: Command = serde_json::from_value(Value::Object(obj.clone()))
        .map_err(|e| format!("Invalid native edit: {e}"))?;
    match command {
        Command::SetGrade { node, grade, .. } => {
            if node == 0 && matches!(json!(grade.mode).as_str(), Some("Parallel" | "Layer")) {
                return Err("A first node has no preceding Parallel/Layer branch".into());
            }
            if grade.label.chars().any(char::is_control) {
                return Err("Grade label contains a control character".into());
            }
            if grade.matte_alpha && json!(grade.mode) != "Serial" {
                return Err("Matte alpha requires a Serial node".into());
            }
            if grade
                .qualifier
                .as_ref()
                .is_some_and(|q| q.sat_low > q.sat_high || q.lum_low > q.lum_high)
            {
                return Err("Qualifier low bounds must not exceed high bounds".into());
            }
            for curve in grade.curves.points.iter().chain(&grade.curves.hue_points) {
                if curve.first().is_none_or(|p| p[0] != 0.0)
                    || curve.last().is_none_or(|p| p[0] != 1.0)
                    || curve.windows(2).any(|p| p[1][0] - p[0][0] < 0.009999)
                {
                    return Err("Curves require increasing input coordinates from 0 to 1 with gaps of at least 0.01".into());
                }
            }
            for window in &grade.windows {
                let shape = json!(window.shape);
                let path = shape == "Polygon" || shape == "BSpline";
                if path
                    && (window.points.len() < if shape == "BSpline" { 4 } else { 3 }
                        || window.points.len() > 32)
                {
                    return Err("Polygon/B-spline requires 3/4 to 32 real points".into());
                }
                if shape == "Brush"
                    && (window.points.is_empty()
                        || window.size[0] > 0.25
                        || window.points.iter().any(|p| {
                            *p != [-2., -2.] && p.iter().any(|v| !(0.0..=1.0).contains(v))
                        }))
                {
                    return Err(
                        "Brush stroke points must be in image fractions, radius <= 0.25".into(),
                    );
                }
                if !path && shape != "Brush" && !window.points.is_empty() {
                    return Err("Only a polygon, B-spline or brush accepts points".into());
                }
            }
            if grade.log.high_range - grade.log.low_range < 0.03999 {
                return Err("Log low/high ranges must be separated by 0.04".into());
            }
            for (r, ring) in grade.hue_warp.offsets.iter().enumerate() {
                let sat = (r + 1) as f32 / 3.;
                if ring.iter().any(|p| {
                    p[0].abs() > 90. || p[1] < -sat - 0.000001 || p[1] > 1. - sat + 0.000001
                }) {
                    return Err(
                        "Hue warp radial adjustment leaves the normalized saturation domain".into(),
                    );
                }
            }
        }
        Command::SetEffect { effect, .. } => validate_effect(effect, &obj["effect"])?,
        Command::SetSpectraBranch {
            branch: Some(b), ..
        } if b.start >= b.end || b.split < b.start || b.split > b.end => {
            return Err("Expected start < end and start <= split <= end".into())
        }
        Command::SetGradeKey {
            param,
            value: Some(v),
            ..
        } => {
            let (lo, hi) = param.range();
            if !v.is_finite() || v < lo || v > hi {
                return Err("Grade keyframe outside actual property range".into());
            }
        }
        Command::SetKeyframe {
            param,
            value: Some(v),
            ..
        } => {
            let (lo, hi) = param.range();
            if v < lo || v > hi {
                return Err("Keyframe outside native property range".into());
            }
        }
        Command::SetKeyCurve {
            curve: picasso_core::KeyCurve::Bezier(h),
            ..
        } => {
            if !(0.0..=1.0).contains(&h[0]) || !(0.0..=1.0).contains(&h[2]) {
                return Err("Bezier x handles must be in [0,1]".into());
            }
        }
        Command::SetTransition {
            transition: Some(t),
            ..
        } => {
            let k = t.kind;
            let s = t.settings;
            if (s.direction.is_some() && !k.supports_direction())
                || (s.zoom.is_some() && !k.supports_zoom())
                || (s.strength.is_some() && !k.supports_strength())
                || (s.elements.is_some() && k.default_elements().is_none())
                || (s.angle.is_some() && !k.supports_angle())
                || (s.effect_color.is_some() && k.default_effect_color().is_none())
                || (s.dip_color.is_some() && k != TransitionKind::DipToBlack)
                || ((s.border != 0 || s.feather != 0) && !k.supports_edge())
            {
                return Err(
                    "The selected transition does not implement one or more requested settings"
                        .into(),
                );
            }
        }
        _ => {}
    }
    Ok(())
}
fn validate_effect(effect: Effect, provided: &Value) -> Result<()> {
    let kind = effect.kind;
    let default = Effect::new(kind);
    let marker = effect.expanded_params().is_some() || effect.collage_params().is_some();
    if provided.get("params").is_none() && default.params != [0.; 9] {
        return Err(
            "This effect needs its native default or explicit params; query list_video_effects"
                .into(),
        );
    }
    if marker && effect.params[8] != 0. && effect.params[8] != 1. {
        return Err("Expanded parameter marker must be 0 or 1".into());
    }
    if marker && effect.params[8] == 0. && effect.params != default.params {
        return Err(
            "Enable native expanded parameters with params[8]=1 before editing their values".into(),
        );
    }
    if !marker || effect.params[8] == 1. {
        for (i, &v) in effect.params.iter().enumerate() {
            if marker && i == 8 {
                continue;
            }
            match EffectProperty::Param(i as u8).descriptor(kind) {
                Some((label, lo, hi)) if v < lo || v > hi => {
                    return Err(format!("Effect parameter {label} outside [{lo},{hi}]"))
                }
                None if v != 0. && v != default.params[i] => {
                    return Err(format!("Unused effect parameter slot {i}"))
                }
                _ => {}
            }
        }
    }
    if effect.sanitized() != effect {
        return Err("Effect settings would be clamped/reset; choose valid discrete values and non-folded warp geometry".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;
    use picasso_core::{MediaSource, Outcome, Project, Session};
    use picasso_render::{render_frame, MediaCache};
    fn edit(v: Value) -> Result<Command> {
        let obj = v.as_object().ok_or("edit object")?;
        let kind = v["command"].as_str().ok_or("command")?;
        validate(kind, obj)?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
    fn run(s: &mut Session, v: Value) -> Result<()> {
        s.dispatch(edit(v)?).map_err(|e| e.to_string())?;
        Ok(())
    }
    fn solid() -> (Session, picasso_core::ClipId) {
        let mut p = Project::new("MCP native color");
        p.width = 64;
        p.height = 32;
        let mut s = Session::new(p);
        let Outcome::Media(media) = s
            .dispatch(Command::AddMedia {
                name: "Sample".into(),
                source: MediaSource::Solid {
                    rgb: [90, 100, 110],
                },
                length: None,
                default_duration: 8,
            })
            .unwrap()
        else {
            panic!()
        };
        let Outcome::Clip(clip) = s
            .dispatch(Command::AddClip {
                track: s.project().tracks[0].id,
                media,
                start: 0,
                duration: None,
                with_sound: false,
            })
            .unwrap()
        else {
            panic!()
        };
        (s, clip)
    }
    #[test]
    fn catalog_defaults_and_schema_coverage_are_real() {
        let catalog = effects_catalog();
        let entries = catalog.as_array().unwrap();
        assert_eq!(entries.len(), EffectKind::ALL.len());
        let mut set = std::collections::BTreeSet::new();
        for (k, _, _) in specs() {
            assert!(set.insert(k), "duplicate {k}");
        }
        for entry in entries {
            let kind = &entry["kind"];
            assert!(edit(json!({"command":"add_effect","clip":1,"kind":kind})).is_ok());
            // Every published default can actually be round-tripped using the set-effect command.
            let result =
                edit(json!({"command":"set_effect","clip":1,"index":0,"effect":entry["default"]}));
            assert!(result.is_ok(), "{kind}: {result:?}");
            let mut effect = entry["default"].clone();
            effect["params"] = entry["editable_params"].clone();
            let result = edit(json!({"command":"set_effect","clip":1,"index":0,"effect":effect}));
            assert!(result.is_ok(), "{kind} editable defaults: {result:?}");
        }
        for kind in TransitionKind::ALL {
            assert!(edit(
                json!({"command":"set_transition","clip":1,"transition":{"kind":kind,"frames":8}})
            )
            .is_ok());
        }
    }
    #[test]
    fn single_node_details_never_serialize_raster_or_lut_payloads() {
        let mut grade = picasso_core::ColorGrade {
            label: "Round trip".into(),
            offset: [0.1, 0., 0.],
            ..Default::default()
        };
        let safe = safe_grade_details(&grade);
        assert_eq!(safe["replacement_complete"], true);
        assert!(edit(json!({"command":"set_grade","clip":1,"grade":safe["grade"]})).is_ok());
        let window = picasso_core::PowerWindow {
            shape: serde_json::from_value(json!("Raster")).unwrap(),
            raster: vec![230; 320 * 320],
            ..Default::default()
        };
        grade.windows.push(window);
        let safe = safe_grade_details(&grade);
        assert_eq!(safe["replacement_complete"], false);
        assert_eq!(safe["grade"]["windows"], json!([]));
        assert!(safe.to_string().len() < 10000);
        assert!(!safe.to_string().contains("230,230"));
    }
    #[test]
    fn nested_unknown_fields_and_invalid_geometry_are_rejected() {
        for v in [
            json!({"command":"set_grade","clip":1,"grade":{"lut":{"size":1,"table":[0]}}}),
            json!({"command":"set_grade","clip":1,"grade":{"windows":[{"shape":"Raster","raster":[0]}]}}),
            json!({"command":"set_grade","clip":1,"grade":{"windows":[{"shape":"Circle","raster_motion":{}}]}}),
            json!({"command":"set_grade","clip":1,"grade":{"curves":{"points":[[[0,0],[1,1]],[[0,0],[1,1]],[[0,0],[1,1]],[[0,0],[0,1]]]}}}),
            json!({"command":"set_grade","clip":1,"grade":{"windows":[{"shape":"Polygon","points":[[0,0],[1,1]]}]}}),
            json!({"command":"set_grade","clip":1,"grade":{"qualifier":{"sat_low":0.9,"sat_high":0.2}}}),
            json!({"command":"set_grade","clip":1,"grade":{"mode":"Parallel","matte_alpha":true}}),
            json!({"command":"set_grade","clip":1,"grade":{"mode":"Parallel"}}),
            json!({"command":"set_effect","clip":1,"index":0,"effect":{"kind":"Invert","amount":100,"params":[1,0,0,0,0,0,0,0,0]}}),
            json!({"command":"set_effect","clip":1,"index":0,"effect":{"kind":"Invert","amount":100,"path":"/tmp/plugin"}}),
            json!({"command":"set_effect","clip":1,"index":0,"effect":{"kind":"FreeCornerPin","amount":100,"warp_points":[0,0,-1,1,1,-1,0,0,0,0,0,0,0,0,0,0,0,0]}}),
            json!({"command":"set_spectra_branch","clip":1,"branch":{"start":2,"split":1,"end":3,"mix":50,"mode":"over"}}),
            json!({"command":"set_title","media":1,"title":{"text":"hi","style":{"font_path":"/tmp/font"}}}),
            json!({"command":"set_keyframe","clip":1,"param":{"Effect":{"index":18,"property":{"Param":0}}},"at":0,"value":1}),
            json!({"command":"set_key_curve","clip":1,"param":"Opacity","at":0,"curve":{"Section":{"root":"Linear","from":0,"amplitude":0,"start_offset":0}}}),
            json!({"command":"set_key_curve","clip":1,"param":"Opacity","at":0,"curve":{"Bezier":[-1,0,1,1]}}),
            json!({"command":"set_transition","clip":1,"transition":{"kind":"CrossDissolve","frames":8,"settings":{"zoom":10}}}),
        ] {
            assert!(
                edit(v.clone()).is_err(),
                "dangerous/invalid input accepted: {v}"
            );
        }
    }
    #[test]
    fn mcp_grade_window_effect_keyframes_and_spectra_change_real_pixels_and_persist() -> Result<()>
    {
        let (mut s, clip) = solid();
        let cache = MediaCache::new();
        let base = render_frame(s.project(), &cache, 0, 64, 32).map_err(|e| e.to_string())?;
        run(
            &mut s,
            json!({"command":"set_grade","clip":clip,"node":0,"grade":{"label":"Window correction","offset":[0.25,0,0],"windows":[{"shape":"Linear","center":[0.25,0.5],"size":[0.4,1],"softness":0}],"key_output":{"gain":100,"offset":0,"invert":false},"color_space":{"enabled":false,"input_primaries":"rec709","input_transfer":"srgb","output_primaries":"rec709","output_transfer":"srgb","gamut_mapping":"clip"}}}),
        )?;
        let graded = render_frame(s.project(), &cache, 0, 64, 32).map_err(|e| e.to_string())?;
        let i = (16 * 64 + 16) * 4;
        let outside = (16 * 64 + 52) * 4;
        assert!(graded.rgba[i] > base.rgba[i] + 20);
        assert_eq!(
            &graded.rgba[outside..outside + 4],
            &base.rgba[outside..outside + 4]
        );
        assert_eq!(
            s.project().clip(clip).ok_or("clip")?.1.grade.label,
            "Window correction"
        );
        assert!(s.undo());
        assert_eq!(
            render_frame(s.project(), &cache, 0, 64, 32).map_err(|e| e.to_string())?,
            base
        );
        assert!(s.redo());
        run(&mut s, json!({"command":"reset_nodes","clip":clip}))?;
        run(
            &mut s,
            json!({"command":"add_effect","clip":clip,"kind":"Invert"}),
        )?;
        run(
            &mut s,
            json!({"command":"set_effect","clip":clip,"index":0,"effect":{"kind":"Invert","amount":100,"enabled":true}}),
        )?;
        run(
            &mut s,
            json!({"command":"set_keyframe","clip":clip,"param":{"Effect":{"index":0,"property":"Amount"}},"at":0,"value":0}),
        )?;
        run(
            &mut s,
            json!({"command":"set_keyframe","clip":clip,"param":{"Effect":{"index":0,"property":"Amount"}},"at":3,"value":100}),
        )?;
        run(
            &mut s,
            json!({"command":"set_key_curve","clip":clip,"param":{"Effect":{"index":0,"property":"Amount"}},"at":0,"curve":"Hold"}),
        )?;
        assert_eq!(
            render_frame(s.project(), &cache, 2, 64, 32).map_err(|e| e.to_string())?,
            base
        );
        let inverted = render_frame(s.project(), &cache, 3, 64, 32).map_err(|e| e.to_string())?;
        assert_ne!(inverted, base);
        run(
            &mut s,
            json!({"command":"clear_keyframes","clip":clip,"param":{"Effect":{"index":0,"property":"Amount"}}}),
        )?;
        run(
            &mut s,
            json!({"command":"add_effect","clip":clip,"kind":"Invert"}),
        )?;
        let serial = render_frame(s.project(), &cache, 0, 64, 32).map_err(|e| e.to_string())?;
        assert_eq!(serial, base);
        run(
            &mut s,
            json!({"command":"set_spectra_branch","clip":clip,"branch":{"start":0,"split":1,"end":2,"mode":"crossfade","mix":50}}),
        )?;
        let branched = render_frame(s.project(), &cache, 0, 64, 32).map_err(|e| e.to_string())?;
        assert_eq!(branched, inverted);
        let reloaded = Project::from_json(&s.project().to_json().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        assert_eq!(
            render_frame(&reloaded, &cache, 0, 64, 32).map_err(|e| e.to_string())?,
            branched
        );
        assert!(s.undo());
        assert_eq!(
            render_frame(s.project(), &cache, 0, 64, 32).map_err(|e| e.to_string())?,
            base
        );
        Ok(())
    }
    #[test]
    fn title_look_uses_native_renderer() -> Result<()> {
        let (mut s, _) = solid();
        let title = picasso_core::TitleText {
            text: "MCP".into(),
            size: 300,
            ..Default::default()
        };
        let Outcome::Media(media) = s
            .dispatch(Command::AddMedia {
                name: "Title".into(),
                source: MediaSource::Title(title),
                length: None,
                default_duration: 8,
            })
            .map_err(|e| e.to_string())?
        else {
            return Err("title media missing".into());
        };
        let Outcome::Track(track) = s
            .dispatch(Command::AddTrack {
                kind: picasso_core::TrackKind::Video,
            })
            .map_err(|e| e.to_string())?
        else {
            return Err("track missing".into());
        };
        let Outcome::Clip(clip) = s.dispatch(Command::AddClip {
            track,
            media,
            start: 0,
            duration: None,
            with_sound: false,
        }).map_err(|e| e.to_string())? else { return Err("title clip missing".into()); };
        let cache = MediaCache::new();
        let plain = render_frame(s.project(), &cache, 0, 64, 32).map_err(|e| e.to_string())?;
        run(
            &mut s,
            json!({"command":"set_title","media":media,"title":{"text":"MCP","size":300,"color":[255,40,40],"style":{"outline":30,"outline_color":[0,0,0],"shadow":20,"shadow_opacity":100,"background":true,"background_color":[20,140,20],"background_opacity":100,"padding":90,"look":"neon","accent":[255,80,40],"animation":"none"}}}),
        )?;
        let changed = render_frame(s.project(), &cache, 0, 64, 32).map_err(|e| e.to_string())?;
        assert_ne!(plain, changed);
        run(&mut s,json!({"command":"set_keyframe","clip":clip,"param":{"Title":"Opacity"},"at":0,"value":100}))?;
        run(&mut s,json!({"command":"set_keyframe","clip":clip,"param":{"Title":"Opacity"},"at":7,"value":0}))?;
        let animated_first=render_frame(s.project(),&cache,0,64,32).map_err(|e|e.to_string())?;
        let animated_last=render_frame(s.project(),&cache,7,64,32).map_err(|e|e.to_string())?;
        assert_eq!(animated_first,changed);
        assert_ne!(animated_last,animated_first);
        assert!(run(&mut s,json!({"command":"set_keyframe","clip":clip,"param":{"Title":"Opacity"},"at":7,"value":101})).is_err());
        Ok(())
    }
}
