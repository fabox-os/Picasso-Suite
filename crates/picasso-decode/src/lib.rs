//! Reads video files through FFmpeg (Agents.md: "Decode: ffmpeg-next"). Native only; the browser
//! build has no FFmpeg. Times are whole microseconds (`i64`), never floating-point seconds.

pub mod audio;
pub mod hw;
pub mod hdr_native;
pub mod raw;

use std::path::{Path, PathBuf};
use std::sync::Once;

use ff::format::{context::Input, Pixel};
use ff::media::Type;
use ff::software::scaling::{context::Context as Scaler, flag::Flags};
use ffmpeg_next as ff;
use thiserror::Error;

/// Microseconds in a second, FFmpeg's own `AV_TIME_BASE`.
pub(crate) const MICROS: i64 = 1_000_000;

#[derive(Debug, Error)]
pub enum DecodeError {
    #[error("could not read the file: {0}")]
    Open(String),
    #[error("{0}")]
    Refused(String),
    #[error("the file has no video")]
    NoVideo,
    #[error("the file has no sound")]
    NoAudio,
    #[error("could not decode: {0}")]
    Decode(String),
    #[error("there is no frame at that time")]
    NoFrame,
    /// A newer picture was asked for while this one was being decoded ([`Scrub::cancel`]).
    #[error("the picture was not wanted any more")]
    Cancelled,
}

impl From<ff::Error> for DecodeError {
    fn from(e: ff::Error) -> Self {
        Self::Decode(e.to_string())
    }
}

/// What a file contains.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaInfo {
    pub width: u32,
    pub height: u32,
    /// Frame rate as a fraction (frames, seconds).
    pub fps: (u32, u32),
    /// Length in microseconds; `None` when the container does not say.
    pub duration_us: Option<i64>,
    pub video_codec: String,
    pub audio_codec: Option<String>,
    /// Explicit stream transfer tag, for choosing a native HDR Deliver mode; not certification
    /// that every decoded frame or the source bit depth qualifies for native HDR.
    pub hdr_signal: Option<picasso_color::HdrSignal>,
    /// The video codec's profile ("High", "Main 10"), when the codec has profiles.
    pub profile: Option<String>,
    /// Its level ("4.0", "5.1"), read from the codec's configuration in the file.
    pub level: Option<String>,
    /// The start timecode the file carries ("01:00:00:00"), when it has one.
    pub timecode: Option<String>,
    /// Whether the pictures are not a fixed time apart (a phone or a screen recording): the rate
    /// the file is made to run at differs from the average one by more than a few percent. A copy
    /// of such a file at one rate would not have its pictures at the original's times.
    pub variable_frame_rate: bool,
}

impl MediaInfo {
    /// The codec as editors show it: "H.264 High L4.0", "H.265 Main L5.1", "VP9".
    pub fn codec_label(&self) -> String {
        let name = match self.video_codec.as_str() {
            "h264" => "H.264".to_string(),
            "hevc" => "H.265".to_string(),
            "prores" => "Apple ProRes".to_string(),
            "av1" => "AV1".to_string(),
            "vp9" => "VP9".to_string(),
            "vp8" => "VP8".to_string(),
            "mpeg4" => "MPEG-4".to_string(),
            "mjpeg" => "Motion JPEG".to_string(),
            other => other.to_uppercase(),
        };
        let mut label = name;
        if let Some(p) = &self.profile {
            label.push(' ');
            label.push_str(p);
        }
        if let Some(l) = &self.level {
            label.push_str(" L");
            label.push_str(l);
        }
        if let Some(signal)=self.hdr_signal {
            label.push_str(match signal{picasso_color::HdrSignal::Pq=>" / PQ tag",picasso_color::HdrSignal::Hlg=>" / HLG tag"});
        }
        label
    }
}

/// A readable name for a codec profile (`H264(High10)` is "High 10").
fn profile_name(profile: ff::codec::Profile) -> Option<String> {
    use ff::codec::Profile;
    let text = match profile {
        Profile::Unknown | Profile::Reserved => return None,
        other => format!("{other:?}"),
    };
    // "H264(ConstrainedBaseline)" -> "Constrained Baseline".
    let inner = text
        .split_once('(')
        .map_or(text.as_str(), |(_, rest)| rest.trim_end_matches(')'));
    let mut out = String::new();
    for (i, c) in inner.chars().enumerate() {
        let after_letter = out.chars().last().is_some_and(|p: char| p.is_alphabetic());
        if i > 0 && ((c.is_uppercase() && after_letter) || (c.is_ascii_digit() && after_letter)) {
            out.push(' ');
        }
        out.push(c);
    }
    (!out.is_empty()).then_some(out)
}

/// The level of an H.264 or H.265 stream, from its configuration record in the file (`avcC` or
/// `hvcC`), which sits near the start or the end of an MP4 or QuickTime file.
fn level_of(path: &Path, codec: &str) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    const PART: u64 = 4 << 20;
    let (tag, at): (&[u8], usize) = match codec {
        "h264" => (b"avcC", 3),
        "hevc" => (b"hvcC", 12),
        _ => return None,
    };
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut found = None;
    for start in [0, size.saturating_sub(PART)] {
        if file.seek(SeekFrom::Start(start)).is_err() {
            continue;
        }
        let mut buf = Vec::new();
        if (&mut file).take(PART).read_to_end(&mut buf).is_err() {
            continue;
        }
        if let Some(i) = buf.windows(4).position(|w| w == tag) {
            // The record starts after the four letters.
            found = buf.get(i + 4 + at).copied();
            if found.is_some() {
                break;
            }
        }
    }
    let idc = found.filter(|v| *v > 0)?;
    Some(if codec == "hevc" {
        // H.265 levels are 30 times the level: 153 is 5.1.
        let tenths = u32::from(idc) / 3;
        format!("{}.{}", tenths / 10, tenths % 10)
    } else {
        format!("{}.{}", idc / 10, idc % 10)
    })
}

/// One decoded picture, 8-bit RGBA.
#[derive(Clone, Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Presentation time in microseconds.
    pub pts_us: i64,
    pub rgba: Vec<u8>,
}

/// Anything that can give the picture at a time (Agents.md: `FrameProvider`).
pub trait FrameProvider {
    fn frame_at(&mut self, pts_us: i64) -> Result<Frame, DecodeError>;
}

pub(crate) fn init() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if let Err(e) = ff::init() {
            tracing::error!("ffmpeg did not start: {e}");
        }
        ff::util::log::set_level(ff::util::log::Level::Error);
    });
}

/// Why a media path must not be opened on its own, or `None` when it is an ordinary file path.
///
/// Project files and Resolve files carry media paths, and a file from someone else must not be
/// able to make the program reach out:
/// - FFmpeg reads `http://...`, `ftp:`, `concat:`, `pipe:`, `subfile,...` and the like as protocols
///   and not as file names, so those are refused;
/// - on Windows, touching `\server\share` sends the user's login hash to that server, so network
///   paths are refused unless `PICASSO_ALLOW_NETWORK_MEDIA` is set. Mapped drive letters are fine.
pub fn refuse_path(path: &str) -> Option<String> {
    let p = path.trim_start();
    let scheme_len = p
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        .count();
    // One letter before the colon is a drive (`C:`); more is a protocol.
    if p.as_bytes().get(scheme_len) == Some(&b':') && scheme_len > 1 {
        return Some(format!(
            "{}: is a network or special address, not a file on this computer",
            &p[..scheme_len]
        ));
    }
    if p.starts_with("subfile,") {
        return Some("special FFmpeg addresses are not opened".to_string());
    }
    if (p.starts_with("\\\\") || p.starts_with("//"))
        && std::env::var_os("PICASSO_ALLOW_NETWORK_MEDIA").is_none()
    {
        return Some(
            "network paths are not opened automatically (set PICASSO_ALLOW_NETWORK_MEDIA=1 to allow them)".to_string(),
        );
    }
    None
}

