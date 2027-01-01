//! What differs between the desktop and the browser: file dialogs and background work.
//!
//! Dialogs run as futures. On the desktop a thread drives each one; in the browser the page's
//! event loop does. The result comes back through an [`Inbox`] that the UI empties every frame.

use std::future::Future;
use std::sync::{Arc, Mutex};

/// A file the user gave Picasso Suite, already read.
pub(crate) struct ImportedFile {
    pub name: String,
    /// Where it was on disk; the browser does not say.
    pub path: Option<String>,
    pub bytes: Vec<u8>,
}

/// Something that finished in the background.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // choosing a folder is desktop only
pub(crate) enum Incoming {
    Media(Vec<ImportedFile>),
    #[cfg(not(target_arch="wasm32"))]
    RawConverted { place: bool, result: Result<(ImportedFile,picasso_core::MediaNotes),String>, epoch:u64 },
    #[cfg(not(target_arch="wasm32"))]
    RawConverterSelected(String),
    #[cfg(not(target_arch="wasm32"))]
    ImfDestination{path:String,epoch:u64},
    #[cfg(not(target_arch="wasm32"))]
    ImfCompleted{id:u64,result:Result<String,String>},
    #[cfg(not(target_arch="wasm32"))]
    CloneDestination{source:String,folder:String,epoch:u64},
    #[cfg(not(target_arch="wasm32"))]
    CloneFinished{result:Result<String,String>,epoch:u64},
    /// A project file: a project database or JSON text.
    Project {
        name: String,
        path: Option<String>,
        bytes: Vec<u8>,
    },
    /// The place to save to was not chosen.
    SaveCancelled,
    ProjectSaveFinished { result: Result<(String, Option<String>), String>, epoch: u64, revision: u64 },
    ProjectSaveCancelled { epoch: u64 },
    /// A file was written; `project` says whether it was the project.
    Saved {
        name: String,
        path: Option<String>,
        project: bool,
    },
    /// A look-up table (`.cube` text) to put on the clip being graded.
    Lut {
        name: String,
        bytes: Vec<u8>,
    },
    /// A folder was chosen (desktop only).
    Folder(String),
    /// A file to render into was chosen (desktop only).
    ExportFile(String),
    /// A folder to import as a bin was chosen (desktop only).
    BinFolder(String),
    #[cfg(not(target_arch = "wasm32"))]
    AssetFolder(String),
    #[cfg(not(target_arch = "wasm32"))]
    LibraryMedia {
        file: ImportedFile,
        epoch: u64,
    },
    #[cfg(not(target_arch = "wasm32"))]
    LibraryLut {
        lut: picasso_color::Lut,
        clip: picasso_core::ClipId,
        node: usize,
        epoch: u64,
        revision: u64,
    },
    /// A folder to look in for media whose files moved was chosen (desktop only).
    #[cfg(not(target_arch = "wasm32"))]
    RelinkFolder(String),
    /// The media found in that folder, read in the background (desktop only).
    #[cfg(not(target_arch = "wasm32"))]
    Relinked {
        found: Vec<crate::relink::FoundFile>,
        /// Names no file under the folder has.
        absent: Vec<String>,
        /// Names more than one file has.
        ambiguous: Vec<String>,
        /// What each found file says about itself.
        facts: Vec<(
            picasso_core::MediaId,
            Option<crate::projectfile::MediaMetadata>,
        )>,
        folder: String,
    },
    /// A folder to archive the project into was chosen (desktop only).
    #[cfg(not(target_arch = "wasm32"))]
    ArchiveFolder(String),
    #[cfg(not(target_arch = "wasm32"))]
    ArchiveZip { path: String, epoch: u64 },
    #[cfg(not(target_arch = "wasm32"))]
    OpenZipArchive { archive: String, epoch: u64 },
    #[cfg(not(target_arch = "wasm32"))]
    OpenArchiveWorkspace { archive: String, folder: String, epoch: u64 },
    #[cfg(not(target_arch = "wasm32"))]
    ManagedArchiveRestored { result: Result<crate::media_management::RestoredArchive, String>, source: String, epoch: u64 },
    #[cfg(not(target_arch = "wasm32"))]
    RestoreZipArchive { archive: String, folder: String, epoch: u64 },
    PreconformedEdl { name: String, bytes: Vec<u8>, epoch: u64, media: picasso_core::MediaId },
    BinRead { name: String, bytes: Vec<u8>, epoch: u64 },
    MediaMetadataCsv {
        bytes: Vec<u8>,
        epoch: u64,
    },
    ProjectLibrary {
        folder: String,
        create: bool,
    },
    RestoreArchive(String),
    ArchiveRestored {
        result: Result<crate::media_management::RestoredArchive, String>,
        epoch: u64,
    },
    /// How far the archive has got: files copied of the total.
    ArchiveProgress {
        done: usize,
        total: usize,
    },
    /// The archive was written: what was copied, what was not there, and what failed.
    Archived {
        folder: String,
        copied: usize,
        missing: Vec<String>,
        failed: Vec<String>,
    },
    /// The bounced mix was written to this file (desktop only).
    Bounced(String),
    /// A clip was rendered to this file, to take its place (desktop only).
    Rendered {
        clip: picasso_core::ClipId,
        path: String,
    },
    /// A video or sound file read in the background: what its file says, ready to import
    /// (desktop only).
    #[cfg(not(target_arch = "wasm32"))]
    Probed {
        file: ImportedFile,
        sound_only: bool,
        probed: Result<picasso_media::MediaMetadata, String>,
    },
    /// A DaVinci Resolve file, unpacked and read in the background (desktop only).
    #[cfg(not(target_arch = "wasm32"))]
    Resolved {
        name: String,
        read: Result<picasso_drp::DrpProject, String>,
        /// The app's epoch when it was asked for: another project opened since wins.
        epoch: u64,
    },
    /// Another editor's timeline file, read in the background because it is large.
    TimelineRead {
        name: String,
        read: Result<picasso_core::otio::OtioTimeline, String>,
        /// The app's epoch when it was asked for: another project opened since wins.
        epoch: u64,
    },
    /// The codec of a video, read from its file in the background (desktop only).
    CodecLabel {
        media: picasso_core::MediaId,
        label: String,
    },
    /// How far the optimised copy of a file has got: pictures written of the total.
    ProxyProgress {
        source: String,
        done: u64,
        total: u64,
    },
    /// The optimised copy of a file was made (where it is), or could not be.
    ProxyDone {
        source: String,
        made: Result<String, String>,
    },
    Error(String),
}

