//! Optional local LibRaw still conversion. No bundled executable, shell, network, fake RAW
//! decoding, or edits to the source file. Explicit machine-local configuration is required.
//! dcraw_emu's real 16-bit P6 output is validated before encoding to a persistent PNG derivative.
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[path = "raw_metadata.rs"]
mod raw_metadata;
pub use raw_metadata::{identify_header,RawHeader};

pub const RAW_EXTENSIONS: &[&str] = &[
    "dng", "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "raf", "rw2", "orf", "pef", "raw",
    "srw", "3fr", "iiq", "mos", "mrw", "erf", "kdc", "dcr", "x3f", "rwl",
];
const MAX_PIXELS: usize = 32 * 1024 * 1024;
const MAX_OUTPUT: usize = MAX_PIXELS * 6 + 4096;
const MAX_INPUT: u64 = 1024 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(120);

pub fn is_raw_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .is_some_and(|v| RAW_EXTENSIONS.iter().any(|e| v.eq_ignore_ascii_case(e)))
}

/// No terminal/bidi controls in metadata values, preference paths or display labels.
pub(crate) fn unsafe_display_char(c:char)->bool{
    c.is_control()||matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'|'\u{fff9}'..='\u{fffb}'|'\u{e0000}'..='\u{e007f}')
}
pub fn safe_raw_label(name:&str)->String{
    let name=name.chars().filter(|c|!unsafe_display_char(*c)).take(256).collect::<String>();
    if name.trim().is_empty(){"RAW still".into()}else{name}
}

/// Refuse special files, final symlink aliases and relative paths. Unix open is nonblocking
/// and no-follow even if the object is swapped between metadata and opening.
fn open_local_regular(path:&Path,max:u64)->Result<File,String>{
    if !path.is_absolute(){return Err("Use an absolute local file path".into());}
    let facts=fs::symlink_metadata(path).map_err(|e|e.to_string())?;
    if !facts.file_type().is_file()||facts.len()==0||facts.len()>max{return Err("Select a regular, non-symlink local file within the size limit".into());}
    let mut options=OpenOptions::new();options.read(true);
    #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;options.custom_flags(libc::O_NONBLOCK|libc::O_NOFOLLOW);}
    let file=options.open(path).map_err(|e|e.to_string())?;
    let opened=file.metadata().map_err(|e|e.to_string())?;
    if !opened.is_file()||opened.len()==0||opened.len()>max{return Err("The selected source is not a bounded regular file".into());}
    #[cfg(unix)] {use std::os::unix::fs::MetadataExt;if facts.dev()!=opened.dev()||facts.ino()!=opened.ino(){return Err("The selected file changed while opening".into());}}
    Ok(file)
}

fn executable_basename(path:&Path)->bool{
    path.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.eq_ignore_ascii_case("dcraw_emu")||n.eq_ignore_ascii_case("dcraw_emu.exe"))
}
fn native_binary_header(file:&mut File)->Result<bool,String>{
    let mut magic=[0_u8;4];file.read_exact(&mut magic).map_err(|e|e.to_string())?;
    // Genuine native executable signature, not a script or arbitrary shell-command alias.
    #[cfg(target_os="linux")] {Ok(magic==*b"\x7fELF")}
    #[cfg(target_os="windows")] {Ok(magic[..2]==*b"MZ")}
    #[cfg(target_os="macos")] {Ok(matches!(magic,[0xfe,0xed,0xfa,0xce]|[0xce,0xfa,0xed,0xfe]|[0xfe,0xed,0xfa,0xcf]|[0xcf,0xfa,0xed,0xfe]|[0xca,0xfe,0xba,0xbe]|[0xbe,0xba,0xfe,0xca]|[0xca,0xfe,0xba,0xbf]|[0xbf,0xba,0xfe,0xca]))}
    #[cfg(not(any(target_os="linux",target_os="windows",target_os="macos")))] {Ok(false)}
}
/// The selected executable is not read from a project or a media file, and is never found by
/// searching potentially untrusted PATH entries. A machine-local opt-in is the only source.
pub fn converter_path(configured: Option<&Path>) -> Result<PathBuf, String> {
    let candidate = configured.map(Path::to_path_buf).or_else(||std::env::var_os("PICASSO_LIBRAW_CONVERTER").map(PathBuf::from))
        .ok_or("Camera RAW conversion is disabled. Choose a trusted LibRaw dcraw_emu in System Preferences (or set PICASSO_LIBRAW_CONVERTER).")?;
    if !candidate.is_absolute()||!executable_basename(&candidate)||candidate.to_str().is_none_or(|v|v.len()>4096||v.chars().any(unsafe_display_char)){
        return Err("Choose the full path of a trusted LibRaw dcraw_emu executable".into());
    }
    let mut file=open_local_regular(&candidate,128*1024*1024)?;
    let canonical=fs::canonicalize(&candidate).map_err(|e|format!("LibRaw executable unavailable: {e}"))?;
    if !executable_basename(&canonical)||!native_binary_header(&mut file)?{return Err("Choose a native LibRaw dcraw_emu executable, not an alias or script".into());}
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        let mode=file.metadata().map_err(|e|e.to_string())?.permissions().mode();
        if mode&0o111==0||mode&0o022!=0{return Err("The LibRaw converter must be executable and not writable by other users".into());}
    }
    Ok(canonical)
}