fn guard(path: &Path) -> Result<(), DecodeError> {
    let name=path.to_str().ok_or_else(||DecodeError::Refused("unsupported media path encoding".into()))?;
    if name.contains('\0'){return Err(DecodeError::Refused("invalid media path".into()));}
    if let Some(why)=refuse_path(name){return Err(DecodeError::Refused(why));}
    let metadata=std::fs::metadata(path).map_err(|e|DecodeError::Open(e.to_string()))?;
    if !metadata.is_file(){return Err(DecodeError::Refused("media must be a regular file, not a directory, pipe or device".into()));}
    Ok(())
}

/// Bounded local still/media byte read; a saved project cannot hang on a named pipe or device.
pub fn read_bounded_local(path: &Path, max_bytes: u64) -> Result<Vec<u8>, DecodeError> {
    use std::io::Read;
    guard(path)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)] {
        use std::os::unix::fs::OpenOptionsExt;
        // A FIFO swapped in after metadata inspection cannot block the application.
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file=options.open(path).map_err(|e| DecodeError::Open(e.to_string()))?;
    let metadata=file.metadata().map_err(|e| DecodeError::Open(e.to_string()))?;
    if !metadata.is_file() || metadata.len()>max_bytes {
        return Err(DecodeError::Refused("media exceeds the bounded regular-file read".into()));
    }
    let mut bytes=Vec::new();
    file.take(max_bytes.saturating_add(1)).read_to_end(&mut bytes).map_err(|e|DecodeError::Open(e.to_string()))?;
    if bytes.len() as u64>max_bytes {return Err(DecodeError::Refused("media exceeds the bounded regular-file read".into()));}
    Ok(bytes)
}

mod imf;
pub use imf::{is_imf_cpl, validate_imf_cpl};

fn open(path: &Path) -> Result<Input, DecodeError> {
    guard(path)?;
    init();
    let mut options = ff::Dictionary::new();
    options.set("formatprobesize", &imf::PROBE_BYTES.to_string());
    if imf::is_imf_cpl(path) {
        let safe = imf::validate_imf_cpl(path)
            .map_err(|e| DecodeError::Refused(format!("IMF package: {e}")))?;
        options.set("protocol_whitelist", "file");
        options.set("format_whitelist", "imf,mxf");
        return ff::format::input_with_dictionary(&safe, options)
            .map_err(|e| DecodeError::Open(e.to_string()));
    }
    // A project may choose ordinary local media but not a demuxer that interprets a file as
    // an instruction to fetch URLs or open arbitrary additional filesystem paths.
    options.set("protocol_whitelist","file");
    options.set("format_whitelist","mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mxf,mpegts,mpegtsraw,mpeg,mpegvideo,asf,asf_o,flv,ogg,dv,aac,mp3,flac,wav,aiff,caf,ac3,eac3,dts,dtshd,h264,hevc,av1,vc1,yuv4mpegpipe,gif,png_pipe,jpeg_pipe,webp_pipe,bmp_pipe,tiff_pipe");
    options.set("enable_drefs","0");
    options.set("use_absolute_path","0");
    ff::format::input_with_dictionary(path, options).map_err(|e| DecodeError::Open(e.to_string()))
}

fn rational(r: ff::Rational) -> (u32, u32) {
    (
        u32::try_from(r.numerator()).unwrap_or(0),
        u32::try_from(r.denominator()).unwrap_or(1).max(1),
    )
}

/// Reads the metadata of a file without decoding it.
pub fn probe(path: &Path) -> Result<MediaInfo, DecodeError> {
    let input = open(path)?;
    let video = input
        .streams()
        .best(Type::Video)
        .ok_or(DecodeError::NoVideo)?;
    let ctx = ff::codec::context::Context::from_parameters(video.parameters())?;
    let codec_name = ctx.id().name().to_string();
    let decoder = ctx.decoder().video()?;
    let profile = profile_name(decoder.profile());
    let fps = {
        let r = rational(video.avg_frame_rate());
        if r.0 == 0 {
            rational(video.rate())
        } else {
            r
        }
    };
    let variable_frame_rate = {
        let (avg, base) = (rational(video.avg_frame_rate()), rational(video.rate()));
        avg.0 > 0 && base.0 > 0 && {
            let (a, b) = (
                f64::from(avg.0) / f64::from(avg.1),
                f64::from(base.0) / f64::from(base.1),
            );
            (a - b).abs() / b > 0.03
        }
    };
    let duration = input.duration();
    // A camera writes its start timecode in the video stream's metadata (the `tmcd` track of a
    // QuickTime file); some containers keep it on the file instead.
    let stream_timecode = video.metadata().get("timecode").map(str::to_string);
    let timecode = stream_timecode.or_else(|| input.metadata().get("timecode").map(str::to_string));
    Ok(MediaInfo {
        width: decoder.width(),
        height: decoder.height(),
        fps,
        duration_us: (duration > 0).then_some(duration),
        level: level_of(path, &codec_name),
        profile,
        video_codec: codec_name,
        hdr_signal: match decoder.color_transfer_characteristic(){
            ff::util::color::TransferCharacteristic::SMPTE2084=>Some(picasso_color::HdrSignal::Pq),
            ff::util::color::TransferCharacteristic::ARIB_STD_B67=>Some(picasso_color::HdrSignal::Hlg),
            _=>None,
        },
        timecode,
        variable_frame_rate,
        audio_codec: input.streams().best(Type::Audio).and_then(|a| {
            ff::codec::context::Context::from_parameters(a.parameters())
                .ok()
                .map(|c| c.id().name().to_string())
        }),
    })
}

/// A key frame this much earlier than the picture asked for is worth showing on its own: the
/// pictures between them take longer than that to decode.
const PREVIEW_GAP_US: i64 = 250_000;

/// What dragging the playhead needs of a read ([`VideoDecoder::frame_at_scrub`]): the decoder
/// seeks to the key frame before the picture asked for and decodes forward, which on video with
/// few key frames takes long enough that a newer request is waiting by the end.
pub struct Scrub<'a> {
    /// Asked between packets: when it says yes, the read stops with [`DecodeError::Cancelled`].
    /// The decoder stays where it got to, so the next read goes on from there when it can.
    pub cancel: &'a dyn Fn() -> bool,
    /// Gets the key frame the read started from, as soon as it is decoded, when the picture
    /// asked for is far after it: something to show while the rest is decoded.
    pub preview: &'a mut dyn FnMut(Frame),
}