/// A queue the background tasks put their results in.
#[derive(Clone, Default)]
pub(crate) struct Inbox(Arc<Mutex<Vec<Incoming>>>);

impl Inbox {
    pub fn push(&self, ctx: &egui::Context, item: Incoming) {
        if let Ok(mut queue) = self.0.lock() {
            queue.push(item);
        }
        ctx.request_repaint();
    }

    pub fn take(&self) -> Vec<Incoming> {
        self.0
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn(future: impl Future<Output = ()> + Send + 'static) {
    std::thread::spawn(move || pollster::block_on(future));
}

#[cfg(target_arch = "wasm32")]
fn spawn(future: impl Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(future);
}

#[cfg(not(target_arch = "wasm32"))]
fn path_of(handle: &rfd::FileHandle) -> Option<String> {
    Some(handle.path().to_string_lossy().into_owned())
}

#[cfg(target_arch = "wasm32")]
fn path_of(_: &rfd::FileHandle) -> Option<String> {
    None
}

/// File extensions of a project.
pub(crate) const PROJECT_EXTENSIONS: [&str; 2] = ["picasso", "json"];

/// File extensions of video the desktop app can read through FFmpeg.
pub(crate) const VIDEO_EXTENSIONS: [&str; 21] = [
    "mp4", "mov", "mkv", "webm", "avi", "mxf", "m4v", "ts", "mts", "m2ts", "wmv", "flv", "mpg",
    "mpeg", "ogv", "3gp", "3g2", "f4v", "vob", "dv", "asf",
];

pub(crate) fn is_video_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    VIDEO_EXTENSIONS
        .iter()
        .any(|e| lower.ends_with(&format!(".{e}")))
}

/// File extensions of sound the desktop app can read through FFmpeg.
pub(crate) const AUDIO_EXTENSIONS: [&str; 10] = [
    "wav", "mp3", "flac", "aac", "m4a", "ogg", "opus", "aif", "aiff", "wma",
];

pub(crate) fn is_audio_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    AUDIO_EXTENSIONS
        .iter()
        .any(|e| lower.ends_with(&format!(".{e}")))
}

