//! Optional local IMF App2E (2016) authoring via explicitly configured external tools.
//! Narrow tested profile: HD 1920x1080, progressive 24 fps, Rec.709 legal-range RGB10
//! reversible JPEG2000 (2K_R), 48kHz PCM24 stereo full mix. Sources use the normal SDR
//! 8-bit render pipeline mapped into the 10-bit signal; this is not native 10-bit grading.
//! Every completed package must pass independent Photon 5.0.1 analysis and local decode.
use super::{ExportError, Options, Preset, Settings};
use picasso_core::{MediaSource, Project};
use picasso_render::MediaCache;
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

pub const PROFILE: &str = "IMF App2E 2016 • 1080p24 SDR • RGB10 JPEG2000 • stereo PCM24 masters";
const JAVA_SOURCE: &str = include_str!("imf/PackageBuilder.java");
const MAX_FRAMES: u64 = 24 * 60 * 60; // existing audio decoder source window
const MAX_AUDIO_SAMPLES: u64 = 48_000 * 60 * 60;
pub const MAX_ALTERNATE_AUDIO: usize = 7;

#[derive(Clone, Debug)]
pub struct AlternateAudio {
    /// Explicit local prepared full-length stereo PCM24 WAV master.
    pub path: PathBuf,
    pub language: String,
}
#[derive(Clone, Debug)]
pub struct AudioOptions {
    /// Language of the actual timeline full mix, not inferred from speech.
    pub primary_language: String,
    pub alternate: Vec<AlternateAudio>,
}
impl Default for AudioOptions {
    fn default() -> Self {
        Self {
            primary_language: "und".into(),
            alternate: Vec::new(),
        }
    }
}
/// A deliberately bounded BCP47 subset: 2/3-letter primary subtag syntax, optionally followed by
/// a 2-letter region or 3-digit region. This is passed to the actual MCA label authoring tool.
fn language(value: &str) -> bool {
    let mut parts = value.split('-');
    let first = parts.next().unwrap_or("");
    let good = (2..=3).contains(&first.len()) && first.bytes().all(|c| c.is_ascii_alphabetic());
    let region = parts.next().is_none_or(|r| {
        (r.len() == 2 && r.bytes().all(|c| c.is_ascii_alphabetic()))
            || (r.len() == 3 && r.bytes().all(|c| c.is_ascii_digit()))
    });
    good && region && parts.next().is_none()
}
pub fn validate_audio_options(options: &AudioOptions) -> Result<(), ExportError> {
    if options.alternate.len() > MAX_ALTERNATE_AUDIO || !language(&options.primary_language) {
        return Err(encode(
            "Choose a valid primary language code and at most seven alternate audio masters",
        ));
    }
    let mut seen =
        std::collections::BTreeSet::from([options.primary_language.to_ascii_lowercase()]);
    for a in &options.alternate {
        if !language(&a.language)
            || a.language.eq_ignore_ascii_case("und")
            || !seen.insert(a.language.to_ascii_lowercase())
        {
            return Err(encode(
                "Each alternate audio master requires a distinct explicit language code",
            ));
        }
        if !a.path.is_file() || picasso_decode::refuse_path(&a.path.to_string_lossy()).is_some() {
            return Err(encode(
                "Choose an existing local WAV file for every alternate audio master",
            ));
        }
    }
    Ok(())
}
/// Parse a bounded RIFF PCM master, validating sample count before taking a private copy.
/// Accept canonical PCM or PCM WAVEFORMATEXTENSIBLE stereo L/R. No resampling, length
/// guess, silent padding or metadata copying: preserve exactly the requested PCM24 samples.
fn copy_pcm_master(
    path: &Path,
    output: &Path,
    samples: u64,
    progress: &mut dyn FnMut() -> bool,
) -> Result<(), ExportError> {
    let mut input = fs::File::open(path).map_err(write)?;
    let len = input.metadata().map_err(write)?.len();
    let data_bytes = samples
        .checked_mul(6)
        .ok_or_else(|| encode("PCM master too long"))?;
    if len < 44 || len > data_bytes.saturating_add(16 << 20) || len > u64::from(u32::MAX) {
        return Err(encode("Alternate WAV has invalid size or duration"));
    }
    let mut head = [0u8; 12];
    input.read_exact(&mut head).map_err(write)?;
    let u16_at = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32_at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" || u64::from(u32_at(&head, 4)) + 8 != len {
        return Err(encode(
            "Alternate master must be a regular RIFF/WAVE PCM container",
        ));
    }
    let (mut fmt, mut data) = (false, None);
    let mut offset = 12u64;
    let mut chunks = 0;
    while offset < len {
        chunks += 1;
        if chunks > 1024 || len - offset < 8 {
            return Err(encode("Malformed or excessive WAV chunks"));
        }
        input.seek(SeekFrom::Start(offset)).map_err(write)?;
        let mut h = [0u8; 8];
        input.read_exact(&mut h).map_err(write)?;
        let size = u64::from(u32_at(&h, 4));
        let next = offset
            .checked_add(8 + size + (size & 1))
            .filter(|n| *n <= len)
            .ok_or_else(|| encode("WAV chunk exceeds file"))?;
        match &h[..4] {
            b"fmt " => {
                if fmt || !(16..=64).contains(&size) {
                    return Err(encode("Invalid WAV format chunk"));
                }
                let mut b = vec![0u8; size as usize];
                input.read_exact(&mut b).map_err(write)?;
                let pcm = u16_at(&b, 0) == 1
                    || (u16_at(&b, 0) == 0xfffe
                        && b.len() >= 40
                        && u16_at(&b, 16) >= 22
                        && u16_at(&b, 18) == 24
                        && matches!(u32_at(&b, 20), 0 | 3)
                        && b[24..40] == [1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]);
                if !pcm
                    || u16_at(&b, 2) != 2
                    || u32_at(&b, 4) != 48000
                    || u32_at(&b, 8) != 288000
                    || u16_at(&b, 12) != 6
                    || u16_at(&b, 14) != 24
                {
                    return Err(encode("Alternate master requires 48 kHz stereo L/R PCM24"));
                }
                fmt = true;
            }
            b"data" => {
                if data.is_some() || size != data_bytes {
                    return Err(encode(
                        "Alternate master must have exactly the selected timeline's sample duration",
                    ));
                }
                data = Some(offset + 8);
            }
            _ => {}
        }
        offset = next;
    }
    let data = data
        .filter(|_| fmt)
        .ok_or_else(|| encode("Missing WAV PCM data or format"))?;
    input.seek(SeekFrom::Start(data)).map_err(write)?;
    let header = super::wav_header(super::WavFormat::Pcm24, 48000, samples)
        .ok_or_else(|| encode("PCM duration exceeds RIFF limit"))?;
    let mut out = fs::File::create(output).map_err(write)?;
    out.write_all(&header).map_err(write)?;
    let mut remaining = data_bytes;
    let mut buffer = vec![0u8; 1 << 20];
    while remaining > 0 {
        if !progress() {
            return Err(ExportError::Cancelled);
        }
        let n = remaining.min(buffer.len() as u64) as usize;
        input.read_exact(&mut buffer[..n]).map_err(write)?;
        out.write_all(&buffer[..n]).map_err(write)?;
        remaining -= n as u64;
    }
    out.flush().map_err(write)
}

