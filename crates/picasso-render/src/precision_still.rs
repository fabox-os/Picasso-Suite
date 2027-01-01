//! Strict native 16-bit SDR still sequence export. Never promotes an 8-bit compositor result.
//! Unsupported timeline features return an explicit error before writing the first frame.
use crate::RenderError;
use image::{
    codecs::png::{PngDecoder, PngEncoder},
    ColorType, DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder,
};
use picasso_core::{BlendMode, Clip, MediaId, MediaSource, Project, TrackKind};
use std::{
    collections::HashSet,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
};

fn unsupported(why: &str) -> RenderError {
    RenderError::Encode(format!(
        "Native 16-bit PNG: {why}. Use ordinary 8-bit PNG for other timelines"
    ))
}

fn source_at(project: &Project, at: u64) -> Result<&Clip, RenderError> {
    let mut visible = None;
    for track in project
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Video && !t.muted && t.picture)
    {
        if picasso_core::transition_at(track, at).is_some() {
            return Err(unsupported("transitions are not supported"));
        }
        if let Some(clip) = Project::clip_at(track, at).filter(|c| c.enabled) {
            if visible.replace(clip).is_some() {
                return Err(unsupported("only one visible clip per frame is supported"));
            }
        }
    }
    let clip = visible.ok_or_else(|| unsupported("the range contains a visible-track gap"))?;
    if clip.opacity != 1.0
        || clip.blend != BlendMode::Normal
        || !clip.transform.is_identity()
        || !clip.keyframes.is_empty()
        || clip.stabilization.enabled
        || !clip.tracking_data.is_empty()
        || !clip.effects.is_empty()
        || !clip.ofx_effects.is_empty()
        || clip.spectra_branch.is_some()
    {
        return Err(unsupported("placement, opacity, effects, stabilization, blend and picture animation must be neutral"));
    }
    if std::iter::once(&clip.grade)
        .chain(&clip.nodes)
        .any(|g| !g.precision_graph_compatible())
    {
        return Err(unsupported(
            "only compatible per-pixel Color graph corrections are supported",
        ));
    }
    Ok(clip)
}

fn read_source(
    project: &Project,
    media: MediaId,
    size: (u32, u32),
) -> Result<Vec<u16>, RenderError> {
    let item = project
        .media(media)
        .ok_or_else(|| unsupported("missing source"))?;
    let MediaSource::Image { path } = &item.source else {
        return Err(unsupported(
            "only imported 16-bit RGB/RGBA PNG stills are supported",
        ));
    };
    let mut file =
        BufReader::new(File::open(path).map_err(|e| RenderError::Decode(e.to_string()))?);
    // Reject explicit non-SDR or custom gamut/profile metadata rather than silently treating it
    // as standard RGB. A standard sRGB chunk or untagged image is permitted.
    let mut sig = [0; 8];
    file.read_exact(&mut sig)
        .map_err(|e| RenderError::Decode(e.to_string()))?;
    if sig != *b"\x89PNG\r\n\x1a\n" {
        return Err(unsupported("source is not a PNG"));
    }
    let mut metadata_bytes = 0u64;
    loop {
        let mut header = [0; 8];
        file.read_exact(&mut header)
            .map_err(|e| RenderError::Decode(e.to_string()))?;
        let length = u32::from_be_bytes(
            header[..4]
                .try_into()
                .map_err(|_| unsupported("invalid PNG header"))?,
        );
        let kind = &header[4..];
        if kind == b"IDAT" {
            break;
        }
        metadata_bytes += u64::from(length) + 12;
        if metadata_bytes > 16 * 1024 * 1024 {
            return Err(unsupported("PNG metadata exceeds the safe scan limit"));
        }
        if matches!(
            kind,
            b"iCCP" | b"cICP" | b"cHRM" | b"mDCv" | b"cLLi" | b"acTL"
        ) {
            return Err(unsupported(
                "ICC, HDR, custom chromaticity and animated PNG sources are not supported",
            ));
        }
        if kind == b"IEND" {
            return Err(unsupported("PNG has no picture"));
        }
        file.seek(SeekFrom::Current(i64::from(length) + 4))
            .map_err(|e| RenderError::Decode(e.to_string()))?;
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|e| RenderError::Decode(e.to_string()))?;
    let decoder = PngDecoder::new(file).map_err(|e| RenderError::Decode(e.to_string()))?;
    if decoder.dimensions() != size {
        return Err(unsupported("source, timeline/export resolution must match"));
    }
    if !matches!(decoder.color_type(), ColorType::Rgb16 | ColorType::Rgba16) {
        return Err(unsupported("source must contain native 16-bit RGB samples"));
    }
    if decoder
        .gamma_value()
        .map_err(|e| RenderError::Decode(e.to_string()))?
        .is_some_and(|g| (g - 0.45455).abs() > 0.0001)
    {
        return Err(unsupported("source has a non-sRGB gamma"));
    }
    let image =
        DynamicImage::from_decoder(decoder).map_err(|e| RenderError::Decode(e.to_string()))?;
    Ok(image.into_rgba16().into_raw())
}