/// Media that FFmpeg reads from its path (so the bytes are not read in advance).
pub(crate) fn is_path_media(name: &str) -> bool {
    is_video_name(name) || is_audio_name(name)
}

/// DaVinci Resolve's files that can be opened: projects, timelines, bins and XML exports.
pub(crate) const RESOLVE_EXTENSIONS: [&str; 4] = ["drp", "drt", "drb", "xml"];

pub(crate) fn is_resolve_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    RESOLVE_EXTENSIONS
        .iter()
        .any(|e| lower.ends_with(&format!(".{e}")))
}

pub(crate) fn is_project_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    PROJECT_EXTENSIONS
        .iter()
        .any(|e| lower.ends_with(&format!(".{e}")))
}

#[cfg(not(target_arch="wasm32"))]
pub(crate) fn is_raw_name(name:&str)->bool {picasso_decode::raw::is_raw_name(name)}
#[cfg(target_arch="wasm32")]
pub(crate) fn is_raw_name(_name:&str)->bool {false}

#[cfg(not(target_arch="wasm32"))]
pub(crate) fn pick_raw_converter(inbox:Inbox,ctx:egui::Context){
    spawn(async move {
        if let Some(handle)=rfd::AsyncFileDialog::new().set_title("Choose trusted LibRaw dcraw_emu executable").pick_file().await {
            inbox.push(&ctx,Incoming::RawConverterSelected(handle.path().to_string_lossy().into_owned()));
        }
    });
}

#[cfg(not(target_arch="wasm32"))]
pub(crate) fn pick_raw_stills(inbox:Inbox,ctx:egui::Context){
    spawn(async move {
        if let Some(handles)=rfd::AsyncFileDialog::new().set_title("Develop camera RAW stills")
            .add_filter("Camera RAW stills",picasso_decode::raw::RAW_EXTENSIONS).pick_files().await{
            let files=handles.into_iter().filter(|h|is_raw_name(&h.file_name())).map(|h|ImportedFile{
                name:h.file_name(),path:path_of(&h),bytes:Vec::new()
            }).collect();
            inbox.push(&ctx,Incoming::Media(files));
        }
    });
}

/// Lets the user pick images to import.
pub(crate) fn pick_media(inbox: Inbox, ctx: egui::Context) {
    spawn(async move {
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Import media");
        #[cfg(not(target_arch="wasm32"))]
        let dialog=dialog.add_filter("Camera RAW stills (LibRaw)",picasso_decode::raw::RAW_EXTENSIONS);
        let Some(handles) = dialog
            .add_filter("Images", &["png", "jpg", "jpeg"])
            .add_filter("Video", &VIDEO_EXTENSIONS)
            .add_filter("Audio", &AUDIO_EXTENSIONS)
            .add_filter("IMF Composition Playlist", &["xml"])
            .pick_files()
            .await
        else {
            return;
        };
        let mut files = Vec::new();
        for handle in handles {
            // A video is read by FFmpeg from its path; reading it all into memory would be slow.
            let bytes = if cfg!(not(target_arch = "wasm32")) && (is_path_media(&handle.file_name()) || is_raw_name(&handle.file_name())) {
                Vec::new()
            } else {
                handle.read().await
            };
            files.push(ImportedFile {
                name: handle.file_name(),
                path: path_of(&handle),
                bytes,
            });
        }
        inbox.push(&ctx, Incoming::Media(files));
    });
}