/// A durable 16-bit PNG derivative. Original camera RAW is not altered; edit operations work
/// on the derivative, not on camera sensor samples. The path is never a temporary playback cache.
#[derive(Debug)]
pub struct ConvertedRaw {
    pub png: PathBuf,
    pub width: u32,
    pub height: u32,
    pub header:Option<RawHeader>,
}

fn token<'a>(input: &'a [u8], pos: &mut usize) -> Result<&'a [u8], String> {
    loop {
        while *pos<=4096 && input.get(*pos).is_some_and(u8::is_ascii_whitespace) {
            *pos += 1;
        }
        if input.get(*pos) == Some(&b'#') {
            while *pos<=4096 && input.get(*pos).is_some_and(|c| *c != b'\n') {
                *pos += 1;
            }
        } else {
            break;
        }
        if *pos > 4096 {
            return Err("LibRaw PPM header too long".into());
        }
    }
    let start = *pos;
    while *pos<=4096 && input
        .get(*pos)
        .is_some_and(|v| !v.is_ascii_whitespace() && *v != b'#')
    {
        *pos += 1;
    }
    if start == *pos || *pos > 4096 {
        return Err("Invalid LibRaw PPM header".into());
    }
    Ok(&input[start..*pos])
}

fn ppm16(input: &[u8]) -> Result<(u32, u32, usize), String> {
    let mut pos = 0;
    if token(input, &mut pos)? != b"P6" {
        return Err("LibRaw did not return binary RGB PPM".into());
    }
    let number = |p: &mut usize| -> Result<u32, String> {
        std::str::from_utf8(token(input, p)?)
            .map_err(|_| "Invalid LibRaw PPM dimensions".to_string())?
            .parse::<u32>()
            .map_err(|_| "Invalid LibRaw PPM dimensions".to_string())
    };
    let (w, h) = (number(&mut pos)?, number(&mut pos)?);
    if number(&mut pos)? != 65535 {
        return Err("LibRaw did not return native 16-bit RGB".into());
    }
    // One delimiter belongs to the format, not a series of whitespace-valued pixel bytes.
    if !input.get(pos).is_some_and(u8::is_ascii_whitespace) {
        return Err("Invalid LibRaw PPM raster delimiter".into());
    }
    pos += 1;
    if input.get(pos - 1) == Some(&b'\r') && input.get(pos) == Some(&b'\n') {
        pos += 1;
    }
    let pixels = (w as usize)
        .checked_mul(h as usize)
        .ok_or("RAW dimensions overflow")?;
    if w == 0 || h == 0 || w > 16384 || h > 16384 || pixels > MAX_PIXELS {
        return Err("RAW exceeds the 32-megapixel still conversion limit".into());
    }
    if input.len().checked_sub(pos) != Some(pixels * 6) {
        return Err("LibRaw produced a truncated or oversized raster".into());
    }
    Ok((w, h, pos))
}