#[derive(Clone, Debug)]
pub struct Tools {
    opj: PathBuf,
    as02: PathBuf,
    java: PathBuf,
    photon: PathBuf,
}
impl Tools {
    /// User configures trusted executables and Photon dependency directory; no download or
    /// discovery/execution of a project-provided binary happens from this application.
    pub fn from_env() -> Result<Self, ExportError> {
        let file = |name: &str| -> Result<PathBuf, ExportError> {
            let raw = std::env::var_os(name).ok_or_else(|| {
                encode(format!(
                    "Set {name} to the absolute path of the trusted tool"
                ))
            })?;
            let path = PathBuf::from(raw);
            if !path.is_absolute() || !path.is_file() {
                return Err(encode(format!(
                    "{name} must name an existing absolute executable path"
                )));
            }
            fs::canonicalize(path).map_err(|e| encode(e.to_string()))
        };
        let photon=PathBuf::from(std::env::var_os("PICASSO_IMF_PHOTON_LIBS").ok_or_else(||encode("Set PICASSO_IMF_PHOTON_LIBS to the directory containing Photon 5.0.1 and its runtime dependencies"))?);
        if !photon.is_absolute() || !photon.join("Photon-5.0.1.jar").is_file() {
            return Err(encode("Photon 5.0.1 and its runtime jars are required"));
        }
        Ok(Self {
            opj: file("PICASSO_IMF_OPENJPEG")?,
            as02: file("PICASSO_IMF_AS02_WRAP")?,
            java: file("PICASSO_IMF_JAVA")?,
            photon: fs::canonicalize(photon).map_err(|e| encode(e.to_string()))?,
        })
    }
}
fn encode(e: impl ToString) -> ExportError {
    ExportError::Encode(e.to_string())
}
fn write(e: impl ToString) -> ExportError {
    ExportError::Write(e.to_string())
}