/// Lets the user pick a look-up table (`.cube`).
pub(crate) fn pick_lut(inbox: Inbox, ctx: egui::Context) {
    spawn(async move {
        let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Apply LUT")
            .add_filter("Cube LUT", &["cube"])
            .pick_file()
            .await
        else {
            return;
        };
        let bytes = handle.read().await;
        inbox.push(
            &ctx,
            Incoming::Lut {
                name: handle.file_name(),
                bytes,
            },
        );
    });
}

/// The largest picture the browser keeps: the roadmap's 720p proxy, so that a 4K still does
/// not fill the page's memory.
pub(crate) const BROWSER_PICTURE: (u32, u32) = (1280, 720);

/// A picture as this build keeps it: whole on the desktop, at most [`BROWSER_PICTURE`] in the
/// browser.
pub(crate) fn fit_picture(image: picasso_render::Decoded) -> picasso_render::Decoded {
    if cfg!(target_arch = "wasm32") {
        image.fit_within(BROWSER_PICTURE.0, BROWSER_PICTURE.1)
    } else {
        image
    }
}

/// Timelines and subtitles from other programs, opened as the project's files are.
pub(crate) fn is_timeline_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".otio", ".aaf", ".edl", ".srt", ".vtt"]
        .iter()
        .any(|e| lower.ends_with(e))
}

pub(crate) fn is_lut_name(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".cube")
}

/// Effect bundles: `.picef` (the roadmap's name).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use picasso_drp::bundle::is_bundle_name;

#[cfg(target_arch = "wasm32")]
pub(crate) const BUNDLE_EXTENSIONS: [&str; 1] = ["picef"];

/// Whether a file name is an effect bundle (the browser cannot install one, but says so).
#[cfg(target_arch = "wasm32")]
pub(crate) fn is_bundle_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    BUNDLE_EXTENSIONS
        .iter()
        .any(|e| lower.ends_with(&format!(".{e}")))
}

/// Whether a file on disk is bigger than an effect bundle may be. The browser has no path to ask
/// about, so nothing is refused here.
#[cfg(not(target_arch = "wasm32"))]
fn bundle_is_too_big(path: &std::path::Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.len() > picasso_drp::bundle::MAX_BUNDLE_BYTES)
        .unwrap_or(false)
}

/// Lets the user pick an effect bundle (`.picef`) to install.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_bundle(inbox: Inbox, ctx: egui::Context) {
    spawn(async move {
        let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Install Effect Bundle")
            .add_filter("Effect bundle", &["picef"])
            .pick_file()
            .await
        else {
            return;
        };
        // Refuse an oversized bundle before reading it into memory (desktop only: the browser has
        // no path to ask about).
        if path_of(&handle).is_some_and(|p| bundle_is_too_big(std::path::Path::new(&p))) {
            inbox.push(
                &ctx,
                Incoming::Error(format!(
                    "{}: the bundle is too big to read",
                    handle.file_name()
                )),
            );
            return;
        }
        let bytes = handle.read().await;
        inbox.push(
            &ctx,
            Incoming::Media(vec![ImportedFile {
                name: handle.file_name(),
                path: path_of(&handle),
                bytes,
            }]),
        );
    });
}

/// Lets the user pick a project to open.
pub(crate) fn pick_project(inbox: Inbox, ctx: egui::Context, epoch: u64) {
    spawn(async move {
        let dialog = rfd::AsyncFileDialog::new().set_title("Open project");
        #[cfg(not(target_arch = "wasm32"))]
        let dialog = dialog.add_filter("Portable Picasso archive", &["picarchive"]);
        let Some(handle) = dialog
            .add_filter("Picasso Suite project", &PROJECT_EXTENSIONS)
            .add_filter("DaVinci Resolve project", &RESOLVE_EXTENSIONS)
            .add_filter("Edit decision list", &["edl"])
            .add_filter("OpenTimelineIO", &["otio"])
            .add_filter("Final Cut Pro 7 / Premiere XML", &["xml"])
            .add_filter("AAF", &["aaf"])
            .add_filter("Subtitles", &["srt", "vtt"])
            .pick_file()
            .await
        else {
            return;
        };
        #[cfg(not(target_arch = "wasm32"))]
        if handle.file_name().to_ascii_lowercase().ends_with(".picarchive") {
            inbox.push(&ctx, Incoming::OpenZipArchive { archive: handle.path().to_string_lossy().into_owned(), epoch });
            return;
        }
        #[cfg(target_arch = "wasm32")]
        let _ = epoch;
        let bytes = handle.read().await;
        inbox.push(
            &ctx,
            Incoming::Project {
                name: handle.file_name(),
                path: path_of(&handle),
                bytes,
            },
        );
    });
}

