//! `picasso-bridge`: moves DaVinci Resolve projects into Picasso Suite from the command line.
//!
//! ```text
//! picasso-bridge info <file.drp>              what the file holds, and which media is missing
//! picasso-bridge convert <file.drp> [out]     writes a Picasso Suite project (default: next to it)
//! picasso-bridge export-otio <project.picasso> [out.otio]
//! picasso-bridge export-xml <project.picasso> [out.xml]
//! picasso-bridge install-linux [--exec PATH]  opens Resolve files with Picasso Suite from the
//!                                             desktop (Linux: a .desktop entry and MIME types)
//! ```
//!
//! It reads `.drp` (project), `.drt` (timeline) and `.drb` (bin) archives and plain XML exports;
//! see the `picasso-drp` crate for what is read from them.

mod mcp;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage:
  picasso-bridge info <file.drp>
  picasso-bridge convert <file.drp> [out.picasso]
  picasso-bridge export-otio <project.picasso> [out.otio]
  picasso-bridge export-xml <project.picasso> [out.xml]
  picasso-bridge export-imf <project.picasso> <new-directory> [--language en] [--audio pt=/path/master.wav] ...
  picasso-bridge install-linux [--exec /path/to/picasso-suite]\n  picasso-bridge mcp --workspace /path/to/workspace";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("mcp") if args.len() == 3 && args[1] == "--workspace" => {
            mcp::serve(Path::new(&args[2]))
        }
        Some("info") => args.get(1).ok_or(USAGE.to_string()).and_then(|f| info(f)),
        Some("convert") => args
            .get(1)
            .ok_or(USAGE.to_string())
            .and_then(|f| convert(f, args.get(2).map(String::as_str))),
        Some("export-imf") if args.len() >= 3 => export_imf(&args[1], &args[2], &args[3..]),
        Some("export-otio" | "export-xml") if (2..=3).contains(&args.len()) => export_timeline(
            &args[1],
            args.get(2).map(String::as_str),
            args[0] == "export-xml",
        ),
        Some("install-linux") => {
            let exec = args
                .iter()
                .position(|a| a == "--exec")
                .and_then(|i| args.get(i + 1))
                .cloned();
            install_linux(exec)
        }
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn read(file: &str) -> Result<picasso_drp::DrpProject, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    picasso_drp::read(&bytes).map_err(|e| format!("{file}: {e}"))
}

fn stem(file: &str) -> String {
    Path::new(file).file_stem().map_or_else(
        || "Imported Project".to_string(),
        |s| s.to_string_lossy().into_owned(),
    )
}

fn info(file: &str) -> Result<(), String> {
    let p = read(file)?;
    println!(
        "Project:     {}",
        p.name.clone().unwrap_or_else(|| stem(file))
    );
    println!(
        "Frame rate:  {}",
        p.fps.map_or("not given".to_string(), |f| format!("{f}"))
    );
    match (p.width, p.height) {
        (Some(w), Some(h)) => println!("Picture:     {w} x {h}"),
        _ => println!("Picture:     not given"),
    }
    println!(
        "Documents:   {} of {} entries",
        p.documents,
        p.entries.len()
    );
    println!("Media:       {} references (not probed)",p.media.len());
    for m in &p.media{println!("  {:?}  {}",m.kind,m.path);}
    Ok(())
}

fn convert(file: &str, out: Option<&str>) -> Result<(), String> {
    let p = read(file)?;
    let project = picasso_drp::to_project(&p, &stem(file));
    let text = project.to_json().map_err(|e| e.to_string())?;
    let out = out.map_or_else(|| Path::new(file).with_extension("picasso"), PathBuf::from);
    // A conversion must never overwrite an existing project or follow an output symlink.
    use std::io::Write;
    let mut output=std::fs::OpenOptions::new().write(true).create_new(true).open(&out).map_err(|e|format!("{}: {e}",out.display()))?;
    if let Err(e)=output.write_all(text.as_bytes()).and_then(|_|output.sync_all()){
        drop(output);let _=std::fs::remove_file(&out);return Err(format!("{}: {e}",out.display()));
    }
    println!(
        "Wrote {} ({} media files)",
        out.display(),
        project.media.len()
    );
    Ok(())
}