/// Restrict this authoring path to the exact independently validated profile, rather than
/// silently scaling, relabelling non-SDR transforms or converting frame rates.
pub fn validate_profile(project: &Project, start: u64, end: u64) -> Result<(), ExportError> {
    if (
        project.width,
        project.height,
        project.fps.num,
        project.fps.den,
    ) != (1920, 1080, 24, 1)
    {
        return Err(encode(
            "IMF export currently requires a 1920×1080 24 fps progressive SDR timeline",
        ));
    }
    if start >= end || end > project.duration() || end - start > MAX_FRAMES {
        return Err(encode(
            "Choose a nonempty timeline range of at most one hour",
        ));
    }
    for c in project
        .tracks
        .iter()
        .chain(project.timelines.iter().flat_map(|t| t.tracks.iter()))
        .flat_map(|t| &t.clips)
    {
        if !c.hdr_grade.is_identity()
            || c.grade.color_space.enabled
            || c.nodes.iter().any(|g| g.color_space.enabled)
        {
            return Err(encode(
                "IMF SDR authoring currently requires default SDR colour-space transforms",
            ));
        }
    }
    // The existing native audio decoder clamps seeks at one hour. Reject any projected
    // source span outside that boundary, including reversed/retimed compound leaf sounds.
    for c in picasso_audio::plan(project).clips {
        let span = (c.len as f64 * f64::from(c.speed)).ceil();
        if !span.is_finite()
            || span < 0.0
            || c.source_in.saturating_add(span as u64) > MAX_AUDIO_SAMPLES
        {
            return Err(encode(
                "IMF source audio exceeds the supported one-hour decode window",
            ));
        }
    }
    Ok(())
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn scratch(parent: &Path) -> Result<Scratch, ExportError> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    for _ in 0..100 {
        let p = parent.join(format!(
            ".picasso-imf-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::create_dir(&p) {
            Ok(()) => return Ok(Scratch(p)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(write(e)),
        }
    }
    Err(write("cannot reserve staging directory"))
}
fn check(
    progress: &mut dyn FnMut(u64, u64) -> bool,
    done: u64,
    total: u64,
) -> Result<(), ExportError> {
    if progress(done, total) {
        Ok(())
    } else {
        Err(ExportError::Cancelled)
    }
}
fn run(
    command: &mut Command,
    log: &Path,
    progress: &mut dyn FnMut(u64, u64) -> bool,
    done: u64,
    total: u64,
) -> Result<(), ExportError> {
    check(progress, done, total)?;
    let output = fs::File::create(log).map_err(write)?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(write)?)
        .stderr(output)
        .spawn()
        .map_err(encode)?;
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(s)) => {
                let mut f = fs::File::open(log).map_err(write)?;
                let len = f.metadata().map_err(write)?.len();
                f.seek(SeekFrom::Start(len.saturating_sub(8192)))
                    .map_err(write)?;
                let mut tail = Vec::new();
                f.read_to_end(&mut tail).map_err(write)?;
                return Err(encode(format!("{s}: {}", String::from_utf8_lossy(&tail))));
            }
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(encode(e));
            }
        }
        if !progress(done, total) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ExportError::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