/// Explicit local development options for future RAW imports, not a sensor-data edit stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RawWhiteBalance {
    #[default]
    Camera,
    Average,
    Daylight,
}
impl RawWhiteBalance {
    pub const ALL:[Self;3]=[Self::Camera,Self::Average,Self::Daylight];
    pub fn label(self)->&'static str {match self {Self::Camera=>"Camera",Self::Average=>"Auto average",Self::Daylight=>"Daylight"}}
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct RawDevelopment {
    pub white_balance:RawWhiteBalance,
    pub exposure_tenths:i16,
    /// LibRaw native highlight policy: clip, unclip or blend.
    pub highlights:u8,
    pub half_size:bool,
}
impl RawDevelopment {
    pub fn sanitized(mut self)->Self {
        self.exposure_tenths=self.exposure_tenths.clamp(-20,20);
        self.highlights=self.highlights.min(2);self
    }
    pub fn prefs(self)->String{
        let s=self.sanitized();
        let wb=match s.white_balance{RawWhiteBalance::Camera=>0,RawWhiteBalance::Average=>1,RawWhiteBalance::Daylight=>2};
        format!("{wb},{},{},{}",s.exposure_tenths,s.highlights,u8::from(s.half_size))
    }
    pub fn from_prefs(text:&str)->Option<Self>{
        let mut v=text.split(',');
        let white_balance=match v.next()?{"0"=>RawWhiteBalance::Camera,"1"=>RawWhiteBalance::Average,"2"=>RawWhiteBalance::Daylight,_=>return None};
        let exposure_tenths=v.next()?.parse().ok()?;
        let highlights=v.next()?.parse().ok()?;
        let half_size=match v.next()?{"0"=>false,"1"=>true,_=>return None};
        if v.next().is_some(){return None;}
        Some(Self {white_balance,exposure_tenths,highlights,half_size}.sanitized())
    }
    pub fn label(self)->String{
        let s=self.sanitized();
        format!("{} · {:+.1} EV · {} · {}",s.white_balance.label(),f32::from(s.exposure_tenths)/10.0,
            ["Clip highlights","Unclip highlights","Blend highlights"][usize::from(s.highlights)],if s.half_size{"Half size"}else{"Full size"})
    }
}
fn read_converter(converter: &Path, source: &Path, settings: RawDevelopment) -> Result<Vec<u8>, String> {
    let settings=settings.sanitized();
    let mut command=Command::new(converter);
    // Do not leak inherited application credentials or allow LD_PRELOAD/PATH injection.
    // The chosen binary must be locally installed with its native library dependencies.
    command.env_clear().env("OMP_NUM_THREADS","2");
    #[cfg(target_os="windows")]
    if let Some(root)=std::env::var_os("SystemRoot"){command.env("SystemRoot",root);}
    if let Some(folder)=source.parent(){command.current_dir(folder);}

    // Always 16-bit SDR sRGB with no automatic brightening. Typed settings never accept shell
    // arguments, file paths or ICC profiles from the RAW file.
    command.args(["-6","-W"]);
    match settings.white_balance{
        RawWhiteBalance::Camera=>{command.arg("-w");}
        RawWhiteBalance::Average=>{command.arg("-a");}
        RawWhiteBalance::Daylight=>{}
    }
    command.args(["-o","1","-g","2.4","12.92"]);
    if settings.exposure_tenths!=0{
        let multiplier=2.0_f32.powf(f32::from(settings.exposure_tenths)/10.0);
        command.arg("-aexpo").arg(format!("{multiplier:.6}")).arg("0");
    }
    if settings.highlights!=0{command.arg("-H").arg(settings.highlights.to_string());}
    if settings.half_size{command.arg("-h");}
    let mut child=command.args(["-Z","-"]).arg(source)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("LibRaw could not start: {e}"))?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("LibRaw output unavailable".into());
    };
    std::thread::scope(|scope| {
        let reader = scope.spawn(move || -> Result<Vec<u8>, String> {
            let mut out = Vec::new();
            stdout
                .take((MAX_OUTPUT + 1) as u64)
                .read_to_end(&mut out)
                .map_err(|e| format!("LibRaw output: {e}"))?;
            if out.len() > MAX_OUTPUT {
                return Err("LibRaw output exceeded the safe 32-megapixel limit".into());
            }
            Ok(out)
        });
        let deadline = Instant::now() + TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25))
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err("LibRaw conversion timed out".to_string());
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(format!("LibRaw process: {e}"));
                }
            }
        };
        let out = reader
            .join()
            .map_err(|_| "LibRaw output worker failed".to_string())??;
        if !status?.success() {
            return Err("LibRaw could not decode this camera RAW file; the camera or file may be unsupported".into());
        }
        Ok(out)
    })
}