/// A synced sibling is published by a single same-filesystem rename. Existing projects are
/// never truncated first; failed writes remove only the temporary file created by this call.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_project_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::{fs, io::{self,Write}, sync::atomic::{AtomicU64,Ordering}};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let parent=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||std::path::Path::new("."));
    let original=match fs::symlink_metadata(path){
        Ok(m) if m.is_file() && !m.file_type().is_symlink()=>Some(m),
        Ok(_)=>return Err(io::Error::other("Project destination is not a regular file")),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>None,
        Err(e)=>return Err(e),
    };
    let (temp,mut file)=loop {
        let n=COUNTER.fetch_add(1,Ordering::Relaxed);
        let temp=parent.join(format!(".picasso-save-{}-{n}.tmp",std::process::id()));
        match fs::OpenOptions::new().write(true).create_new(true).open(&temp){
            Ok(file)=>break(temp,file),
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>continue,
            Err(e)=>return Err(e),
        }
    };
    let result=(||{
        file.write_all(bytes)?;
        if let Some(m)=original.as_ref(){file.set_permissions(m.permissions())?;}
        file.sync_all()?;
        drop(file);
        // Catch a changed/redirected destination during this write instead of clobbering it.
        match (original.as_ref(),fs::symlink_metadata(path)){
            (None,Err(e)) if e.kind()==io::ErrorKind::NotFound=>{},
            (Some(old),Ok(now)) if now.is_file()&&!now.file_type().is_symlink()&&old.len()==now.len()&&old.modified().ok()==now.modified().ok()=>{},
            _=>return Err(io::Error::other("Project file changed during save; choose Save As to preserve both versions")),
        }
        fs::rename(&temp,path)?;
        #[cfg(unix)] { if let Ok(directory)=fs::File::open(parent){let _=directory.sync_all();} }
        Ok(())
    })();
    if result.is_err(){let _=fs::remove_file(&temp);}
    result
}

/// Writes the exact saved revision to `path` off the UI thread.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_project(inbox: Inbox, ctx: egui::Context, path: String, bytes: Vec<u8>,epoch:u64,revision:u64) {
    std::thread::spawn(move || {
        let name=std::path::Path::new(&path).file_name().map_or_else(||path.clone(),|n|n.to_string_lossy().into_owned());
        let result=write_project_atomic(std::path::Path::new(&path),&bytes).map(|()|(name,Some(path))).map_err(|e|format!("could not save: {e}"));
        inbox.push(&ctx,Incoming::ProjectSaveFinished{result,epoch,revision});
    });
}

pub(crate) fn save_project_as(inbox: Inbox,ctx:egui::Context,suggested:String,bytes:Vec<u8>,epoch:u64,revision:u64){
    spawn(async move {
        let Some(handle)=rfd::AsyncFileDialog::new().set_title("Save Project").set_file_name(suggested).add_filter("Picasso Suite project",&PROJECT_EXTENSIONS).save_file().await else {inbox.push(&ctx,Incoming::ProjectSaveCancelled{epoch});return;};
        #[cfg(not(target_arch="wasm32"))] let result=write_project_atomic(handle.path(),&bytes).map_err(|e|e.to_string());
        #[cfg(target_arch="wasm32")] let result=handle.write(&bytes).await.map_err(|e|e.to_string());
        let result=result.map(|()|(handle.file_name(),path_of(&handle)));
        inbox.push(&ctx,Incoming::ProjectSaveFinished{result,epoch,revision});
    });
}