/// Render output is bounded sRGB (Rec.709 primaries). Convert its transfer curve to Rec.709 OETF
/// then encode the nominal video range 64..940 in 10 bits, preserving the original 8-bit source.
fn code(v: u8) -> u16 {
    let s = f64::from(v) / 255.;
    let linear = if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    };
    let r = if linear < 0.018 {
        4.5 * linear
    } else {
        1.099 * linear.powf(0.45) - 0.099
    };
    (64. + 876. * r).round().clamp(64., 940.) as u16
}
fn ppm(path: &Path, rgba: &[u8]) -> Result<(), ExportError> {
    if rgba.len() != 1920 * 1080 * 4 {
        return Err(encode("unexpected SDR frame size"));
    }
    let mut file = std::io::BufWriter::new(fs::File::create(path).map_err(write)?);
    file.write_all(b"P6\n1920 1080\n1023\n").map_err(write)?;
    let lut: Vec<_> = (0..=255).map(|v| code(v).to_be_bytes()).collect();
    let mut row = Vec::with_capacity(1920 * 6);
    for pixels in rgba.chunks_exact(1920 * 4) {
        row.clear();
        for px in pixels.chunks_exact(4) {
            for c in &px[..3] {
                row.extend_from_slice(&lut[usize::from(*c)])
            }
        }
        file.write_all(&row).map_err(write)?;
    }
    file.flush().map_err(write)
}
fn title(project: &Project) -> String {
    let t: String = project
        .name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.'))
        .take(96)
        .collect();
    let t = t.trim().trim_start_matches('-').trim();
    if t.is_empty() {
        "Picasso Suite master".into()
    } else {
        t.into()
    }
}
fn cpl_in(package: &Path, audio_count: usize) -> Result<PathBuf, ExportError> {
    let mut cpls = Vec::new();
    let mut pkls = 0;
    let mut count = 0;
    let mut expected = std::collections::BTreeSet::from([
        "ASSETMAP.xml".to_string(),
        "VIDEO.mxf".to_string(),
        "AUDIO.mxf".to_string(),
    ]);
    for n in 2..=audio_count {
        expected.insert(format!("AUDIO-{n:03}.mxf"));
    }
    for entry in fs::read_dir(package).map_err(write)? {
        let entry = entry.map_err(write)?;
        let p = entry.path();
        if !entry.file_type().map_err(write)?.is_file() {
            return Err(encode("unexpected package entry"));
        }
        count += 1;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("CPL-") && name.ends_with(".xml") {
            cpls.push(p)
        } else if name.starts_with("PKL-") && name.ends_with(".xml") {
            pkls += 1
        } else if !expected.remove(&name) {
            return Err(encode("unexpected output file"));
        }
    }
    if count != 4 + audio_count || cpls.len() != 1 || pkls != 1 || !expected.is_empty() {
        return Err(encode("incomplete IMF package"));
    }
    Ok(cpls.remove(0))
}
/// New directory only. Each verified file is linked from the same-filesystem staging area;
/// ASSETMAP is the commit marker and is published last. A crash before it creates no usable
/// package and cannot overwrite a user's existing destination. No raw image/audio intermediates
/// or Java helper are published.
fn publish(package: &Path, dest: &Path) -> Result<(), ExportError> {
    fs::create_dir(dest).map_err(write)?;
    let mut made = Vec::new();
    let result = (|| {
        let mut paths = Vec::new();
        for entry in fs::read_dir(package).map_err(write)? {
            paths.push(entry.map_err(write)?.path())
        }
        paths.sort_by_key(|p| p.file_name().is_some_and(|n| n == "ASSETMAP.xml"));
        for p in paths {
            fs::File::open(&p)
                .and_then(|f| f.sync_all())
                .map_err(write)?;
            let target = dest.join(p.file_name().ok_or_else(|| encode("output path"))?);
            fs::hard_link(&p, &target).map_err(write)?;
            made.push(target);
        }
        #[cfg(unix)]
        {
            fs::File::open(dest)
                .and_then(|f| f.sync_all())
                .map_err(write)?;
        }
        Ok(())
    })();
    if result.is_err() {
        for p in made {
            let _ = fs::remove_file(p);
        }
        let _ = fs::remove_dir(dest);
    }
    result
}
/// Author and independently validate a real local package. The caller must explicitly choose a
/// new directory. No previous package is replaced, and all temporary intermediates are removed.
pub fn render(
    project: &Project,
    cache: &MediaCache,
    start: u64,
    end: u64,
    dest: &Path,
    tools: &Tools,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), ExportError> {
    render_with_audio(
        project,
        cache,
        start,
        end,
        dest,
        tools,
        &AudioOptions::default(),
        progress,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_with_audio(
    project: &Project,
    cache: &MediaCache,
    start: u64,
    end: u64,
    dest: &Path,
    tools: &Tools,
    audio_options: &AudioOptions,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), ExportError> {
    validate_audio_options(audio_options)?;
    validate_profile(project, start, end)?;
    if fs::symlink_metadata(dest).is_ok() {
        return Err(write(
            "IMF destination already exists; choose a new directory",
        ));
    }
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = fs::canonicalize(parent).map_err(write)?;
    let dest = parent.join(
        dest.file_name()
            .ok_or_else(|| write("invalid destination"))?,
    );
    // Missing audio or video must not silently become black/silent in a professional deliverable.
    for c in picasso_audio::plan(project).clips {
        if picasso_decode::refuse_path(&c.path).is_some() || !Path::new(&c.path).is_file() {
            return Err(encode(format!("Offline media: {}", c.path)));
        }
        if let Some(item) = project.media(c.media) {
            if matches!(item.source, MediaSource::Audio { .. }) {
                picasso_decode::audio::probe_audio(Path::new(&c.path)).map_err(encode)?;
            }
        }
    }
    let stage = scratch(&parent)?;
    let package = stage.0.join("package");
    let j2k = stage.0.join("j2k");
    let java_scratch = stage.0.join("java-scratch");
    for p in [&package, &j2k, &java_scratch] {
        fs::create_dir(p).map_err(write)?
    }
    let raw = stage.0.join("frame.ppm");
    let log = stage.0.join("tools.log");
    let frames = end - start;
    let audio_count = 1 + audio_options.alternate.len();
    let total = frames + 4 + audio_options.alternate.len() as u64;
    // Snapshot externally prepared masters before expensive video rendering.
    let mut alternates = Vec::new();
    for (i, a) in audio_options.alternate.iter().enumerate() {
        let wav = stage.0.join(format!("alternate-{i}.wav"));
        copy_pcm_master(&a.path, &wav, frames * 2000, &mut || progress(0, total))?;
        alternates.push(wav);
    }
    let cache = cache.blocking();
    for at in start..end {
        check(progress, at - start, total)?;
        let (frame, exact) = picasso_render::render_frame_exact(project, &cache, at, 1920, 1080)
            .map_err(|e| ExportError::Render(e.to_string()))?;
        if !exact {
            return Err(ExportError::Render(format!(
                "Missing source picture at frame {at}"
            )));
        }
        ppm(&raw, &frame.rgba)?;
        let output = j2k.join(format!("{:09}.j2c", at - start));
        run(
            Command::new(&tools.opj)
                .arg("-i")
                .arg(&raw)
                .arg("-o")
                .arg(&output)
                .args([
                    "-IMF",
                    "2K_R,mainlevel=3,sublevel=0,framerate=24",
                    "-threads",
                    "2",
                ]),
            &log,
            progress,
            at - start,
            total,
        )?;
        if !output.is_file() {
            return Err(encode("OpenJPEG did not produce the expected codestream"));
        }
    }
    fs::remove_file(raw).map_err(write)?;
    let video = package.join("VIDEO.mxf");
    let audio = package.join("AUDIO.mxf");
    let wav = stage.0.join("sound.wav");
    let title = title(project);
    run(
        Command::new(&tools.as02)
            .args([
                "-r", "24/1", "-c", "3", "-R", "-D", "10", "-A", "16/9", "-t", "64", "-T", "940",
                "-J", "-l", "0,0", "-b", "16777216",
            ])
            .arg(&j2k)
            .arg(&video),
        &log,
        progress,
        frames,
        total,
    )?;
    let settings = Settings {
        preset: Preset::Wav,
        path: wav.clone(),
        start,
        end,
        options: Options::default(),
    };
    super::wav(project, &settings, &mut |_, _| progress(frames + 1, total))?;
    run(
        Command::new(&tools.as02)
            .args([
                "-r",
                "24/1",
                "-m",
                "ST(L,R)",
                "-g",
                &audio_options.primary_language,
                "--mca-title",
            ])
            .arg(&title)
            .args([
                "--mca-title-version",
                "1",
                "--mca-audio-content-kind",
                "PRM",
                "--mca-audio-element-kind",
                "FCMP",
            ])
            .arg(&wav)
            .arg(&audio),
        &log,
        progress,
        frames + 2,
        total,
    )?;
    for (i, (a, wav)) in audio_options
        .alternate
        .iter()
        .zip(alternates.iter())
        .enumerate()
    {
        let audio = package.join(format!("AUDIO-{:03}.mxf", i + 2));
        run(
            Command::new(&tools.as02)
                .args([
                    "-r",
                    "24/1",
                    "-m",
                    "ST(L,R)",
                    "-g",
                    &a.language,
                    "--mca-title",
                ])
                .arg(&title)
                .args([
                    "--mca-title-version",
                    "1",
                    "--mca-audio-content-kind",
                    "PRM",
                    "--mca-audio-element-kind",
                    "FCMP",
                ])
                .arg(wav)
                .arg(&audio),
            &log,
            progress,
            frames + 3 + i as u64,
            total,
        )?;
    }
    let java_source = stage.0.join("PackageBuilder.java");
    fs::write(&java_source, JAVA_SOURCE).map_err(write)?;
    run(
        Command::new(&tools.java)
            .arg("--class-path")
            .arg(tools.photon.join("*"))
            .arg(java_source)
            .arg(&package)
            .arg(&java_scratch)
            .arg(&title)
            .arg(audio_count.to_string())
            .arg(&audio_options.primary_language)
            .args(audio_options.alternate.iter().map(|a| &a.language)),
        &log,
        progress,
        total - 1,
        total,
    )?;
    let cpl = cpl_in(&package, audio_count)?;
    let info = picasso_decode::probe(&cpl).map_err(encode)?;
    if (info.width, info.height, info.fps) != (1920, 1080, (24, 1))
        || info.audio_codec.as_deref() != Some("pcm_s24le")
    {
        return Err(encode("independent CPL playback profile mismatch"));
    }
    let expected = (frames as i128 * 1_000_000 / 24) as i64;
    let close = |d: Option<i64>| d.is_some_and(|x| x.abs_diff(expected) <= 2);
    if !close(info.duration_us) || !close(picasso_decode::audio::probe_audio(&cpl).map_err(encode)?)
    {
        return Err(encode("independent CPL duration mismatch"));
    }
    // Independent decoder metadata for *every* authored sound stream/essence.
    // The local package is trusted output, never a project-provided external locator.
    for index in 1..=audio_count {
        let path = package.join(if index == 1 {
            "AUDIO.mxf".into()
        } else {
            format!("AUDIO-{index:03}.mxf")
        });
        if !close(picasso_decode::audio::probe_audio(&path).map_err(encode)?) {
            return Err(encode("Audio track length mismatch"));
        }
        let input = ffmpeg_next::format::input(&path).map_err(encode)?;
        let audio = input
            .streams()
            .best(ffmpeg_next::media::Type::Audio)
            .ok_or_else(|| encode("Missing audio stream"))?;
        let decoder = ffmpeg_next::codec::context::Context::from_parameters(audio.parameters())
            .and_then(|c| c.decoder().audio())
            .map_err(encode)?;
        if decoder.id().name() != "pcm_s24le" || decoder.channels() != 2 || decoder.rate() != 48000
        {
            return Err(encode("PCM24 stereo track profile mismatch"));
        }
    }
    // Guarded CPL open already verified with the production decoder above; after Photon has
    // validated all local resource paths, FFmpeg must see exactly the intended sound streams.
    let input = ffmpeg_next::format::input(&cpl).map_err(encode)?;
    if input
        .streams()
        .filter(|s| s.parameters().medium() == ffmpeg_next::media::Type::Audio)
        .count()
        != audio_count
    {
        return Err(encode("CPL virtual audio track count mismatch"));
    }
    check(progress, total, total)?;
    publish(&package, &dest)
}

/// Synchronous local frame source for the explicitly invoked bridge CLI. The desktop uses its
/// own original-media cache. No project-provided OpenFX code is executed through this CLI.
pub fn local_cache(project: &Project) -> Result<MediaCache, ExportError> {
    use picasso_render::{Decoded, FrameSource, VideoFrame};
    use std::sync::Arc;
    #[derive(Debug)]
    struct Local;
    impl FrameSource for Local {
        fn video_frame(
            &self,
            _: picasso_core::MediaId,
            path: &str,
            time_us: i64,
            reduce: u32,
            _: bool,
        ) -> VideoFrame {
            match picasso_decode::VideoDecoder::open(Path::new(path))
                .and_then(|mut decoder| decoder.frame_at_reduced(time_us, reduce))
            {
                Ok(frame) => VideoFrame::Ready(Arc::new(Decoded {
                    width: frame.width,
                    height: frame.height,
                    rgba: frame.rgba,
                })),
                Err(_) => VideoFrame::Offline,
            }
        }
    }
    if project
        .tracks
        .iter()
        .chain(project.timelines.iter().flat_map(|t| t.tracks.iter()))
        .flat_map(|t| &t.clips)
        .any(|c| !c.ofx_effects.is_empty())
    {
        return Err(encode(
            "CLI IMF refuses external OpenFX plugins; use the desktop app for explicitly approved plugins",
        ));
    }
    let mut cache = MediaCache::with_video_source(Arc::new(Local));
    let mut total = 0u64;
    for media in &project.media {
        if let MediaSource::Image { path } = &media.source {
            if picasso_decode::refuse_path(path).is_some() {
                continue;
            }
            let Ok(file) = fs::File::open(path) else {
                continue;
            };
            let mut bytes = Vec::new();
            file.take((64 << 20) + 1)
                .read_to_end(&mut bytes)
                .map_err(encode)?;
            if bytes.len() > (64 << 20) {
                return Err(encode("CLI still image exceeds 64 MiB"));
            }
            let decoded = Decoded::from_bytes(&bytes).map_err(encode)?;
            total = total.saturating_add(decoded.rgba.len() as u64);
            if total > 512 << 20 {
                return Err(encode("CLI still image cache exceeds 512 MiB"));
            }
            cache.insert(media.id, decoded);
        }
    }
    Ok(cache)
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::{Command, Outcome, TrackKind};
    #[test]
    fn exact_pcm_snapshot_and_language_validation() {
        let dir = scratch(&std::env::temp_dir()).unwrap();
        let source = dir.0.join("source.wav");
        let target = dir.0.join("copy.wav");
        let mut bytes = picasso_audio::wav_header(picasso_audio::WavFormat::Pcm24, 48_000, 20)
            .unwrap()
            .to_vec();
        bytes.extend(std::iter::repeat_n(0x12, 120));
        fs::write(&source, &bytes).unwrap();
        copy_pcm_master(&source, &target, 20, &mut || true).unwrap();
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert!(copy_pcm_master(&source, &target, 19, &mut || true).is_err());
        assert_eq!(
            copy_pcm_master(&source, &target, 20, &mut || false),
            Err(ExportError::Cancelled)
        );
        let options = AudioOptions {
            primary_language: "en".into(),
            alternate: vec![AlternateAudio {
                language: "EN".into(),
                path: source.clone(),
            }],
        };
        assert!(validate_audio_options(&options).is_err());
        assert!(
            validate_audio_options(&AudioOptions {
                primary_language: "pt-PT".into(),
                alternate: vec![AlternateAudio {
                    language: "en".into(),
                    path: source.clone()
                }]
            })
            .is_ok()
        );
        bytes[34] = 16; // advertised precision is now wrong despite equal file size
        fs::write(&source, bytes).unwrap();
        assert!(copy_pcm_master(&source, &target, 20, &mut || true).is_err());
    }
    #[test]
    fn validates_exact_profile_and_legal_rgb() {
        let mut p = Project::start("IMF test");
        p.width = 1920;
        p.height = 1080;
        p.fps = picasso_core::Fps { num: 24, den: 1 };
        assert_eq!((code(0), code(255)), (64, 940));
        assert!(code(128) > 64 && code(128) < 940);
        assert!(validate_profile(&p, 0, 1).is_err());
        p.fps.num = 25;
        assert!(validate_profile(&p, 0, 1).is_err());
    }
    #[test]
    fn refuses_timeline_and_source_audio_over_one_hour() {
        let mut p = Project::start("IMF bounds");
        p.width = 1920;
        p.height = 1080;
        p.fps = picasso_core::Fps { num: 24, den: 1 };
        let Outcome::Media(media) = (Command::AddMedia {
            name: "long audio".into(),
            source: MediaSource::Audio {
                path: "long.wav".into(),
            },
            length: Some(MAX_FRAMES + 100),
            default_duration: 1,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let track = p
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .id;
        let Outcome::Clip(clip) = (Command::AddClip {
            track,
            media,
            start: 0,
            duration: Some(1),
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        assert!(validate_profile(&p, 0, 1).is_ok());
        Command::SlipClip {
            clip,
            source_in: MAX_FRAMES,
        }
        .apply(&mut p)
        .unwrap();
        assert!(
            validate_profile(&p, 0, 1)
                .unwrap_err()
                .to_string()
                .contains("source audio")
        );
        // A valid long timeline must still be refused even when it contains generated pictures.
        let mut long = Project::start("long timeline");
        long.width = 1920;
        long.height = 1080;
        long.fps = p.fps;
        let Outcome::Media(media) = (Command::AddMedia {
            name: "still".into(),
            source: MediaSource::Solid { rgb: [0, 0, 0] },
            length: None,
            default_duration: 1,
        })
        .apply(&mut long)
        .unwrap() else {
            panic!()
        };
        let track = long.tracks[0].id;
        Command::AddClip {
            track,
            media,
            start: MAX_FRAMES,
            duration: Some(1),
            with_sound: false,
        }
        .apply(&mut long)
        .unwrap();
        assert!(
            validate_profile(&long, 0, long.duration())
                .unwrap_err()
                .to_string()
                .contains("one hour")
        );
    }
    #[test]
    #[ignore = "requires explicit user-configured OpenJPEG/asdcplib/JDK11/Photon 5.0.1 tools"]
    fn actual_imf_render_authors_validates_decodes_and_never_overwrites() {
        use picasso_decode::FrameProvider;
        let mut p = Project::start("Picasso IMF validation");
        p.width = 1920;
        p.height = 1080;
        p.fps = picasso_core::Fps { num: 24, den: 1 };
        let dir = scratch(&std::env::temp_dir()).unwrap();
        let target = dir.0.join("result");
        for (frame, rgb) in [[255, 0, 0], [0, 0, 255]].into_iter().enumerate() {
            let Outcome::Media(media) = (Command::AddMedia {
                name: format!("color {frame}"),
                source: MediaSource::Solid { rgb },
                length: None,
                default_duration: 1,
            })
            .apply(&mut p)
            .unwrap() else {
                panic!()
            };
            let track = p.tracks[0].id;
            Command::AddClip {
                track,
                media,
                start: frame as u64,
                duration: Some(1),
                with_sound: false,
            }
            .apply(&mut p)
            .unwrap();
        }
        let audio = dir.0.join("test.wav");
        let mut wav = picasso_audio::wav_header(picasso_audio::WavFormat::Pcm24, 48_000, 4000)
            .unwrap()
            .to_vec();
        let input: Vec<_> = (0..4000)
            .flat_map(|i| {
                let v = if i < 2000 { 0.25 } else { -0.125 };
                [v, v]
            })
            .collect();
        let mut bytes = Vec::new();
        picasso_audio::encode_wav(picasso_audio::WavFormat::Pcm24, &input, &mut bytes);
        wav.extend(bytes);
        fs::write(&audio, wav).unwrap();
        let Outcome::Media(media) = (Command::AddMedia {
            name: "PCM test".into(),
            source: MediaSource::Audio {
                path: audio.to_string_lossy().into_owned(),
            },
            length: Some(2),
            default_duration: 2,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let track = p
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .id;
        Command::AddClip {
            track,
            media,
            start: 0,
            duration: Some(2),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap();
        let tools = Tools::from_env().unwrap();
        render(
            &p,
            &MediaCache::new(),
            0,
            2,
            &target,
            &tools,
            &mut |_, _| true,
        )
        .unwrap();
        let cpl = cpl_in(&target, 1).unwrap();
        let mut video = picasso_decode::VideoDecoder::open(&cpl).unwrap();
        let a = video.frame_at(0).unwrap();
        let b = video.frame_at(42_000).unwrap();
        assert!(a.rgba[0] > a.rgba[2] + 100);
        assert!(b.rgba[2] > b.rgba[0] + 100);
        let mut pcm = picasso_decode::audio::AudioDecoder::open(&cpl)
            .unwrap()
            .unwrap();
        let first = pcm.read_at(100, 16).unwrap();
        let second = pcm.read_at(2100, 16).unwrap();
        assert!(first.iter().all(|v| (*v - 0.25).abs() < 0.0001));
        assert!(second.iter().all(|v| (*v + 0.125).abs() < 0.0001));
        assert!(
            render(
                &p,
                &MediaCache::new(),
                0,
                2,
                &target,
                &tools,
                &mut |_, _| true
            )
            .is_err()
        );
        let cancelled = dir.0.join("cancelled");
        assert_eq!(
            render(
                &p,
                &MediaCache::new(),
                0,
                2,
                &cancelled,
                &tools,
                &mut |_, _| false
            ),
            Err(ExportError::Cancelled)
        );
        assert!(!cancelled.exists());
        // A second independently tagged full master with a different actual signal.
        let alternate = dir.0.join("alternate.wav");
        let mut wav = picasso_audio::wav_header(picasso_audio::WavFormat::Pcm24, 48_000, 4000)
            .unwrap()
            .to_vec();
        let data: Vec<_> = (0..4000).flat_map(|_| [-0.375, 0.125]).collect();
        let mut encoded = Vec::new();
        picasso_audio::encode_wav(picasso_audio::WavFormat::Pcm24, &data, &mut encoded);
        wav.extend(encoded);
        fs::write(&alternate, &wav).unwrap();
        let options = AudioOptions {
            primary_language: "en".into(),
            alternate: vec![AlternateAudio {
                language: "pt".into(),
                path: alternate.clone(),
            }],
        };
        let multi = dir.0.join("multilingual");
        render_with_audio(
            &p,
            &MediaCache::new(),
            0,
            2,
            &multi,
            &tools,
            &options,
            &mut |_, _| true,
        )
        .unwrap();
        let cpl = cpl_in(&multi, 2).unwrap();
        let container = ffmpeg_next::format::input(&cpl).unwrap();
        let audio_tags: Vec<_> = container
            .streams()
            .filter(|s| s.parameters().medium() == ffmpeg_next::media::Type::Audio)
            .map(|s| s.metadata().get("language").unwrap_or("").to_string())
            .collect();
        assert_eq!(audio_tags, ["eng", "por"]);
        let mut pcm = picasso_decode::audio::AudioDecoder::open(&multi.join("AUDIO-002.mxf"))
            .unwrap()
            .unwrap();
        let sample = pcm.read_at(100, 16).unwrap();
        assert!(
            sample
                .chunks_exact(2)
                .all(|s| (s[0] + 0.375).abs() < 0.0001 && (s[1] - 0.125).abs() < 0.0001)
        );
        let bad = dir.0.join("short");
        assert!(
            render_with_audio(
                &p,
                &MediaCache::new(),
                0,
                1,
                &bad,
                &tools,
                &options,
                &mut |_, _| true
            )
            .is_err()
        );
        assert!(!bad.exists());
        if let Ok(path) = std::env::var("PICASSO_IMF_MULTI_TEST_COPY") {
            publish(&multi, Path::new(&path)).unwrap();
        }
        if let Ok(path) = std::env::var("PICASSO_IMF_TEST_COPY") {
            let out = PathBuf::from(path);
            publish(&target, &out).unwrap();
        }
    }
}