/// Convert from a selected local RAW photo to a new persistent file. All paths are absolute;
/// no subsidiary command arguments are accepted from the input. This never writes adjacent to
/// the source or overwrites an existing derivative.
pub fn convert_to_png(
    source: &Path,
    configured_converter: Option<&Path>,
    destination: &Path,
) -> Result<ConvertedRaw, String> {
    develop_to_png(source,configured_converter,destination,RawDevelopment::default())
}

/// Develop a newly selected sensor still into a separate persistent RGB16 derivative.
pub fn develop_to_png(
    source:&Path,configured_converter:Option<&Path>,destination:&Path,settings:RawDevelopment,
)->Result<ConvertedRaw,String>{
    let converter=converter_path(configured_converter)?;
    if !source.file_name().and_then(|n|n.to_str()).is_some_and(is_raw_name){return Err("Not a supported camera RAW still extension".into());}
    let mut input=open_local_regular(source,MAX_INPUT)?;
    let expected=input.metadata().map_err(|e|e.to_string())?.len();
    // Work on a private immutable snapshot of the selected regular file. The decoder sees
    // neither the camera original nor its neighbouring files and metadata reads the same bytes.
    let staging=RawStaging::new(destination)?;
    let ext=source.extension().and_then(|e|e.to_str()).ok_or("RAW source extension unavailable")?;
    let snapshot=staging.path.join(format!("source.{ext}"));
    let mut copy=create_private_file(&snapshot)?;
    let length=std::io::copy(&mut Read::by_ref(&mut input).take(MAX_INPUT+1),&mut copy).map_err(|e|e.to_string())?;
    if length!=expected||length>MAX_INPUT{return Err("The RAW source changed or exceeded its size limit".into());}
    copy.flush().map_err(|e|e.to_string())?;drop(copy);
    let header=identify_header(&snapshot).ok();
    let mut raster=read_converter(&converter,&snapshot,settings)?;
    let (width,height,offset)=ppm16(&raster)?;
    if cfg!(target_endian="little"){for sample in raster[offset..].chunks_exact_mut(2){sample.swap(0,1);}}
    let stem=source.file_stem().and_then(|s|s.to_str()).unwrap_or("RAW");
    let safe:String=stem.chars().filter(|c|c.is_alphanumeric()||*c=='-'||*c=='_').take(50).collect();
    let png=staging.destination.join(format!("{safe}-RAW16-{}.png",staging.nonce));
    let pending=staging.path.join("developed.png");
    let mut file=create_private_file(&pending)?;
    PngEncoder::new(&mut file).write_image(&raster[offset..],width,height,ExtendedColorType::Rgb16).map_err(|e|format!("RAW PNG encode: {e}"))?;
    file.sync_all().map_err(|e|format!("RAW PNG write: {e}"))?;drop(file);
    // Hard link is atomic and refuses an already existing file, including symlinks. No partial
    // final PNG can appear and no existing derivative or original can be overwritten.
    publish_new(&pending,&png)?;
    Ok(ConvertedRaw{png,width,height,header})
}