/// Pictures read at the start of a trial before it counts: the first ones after opening carry
/// the decoder's start-up.
const TRIAL_SKIP: u32 = 5;
/// Pictures each way is timed over.
const TRIAL_PICTURES: u32 = 30;
/// A card this fast (ms a picture, read and converted) is kept without trying the processor.
const CARD_FAST_MS: f64 = 6.0;
/// The processor is kept only when it is this much faster than the card (it uses more power).
const PROCESSOR_MARGIN: f64 = 0.85;

/// Which way each file decodes faster, learnt while it played (true: the graphics card), so it
/// is learnt once a run.
static FASTER: std::sync::Mutex<Option<std::collections::HashMap<PathBuf, bool>>> =
    std::sync::Mutex::new(None);

fn faster_way(path: &Path) -> Option<bool> {
    let known = FASTER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    known.as_ref()?.get(path).copied()
}

fn learn_faster_way(path: &Path, card: bool) {
    let mut known = FASTER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    known
        .get_or_insert_with(Default::default)
        .insert(path.to_path_buf(), card);
}

/// What a [`Trial`] says after a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TrialStep {
    /// Still timing.
    Timing,
    /// The card was timed and is slow: time the processor now.
    TryProcessor,
    /// Decided: the card (true) or the processor.
    Use(bool),
}

/// Times how long the pictures of a file take while it plays, first on the graphics card and,
/// when that is slow, on the processor, to keep the faster way. Copying a picture off the card
/// costs more on some systems (Direct3D 11 on Windows, 10-bit pictures above all) than decoding
/// it on a processor with many cores; on others the card is far ahead.
#[derive(Clone, Debug, Default)]
struct Trial {
    /// The card's time, ms a picture, once measured.
    card_ms: Option<f64>,
    sum_ms: f64,
    count: u32,
}

impl Trial {
    /// Counts one picture read while playing forward, `ms` long, read the way `on_card` says.
    fn record(&mut self, ms: f64, on_card: bool) -> TrialStep {
        self.count += 1;
        if self.count <= TRIAL_SKIP {
            return TrialStep::Timing;
        }
        self.sum_ms += ms;
        if self.count < TRIAL_SKIP + TRIAL_PICTURES {
            return TrialStep::Timing;
        }
        let average = self.sum_ms / f64::from(TRIAL_PICTURES);
        (self.count, self.sum_ms) = (0, 0.0);
        if on_card {
            if average <= CARD_FAST_MS {
                return TrialStep::Use(true);
            }
            self.card_ms = Some(average);
            return TrialStep::TryProcessor;
        }
        let card = self.card_ms.unwrap_or(f64::INFINITY);
        TrialStep::Use(average >= card * PROCESSOR_MARGIN)
    }
}

/// Whether a card decoder for this codec is on this machine. It is asked on a context of its own,
/// so the context the file is decoded with is left for the processor when the file stays there.
fn card_decoder_exists(params: &ff::codec::parameters::Parameters) -> bool {
    let Ok(mut probe) = ff::codec::context::Context::from_parameters(params.clone()) else {
        return false;
    };
    hw::attach(&mut probe)
}

/// Decodes the pictures of one file, on request.
pub struct VideoDecoder {
    path: PathBuf,
    /// The pictures come from the graphics card ([`hw`]).
    on_card: bool,
    /// Whether hardware decoding was asked for when the file was opened.
    asked: bool,
    /// Whether this file fell back from the graphics card to the processor (a hardware read
    /// error, or the speed trial choosing the processor). Stays false when the file was never
    /// on the card (user switched hardware decoding off, or no card decoder available).
    fell_back: bool,
    input: Input,
    stream: usize,
    decoder: ff::decoder::Video,
    time_base: ff::Rational,
    /// The last picture at or before the time asked for, kept so playing forward needs no seek.
    best: Option<(ff::frame::Video, i64)>,
    /// The first picture after it.
    ahead: Option<(ff::frame::Video, i64)>,
    /// The end of the file was read and the decoder drained: nothing more comes until a seek.
    at_end: bool,
    /// The converter to RGBA, kept while the pictures keep their format and size.
    scaler: Option<Scaler>,
    /// Timing the card against the processor while the file plays ([`Trial`]); `None` once
    /// decided, or when there is nothing to choose.
    trial: Option<Trial>,
    /// Whether the last read had to seek (it is not counted by the trial).
    sought: bool,
    /// The converter's output, kept so each picture is not written into a fresh allocation of
    /// several megabytes (which costs page faults, more of them on Windows).
    rgba: ff::frame::Video,
}

impl VideoDecoder {
    /// Opens the video of a file, decoding it on the graphics card when System Preferences says
    /// so and the card can.
    pub fn open(path: &Path) -> Result<Self, DecodeError> {
        Self::open_with(path, hw::hardware_decoding())
    }

    fn open_with(path: &Path, hardware: bool) -> Result<Self, DecodeError> {
        Self::from_input(path, hardware, open(path)?, None)
    }

    /// The optional native reference reader uses software decoding with explicit bounds.
    fn from_input(path: &Path, hardware: bool, input: Input, limits: Option<(usize,i64)>) -> Result<Self, DecodeError> {
        let (stream, params, time_base) = {
            let s = input
                .streams()
                .best(Type::Video)
                .ok_or(DecodeError::NoVideo)?;
            (s.index(), s.parameters(), s.time_base())
        };
        // A file found to decode faster on the processor stays there for the rest of the run.
        let learnt = if hardware { faster_way(path) } else { None };
        // The file was found to decode faster on the processor, and a card decoder is on this
        // machine: it is read on the processor although the card was asked for, and the caller
        // is told so. A machine without a card decoder, and a user who turned hardware decoding
        // off, are not a fallback: there the file was never on the card to begin with.
        let fell_back = hardware && learnt == Some(false) && card_decoder_exists(&params);
        let mut context = ff::codec::context::Context::from_parameters(params)?;
        let on_card = hardware && learnt != Some(false) && hw::attach(&mut context);
        // Decode on every core: pictures of a 1080p or 4K file do not arrive in time on one. The
        // card needs no threads, and each would hold more of its memory.
        context.set_threading(ff::threading::Config {
            kind: ff::threading::Type::Frame,
            count: if on_card { 1 } else { limits.map_or(0, |(threads,_)| threads) },
        });
        let decoder = if let Some((_,max_pixels))=limits {
            let codec=ff::codec::decoder::find(context.id()).ok_or(DecodeError::NoVideo)?;
            let mut opts=ff::Dictionary::new();
            opts.set("max_pixels",&max_pixels.to_string());
            context.decoder().open_as_with(codec,opts)?.video()?
        }else{context.decoder().video()?};
        Ok(Self {
            path: path.to_path_buf(),
            on_card,
            asked: hardware,
            fell_back,
            input,
            stream,
            decoder,
            time_base,
            best: None,
            ahead: None,
            at_end: false,
            scaler: None,
            trial: (on_card && learnt.is_none()).then(Trial::default),
            sought: false,
            rgba: ff::frame::Video::empty(),
        })
    }

    fn to_us(&self, pts: i64) -> i64 {
        let tb = self.time_base;
        pts.saturating_mul(i64::from(tb.numerator()))
            .saturating_mul(MICROS)
            / i64::from(tb.denominator()).max(1)
    }