/// Asks where to save `bytes`, then writes them. In the browser this is a download.
pub(crate) fn save_as(
    inbox: Inbox,
    ctx: egui::Context,
    suggested: String,
    filter: (&'static str, Vec<&'static str>),
    bytes: Vec<u8>,
    project: bool,
) {
    spawn(async move {
        let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Save")
            .set_file_name(suggested)
            .add_filter(filter.0, &filter.1)
            .save_file()
            .await
        else {
            inbox.push(&ctx, Incoming::SaveCancelled);
            return;
        };
        #[cfg(not(target_arch = "wasm32"))]
        let saved = if filter.0 == "Picasso Suite project" { write_project_atomic(handle.path(), &bytes).map_err(|e|e.to_string()) } else { handle.write(&bytes).await.map_err(|e|e.to_string()) };
        #[cfg(target_arch = "wasm32")]
        let saved = handle.write(&bytes).await.map_err(|e|e.to_string());
        match saved {
            Ok(()) => inbox.push(
                &ctx,
                Incoming::Saved {
                    name: handle.file_name(),
                    path: path_of(&handle),
                    project,
                },
            ),
            Err(e) => inbox.push(&ctx, Incoming::Error(format!("could not save: {e}"))),
        }
    });
}

#[cfg(not(target_arch="wasm32"))]
pub(crate) fn pick_clone_destination(inbox:Inbox,ctx:egui::Context,source:String,epoch:u64){spawn(async move{if let Some(folder)=rfd::AsyncFileDialog::new().set_title("Choose destination for verified media clone").pick_folder().await{inbox.push(&ctx,Incoming::CloneDestination{source,folder:folder.path().to_string_lossy().into_owned(),epoch});}});}

/// Lets the user pick a folder to export into.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_folder(inbox: Inbox, ctx: egui::Context) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Export into folder")
            .pick_folder()
            .await
        {
            inbox.push(
                &ctx,
                Incoming::Folder(handle.path().to_string_lossy().into_owned()),
            );
        }
    });
}

/// Lets the user pick a folder whose media is imported into a new bin.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_bin_folder(inbox: Inbox, ctx: egui::Context) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Import folder as bin")
            .pick_folder()
            .await
        {
            inbox.push(
                &ctx,
                Incoming::BinFolder(handle.path().to_string_lossy().into_owned()),
            );
        }
    });
}

/// Chooses a linked asset-library root; scanning runs on its own worker.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_asset_folder(inbox: Inbox, ctx: egui::Context) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Add asset library folder")
            .pick_folder()
            .await
        {
            inbox.push(
                &ctx,
                Incoming::AssetFolder(handle.path().to_string_lossy().into_owned()),
            );
        }
    });
}

/// Lets the user pick a folder to look in for media whose files moved.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_relink_folder(inbox: Inbox, ctx: egui::Context) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Find the media in")
            .pick_folder()
            .await
        {
            inbox.push(
                &ctx,
                Incoming::RelinkFolder(handle.path().to_string_lossy().into_owned()),
            );
        }
    });
}