/// Validates the full range before export, then writes real 16-bit PNG pictures. The one-source
/// cache is intentionally bounded; a full-size float/16-bit cache of the whole timeline is not
/// needed. Native resolution, pure Color graph nodes including animated grades, no effects or
/// transitions. Alpha is composited over black at 16-bit precision, matching normal Deliver.
pub fn export_native_png16(
    project: &Project,
    start: u64,
    end: u64,
    size: (u32, u32),
    mut sink: impl FnMut(u64, &[u8]) -> Result<(), String>,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), RenderError> {
    use picasso_color::ColorGrade;
    if end <= start {
        return Err(unsupported("empty render range"));
    }
    // Bound source + processed RGBA16 + native-endian encoder input to roughly 768 MiB
    // before compressed PNG output at 32 Mi-pixels; check dimensions before any image decode.
    if size != (project.width, project.height)
        || size.0 == 0
        || size.1 == 0
        || u64::from(size.0) * u64::from(size.1) > 33_554_432
    {
        return Err(unsupported(
            "native timeline resolution is required (maximum 32 megapixels)",
        ));
    }
    if !progress(0, end - start) {
        return Err(RenderError::Cancelled);
    }
    let mut seen = HashSet::new();
    for at in start..end {
        let clip = source_at(project, at)?;
        if seen.insert(clip.media) {
            if !progress(0, end - start) {
                return Err(RenderError::Cancelled);
            }
            let _ = read_source(project, clip.media, size)?;
        }
        let local = at.saturating_sub(clip.start);
        if std::iter::once(&clip.grade)
            .chain(&clip.nodes)
            .any(|g| !g.at_frame(local).precision_graph_compatible())
        {
            return Err(unsupported(
                "the grade animation activates incompatible nodes",
            ));
        }
    }
    let mut current = None;
    let mut source = Vec::new();
    for at in start..end {
        if !progress(at - start, end - start) {
            return Err(RenderError::Cancelled);
        }
        let clip = source_at(project, at)?;
        if current != Some(clip.media) {
            source = read_source(project, clip.media, size)?;
            current = Some(clip.media);
        }
        let mut rgba = source.clone();
        let local = at.saturating_sub(clip.start);
        let grades: Vec<_> = std::iter::once(&clip.grade)
            .chain(&clip.nodes)
            .map(|g| g.at_frame(local))
            .collect();
        let refs: Vec<_> = grades.iter().map(|g| g.as_ref()).collect();
        if !ColorGrade::apply_rgba16_chain(&refs, &mut rgba) {
            return Err(unsupported("incompatible Color correction"));
        }
        for p in rgba.chunks_exact_mut(4) {
            let a = u32::from(p[3]);
            for v in &mut p[..3] {
                *v = ((u32::from(*v) * a + 32767) / 65535) as u16;
            }
            p[3] = 65535;
        }
        let mut bytes = Vec::with_capacity(rgba.len() * 2);
        for sample in rgba {
            bytes.extend(sample.to_ne_bytes());
        }
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&bytes, size.0, size.1, ExtendedColorType::Rgba16)
            .map_err(|e| RenderError::Encode(e.to_string()))?;
        sink(at, &png).map_err(RenderError::Sink)?;
    }
    if !progress(end - start, end - start) {
        return Err(RenderError::Cancelled);
    }
    Ok(())
}