    fn convert(
        &mut self,
        decoded: &ff::frame::Video,
        pts_us: i64,
        reduce: u32,
    ) -> Result<Frame, DecodeError> {
        // A proxy: the picture is made smaller while it is converted, which costs less than
        // converting it whole and scaling it afterwards.
        let reduce = reduce.max(1);
        let out_w = (decoded.width() / reduce).max(2);
        let out_h = (decoded.height() / reduce).max(2);
        use ff::util::color::{Primaries, Range, Space, TransferCharacteristic};
        let transfer = match decoded.color_transfer_characteristic() {
            TransferCharacteristic::Unspecified => self.decoder.color_transfer_characteristic(),
            value => value,
        };
        let primaries = match decoded.color_primaries() {
            Primaries::Unspecified => self.decoder.color_primaries(),
            value => value,
        };
        let space = match decoded.color_space() {
            Space::Unspecified => self.decoder.color_space(),
            value => value,
        };
        let range = match decoded.color_range() {
            Range::Unspecified => self.decoder.color_range(),
            value => value,
        };
        let mapping = hdr_mapping(transfer, primaries);
        let pixel = if mapping == picasso_color::HdrMapping::None {
            Pixel::RGBA
        } else {
            Pixel::RGBA64LE
        };
        let same = self.scaler.as_ref().is_some_and(|s| {
            let (input, output) = (s.input(), s.output());
            input.format == decoded.format()
                && input.width == decoded.width()
                && input.height == decoded.height()
                && output.format == pixel
                && output.width == out_w
                && output.height == out_h
        });
        if !same {
            let scaler = Scaler::get(
                decoded.format(),
                decoded.width(),
                decoded.height(),
                pixel,
                out_w,
                out_h,
                Flags::FAST_BILINEAR,
            )?;
            self.scaler = Some(scaler);
            self.rgba = ff::frame::Video::empty();
        }
        let scaler = self.scaler.as_mut().ok_or(DecodeError::NoFrame)?;
        // Frame-level metadata may change within a stream or only exist on the decoder.
        hw::set_scaler_colorspace(scaler, space, range == Range::JPEG, decoded.height());
        let rgba = &mut self.rgba;
        scaler.run(decoded, rgba)?;
        let (w, h) = (rgba.width() as usize, rgba.height() as usize);
        let stride = rgba.stride(0);
        let data = rgba.data(0);
        let row = w * if pixel == Pixel::RGBA64LE { 8 } else { 4 };
        let out = if stride == row {
            data.get(..row * h).ok_or(DecodeError::NoFrame)?.to_vec()
        } else {
            let mut out = Vec::with_capacity(row * h);
            for y in 0..h {
                let start = y * stride;
                out.extend_from_slice(data.get(start..start + row).ok_or(DecodeError::NoFrame)?);
            }
            out
        };
        // Preserve the HDR signal at 16 bits until after mapping to the SDR timeline.
        // SDR keeps the old byte-exact RGBA conversion.
        let out = if pixel == Pixel::RGBA64LE {
            let mut mapped = Vec::new();
            picasso_color::map_rgba64le_to_sdr(&out, mapping, &mut mapped);
            mapped
        } else {
            out
        };
        Ok(Frame {
            width: rgba.width(),
            height: rgba.height(),
            pts_us,
            rgba: out,
        })
    }
}

/// How the colours of a decoded picture are mapped to SDR BT.709, from its tags: HLG and PQ by
/// transfer characteristic (their primaries are BT.2020, as every HDR camera writes them), an SDR
/// picture tagged with BT.2020 primaries by gamut only.
fn hdr_mapping(
    transfer: ff::util::color::TransferCharacteristic,
    primaries: ff::util::color::Primaries,
) -> picasso_color::HdrMapping {
    use ff::util::color::{Primaries, TransferCharacteristic};
    use picasso_color::HdrMapping;
    match transfer {
        TransferCharacteristic::ARIB_STD_B67 => HdrMapping::Hlg,
        TransferCharacteristic::SMPTE2084 => HdrMapping::Pq,
        _ if primaries == Primaries::BT2020 => HdrMapping::WideGamut,
        _ => HdrMapping::None,
    }
}

impl FrameProvider for VideoDecoder {
    fn frame_at(&mut self, pts_us: i64) -> Result<Frame, DecodeError> {
        self.frame_at_reduced(pts_us, 1)
    }
}

impl VideoDecoder {
    /// The picture shown at `pts_us`: the last one that starts at or before it, made `reduce`
    /// times smaller on each side (1 is the whole picture). Asking for times that move forward a
    /// little each time decodes on from where it was; anything else seeks to the key frame before
    /// the time.
    ///
    /// If the graphics card fails, the file is opened again and decoded on the processor.
    pub fn frame_at_reduced(&mut self, pts_us: i64, reduce: u32) -> Result<Frame, DecodeError> {
        self.frame_at_with(pts_us, reduce, None)
    }

    /// `frame_at_reduced` for a playhead that is being dragged: it gives up as soon as `scrub`
    /// says a newer picture is wanted, and hands over the key frame it starts from on the way.
    pub fn frame_at_scrub(
        &mut self,
        pts_us: i64,
        reduce: u32,
        scrub: &mut Scrub<'_>,
    ) -> Result<Frame, DecodeError> {
        self.frame_at_with(pts_us, reduce, Some(scrub))
    }

    fn frame_at_with(
        &mut self,
        pts_us: i64,
        reduce: u32,
        scrub: Option<&mut Scrub<'_>>,
    ) -> Result<Frame, DecodeError> {
        let started = std::time::Instant::now();
        let read = self.read_or_fall_back(pts_us, reduce, scrub);
        if read.is_ok() && !self.sought {
            self.time_picture(started.elapsed().as_secs_f64() * 1000.0);
        }
        read
    }

    /// Counts a picture read while playing forward, and acts on what the trial says: the
    /// processor is tried, or the faster way is kept for this file. A change opens the file
    /// again; the next read seeks to its picture.
    fn time_picture(&mut self, ms: f64) {
        let on_card = self.on_card;
        let Some(step) = self.trial.as_mut().map(|t| t.record(ms, on_card)) else {
            return;
        };
        let reopen = |this: &Self, hardware: bool| {
            let asked = this.asked;
            Self::open_with(&this.path, hardware).map(|mut d| {
                d.asked = asked;
                d
            })
        };
        match step {
            TrialStep::Timing => {}
            TrialStep::TryProcessor => {
                let trial = self.trial.take();
                if let Ok(d) = reopen(self, false) {
                    *self = d;
                    self.fell_back = true;
                }
                self.trial = trial;
            }
            TrialStep::Use(card) => {
                let card_ms = self.trial.take().and_then(|t| t.card_ms);
                tracing::info!(
                    "{}: decoding on the {} (the card took {} ms a picture)",
                    self.path.display(),
                    if card { "graphics card" } else { "processor" },
                    card_ms
                        .map_or_else(|| format!("at most {CARD_FAST_MS}"), |m| format!("{m:.1}")),
                );
                learn_faster_way(&self.path, card);
                if card != self.on_card {
                    if let Ok(d) = reopen(self, true) {
                        *self = d;
                        self.fell_back = !card;
                    }
                }
            }
        }
    }