/// Read only a newly published bounded PNG derivative. Queue completion stores paths/metadata,
/// not potentially hundreds of megabytes for every pending RAW import.
pub fn read_developed_png(path:&Path)->Result<Vec<u8>,String>{
    let file=open_local_regular(path,(MAX_OUTPUT+1024*1024)as u64)?;
    let mut bytes=Vec::new();
    file.take((MAX_OUTPUT+1024*1024+1)as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    // Bound the *declared raster*, not just the compressed byte length. A hostile replacement
    // of the generated file must not drive the general still decoder to allocate a giant image.
    if bytes.len()>MAX_OUTPUT+1024*1024||bytes.get(..16)!=Some(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")||bytes.get(24..29)!=Some(&[16,2,0,0,0]){
        return Err("Invalid or oversized RAW RGB16 derivative".into());
    }
    let dimensions=bytes.get(16..24).ok_or("Missing RAW derivative dimensions")?;
    let width=u32::from_be_bytes([dimensions[0],dimensions[1],dimensions[2],dimensions[3]])as usize;
    let height=u32::from_be_bytes([dimensions[4],dimensions[5],dimensions[6],dimensions[7]])as usize;
    if width==0||height==0||width>16384||height>16384||width.checked_mul(height).is_none_or(|pixels|pixels>MAX_PIXELS){
        return Err("RAW derivative exceeds the 32-megapixel limit".into());
    }
    Ok(bytes)
}

fn create_private_file(path:&Path)->Result<File,String>{
    let mut options=OpenOptions::new();options.write(true).create_new(true);
    #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
    options.open(path).map_err(|e|format!("RAW private file: {e}"))
}
fn publish_new(pending:&Path,final_path:&Path)->Result<(),String>{
    fs::hard_link(pending,final_path).map_err(|e|format!("RAW derivative publication (no overwrite): {e}"))
}
struct RawStaging{destination:PathBuf,path:PathBuf,nonce:String}
impl RawStaging{
    fn new(destination:&Path)->Result<Self,String>{
        if !destination.is_absolute(){return Err("RAW derivative directory must be absolute".into());}
        let mut destination_builder=fs::DirBuilder::new();destination_builder.recursive(true);
        #[cfg(unix)] {use std::os::unix::fs::DirBuilderExt;destination_builder.mode(0o700);}
        destination_builder.create(destination).map_err(|e|format!("RAW import folder: {e}"))?;
        let facts=fs::symlink_metadata(destination).map_err(|e|e.to_string())?;
        if !facts.file_type().is_dir(){return Err("RAW derivative folder must be a real directory, not a symlink".into());}
        #[cfg(unix)] {use std::os::unix::fs::PermissionsExt;if facts.permissions().mode()&0o022!=0{return Err("RAW derivative folder must not be writable by other users".into());}}
        let destination=fs::canonicalize(destination).map_err(|e|e.to_string())?;
        static SERIAL:AtomicU64=AtomicU64::new(0);
        let nonce=format!("{}-{}-{}",SystemTime::now().duration_since(UNIX_EPOCH).map_or(0,|t|t.as_nanos()),std::process::id(),SERIAL.fetch_add(1,Ordering::Relaxed));
        let path=destination.join(format!(".raw-stage-{nonce}"));
        let mut builder=fs::DirBuilder::new();
        #[cfg(unix)] {use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
        builder.create(&path).map_err(|e|format!("RAW private staging directory: {e}"))?;
        Ok(Self{destination,path,nonce})
    }
}
impl Drop for RawStaging{fn drop(&mut self){let _=fs::remove_dir_all(&self.path);}}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn raw_refuses_aliases_scripts_special_files_and_output_clobber()->Result<(),String>{
        use std::os::unix::fs::{symlink,PermissionsExt};
        let root=std::env::temp_dir().join(format!("picasso-raw-security-{}",std::process::id()));
        fs::create_dir_all(&root).map_err(|e|e.to_string())?;
        let source=root.join("source.dng");fs::write(&source,b"contents").map_err(|e|e.to_string())?;
        let alias=root.join("alias.dng");symlink(&source,&alias).map_err(|e|e.to_string())?;
        assert!(open_local_regular(&alias,MAX_INPUT).is_err());
        assert!(identify_header(&alias).is_err());
        assert!(open_local_regular(Path::new("relative.dng"),MAX_INPUT).is_err());
        assert!(open_local_regular(&root,MAX_INPUT).is_err());
        let executable=root.join("dcraw_emu");
        fs::write(&executable,b"#!/bin/sh\nexit 0\n").map_err(|e|e.to_string())?;
        fs::set_permissions(&executable,fs::Permissions::from_mode(0o700)).map_err(|e|e.to_string())?;
        assert!(converter_path(Some(&executable)).is_err());
        fs::remove_file(&executable).map_err(|e|e.to_string())?;
        symlink(&source,&executable).map_err(|e|e.to_string())?;
        assert!(converter_path(Some(&executable)).is_err());
        #[cfg(target_os="linux")]
        {
            let fifo=root.join("pipe.dng");
            let status=Command::new("/usr/bin/mkfifo").arg(&fifo).status().map_err(|e|e.to_string())?;
            assert!(status.success());
            assert!(open_local_regular(&fifo,MAX_INPUT).is_err());
            assert!(identify_header(&fifo).is_err());
        }
        let dest=root.join("derivatives");fs::create_dir(&dest).map_err(|e|e.to_string())?;
        fs::set_permissions(&dest,fs::Permissions::from_mode(0o700)).map_err(|e|e.to_string())?;
        let redirected=root.join("redirected");symlink(&dest,&redirected).map_err(|e|e.to_string())?;
        assert!(RawStaging::new(&redirected).is_err());
        let stage=RawStaging::new(&dest)?;let stage_path=stage.path.clone();
        let pending=stage.path.join("pending");fs::write(&pending,b"new pixels").map_err(|e|e.to_string())?;
        let existing=dest.join("existing.png");fs::write(&existing,b"old pixels").map_err(|e|e.to_string())?;
        assert!(publish_new(&pending,&existing).is_err());
        let link=dest.join("alias.png");symlink(&existing,&link).map_err(|e|e.to_string())?;
        assert!(publish_new(&pending,&link).is_err());assert_eq!(fs::read(&existing).map_err(|e|e.to_string())?,b"old pixels");
        let final_path=dest.join("new.png");publish_new(&pending,&final_path)?;
        drop(stage);assert!(!stage_path.exists());assert_eq!(fs::read(&final_path).map_err(|e|e.to_string())?,b"new pixels");
        assert_eq!(safe_raw_label("test\n\u{202e}name"),"testname");
        assert!(read_developed_png(&alias).is_err());
        // A tiny compressed/header-only file may claim a giant RGB16 raster. Refuse before
        // passing it to the image decoder or allocating as if it were the original conversion.
        let bogus=dest.join("giant.png");let mut header=b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        header.extend(16384_u32.to_be_bytes());header.extend(16384_u32.to_be_bytes());header.extend([16,2,0,0,0,0,0,0,0]);
        fs::write(&bogus,header).map_err(|e|e.to_string())?;
        assert!(read_developed_png(&bogus).is_err());

        let _=fs::remove_dir_all(root);Ok(())
    }

    #[test]
    fn ppm_header_is_strict_and_does_not_eat_whitespace_pixels() -> Result<(), String> {
        let mut bytes = b"P6\n# test\n1 1\n65535\n".to_vec();
        let header = bytes.len();
        bytes.extend([0x20, 0x0a, 0x00, 0x01, 0xff, 0xff]);
        assert_eq!(ppm16(&bytes)?, (1, 1, header));
        assert!(ppm16(&bytes[..bytes.len() - 1]).is_err());
        assert!(ppm16(b"P6\n1 1\n255\nabc").is_err());
        assert!(ppm16(b"P6\n999999 999999\n65535\n").is_err());
        assert!(converter_path(Some(Path::new("dcraw_emu"))).is_err());
        assert!(converter_path(Some(Path::new("/bin/sh"))).is_err());
        assert!(is_raw_name("foo.DNG") && is_raw_name("photo.CR3"));
        assert!(!is_raw_name("clip.braw") && !is_raw_name("photo.png"));
        Ok(())
    }

    #[test]
    fn raw_settings_are_bounded_and_roundtrip(){
        let settings=RawDevelopment {white_balance:RawWhiteBalance::Average,exposure_tenths:999,highlights:9,half_size:true};
        assert_eq!(RawDevelopment::from_prefs(&settings.prefs()),Some(settings.sanitized()));
        assert!(RawDevelopment::from_prefs("2,1,1,1,unexpected").is_none());
        assert_eq!(RawDevelopment::from_prefs("0,0,0,0"),Some(RawDevelopment::default()));
    }

    /// The official converter must actually change RGB16 sensor development, not merely labels.
    #[test]
    fn official_libraw_development_changes_white_balance_exposure_and_dimensions()->Result<(),String>{
        let Some(configured)=std::env::var_os("PICASSO_LIBRAW_CONVERTER")else{return Ok(());};
        let configured=PathBuf::from(configured);
        let root=std::env::temp_dir().join(format!("picasso-libraw-development-{}",std::process::id()));
        fs::create_dir_all(&root).map_err(|e|e.to_string())?;
        let source=root.join("synthetic.dng");
        let original=include_bytes!("../tests/fixtures/synthetic-bayer.dng");
        fs::write(&source,original).map_err(|e|e.to_string())?;
        let convert=|settings|->Result<(ConvertedRaw,Vec<u16>),String>{
            let c=develop_to_png(&source,Some(&configured),&root.join("derivatives"),settings)?;
            let image=image::open(&c.png).map_err(|e|e.to_string())?;
            assert_eq!(image.color(),image::ColorType::Rgb16);
            Ok((c,image.into_rgb16().into_raw()))
        };
        let (base,b)=convert(RawDevelopment::default())?;
        let (wb,w)=convert(RawDevelopment{white_balance:RawWhiteBalance::Average,..Default::default()})?;
        let (exp,e)=convert(RawDevelopment{exposure_tenths:10,..Default::default()})?;
        let (half,h)=convert(RawDevelopment{half_size:true,..Default::default()})?;
        assert_ne!(b,w);assert_ne!(b,e);assert!(e.iter().map(|v|u64::from(*v)).sum::<u64>()>b.iter().map(|v|u64::from(*v)).sum());
        assert_eq!((half.width,half.height),(32,32));assert_eq!(h.len(),32*32*3);
        assert!(b.iter().any(|v|v%257!=0)&&w.iter().any(|v|v%257!=0)&&e.iter().any(|v|v%257!=0));
        assert_ne!(base.png,wb.png);assert_ne!(base.png,exp.png);
        assert_eq!(fs::read(&source).map_err(|e|e.to_string())?,original);
        let _=fs::remove_dir_all(root);Ok(())
    }

    /// Run with PICASSO_LIBRAW_CONVERTER set to the trusted existing official dcraw_emu. No
    /// installation/network from the test, and no claim that unsupported cameras were tested.
    #[test]
    fn official_libraw_demosaics_generated_dng_to_exact_sixteen_bit_png() -> Result<(), String> {
        let Some(configured) = std::env::var_os("PICASSO_LIBRAW_CONVERTER") else {
            return Ok(());
        };
        let configured = PathBuf::from(configured);
        let root = std::env::temp_dir().join(format!("picasso-libraw-real-{}", std::process::id()));
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let source = root.join("synthetic-bayer.dng");
        let original = include_bytes!("../tests/fixtures/synthetic-bayer.dng");
        fs::write(&source, original).map_err(|e| e.to_string())?;
        let converted = convert_to_png(&source, Some(&configured), &root.join("derivatives"))?;
        assert_eq!((converted.width, converted.height), (64, 64));
        let verified = image::open(&converted.png).map_err(|e| e.to_string())?;
        assert_eq!(verified.color(), image::ColorType::Rgb16);
        let samples = verified.into_rgb16().into_raw();
        // Independent CLI invocation with actual official converter; match every RGB16 sample.
        let direct = Command::new(converter_path(Some(&configured))?)
            .args(["-6", "-W", "-w", "-o", "1", "-g", "2.4", "12.92", "-Z", "-"])
            .arg(&source)
            .output()
            .map_err(|e| e.to_string())?;
        assert!(direct.status.success());
        assert!(direct.stdout.starts_with(b"P6\n64 64\n65535\n"));
        let expected = direct.stdout[b"P6\n64 64\n65535\n".len()..]
            .chunks_exact(2)
            .map(|p| u16::from_be_bytes([p[0], p[1]]))
            .collect::<Vec<_>>();
        assert_eq!(samples, expected);
        assert!(samples.iter().any(|v| v % 257 != 0)); // not an upsampled 8-bit picture
        assert!(samples
            .chunks_exact(3)
            .any(|p| p[0] != p[1] && p[1] != p[2])); // actual Bayer color
        assert_eq!(fs::read(&source).map_err(|e| e.to_string())?, original);
        assert!(converted.header.as_ref().is_some_and(|h|h.dimensions==Some((64,64))));
        assert_eq!(read_developed_png(&converted.png)?,fs::read(&converted.png).map_err(|e|e.to_string())?);
        let other = convert_to_png(&source, Some(&configured), &root.join("derivatives"))?;
        assert_ne!(other.png, converted.png);
        assert!(converted.png.is_file());
        let bad = root.join("broken.dng");
        fs::write(&bad, b"not camera raw").map_err(|e| e.to_string())?;
        assert!(convert_to_png(&bad, Some(&configured), &root.join("derivatives")).is_err());
        assert!(fs::read_dir(root.join("derivatives")).map_err(|e|e.to_string())?.all(|entry|entry.is_ok_and(|e|!e.file_name().to_string_lossy().starts_with(".raw-stage-"))));
        let _ = fs::remove_dir_all(root);
        Ok(())
    }
}
