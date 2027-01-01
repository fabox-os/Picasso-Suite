//! Native HDR source frames for a constrained mastering path. The ordinary preview still
//! tone-maps to SDR. No SDR bytes are ever used here, and all frames' color tags are checked.
use crate::{DecodeError, VideoDecoder};
use ffmpeg_next::{
    self as ff,
    color::{Primaries, Range, Space, TransferCharacteristic},
    format::Pixel,
    software::scaling::{context::Context as Scaler, flag::Flags},
};
pub use picasso_color::HdrSignal;
use picasso_color::{HdrExposure, HdrGrade, PreparedHdrGrade};
use std::path::Path;

pub struct HdrNativeDecoder {
    source: VideoDecoder,
    signal: HdrSignal,
    exposure: HdrExposure,
    master_exposure: i16,
    duration_us: i64,
    clip_grade: Option<PreparedHdrGrade>,
    source_to_rgb: Option<Scaler>,
    rgb_to_output: Option<Scaler>,
    direct: Option<Scaler>,
}
impl HdrNativeDecoder {
    pub fn open(path: &Path, signal: HdrSignal, hundredths: i16) -> Result<Self, DecodeError> {
        if !(-400..=400).contains(&hundredths) {
            return Err(refused("invalid master HDR exposure"));
        }
        let input = open_hdr_input(path)?;
        let duration_us = input.duration();
        let source = VideoDecoder::from_input(path, false, input, Some((2, NATIVE_SOURCE_PIXELS)))?;
        validate_size(
            (source.decoder.width(), source.decoder.height()),
            NATIVE_SOURCE_PIXELS,
        )?;
        Ok(Self {
            source,
            signal,
            duration_us,
            exposure: HdrExposure::new(signal, hundredths),
            master_exposure: hundredths,
            clip_grade: None,
            source_to_rgb: None,
            rgb_to_output: None,
            direct: None,
        })
    }

    /// Reprepare only when the clip-local grade changes; reuse decoder/scalers across cuts.
    pub fn set_grade(&mut self, grade: HdrGrade) -> Result<(), DecodeError> {
        if !grade.is_valid() {
            return Err(refused("invalid clip HDR grade"));
        }
        if grade.is_identity() {
            self.clip_grade = None;
        } else if self.clip_grade.as_ref().is_none_or(|g| g.grade() != grade) {
            self.clip_grade = Some(
                PreparedHdrGrade::new(self.signal, grade, self.master_exposure)
                    .ok_or_else(|| refused("invalid HDR grade or master exposure"))?,
            );
        }
        Ok(())
    }

    pub fn transfer(&self) -> TransferCharacteristic {
        match self.signal {
            HdrSignal::Pq => TransferCharacteristic::SMPTE2084,
            HdrSignal::Hlg => TransferCharacteristic::ARIB_STD_B67,
        }
    }