/// Lets the user pick the folder the archive of the project goes into.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_archive_folder(inbox: Inbox, ctx: egui::Context) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Archive project in")
            .pick_folder()
            .await
        {
            inbox.push(
                &ctx,
                Incoming::ArchiveFolder(handle.path().to_string_lossy().into_owned()),
            );
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_project_library(inbox: Inbox, ctx: egui::Context, create: bool) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title(if create {
                "Choose an empty folder for the new library"
            } else {
                "Open project library"
            })
            .pick_folder()
            .await
        {
            inbox.push(
                &ctx,
                Incoming::ProjectLibrary {
                    folder: handle.path().to_string_lossy().into_owned(),
                    create,
                },
            );
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_restore_archive(inbox: Inbox, ctx: egui::Context) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Choose Picasso archive folder")
            .pick_folder()
            .await
        {
            inbox.push(
                &ctx,
                Incoming::RestoreArchive(handle.path().to_string_lossy().into_owned()),
            );
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_archive_zip(inbox: Inbox, ctx: egui::Context, epoch: u64, suggested: String) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new().set_title("Export portable project archive").add_filter("Picasso Archive", &["picarchive"]).set_file_name(suggested).save_file().await {
            inbox.push(&ctx, Incoming::ArchiveZip { path: handle.path().to_string_lossy().into_owned(), epoch });
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_restore_zip_archive(inbox: Inbox, ctx: egui::Context, epoch: u64) {
    spawn(async move {
        if let Some(archive) = rfd::AsyncFileDialog::new().set_title("Restore portable project archive").add_filter("Picasso Archive", &["picarchive", "zip"]).pick_file().await {
            if let Some(folder) = rfd::AsyncFileDialog::new().set_title("Choose destination for extracted project media").pick_folder().await {
                inbox.push(&ctx, Incoming::RestoreZipArchive { archive: archive.path().to_string_lossy().into_owned(), folder: folder.path().to_string_lossy().into_owned(), epoch });
            }
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_open_archive_workspace(inbox: Inbox, ctx: egui::Context, archive: String, epoch: u64) {
    spawn(async move {
        if let Some(folder) = rfd::AsyncFileDialog::new().set_title("Choose parent folder for a new editable archive workspace").pick_folder().await {
            inbox.push(&ctx, Incoming::OpenArchiveWorkspace { archive, folder: folder.path().to_string_lossy().into_owned(), epoch });
        }
    });
}

pub(crate) fn pick_preconformed_edl(inbox: Inbox, ctx: egui::Context, epoch: u64, media: picasso_core::MediaId) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new().set_title("Import pre-conformed EDL").add_filter("EDL", &["edl"]).pick_file().await {
            #[cfg(not(target_arch = "wasm32"))]
            if !std::fs::metadata(handle.path()).is_ok_and(|m| m.is_file() && m.len() <= 8 * 1024 * 1024) { inbox.push(&ctx, Incoming::Error("EDL exceeds 8 MB or is not a regular file".into())); return; }
            let bytes = handle.read().await;
            if bytes.len() <= 8 * 1024 * 1024 { inbox.push(&ctx, Incoming::PreconformedEdl { name: handle.file_name(), bytes, epoch, media }); } else { inbox.push(&ctx, Incoming::Error("EDL exceeds 8 MB".into())); }
        }
    });
}

pub(crate) fn pick_bin_file(inbox: Inbox, ctx: egui::Context, epoch: u64) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new().set_title("Import media bin").add_filter("Picasso Bin", &["picbin"]).pick_file().await {
            #[cfg(not(target_arch = "wasm32"))]
            if !std::fs::metadata(handle.path()).is_ok_and(|m| m.is_file() && m.len() <= 8 * 1024 * 1024) { inbox.push(&ctx, Incoming::Error("Bin exceeds 8 MB or is not a regular file".into())); return; }
            let bytes = handle.read().await;
            if bytes.len() <= 8 * 1024 * 1024 { inbox.push(&ctx, Incoming::BinRead { name: handle.file_name(), bytes, epoch }); } else { inbox.push(&ctx, Incoming::Error("Bin exceeds 8 MB".into())); }
        }
    });
}

pub(crate) fn pick_metadata_csv(inbox: Inbox, ctx: egui::Context, epoch: u64) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Import media metadata CSV")
            .add_filter("CSV", &["csv"])
            .pick_file()
            .await
        {
            #[cfg(not(target_arch = "wasm32"))]
            if !std::fs::metadata(handle.path())
                .is_ok_and(|m| m.is_file() && m.len() <= 4 * 1024 * 1024)
            {
                inbox.push(
                    &ctx,
                    Incoming::Error("Metadata CSV exceeds 4 MB or is not a regular file".into()),
                );
                return;
            }
            let bytes = handle.read().await;
            inbox.push(&ctx, Incoming::MediaMetadataCsv { bytes, epoch });
        }
    });
}