/// Export the active timeline of a native Picasso project (JSON or SQLite). Resolve archives
/// only expose media references via `convert`; do not pretend they supply an editable timeline.
fn export_imf(input:&str, output:&str, args:&[String])->Result<(),String>{
    let mut audio=picasso_export::imf::AudioOptions::default();
    let mut primary_set=false;
    for pair in args.chunks(2) {
        let [flag,value]=pair else{return Err("Expected --language CODE or --audio CODE=path.wav".into())};
        match flag.as_str(){
            "--language" if !primary_set=>{audio.primary_language=value.clone();primary_set=true;}
            "--audio"=>{let (language,path)=value.split_once('=').ok_or("Expected --audio CODE=path.wav")?;
                audio.alternate.push(picasso_export::imf::AlternateAudio{language:language.into(),path:path.into()});}
            _=>return Err("Only --language and repeatable --audio CODE=path.wav options are supported".into())
        }
    }
    picasso_export::imf::validate_audio_options(&audio).map_err(|e|e.to_string())?;

    use std::io::Read;
    let file=std::fs::File::open(input).map_err(|e|e.to_string())?;
    if !file.metadata().map_err(|e|e.to_string())?.is_file(){return Err("Choose a regular Picasso project file".into());}
    let mut bytes=Vec::new();file.take((256<<20)+1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len()>256<<20{return Err("Project exceeds 256 MiB".into())}
    let text=if picasso_media::is_database(&bytes){picasso_media::from_bytes(&bytes).map_err(|e|e.to_string())?.0}else{String::from_utf8(bytes).map_err(|e|e.to_string())?};
    let mut project=picasso_core::Project::from_json(&text).map_err(|e|e.to_string())?;
    let base=std::fs::canonicalize(Path::new(input)).map_err(|e|e.to_string())?;
    let relinks:Vec<_>=project.media.iter().filter_map(|m|match &m.source {picasso_core::MediaSource::Image{path}|picasso_core::MediaSource::Video{path}|picasso_core::MediaSource::Audio{path} if Path::new(path).is_relative() && !path.contains(':')=>Some((m.id,base.parent()?.join(path).to_string_lossy().into_owned())),_=>None}).collect();
    for (media,path) in relinks{picasso_core::Command::RelinkMedia{media,path}.apply(&mut project).map_err(|e|e.to_string())?;}
    let tools=picasso_export::imf::Tools::from_env().map_err(|e|e.to_string())?;
    picasso_export::imf::validate_profile(&project,0,project.duration()).map_err(|e|e.to_string())?;
    let cache=picasso_export::imf::local_cache(&project).map_err(|e|e.to_string())?;
    let mut shown=u64::MAX;
    picasso_export::imf::render_with_audio(&project,&cache,0,project.duration(),Path::new(output),&tools,&audio,&mut |done,total|{if done!=shown{eprintln!("IMF {done}/{total}");shown=done;}true}).map_err(|e|e.to_string())?;
    println!("Published independently validated IMF package: {output}");Ok(())
}

fn export_timeline(file: &str, out: Option<&str>, xml: bool) -> Result<(), String> {
    use std::io::{Read, Write};
    const MAX_PROJECT: u64 = 256 * 1024 * 1024;
    let input = std::fs::File::open(file).map_err(|e| format!("{file}: {e}"))?;
    let meta = input.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX_PROJECT {
        return Err("Choose a regular Picasso project file under 256 MB".into());
    }
    let mut bytes = Vec::new();
    input
        .take(MAX_PROJECT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_PROJECT {
        return Err("Project exceeds 256 MB".into());
    }
    let text = if picasso_media::is_database(&bytes) {
        picasso_media::from_bytes(&bytes)
            .map_err(|e| e.to_string())?
            .0
    } else {
        String::from_utf8(bytes)
            .map_err(|_| "Not a native Picasso project; convert the source first")?
    };
    let project = picasso_core::Project::from_json(&text)
        .map_err(|e| format!("Not a readable Picasso project: {e}"))?;
    let (text, skipped, warning, ext) = if xml {
        let written = picasso_core::xmeml::to_xmeml(&project);
        (
            written.text,
            written.skipped,
            "unsupported (generated, retimed/audio compound or over-limit) XML clip(s) left out",
            "xml",
        )
    } else {
        let written = picasso_core::otio::to_otio_report(&project);
        (
            written.text,
            written.skipped_nested,
            "unsupported nested OTIO placement(s) preserved as gaps",
            "otio",
        )
    };
    let out = out.map_or_else(|| Path::new(file).with_extension(ext), PathBuf::from);
    // Never overwrite an existing export or input; failed writes are not left as final files.
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&out)
        .map_err(|e| format!("{}: {e}", out.display()))?;
    if let Err(e) = output
        .write_all(text.as_bytes())
        .and_then(|()| output.sync_all())
    {
        drop(output);
        let _ = std::fs::remove_file(&out);
        return Err(format!("{}: {e}", out.display()));
    }
    let name = &project.timeline_name;
    println!("Wrote {} (active timeline: {name})", out.display());
    if skipped > 0 {
        eprintln!("Warning: {skipped} {warning}");
    }
    Ok(())
}

/// The MIME types of Resolve's files, for the desktop's file associations.
const MIME_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-davinci-resolve-project">
    <comment>DaVinci Resolve project</comment>
    <glob pattern="*.drp"/>
  </mime-type>
  <mime-type type="application/x-davinci-resolve-timeline">
    <comment>DaVinci Resolve timeline</comment>
    <glob pattern="*.drt"/>
  </mime-type>
  <mime-type type="application/x-davinci-resolve-bin">
    <comment>DaVinci Resolve bin</comment>
    <glob pattern="*.drb"/>
  </mime-type>
  <mime-type type="application/x-picasso-project">
    <comment>Picasso Suite project</comment>
    <glob pattern="*.picasso"/>
  </mime-type>
</mime-info>
"#;

fn desktop_entry(exec: &str) -> String {
    format!(
        "[Desktop Entry]
Type=Application
Name=Picasso Suite
Comment=Video editor; opens DaVinci Resolve projects
Exec={exec} %f
Icon=picasso-suite
Terminal=false
Categories=AudioVideo;Video;AudioVideoEditing;
MimeType=application/x-picasso-project;application/x-davinci-resolve-project;application/x-davinci-resolve-timeline;application/x-davinci-resolve-bin;
"
    )
}

fn install_linux(exec: Option<String>) -> Result<(), String> {
    if !cfg!(target_os = "linux") {
        return Err(
            "install-linux registers Resolve files with Linux desktops; on this system open them \
             with File > Open in Picasso Suite"
                .to_string(),
        );
    }
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let data = std::env::var_os("XDG_DATA_HOME")
        .map_or_else(|| PathBuf::from(&home).join(".local/share"), PathBuf::from);
    // The app sits next to this tool unless told otherwise.
    let exec = exec.unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("picasso-suite")))
            .filter(|p| p.exists())
            .map_or_else(|| "picasso-suite".to_string(), |p| p.display().to_string())
    });
    let apps = data.join("applications");
    let mime = data.join("mime/packages");
    for dir in [&apps, &mime] {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let desktop = apps.join("picasso-suite.desktop");
    std::fs::write(&desktop, desktop_entry(&exec))
        .map_err(|e| format!("{}: {e}", desktop.display()))?;
    let mime_file = mime.join("picasso-suite.xml");
    std::fs::write(&mime_file, MIME_XML).map_err(|e| format!("{}: {e}", mime_file.display()))?;
    // Let the desktop see the new types; these tools are optional.
    let _ = std::process::Command::new("update-mime-database")
        .arg(data.join("mime"))
        .status();
    let _ = std::process::Command::new("update-desktop-database")
        .arg(&apps)
        .status();
    println!("Registered Picasso Suite for .drp, .drt, .drb and .picasso files");
    println!("  {}", desktop.display());
    println!("  {}", mime_file.display());
    println!("Starts: {exec}");
    Ok(())
}