    pub fn frame_at(
        &mut self,
        time_us: i64,
        pixel: Pixel,
        size: (u32, u32),
    ) -> Result<ff::frame::Video, DecodeError> {
        validate_size(size, NATIVE_SOURCE_PIXELS)?;
        if time_us < 0 || (self.duration_us > 0 && time_us > self.duration_us) {
            return Err(refused("native HDR source position outside original media"));
        }
        let declared = (self.source.decoder.width(), self.source.decoder.height());
        if declared != size {
            return Err(refused("source and output dimensions must match"));
        }
        if !matches!(pixel, Pixel::YUV420P10LE | Pixel::YUV444P10LE) {
            return Err(refused("unsupported native HDR encoder layout"));
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let (decoded, _, expected) =
            checked_source_frame(&mut self.source, self.signal, time_us, size, Some(deadline))?;
        if std::time::Instant::now() >= deadline {
            return Err(DecodeError::Cancelled);
        }
        let mut out = ff::frame::Video::new(pixel, size.0, size.1);
        validate_plane_layout(&out)?;
        let exact = self.exposure.is_identity() && self.clip_grade.is_none();
        if exact && decoded.format() == pixel {
            // Copy visible native samples only, not source frame properties or mastering side data.
            if decoded.planes() < 3 || out.planes() < 3 {
                return Err(refused("native plane allocation failed"));
            }
            for i in 0..3 {
                let rows = decoded.plane_height(i) as usize;
                let row = decoded.plane_width(i) as usize * 2;
                let src_stride = decoded.stride(i);
                let dst_stride = out.stride(i);
                let src = decoded.data(i);
                let dst = out.data_mut(i);
                for y in 0..rows {
                    let from = checked_row(src, y, src_stride, row)?;
                    checked_row_mut(dst, y, dst_stride, row)?.copy_from_slice(from);
                }
            }
        } else if exact {
            scale(&mut self.direct, decoded, &mut out, false, false)?;
        } else {
            let mut rgb = ff::frame::Video::new(Pixel::RGBA64LE, size.0, size.1);
            scale(&mut self.source_to_rgb, decoded, &mut rgb, false, true)?;
            if rgb.planes() == 0 {
                return Err(refused("native RGB allocation failed"));
            }
            let stride = rgb.stride(0);
            let row = size.0 as usize * 8;
            let bytes = rgb.data_mut(0);
            for y in 0..size.1 as usize {
                if std::time::Instant::now() >= deadline {
                    return Err(DecodeError::Cancelled);
                }
                let band = checked_row_mut(bytes, y, stride, row)?;
                if let Some(grade) = &self.clip_grade {
                    grade.apply_rgba64le(band);
                } else {
                    self.exposure.apply_rgba64le(band);
                }
            }
            scale(&mut self.rgb_to_output, &rgb, &mut out, true, false)?;
        }
        if std::time::Instant::now() >= deadline {
            return Err(DecodeError::Cancelled);
        }
        out.set_color_space(Space::BT2020NCL);
        out.set_color_range(Range::MPEG);
        out.set_color_primaries(Primaries::BT2020);
        out.set_color_transfer_characteristic(expected);
        Ok(out)
    }
}
/// The exact source validation is shared between native Deliver and SDR reference preview.
fn checked_source_frame(
    source: &mut VideoDecoder,
    signal: HdrSignal,
    time_us: i64,
    size: (u32, u32),
    deadline: Option<std::time::Instant>,
) -> Result<(&ff::frame::Video, i64, TransferCharacteristic), DecodeError> {
    // Matroska and some camera containers round a CFR timestamp to the nearest stream
    // tick (e.g. frame 1 at 24 fps is 42 ms, not 41.666 ms). Native export must not
    // duplicate the preceding frame merely because of sub-millisecond rounding.
    let tb = source.time_base;
    let half_tick =
        (i64::from(tb.numerator()) * 1_000_000 / i64::from(tb.denominator()).max(1) / 2)
            .clamp(0, 1000);
    let expired = || deadline.is_some_and(|d| std::time::Instant::now() >= d);
    source.advance_with_cancel(
        time_us.saturating_add(half_tick),
        1,
        None,
        deadline.map(|_| &expired as &dyn Fn() -> bool),
    )?;
    let (decoded, pts) = source
        .best
        .as_ref()
        .or(source.ahead.as_ref())
        .ok_or(DecodeError::NoFrame)?;
    if (decoded.width(), decoded.height()) != size {
        return Err(refused("source and output dimensions must match"));
    }
    let mut aspect = decoded.aspect_ratio();
    if aspect.numerator() == 0 {
        aspect = source.decoder.aspect_ratio();
    }
    if aspect.numerator() > 0
        && aspect.denominator() > 0
        && aspect.numerator() != aspect.denominator()
    {
        return Err(refused(
            "native HDR currently requires square source pixels",
        ));
    }
    if !matches!(
        decoded.format(),
        Pixel::YUV420P10LE
            | Pixel::YUV422P10LE
            | Pixel::YUV444P10LE
            | Pixel::YUV420P12LE
            | Pixel::YUV422P12LE
            | Pixel::YUV444P12LE
            | Pixel::YUV420P16LE
            | Pixel::YUV422P16LE
            | Pixel::YUV444P16LE
            | Pixel::P010LE
            | Pixel::P210LE
    ) {
        return Err(refused("native 10-bit or higher YUV source required"));
    }
    let transfer = if decoded.color_transfer_characteristic() == TransferCharacteristic::Unspecified
    {
        source.decoder.color_transfer_characteristic()
    } else {
        decoded.color_transfer_characteristic()
    };
    let primaries = if decoded.color_primaries() == Primaries::Unspecified {
        source.decoder.color_primaries()
    } else {
        decoded.color_primaries()
    };
    let space = if decoded.color_space() == Space::Unspecified {
        source.decoder.color_space()
    } else {
        decoded.color_space()
    };
    let range = if decoded.color_range() == Range::Unspecified {
        source.decoder.color_range()
    } else {
        decoded.color_range()
    };
    let expected = match signal {
        HdrSignal::Pq => TransferCharacteristic::SMPTE2084,
        HdrSignal::Hlg => TransferCharacteristic::ARIB_STD_B67,
    };
    if transfer != expected
        || primaries != Primaries::BT2020
        || space != Space::BT2020NCL
        || range != Range::MPEG
    {
        return Err(refused(&format!("expected matching {expected:?}, BT.2020 NCL, limited range; source tags are {transfer:?}, {primaries:?}, {space:?}, {range:?}")));
    }
    validate_plane_layout(decoded)?;
    Ok((decoded, *pts, expected))
}
/// A low-resolution, SDR tone-mapped reference of a native HDR grade, not an HDR monitor.
/// The signal tag denotes the *source*; the returned RGBA is explicitly display SDR.
#[derive(Debug)]
pub struct NativeHdrPreview {
    pub frame: crate::Frame,
    pub signal: HdrSignal,
    pub source_size: (u32, u32),
}
pub const PREVIEW_MAX_WIDTH: u32 = 1280;
pub const PREVIEW_MAX_HEIGHT: u32 = 720;
const PREVIEW_SOURCE_PIXELS: i64 = 16_777_216;
const NATIVE_SOURCE_PIXELS: i64 = 33_554_432;
const MAX_HDR_SIDE: u32 = 8192;
const PREVIEW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

fn preview_size((w, h): (u32, u32)) -> (u32, u32) {
    if w <= PREVIEW_MAX_WIDTH && h <= PREVIEW_MAX_HEIGHT {
        return (w, h);
    }
    if u64::from(w) * u64::from(PREVIEW_MAX_HEIGHT) > u64::from(h) * u64::from(PREVIEW_MAX_WIDTH) {
        (
            PREVIEW_MAX_WIDTH,
            ((u64::from(h) * u64::from(PREVIEW_MAX_WIDTH) / u64::from(w)) as u32).max(1),
        )
    } else {
        (
            ((u64::from(w) * u64::from(PREVIEW_MAX_HEIGHT) / u64::from(h)) as u32).max(1),
            PREVIEW_MAX_HEIGHT,
        )
    }
}

/// Decode one original, matching HDR video frame with two CPU threads, ≤16 Mi source pixels,
/// ≤1280×720 output, local-only bounded probe and an 8-second cooperative frame/read deadline. The
/// preview is scaled in high-depth encoded RGB, then uses the same native grade as Deliver
/// before the ordinary SDR tone map (so it is a color reference, not exact output raster).
pub fn preview_native_hdr(
    path: &Path,
    time_us: i64,
    signal: HdrSignal,
    grade: HdrGrade,
    master_exposure: i16,
) -> Result<NativeHdrPreview, DecodeError> {
    if time_us < 0 || !grade.is_valid() || !(-400..=400).contains(&master_exposure) {
        return Err(refused("invalid reference frame position or grade"));
    }
    let deadline = std::time::Instant::now() + PREVIEW_TIMEOUT;
    let input = open_hdr_input(path)?;
    if std::time::Instant::now() >= deadline {
        return Err(DecodeError::Cancelled);
    }
    if input.duration() > 0 && time_us > input.duration() {
        return Err(refused(
            "reference position exceeds original media duration",
        ));
    }
    let mut source =
        VideoDecoder::from_input(path, false, input, Some((2, PREVIEW_SOURCE_PIXELS)))?;
    let size = (source.decoder.width(), source.decoder.height());
    validate_size(size, PREVIEW_SOURCE_PIXELS)?;
    let (decoded, pts, _) =
        checked_source_frame(&mut source, signal, time_us, size, Some(deadline))?;
    if std::time::Instant::now() >= deadline {
        return Err(DecodeError::Cancelled);
    }
    let (w, h) = preview_size(size);
    let mut rgb = ff::frame::Video::new(Pixel::RGBA64LE, w, h);
    scale(&mut None, decoded, &mut rgb, false, true)?;
    let transform = if grade.is_identity() {
        None
    } else {
        Some(
            PreparedHdrGrade::new(signal, grade, master_exposure)
                .ok_or_else(|| refused("invalid reference grade"))?,
        )
    };
    let exposure = HdrExposure::new(signal, master_exposure);
    let mapping = match signal {
        HdrSignal::Pq => picasso_color::HdrMapping::Pq,
        HdrSignal::Hlg => picasso_color::HdrMapping::Hlg,
    };
    if rgb.planes() == 0 {
        return Err(refused("reference RGB allocation failed"));
    }
    let stride = rgb.stride(0);
    let bytes = rgb.data_mut(0);
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    let mut row = Vec::new();
    for y in 0..h as usize {
        if std::time::Instant::now() >= deadline {
            return Err(DecodeError::Cancelled);
        }
        let band = checked_row_mut(bytes, y, stride, w as usize * 8)?;
        if let Some(t) = &transform {
            t.apply_rgba64le(band);
        } else {
            exposure.apply_rgba64le(band);
        }
        picasso_color::map_rgba64le_to_sdr(band, mapping, &mut row);
        rgba.extend_from_slice(&row);
    }
    Ok(NativeHdrPreview {
        frame: crate::Frame {
            width: w,
            height: h,
            pts_us: pts,
            rgba,
        },
        signal,
        source_size: size,
    })
}

/// Bounded local-only probe through the safe ffmpeg-next dictionary interface. The probe
/// has byte/analysis-duration limits; the subsequent frame read checks a wall clock deadline.
fn open_hdr_input(path: &Path) -> Result<ff::format::context::Input, DecodeError> {
    // Refuse UNC even if ordinary network-backed editing was explicitly enabled. Check
    // spelling before metadata so native HDR does not probe a remote credential endpoint.
    if path
        .to_str()
        .is_none_or(|p| p.starts_with("//") || p.starts_with("\\"))
    {
        return Err(refused("native HDR requires a regular local video file"));
    }
    crate::guard(path)?;
    crate::init();
    let mut options = ff::Dictionary::new();
    options.set("protocol_whitelist", "file");
    options.set("format_whitelist", "mov,matroska,webm,mxf,mpegts,avi,hevc");
    options.set("formatprobesize", "5000000");
    options.set("probesize", "5000000");
    options.set("analyzeduration", "3000000");
    options.set("enable_drefs", "0");
    options.set("use_absolute_path", "0");
    ff::format::input_with_dictionary(path, options).map_err(|e| DecodeError::Open(e.to_string()))
}
fn validate_size((w, h): (u32, u32), limit: i64) -> Result<(), DecodeError> {
    if w == 0
        || h == 0
        || w > MAX_HDR_SIDE
        || h > MAX_HDR_SIDE
        || u64::from(w) * u64::from(h) > limit as u64
    {
        return Err(refused(
            "native HDR dimensions exceed allowed pixel or side limit",
        ));
    }
    Ok(())
}
/// ffmpeg-next exposes strides as usize, including a signed negative line size cast to
/// a huge number. Reject unsupported layouts before constructing slices or scaling.
fn validate_plane_layout(frame: &ff::frame::Video) -> Result<(), DecodeError> {
    let expected = match frame.format() {
        Pixel::RGBA64LE => 1,
        Pixel::P010LE | Pixel::P210LE => 2,
        _ => 3,
    };
    if frame.planes() < expected {
        return Err(refused("native HDR plane allocation failed"));
    }
    let max_stride = frame.width() as usize * 8 + 4096;
    if (0..expected).any(|p| frame.stride(p) == 0 || frame.stride(p) > max_stride) {
        return Err(refused("invalid native HDR plane layout"));
    }
    Ok(())
}
fn row_range(y: usize, stride: usize, width: usize) -> Result<std::ops::Range<usize>, DecodeError> {
    if width > stride {
        return Err(refused("invalid native HDR plane stride"));
    }
    let at = y
        .checked_mul(stride)
        .ok_or_else(|| refused("plane offset overflow"))?;
    let end = at
        .checked_add(width)
        .ok_or_else(|| refused("plane width overflow"))?;
    Ok(at..end)
}
fn checked_row(data: &[u8], y: usize, stride: usize, width: usize) -> Result<&[u8], DecodeError> {
    data.get(row_range(y, stride, width)?)
        .ok_or_else(|| refused("short native HDR plane"))
}
fn checked_row_mut(
    data: &mut [u8],
    y: usize,
    stride: usize,
    width: usize,
) -> Result<&mut [u8], DecodeError> {
    data.get_mut(row_range(y, stride, width)?)
        .ok_or_else(|| refused("short native HDR plane"))
}
fn refused(reason: &str) -> DecodeError {
    DecodeError::Refused(format!("Native HDR: {reason}"))
}
fn scale(
    cache: &mut Option<Scaler>,
    input: &ff::frame::Video,
    output: &mut ff::frame::Video,
    source_full: bool,
    dest_full: bool,
) -> Result<(), DecodeError> {
    validate_plane_layout(input)?;
    validate_plane_layout(output)?;
    let size = (input.width(), input.height());
    let same = cache.as_ref().is_some_and(|s| {
        s.input().format == input.format()
            && s.output().format == output.format()
            && s.input().width == size.0
            && s.input().height == size.1
            && s.output().width == output.width()
            && s.output().height == output.height()
    });
    if !same {
        let mut scaler = Scaler::get(
            input.format(),
            size.0,
            size.1,
            output.format(),
            output.width(),
            output.height(),
            Flags::BICUBIC | Flags::ACCURATE_RND,
        )?;
        crate::hw::set_hdr_scaler_colorspace(&mut scaler, source_full, dest_full)
            .map_err(DecodeError::Refused)?;
        *cache = Some(scaler);
    }
    cache
        .as_mut()
        .ok_or(DecodeError::NoFrame)?
        .run(input, output)?;
    Ok(())
}