    fn read_or_fall_back(
        &mut self,
        pts_us: i64,
        reduce: u32,
        mut scrub: Option<&mut Scrub<'_>>,
    ) -> Result<Frame, DecodeError> {
        match self.read(pts_us, reduce, scrub.as_deref_mut()) {
            Err(e) if self.on_card && !matches!(e, DecodeError::Cancelled) => {
                tracing::warn!(
                    "hardware decoding of {} failed ({e}); decoding on the processor",
                    self.path.display()
                );
                let asked = self.asked;
                *self = Self::open_with(&self.path.clone(), false)?;
                // Still counts as opened with the setting on, so it is not opened again for it.
                self.asked = asked;
                self.fell_back = true;
                self.read(pts_us, reduce, scrub)
            }
            other => other,
        }
    }

    /// The time of the picture that `frame_at_reduced(pts_us, ..)` would answer with, when the
    /// decoder already holds it and needs to decode nothing more for it. A project that plays
    /// faster than its video (24 fps footage in a 60 fps project) asks for the same picture
    /// several times in a row; the caller can keep the answer it made and skip the conversion.
    pub fn held_picture_at(&self, pts_us: i64) -> Option<i64> {
        let target = pts_us.max(0);
        let (_, held) = self.best.as_ref()?;
        let (_, next) = self.ahead.as_ref()?;
        (*held <= target && target < *next).then_some(*held)
    }

    /// Whether System Preferences turned hardware decoding on or off since the file was opened,
    /// so it should be opened again.
    pub fn is_stale(&self) -> bool {
        self.asked != hw::hardware_decoding()
    }

    /// The file the decoder is reading. A caller uses it to tell when the file has switched
    /// (the optimised copy standing in for the original it was opened on) and the decoder must
    /// be reopened to read the new one.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether this file fell back from the graphics card to the processor (a hardware read
    /// error, or the speed trial choosing the processor).
    pub fn fell_back(&self) -> bool {
        self.fell_back
    }

    fn read(
        &mut self,
        pts_us: i64,
        reduce: u32,
        scrub: Option<&mut Scrub<'_>>,
    ) -> Result<Frame, DecodeError> {
        self.advance(pts_us, reduce, scrub)?;
        // Before the first picture of the file, show the first one.
        let from_best = self.best.is_some();
        let (frame, t) = self.best.take().or_else(|| self.ahead.take()).ok_or(DecodeError::NoFrame)?;
        let converted = self.convert(&frame, t, reduce);
        if from_best { self.best=Some((frame,t)); } else { self.ahead=Some((frame,t)); }
        converted
    }

    /// Advance the shared decoder to the requested native source picture without converting it.
    fn advance(&mut self, pts_us:i64, reduce:u32, scrub:Option<&mut Scrub<'_>>)->Result<(),DecodeError> {
        self.advance_with_cancel(pts_us, reduce, scrub, None)
    }