/// Lets the user choose the file a render goes into.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_export_file(
    inbox: Inbox,
    ctx: egui::Context,
    suggested: String,
    extension: &'static str,
) {
    spawn(async move {
        if let Some(handle) = rfd::AsyncFileDialog::new()
            .set_title("Render to")
            .set_file_name(suggested)
            .add_filter(extension.to_uppercase(), &[extension])
            .save_file()
            .await
        {
            inbox.push(
                &ctx,
                Incoming::ExportFile(handle.path().to_string_lossy().into_owned()),
            );
        }
    });
}

/// Whether images can be re-read from the paths a project remembers.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const CAN_READ_PATHS: bool = true;

/// Reads a file the project remembers by path. Always `None` in the browser.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_path(path: &str) -> Option<Vec<u8>> {
    if CAN_READ_PATHS {
        picasso_decode::read_bounded_local(std::path::Path::new(path),512*1024*1024).ok()
    } else {
        None
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn read_path(_path: &str) -> Option<Vec<u8>> {
    None
}

/// Reads the files the user dropped on the window and queues them as imports. On the desktop
/// they are read at once; in the browser the page reads them and the result arrives later.
pub(crate) fn queue_dropped(files: Vec<egui::DroppedFileHandle>, inbox: Inbox, ctx: egui::Context) {
    fn name_of(path: &std::path::Path) -> String {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut read = Vec::new();
        for file in &files {
            let name = name_of(file.path());
            // Refuse an oversized bundle before reading it into memory.
            if is_bundle_name(&name) && bundle_is_too_big(file.path()) {
                inbox.push(
                    &ctx,
                    Incoming::Error(format!("{name}: the bundle is too big to read")),
                );
                continue;
            }
            let bytes = if is_path_media(&name) || is_raw_name(&name) || name.to_ascii_lowercase().ends_with(".picarchive") {
                Ok(Vec::new())
            } else {
                file.bytes()
            };
            match bytes {
                Ok(bytes) => read.push(ImportedFile {
                    name,
                    path: Some(file.path().to_string_lossy().into_owned()),
                    bytes,
                }),
                Err(e) => inbox.push(&ctx, Incoming::Error(format!("{name}: {e}"))),
            }
        }
        if !read.is_empty() {
            inbox.push(&ctx, Incoming::Media(read));
        }
    }
    #[cfg(target_arch = "wasm32")]
    spawn(async move {
        let mut read = Vec::new();
        for file in &files {
            match file.bytes_async().await {
                Ok(bytes) => read.push(ImportedFile {
                    name: name_of(file.path()),
                    path: None,
                    bytes,
                }),
                Err(e) => inbox.push(
                    &ctx,
                    Incoming::Error(format!("{}: {e}", name_of(file.path()))),
                ),
            }
        }
        if !read.is_empty() {
            inbox.push(&ctx, Incoming::Media(read));
        }
    });
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod atomic_project_tests {
    use super::*;
    #[test]
    fn project_save_replaces_regular_file_without_temp_or_symlink_damage() {
        let root=std::env::temp_dir().join(format!("picasso-atomic-save-{}",std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path=root.join("project.picasso");
        write_project_atomic(&path,b"old").unwrap();
        write_project_atomic(&path,b"new complete project").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(),b"new complete project");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(),1);
        #[cfg(unix)] {
            let link=root.join("link.picasso");std::os::unix::fs::symlink(&path,&link).unwrap();
            assert!(write_project_atomic(&link,b"bad").is_err());
            assert_eq!(std::fs::read(&path).unwrap(),b"new complete project");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(not(target_arch="wasm32"))]
pub(crate) fn pick_imf_destination(inbox:Inbox,ctx:egui::Context,epoch:u64,name:String){
    spawn(async move {
        if let Some(handle)=rfd::AsyncFileDialog::new().set_title("Choose new IMF package directory name").set_file_name(name).save_file().await {
            inbox.push(&ctx,Incoming::ImfDestination{path:handle.path().to_string_lossy().into_owned(),epoch});
        }
    });
}