    fn advance_with_cancel(&mut self, pts_us:i64, reduce:u32, mut scrub:Option<&mut Scrub<'_>>, cancel:Option<&dyn Fn()->bool>)->Result<(),DecodeError> {
        let target = pts_us.max(0);
        let continuing = self
            .best
            .as_ref()
            .is_some_and(|(_, t)| target >= *t && target - *t <= 2 * MICROS);
        self.sought = !continuing;
        // Only a read that starts from a key frame has one to hand over.
        let mut preview_due = !continuing && scrub.is_some();
        if !continuing {
            // Jump to the key frame at or before the target, then decode forward.
            self.input.seek(target, ..target.saturating_add(1))?;
            self.decoder.flush();
            self.best = None;
            self.ahead = None;
            self.at_end = false;
        }
        // The picture that was already waiting.
        if let Some((frame, t)) = self.ahead.take() {
            if t <= target {
                self.best = Some((frame, t));
            } else {
                self.ahead = Some((frame, t));
            }
        }
        let mut decoded = ff::frame::Video::empty();
        let mut done = self.ahead.is_some();
        while !done {
            if cancel.is_some_and(|f| f()) || scrub.as_deref().is_some_and(|s| (s.cancel)()) {
                return Err(DecodeError::Cancelled);
            }
            if !self.at_end {
                let mut packet = ff::Packet::empty();
                match packet.read(&mut self.input) {
                    Ok(()) => {
                        if packet.stream() != self.stream {
                            continue;
                        }
                        self.decoder.send_packet(&packet)?;
                    }
                    Err(ff::Error::Eof) => {
                        // Once: the decoder then gives what it holds, and past the last
                        // picture the last one stays.
                        self.decoder.send_eof()?;
                        self.at_end = true;
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            let mut got = false;
            while self.decoder.receive_frame(&mut decoded).is_ok() {
                if cancel.is_some_and(|f|f()) { return Err(DecodeError::Cancelled); }
                got = true;
                // The best-effort time also covers streams whose pictures carry no time of their own.
                let t = self.to_us(decoded.timestamp().unwrap_or(0));
                // Pictures on the card are copied out at once: the card has few of them.
                let picture = if hw::on_card(&decoded) {
                    hw::download(&decoded)?
                } else {
                    // Moved, not copied: the decoder fills a fresh frame for the next picture.
                    std::mem::replace(&mut decoded, ff::frame::Video::empty())
                };
                if t <= target {
                    // The first picture after a seek is the key frame.
                    if preview_due && target - t > PREVIEW_GAP_US {
                        preview_due = false;
                        if let Some(s) = scrub.as_deref_mut() {
                            let key = self.convert(&picture, t, reduce)?;
                            (s.preview)(key);
                        }
                    }
                    self.best = Some((picture, t));
                } else {
                    self.ahead = Some((picture, t));
                    done = true;
                    break;
                }
            }
            if self.at_end && !got {
                done = true;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_an_error_not_a_crash() {
        assert!(matches!(
            probe(Path::new("this-file-does-not-exist.mp4")),
            Err(DecodeError::Open(_))
        ));
    }

    /// Makes a two-second test clip with the `ffmpeg` program; `None` when it is not installed.
    fn test_clip(name: &str) -> Option<std::path::PathBuf> {
        let path = std::env::temp_dir().join(name);
        let ok = std::process::Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=duration=2:size=320x180:rate=24")
            .args(["-pix_fmt", "yuv420p", "-g", "12"])
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        ok.then_some(path)
    }

    /// A test clip that carries a start timecode, as a camera writes it.
    fn test_clip_with_timecode(name: &str) -> Option<std::path::PathBuf> {
        let path = std::env::temp_dir().join(name);
        let ok = std::process::Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=duration=2:size=320x180:rate=24")
            .args(["-pix_fmt", "yuv420p", "-timecode", "01:00:00:00"])
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        ok.then_some(path)
    }

    #[test]
    fn the_start_timecode_is_read_from_the_file() -> Result<(), String> {
        let Some(path) = test_clip_with_timecode("picasso_decode_timecode.mp4") else {
            return Ok(());
        };
        let info = probe(&path).map_err(|e| e.to_string())?;
        assert_eq!(info.timecode.as_deref(), Some("01:00:00:00"));
        let _ = std::fs::remove_file(path);
        Ok(())
    }

    #[test]
    fn ten_bit_hlg_source_is_mapped_before_byte_quantization() -> Result<(), String> {
        hdr10_fixture("arib-std-b67", picasso_color::HdrMapping::Hlg)
    }

    #[test]
    fn ten_bit_pq_source_is_mapped_before_byte_quantization() -> Result<(), String> {
        hdr10_fixture("smpte2084", picasso_color::HdrMapping::Pq)
    }

    fn hdr10_fixture(transfer: &str, mapping: picasso_color::HdrMapping) -> Result<(), String> {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let path = std::env::temp_dir().join(format!(
            "picasso_hdr10_{transfer}_{}.mkv",
            std::process::id()
        ));
        let (w, h) = (64usize, 16usize);
        // A 10-bit limited-range luma ramp with neutral chroma. Adjacent signal values
        // that would be combined by RGBA8 before tone mapping must retain their differences.
        let mut raw = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                raw.extend(((64 + x * 12) as u16).to_le_bytes());
            }
        }
        for _ in 0..2 * w * h {
            raw.extend(512u16.to_le_bytes());
        }
        let child = Command::new("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "yuv444p10le",
                "-s",
                "64x16",
                "-r",
                "1",
                "-i",
                "pipe:0",
                "-frames:v",
                "1",
                "-vf",
                &format!(
                    "setparams=color_trc={transfer}:color_primaries=bt2020:colorspace=bt2020nc"
                ),
                "-c:v",
                "ffv1",
                "-color_trc",
                transfer,
                "-color_primaries",
                "bt2020",
                "-colorspace",
                "bt2020nc",
                "-color_range",
                "tv",
            ])
            .arg(&path)
            .stdin(Stdio::piped())
            .spawn();
        // As the other tests that make clips: nothing to check where the program is not installed.
        let mut child = match child {
            Ok(child) => child,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.to_string()),
        };
        child
            .stdin
            .take()
            .ok_or("pipe unavailable")?
            .write_all(&raw)
            .map_err(|e| e.to_string())?;
        if !child.wait().map_err(|e| e.to_string())?.success() {
            return Err("FFV1 fixture creation failed".into());
        }
        let result = (|| {
            let mut decoder = VideoDecoder::open_with(&path, false).map_err(|e| e.to_string())?;
            let frame = decoder.frame_at(0).map_err(|e| e.to_string())?;
            assert_eq!(
                decoder
                    .scaler
                    .as_ref()
                    .ok_or("missing scaler")?
                    .output()
                    .format,
                Pixel::RGBA64LE
            );
            let mut last = 0;
            for x in 0..w {
                let got = frame.rgba[x * 4];
                let signal = (x * 12) as f32 / 876.0;
                let want = picasso_color::map_to_sdr([signal; 3], mapping)[0] * 255.0;
                assert!(
                    (f32::from(got) - want).abs() <= 3.0,
                    "x={x}: {got} vs {want}"
                );
                assert!(got >= last);
                last = got;
            }
            assert!(last > 15);
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        result
    }

    /// A grey test clip, tagged HLG / BT.2020 when `hlg` is set.
    fn grey_clip(name: &str, hlg: bool) -> Option<std::path::PathBuf> {
        let path = std::env::temp_dir().join(name);
        let mut cmd = std::process::Command::new("ffmpeg");
        cmd.args(["-y", "-v", "error", "-f", "lavfi", "-i"])
            .arg("color=c=0x808080:duration=1:size=64x64:rate=24")
            .args(["-pix_fmt", "yuv420p"]);
        if hlg {
            // the frames carry the tags; the encoder writes them into the file from there
            cmd.args([
                "-vf",
                "setparams=color_trc=arib-std-b67:color_primaries=bt2020",
            ])
            .args(["-colorspace", "bt2020nc"]);
        }
        let ok = cmd.arg(&path).status().is_ok_and(|s| s.success());
        ok.then_some(path)
    }

    #[test]
    fn hlg_pictures_are_mapped_to_sdr_and_untagged_ones_are_not() -> Result<(), String> {
        let (Some(plain), Some(hlg)) = (
            grey_clip("picasso_decode_grey_plain.mp4", false),
            grey_clip("picasso_decode_grey_hlg.mp4", true),
        ) else {
            return Ok(());
        };
        let a = VideoDecoder::open(&plain)
            .map_err(|e| e.to_string())?
            .frame_at(0)
            .map_err(|e| e.to_string())?;
        let b = VideoDecoder::open(&hlg)
            .map_err(|e| e.to_string())?
            .frame_at(0)
            .map_err(|e| e.to_string())?;
        let mid = (a.width as usize / 2 + a.height as usize / 2 * a.width as usize) * 4;
        // the same grey signal, shown differently once it is read as HLG
        assert!(
            (i32::from(a.rgba[mid]) - 128).abs() < 8,
            "plain grey changed: {}",
            a.rgba[mid]
        );
        assert!(
            (i32::from(a.rgba[mid]) - i32::from(b.rgba[mid])).abs() > 10,
            "HLG picture not mapped"
        );
        let _ = std::fs::remove_file(plain);
        let _ = std::fs::remove_file(hlg);
        Ok(())
    }

    /// A saturated colour clip made with the matrix `matrix` ("bt709", "bt601" is written as
    /// "smpte170m", "bt2020nc"), tagged with the same.
    fn colour_clip(name: &str, rgb: &str, matrix: &str) -> Option<std::path::PathBuf> {
        let path = std::env::temp_dir().join(name);
        let scale_matrix = if matrix == "bt2020nc" {
            "bt2020"
        } else {
            matrix
        };
        let tag = match matrix {
            "smpte170m" => "smpte170m",
            "bt2020nc" => "bt2020nc",
            _ => "bt709",
        };
        let ok = std::process::Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
            .arg(format!("color=c={rgb}:duration=1:size=64x64:rate=24"))
            .args(["-vf"])
            .arg(format!(
                "scale=out_color_matrix={scale_matrix}:out_range=tv,format=yuv420p"
            ))
            .args(["-colorspace", tag, "-color_range", "tv"])
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        ok.then_some(path)
    }

    /// The picture of the middle of the first frame of `path`.
    fn middle_pixel(path: &std::path::Path) -> Result<[u8; 3], String> {
        let f = VideoDecoder::open(path)
            .map_err(|e| e.to_string())?
            .frame_at(0)
            .map_err(|e| e.to_string())?;
        let mid = (f.width as usize / 2 + f.height as usize / 2 * f.width as usize) * 4;
        Ok([f.rgba[mid], f.rgba[mid + 1], f.rgba[mid + 2]])
    }

    #[test]
    fn pictures_are_read_with_the_matrix_they_were_made_with() -> Result<(), String> {
        // Saturated colours show a wrong matrix at once: red read with another matrix is off in
        // green and blue by tens of levels.
        for (matrix, name) in [
            ("bt709", "picasso_decode_red_709.mp4"),
            ("smpte170m", "picasso_decode_red_601.mp4"),
            ("bt2020nc", "picasso_decode_red_2020.mp4"),
        ] {
            let Some(path) = colour_clip(name, "0xff0000", matrix) else {
                return Ok(());
            };
            let [r, g, b] = middle_pixel(&path)?;
            let _ = std::fs::remove_file(&path);
            // (BT.2020 pictures are also mapped to the SDR primaries, which moves the colour a
            // little; the others are exact.)
            let slack = if matrix == "bt2020nc" { 60 } else { 12 };
            assert!(
                r > 230 && i32::from(g) <= slack && i32::from(b) <= slack,
                "{matrix}: red came out as {r}, {g}, {b}"
            );
        }
        Ok(())
    }

    /// Eight seconds with a key frame only every 250 pictures, as cameras write long GOPs.
    fn long_gop_clip(name: &str) -> Option<std::path::PathBuf> {
        let path = std::env::temp_dir().join(name);
        let ok = std::process::Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=duration=8:size=320x180:rate=25")
            .args(["-pix_fmt", "yuv420p", "-g", "250", "-keyint_min", "250"])
            .args(["-sc_threshold", "0"])
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        ok.then_some(path)
    }

    #[test]
    fn scrubbing_hands_over_the_key_frame_and_stops_when_told() -> Result<(), String> {
        let Some(path) = long_gop_clip("picasso_decode_long_gop.mp4") else {
            return Ok(());
        };
        let target = 6_000_000;
        // What a plain read gives, to compare with.
        let plain = VideoDecoder::open_with(&path, false)
            .and_then(|mut d| d.frame_at_reduced(target, 1))
            .map_err(|e| e.to_string())?;

        let mut d = VideoDecoder::open_with(&path, false).map_err(|e| e.to_string())?;
        // Nobody asks for anything newer: the key frame comes first, then the exact picture.
        let mut previews = Vec::new();
        let never = || false;
        let mut take = |f: Frame| previews.push(f.pts_us);
        let exact = d
            .frame_at_scrub(
                target,
                1,
                &mut Scrub {
                    cancel: &never,
                    preview: &mut take,
                },
            )
            .map_err(|e| e.to_string())?;
        assert_eq!(previews, [0], "the key frame at the start of the file");
        assert_eq!((exact.pts_us, &exact.rgba), (plain.pts_us, &plain.rgba));

        // A newer request arrives while the pictures are being decoded: the read stops, at once.
        let mut d = VideoDecoder::open_with(&path, false).map_err(|e| e.to_string())?;
        let asked = std::cell::Cell::new(0);
        let soon = || {
            asked.set(asked.get() + 1);
            asked.get() > 5
        };
        let mut nothing = |_: Frame| {};
        let stopped = d.frame_at_scrub(
            target,
            1,
            &mut Scrub {
                cancel: &soon,
                preview: &mut nothing,
            },
        );
        assert!(
            matches!(stopped, Err(DecodeError::Cancelled)),
            "{stopped:?}"
        );
        assert!(asked.get() <= 7, "it went on after being told to stop");
        // The decoder is not left broken: the same picture, asked for plainly, is the same.
        let again = d.frame_at_reduced(target, 1).map_err(|e| e.to_string())?;
        assert_eq!((again.pts_us, &again.rgba), (plain.pts_us, &plain.rgba));

        // A picture close after its key frame needs no preview.
        let mut d = VideoDecoder::open_with(&path, false).map_err(|e| e.to_string())?;
        let mut previews = 0;
        let mut count = |_: Frame| previews += 1;
        d.frame_at_scrub(
            100_000,
            1,
            &mut Scrub {
                cancel: &never,
                preview: &mut count,
            },
        )
        .map_err(|e| e.to_string())?;
        assert_eq!(previews, 0);
        let _ = std::fs::remove_file(path);
        Ok(())
    }

    /// Feeds a trial `n` pictures of `ms` each, read the way `on_card` says; the last step.
    fn feed(trial: &mut Trial, n: u32, ms: f64, on_card: bool) -> TrialStep {
        let mut step = TrialStep::Timing;
        for _ in 0..n {
            step = trial.record(ms, on_card);
            if step != TrialStep::Timing {
                break;
            }
        }
        step
    }

    #[test]
    fn a_fast_card_is_kept_without_trying_the_processor() {
        let mut t = Trial::default();
        assert_eq!(feed(&mut t, 100, 3.0, true), TrialStep::Use(true));
    }

    #[test]
    fn a_slow_card_is_timed_against_the_processor_and_the_faster_kept() {
        // The start-up pictures do not count, however slow.
        let mut t = Trial::default();
        for _ in 0..TRIAL_SKIP {
            assert_eq!(t.record(500.0, true), TrialStep::Timing);
        }
        assert_eq!(feed(&mut t, 100, 20.0, true), TrialStep::TryProcessor);
        // The processor is clearly faster: kept.
        let mut faster = t.clone();
        assert_eq!(feed(&mut faster, 100, 9.0, false), TrialStep::Use(false));
        // About as fast: the card is kept, it costs less power.
        let mut same = t.clone();
        assert_eq!(feed(&mut same, 100, 18.0, false), TrialStep::Use(true));
        // Slower: the card.
        assert_eq!(feed(&mut t, 100, 40.0, false), TrialStep::Use(true));
    }

    #[test]
    fn the_way_learnt_for_a_file_is_used_when_it_is_opened_again() -> Result<(), String> {
        let Some(path) = test_clip("picasso_decode_learnt.mp4") else {
            return Ok(());
        };
        learn_faster_way(&path, false);
        let d = VideoDecoder::open_with(&path, true).map_err(|e| e.to_string())?;
        // Asked for the card, but the processor was found faster for this file: no trial again.
        assert!(!d.on_card);
        assert!(d.trial.is_none());
        assert!(!d.is_stale());
        let _ = std::fs::remove_file(path);
        Ok(())
    }

    #[test]
    fn the_picture_held_answers_the_next_requests_without_decoding() -> Result<(), String> {
        let Some(path) = test_clip("picasso_decode_held.mp4") else {
            return Ok(());
        };
        let mut d = VideoDecoder::open_with(&path, false).map_err(|e| e.to_string())?;
        // Nothing is held before the first read.
        assert_eq!(d.held_picture_at(0), None);
        let first = d.frame_at_reduced(0, 1).map_err(|e| e.to_string())?;
        // 24 fps footage: a 60 fps project asks at 0, 16.7 and 33.3 ms; the picture at 0 lasts
        // until 41.7 ms.
        assert_eq!(d.held_picture_at(16_667), Some(first.pts_us));
        assert_eq!(d.held_picture_at(33_333), Some(first.pts_us));
        // Not the next picture, and not a time before the held one.
        assert_eq!(d.held_picture_at(50_000), None);
        let _ = std::fs::remove_file(path);
        Ok(())
    }

    #[test]
    fn profile_names_read_like_words() {
        use ff::codec::profile::{Profile, H264, HEVC};
        assert_eq!(
            profile_name(Profile::H264(H264::ConstrainedBaseline)).as_deref(),
            Some("Constrained Baseline")
        );
        assert_eq!(
            profile_name(Profile::H264(H264::High10)).as_deref(),
            Some("High 10")
        );
        assert_eq!(
            profile_name(Profile::HEVC(HEVC::Main10)).as_deref(),
            Some("Main 10")
        );
        assert_eq!(profile_name(Profile::Unknown), None);
    }

    #[test]
    fn probes_and_decodes_a_clip() -> Result<(), String> {
        let Some(path) = test_clip("picasso_decode_test.mp4") else {
            return Ok(());
        };
        let info = probe(&path).map_err(|e| e.to_string())?;
        assert_eq!((info.width, info.height, info.fps), (320, 180, (24, 1)));
        let label = info.codec_label();
        assert!(label.starts_with("H.264 High L"), "{label}");
        let mut dec = VideoDecoder::open(&path).map_err(|e| e.to_string())?;
        let frame = dec.frame_at(1_000_000).map_err(|e| e.to_string())?;
        assert_eq!((frame.width, frame.rgba.len()), (320, 320 * 180 * 4));
        // 24 fps: one second is where frame 24 starts.
        assert_eq!(frame.pts_us / 1000, 1000);
        // A proxy at a quarter of the size, for the same moment.
        let small = dec
            .frame_at_reduced(1_000_000, 4)
            .map_err(|e| e.to_string())?;
        assert_eq!((small.width, small.height), (80, 45));
        assert_eq!(small.rgba.len(), 80 * 45 * 4);
        assert_eq!(small.pts_us, frame.pts_us);
        let _ = std::fs::remove_file(path);
        Ok(())
    }

    #[test]
    fn the_card_and_the_processor_give_the_same_pictures() -> Result<(), String> {
        let Some(path) = test_clip("picasso_decode_hw.mp4") else {
            return Ok(());
        };
        let mut card = VideoDecoder::open_with(&path, true).map_err(|e| e.to_string())?;
        let mut cpu = VideoDecoder::open_with(&path, false).map_err(|e| e.to_string())?;
        assert!(!cpu.on_card);
        for t in [0, 500_000, 1_000_000, 1_958_333] {
            let a = card.frame_at(t).map_err(|e| e.to_string())?;
            let b = cpu.frame_at(t).map_err(|e| e.to_string())?;
            assert_eq!((a.width, a.height, a.pts_us), (b.width, b.height, b.pts_us));
            // The card hands over NV12 rather than planar YUV, so colour edges round a little
            // differently (about one level in 255 on average); a wrong picture is far off.
            let total: u64 = a
                .rgba
                .iter()
                .zip(&b.rgba)
                .map(|(x, y)| u64::from(x.abs_diff(*y)))
                .sum();
            let mean = total as f64 / a.rgba.len() as f64;
            assert!(
                mean < 3.0,
                "{mean} levels apart at {t} (card: {})",
                card.on_card
            );
        }
        let _ = std::fs::remove_file(path);
        Ok(())
    }

    #[test]
    fn playing_past_the_end_and_looping_back_keeps_decoding() -> Result<(), String> {
        let Some(path) = test_clip("picasso_decode_loop.mp4") else {
            return Ok(());
        };
        let mut dec = VideoDecoder::open(&path).map_err(|e| e.to_string())?;
        // Play the last second forward, then on past the end, as reading ahead does.
        let mut last = 0;
        for k in 0..40 {
            let t = 1_000_000 + k * 41_667;
            let frame = dec.frame_at(t).map_err(|e| format!("at {t}: {e}"))?;
            last = frame.pts_us;
        }
        assert!(last > 1_900_000, "the last picture stays: {last}");
        // A loop goes back to the start.
        let first = dec.frame_at(0).map_err(|e| e.to_string())?;
        assert_eq!(first.pts_us, 0);
        let next = dec.frame_at(41_667).map_err(|e| e.to_string())?;
        assert!(next.pts_us > 0);
        let _ = std::fs::remove_file(path);
        Ok(())
    }
}

#[cfg(test)]
mod refuse_tests {
    use super::*;

    #[test]
    fn addresses_and_network_paths_are_refused_but_files_are_not() {
        for bad in [
            "http://example.com/a.mp4",
            "https://example.com/a.mp4",
            "ftp://h/a.mp4",
            "concat:/etc/passwd|/etc/hosts",
            "pipe:0",
            "data:video/mp4;base64,AAAA",
            "file:///etc/passwd",
            "subfile,,start,0,end,10,,:/etc/passwd",
            r"\\server\share\clip.mov",
            "//server/share/clip.mov",
            "  http://padded.example/a.mp4",
        ] {
            assert!(refuse_path(bad).is_some(), "{bad} should be refused");
        }
        for fine in [
            r"C:\Videos\clip.mp4",
            "C:/Videos/clip.mp4",
            "/home/me/clip.mp4",
            "clip.mp4",
            "relative/dir/clip.mov",
            "/Volumes/Media/shot 1.mov",
        ] {
            assert!(refuse_path(fine).is_none(), "{fine} should be allowed");
        }
    }

    #[test]
    fn local_indirection_and_nonregular_media_are_rejected_without_opening_them() {
        let root=std::env::temp_dir().join(format!("picasso-local-media-{}",std::process::id()));
        std::fs::create_dir_all(&root).expect("fixture directory");
        let source=root.join("ordinary.mp4");
        if !std::process::Command::new("ffmpeg").args(["-y","-v","error","-f","lavfi","-i","testsrc=duration=2:size=32x32:rate=24","-pix_fmt","yuv420p"])
            .arg(&source).status().is_ok_and(|s|s.success()) {
            let _=std::fs::remove_dir_all(root);
            return;
        }
        assert!(probe(&source).is_ok());
        // Valid local concat is still an instruction file, not one original media file.
        let concat=root.join("disguised.mp4");
        std::fs::write(&concat,"ffconcat version 1.0\nfile ordinary.mp4\n").expect("concat fixture");
        assert!(probe(&concat).is_err());
        let hls=root.join("indirection.m3u8");
        std::fs::write(&hls,"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nordinary.mp4\n#EXT-X-ENDLIST\n").expect("playlist fixture");
        assert!(probe(&hls).is_err());
        assert!(matches!(probe(&root),Err(DecodeError::Refused(_))));
        #[cfg(unix)]{
            let pipe=root.join("pipe.mp4");
            if std::process::Command::new("mkfifo").arg(&pipe).status().is_ok_and(|s|s.success()){
                assert!(matches!(probe(&pipe),Err(DecodeError::Refused(_))));
                let link=root.join("link.mp4");
                std::os::unix::fs::symlink(&pipe,&link).expect("pipe link fixture");
                assert!(matches!(probe(&link),Err(DecodeError::Refused(_))));
            }
        }
        let _=std::fs::remove_dir_all(root);
    }

    #[test]
    fn bounded_local_reads_reject_special_and_oversized_files() {
        let d=std::env::temp_dir().join(format!("picasso-bounded-still-{}",std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p=d.join("still.png");
        std::fs::write(&p,b"ordinary").unwrap();
        assert_eq!(read_bounded_local(&p,8).unwrap(),b"ordinary");
        assert!(read_bounded_local(&p,7).is_err());
        assert!(read_bounded_local(&d,8).is_err());
        #[cfg(unix)] {
            let fifo=d.join("pipe");
            if std::process::Command::new("mkfifo").arg(&fifo).status().is_ok_and(|s|s.success()) {
                assert!(read_bounded_local(&fifo,8).is_err());
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn opening_a_refused_path_is_an_error_not_a_network_request() {
        let err = probe(Path::new("http://127.0.0.1:9/a.mp4")).unwrap_err();
        assert!(matches!(err, DecodeError::Refused(_)), "{err}");
    }
}
