//! Timelines to and from other editors: OpenTimelineIO, Final Cut Pro 7 / Premiere XML and AAF
//! import (File > Import > Timeline, or a dropped `.otio`, `.xml` or `.aaf` file) and the XML
//! and AAF exports (File > Export, and the Deliver page's presets of the same names).
//!
//! An imported timeline goes on a new timeline of the project, as one edit. Its clips are matched
//! only to previously selected file media in the pool by exact path or unique name. External
//! locators from an untrusted exchange document are never opened; unmatched references remain
//! offline without a filesystem locator until the user explicitly relinks them.

use picasso_core::otio::{OtioMedia, OtioTimeline};
use picasso_core::{
    Command, ImportedClip, ImportedTrack, MediaId, MediaSource, Project, TrackKind,
};

use crate::app::StudioApp;
use crate::platform;
#[cfg(not(target_arch = "wasm32"))]
use crate::platform::Incoming;

/// Bound native transaction expansion independent of the exchange parser's metadata cap.
const MAX_IMPORT_CLIPS: usize = 10_000;
const MAX_IMPORT_COMPOUNDS: usize = 256;

/// Timeline files larger than this are read on a thread of their own (a feature-length edit's
/// XML or AAF is several megabytes); smaller ones are read at once.
#[cfg(not(target_arch = "wasm32"))]
const READ_IN_BACKGROUND: usize = 1024 * 1024;

/// The kinds of other editors' timeline files that are imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimelineFile {
    Otio,
    Xml,
    Aaf,
}

/// Windows paths compare case-insensitively; Unix paths are case-sensitive.
fn same_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.as_bytes().get(1) == Some(&b':') || path.starts_with("//") {
        path.to_ascii_lowercase()
    } else {
        path
    }
}

/// A file name without its folder or extension, in any case.
fn stem(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    file.rsplit_once('.')
        .map_or(file, |(s, _)| s)
        .to_lowercase()
}

/// The path of media with a file.
fn path_of(source: &MediaSource) -> Option<&str> {
    match source {
        MediaSource::Video { path } | MediaSource::Audio { path } | MediaSource::Image { path } => {
            Some(path)
        }
        _ => None,
    }
}

/// A known pool media reference, not filesystem access. Preindex the pool so a hostile
/// timeline cannot repeatedly scan every media item. Ambiguous names never guess.
struct MediaLocatorIndex {
    paths: std::collections::HashMap<String, Option<MediaId>>,
    names: std::collections::HashMap<String, Option<MediaId>>,
}
impl MediaLocatorIndex {
    fn new(project: &Project) -> Self {
        fn insert(
            map: &mut std::collections::HashMap<String, Option<MediaId>>,
            key: String,
            id: MediaId,
        ) {
            map.entry(key)
                .and_modify(|old| {
                    if *old != Some(id) {
                        *old = None
                    }
                })
                .or_insert(Some(id));
        }
        let mut this = Self {
            paths: Default::default(),
            names: Default::default(),
        };
        for m in &project.media {
            if let Some(path) = path_of(&m.source).filter(|p| !p.is_empty()) {
                insert(&mut this.paths, same_path(path), m.id);
                insert(&mut this.names, stem(path), m.id);
                insert(&mut this.names, stem(&m.name), m.id);
            }
        }
        this
    }
    fn find(&self, path: Option<&str>, names: &[&str]) -> Option<MediaId> {
        if let Some(id) = path
            .filter(|p| !p.is_empty())
            .and_then(|p| self.paths.get(&same_path(p)))
        {
            return *id;
        }
        for name in names.iter().filter(|n| !n.trim().is_empty()) {
            if let Some(id) = self.names.get(&stem(name)) {
                return *id;
            }
        }
        None
    }
}
#[cfg(test)]
fn find_media(project: &Project, path: Option<&str>, names: &[&str]) -> Option<MediaId> {
    MediaLocatorIndex::new(project).find(path, names)
}

/// Keep the media type while erasing its untrusted locator. No later preview/probe can open it.
fn offline_filename(locator: &str) -> Option<String> {
    let file = locator.rsplit(['/', '\\']).next()?;
    if file.is_empty()
        || file == "."
        || file == ".."
        || file.contains(':')
        || file.chars().any(char::is_control)
        || file.chars().count() > 200
    {
        return None;
    }
    Some(file.to_owned())
}
fn clear_locator(source: &mut MediaSource) {
    match source {
        MediaSource::Video { path } | MediaSource::Audio { path } | MediaSource::Image { path } => {
            path.clear()
        }
        _ => {}
    }
}

fn import_budget(
    t: &OtioTimeline,
    clips: &mut usize,
    compounds: &mut usize,
    depth: usize,
) -> Result<(), String> {
    if depth > picasso_core::otio::MAX_NESTING {
        return Err("Imported timeline nests too deeply".into());
    }
    for c in t.tracks.iter().flat_map(|t| &t.clips) {
        *clips += 1;
        if *clips > MAX_IMPORT_CLIPS {
            return Err("Timeline import exceeds 10,000 expanded clips".into());
        }
        if let OtioMedia::Nested(n) = &c.media {
            *compounds += 1;
            if *compounds > MAX_IMPORT_COMPOUNDS {
                return Err("Timeline import exceeds 256 expanded compounds".into());
            }
            import_budget(n, clips, compounds, depth + 1)?;
        }
    }
    Ok(())
}

struct TimelineImport<'a> {
    original: &'a Project,
    index: MediaLocatorIndex,
    draft: Project,
    commands: Vec<Command>,
    offline: usize,
    generated: usize,
    unresolved: std::collections::BTreeMap<(String, u8), MediaId>,
}
impl TimelineImport<'_> {
    fn run(&mut self, c: Command) -> Result<picasso_core::Outcome, String> {
        let result = c
            .clone()
            .apply(&mut self.draft)
            .map_err(|e| e.to_string())?;
        self.commands.push(c);
        Ok(result)
    }
    fn tracks(
        &mut self,
        timeline: &OtioTimeline,
        depth: usize,
    ) -> Result<Vec<ImportedTrack>, String> {
        let mut tracks = Vec::new();
        let fps = self.draft.fps.nominal();
        for track in &timeline.tracks {
            let mut clips = Vec::new();
            for c in &track.clips {
                let media = if let OtioMedia::Nested(nested) = &c.media {
                    let audio_only = nested
                        .tracks
                        .iter()
                        .all(|t| t.kind != TrackKind::Video || t.clips.is_empty());
                    if (track.kind == TrackKind::Audio) != audio_only
                        || depth >= picasso_core::otio::MAX_NESTING
                    {
                        return Err("Unsupported nested track kind or depth".into());
                    }
                    let inner = self.tracks(nested, depth + 1)?;
                    let length = c
                        .available
                        .unwrap_or(c.source_in.saturating_add(c.duration));
                    let title = if nested.name.trim().is_empty() {
                        "Nested timeline".into()
                    } else {
                        nested.name.chars().take(200).collect()
                    };
                    match self.run(Command::ImportCompound {
                        name: title,
                        tracks: inner,
                        markers: nested.markers.clone(),
                        length,
                    })? {
                        picasso_core::Outcome::Media(id) => id,
                        _ => return Err("Compound creation failed".into()),
                    }
                } else {
                    let path = match &c.media {
                        OtioMedia::File { path } => Some(path.as_str()),
                        _ => None,
                    };
                    let found = match &c.media {
                        OtioMedia::Generated(_) => None,
                        _ => self
                            .index
                            .find(path, &[&c.media_name, &c.name])
                            .filter(|id| {
                                self.original
                                    .media(*id)
                                    .is_some_and(|m| m.source.fits(track.kind))
                            }),
                    };
                    if let Some(id) = found {
                        id
                    } else {
                        let mut shown = [&c.media_name, &c.name]
                            .into_iter()
                            .find(|n| !n.trim().is_empty())
                            .map_or_else(|| "Offline".to_string(), |n| stem_keep_case(n))
                            .chars()
                            .take(200)
                            .collect::<String>();
                        let (mut source, key) = match &c.media {
                            OtioMedia::Generated(s)
                                if path_of(s).is_none()
                                    && !matches!(s, MediaSource::Compound { .. }) =>
                            {
                                self.generated += 1;
                                (s.clone(), None)
                            }
                            OtioMedia::Generated(_) => {
                                return Err("Unsafe imported generator source".into());
                            }
                            _ => {
                                let locator = path.unwrap_or(&c.media_name);
                                let source = offline_source(locator.to_owned(), track.kind);
                                let kind = match source {
                                    MediaSource::Audio { .. } => 1,
                                    MediaSource::Image { .. } => 2,
                                    _ => 0,
                                };
                                (source, Some((locator.to_owned(), kind)))
                            }
                        };
                        if let Some(id) = key.as_ref().and_then(|k| self.unresolved.get(k)).copied()
                        {
                            clips.push(imported_clip(c, id));
                            continue;
                        }
                        if let Some((locator, _)) = &key {
                            self.offline += 1;
                            // Store the basename only as a display/relink hint, never a locator.
                            if let Some(name) = offline_filename(locator) {
                                shown = name;
                            }
                            clear_locator(&mut source);
                        }
                        let length = match source {
                            MediaSource::Video { .. } | MediaSource::Audio { .. } => {
                                c.available.filter(|n| *n > 0)
                            }
                            _ => None,
                        };
                        let id = match self.run(Command::AddMedia {
                            name: shown,
                            source,
                            length,
                            default_duration: c.duration.max(1).min(fps * 3600),
                        })? {
                            picasso_core::Outcome::Media(id) => id,
                            _ => return Err("Media creation failed".into()),
                        };
                        if let Some(key) = key {
                            self.unresolved.insert(key, id);
                        }
                        id
                    }
                };
                clips.push(imported_clip(c, media));
            }
            tracks.push(ImportedTrack {
                kind: track.kind,
                muted: !track.enabled,
                clips,
            });
        }
        Ok(tracks)
    }
}

/// A portable bin is a collection of media references, not an archive of their bytes. Compound
/// timelines are project-local, don't serialize them as if their ids were portable.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BinFile {
    format: String,
    version: u32,
    name: String,
    fps: picasso_core::Fps,
    media: Vec<picasso_core::MediaItem>,
}
const BIN_FORMAT: &str = "picasso-bin";
const MAX_BIN_BYTES: usize = 8 * 1024 * 1024;
const MAX_BIN_ITEMS: usize = 10_000;

fn bin_file(p: &Project, view: crate::pool::BinView) -> (BinFile, usize) {
    use crate::pool::BinView;
    let (name, smart) = match view {
        BinView::Master => ("Master".to_string(), None),
        BinView::Bin(id) => (
            p.bins
                .iter()
                .find(|b| b.id == id)
                .map_or_else(|| "Bin".to_string(), |b| b.name.clone()),
            None,
        ),
        BinView::Smart(id) => {
            let smart = p.smart_bins.iter().find(|b| b.id == id);
            (
                smart.map_or_else(|| "Smart bin".into(), |b| b.name.clone()),
                smart,
            )
        }
    };
    let mut skipped = 0;
    let media = p
        .media
        .iter()
        .filter(|m| match view {
            BinView::Master => m.bin.is_none(),
            BinView::Bin(id) => m.bin == Some(id),
            BinView::Smart(_) => smart.is_some_and(|b| b.matches(m)),
        })
        .filter(|m| {
            let supported = !matches!(m.source, MediaSource::Compound { .. });
            if !supported {
                skipped += 1;
            }
            supported
        })
        .cloned()
        .collect();
    (
        BinFile {
            format: BIN_FORMAT.into(),
            version: 1,
            name,
            fps: p.fps,
            media,
        },
        skipped,
    )
}

fn read_bin(bytes: &[u8], fps: picasso_core::Fps) -> Result<BinFile, String> {
    if bytes.len() > MAX_BIN_BYTES {
        return Err("bin exceeds 8 MB".into());
    }
    let mut bin: BinFile =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid Picasso bin: {e}"))?;
    if bin.format != BIN_FORMAT
        || bin.version != 1
        || !bin.fps.is_valid()
        || bin.media.len() > MAX_BIN_ITEMS
    {
        return Err("unsupported bin format, frame rate or item count".into());
    }
    if bin.name.trim().is_empty() {
        return Err("bin has no name".into());
    }
    let mut ids = std::collections::HashSet::new();
    for m in &mut bin.media {
        if !ids.insert(m.id)
            || m.name.trim().is_empty()
            || matches!(m.source, MediaSource::Compound { .. })
        {
            return Err("bin contains a duplicate, unnamed or project-local media item".into());
        }
        if let Some(path) = path_of(&m.source) {
            if path.contains('\0') {
                return Err("invalid media path".into());
            }
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(reason) = picasso_decode::refuse_path(path) {
                return Err(reason);
            }
        }
        let convert = |n: u64| -> Result<u64, String> {
            if n == 0 || n > picasso_core::project::MAX_FRAMES {
                return Err("invalid media length".into());
            }
            let out = fps.frames_in(n as f64 / bin.fps.as_f64()).max(1);
            if out > picasso_core::project::MAX_FRAMES {
                return Err("media duration is too long at this project's frame rate".into());
            }
            Ok(out)
        };
        m.default_duration = convert(m.default_duration)?;
        m.length = m.length.map(convert).transpose()?;
        if let Some(tc) = &m.timecode {
            m.timecode = Some(
                fps.retimed_timecode(tc, bin.fps)
                    .ok_or("invalid source timecode")?,
            );
        }
        m.bin = None;
    }
    Ok(bin)
}

impl StudioApp {
    pub(crate) fn import_preconformed_edl_dialog(&mut self, ctx: &egui::Context) {
        let Some(media) = self.selected_media.filter(|id| {
            self.project().media(*id).is_some_and(|m| {
                matches!(m.source, MediaSource::Video { .. }) && m.length.is_some()
            })
        }) else {
            self.fail("Select a flattened master video in the media pool before importing its pre-conformed EDL");
            return;
        };
        platform::pick_preconformed_edl(self.inbox.clone(), ctx.clone(), self.epoch, media);
    }

    pub(crate) fn import_preconformed_edl(&mut self, name: &str, bytes: &[u8], media: MediaId) {
        let Some(master) = self
            .project()
            .media(media)
            .filter(|m| matches!(m.source, MediaSource::Video { .. }))
        else {
            self.fail("The selected master video is no longer in the media pool");
            return;
        };
        let Some(length) = master.length else {
            self.fail("The master video has no known duration");
            return;
        };
        if bytes.len() > MAX_BIN_BYTES {
            self.fail("EDL exceeds 8 MB");
            return;
        }
        let text = String::from_utf8_lossy(bytes);
        let tracks = match picasso_core::edl::preconformed_edl(
            &text,
            self.project().fps,
            media,
            length,
            master.timecode.as_deref(),
        ) {
            Ok(t) => t,
            Err(e) => {
                self.fail(format!("{name}: {e}"));
                return;
            }
        };
        let cuts = tracks[0].clips.len();
        let assumed = master.timecode.is_none();
        if self
            .run(Command::ImportTimeline {
                name: stem_keep_case(name),
                tracks,
                markers: Vec::new(),
            })
            .is_some()
        {
            self.playhead = 0;
            self.info(format!(
                "Imported {cuts} pre-conformed cuts from {name}{}",
                if assumed {
                    " (first record frame assumed to be the master start)"
                } else {
                    ""
                }
            ));
        }
    }

    pub(crate) fn export_bin(&mut self, ctx: &egui::Context) {
        let (bin, skipped) = bin_file(self.project(), self.pool.bin);
        if bin.media.len() > MAX_BIN_ITEMS {
            self.fail("Bin has too many items (maximum 10,000)");
            return;
        }
        let bytes = match serde_json::to_vec_pretty(&bin) {
            Ok(b) if b.len() <= MAX_BIN_BYTES => b,
            _ => {
                self.fail("Could not serialize bin, or bin exceeds 8 MB");
                return;
            }
        };
        let name: String = bin
            .name
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect();
        platform::save_as(
            self.inbox.clone(),
            ctx.clone(),
            format!("{name}.picbin"),
            ("Picasso Bin (media references)", vec!["picbin"]),
            bytes,
            false,
        );
        self.info(format!(
            "Bin export contains media references, not copied media files{}",
            if skipped > 0 {
                format!("; {skipped} compound clip(s) omitted")
            } else {
                String::new()
            }
        ));
    }

    pub(crate) fn import_bin_dialog(&mut self, ctx: &egui::Context) {
        platform::pick_bin_file(self.inbox.clone(), ctx.clone(), self.epoch);
    }

    pub(crate) fn import_bin(&mut self, name: &str, bytes: &[u8]) {
        let bin = match read_bin(bytes, self.project().fps) {
            Ok(b) => b,
            Err(e) => {
                self.fail(format!("{name}: {e}"));
                return;
            }
        };
        if self.project().media.len().saturating_add(bin.media.len()) > 100_000 {
            self.fail("Too many media items in this project");
            return;
        }
        let add_bin = Command::AddBin {
            name: bin.name.clone(),
        };
        let mut preview = self.project().clone();
        if let Err(e) = add_bin.clone().apply(&mut preview) {
            self.fail(e);
            return;
        }
        let Some(bin_id) = preview.bins.last().map(|b| b.id) else {
            self.fail("Could not create the imported bin");
            return;
        };
        let mut commands = vec![add_bin];
        let count = bin.media.len();
        let timecodes: Vec<_> = bin.media.iter().map(|m| m.timecode.clone()).collect();
        let mut offline = 0;
        let index = MediaLocatorIndex::new(self.project());
        for mut m in bin.media {
            if let Some(path) = path_of(&m.source) {
                let known = index
                    .find(Some(path), &[&m.name])
                    .and_then(|id| self.project().media(id))
                    .filter(|known| {
                        std::mem::discriminant(&known.source) == std::mem::discriminant(&m.source)
                    });
                if let Some(known) = known {
                    m.source = known.source.clone();
                } else {
                    if let Some(name) = offline_filename(path) {
                        m.name = name;
                    }
                    clear_locator(&mut m.source);
                    offline += 1;
                }
            }
            commands.push(Command::AddMedia {
                name: m.name,
                source: m.source,
                length: m.length,
                default_duration: m.default_duration,
            });
        }
        let result = self.session.dispatch_all_then(commands, move |outcomes| {
            let mut edits = Vec::new();
            for (outcome, timecode) in outcomes.iter().skip(1).zip(timecodes) {
                if let picasso_core::Outcome::Media(media) = outcome {
                    edits.push(Command::SetMediaBin {
                        media: *media,
                        bin: Some(bin_id),
                    });
                    if timecode.is_some() {
                        edits.push(Command::SetMediaTimecode {
                            media: *media,
                            timecode,
                        });
                    }
                }
            }
            edits
        });
        match result {
            Ok(_) => {
                self.pool.bin = crate::pool::BinView::Bin(bin_id);
                self.pool.search.clear();
                self.reload_media();
                self.info(format!(
                    "Imported {count} media references into {}; {offline} unlinked (offline until relinked)",
                    bin.name
                ));
            }
            Err(e) => self.fail(format!("{name}: {e}")),
        }
    }

    /// What an export says about omitted generated, unsupported compound or over-limit clips.
    /// AAF does not carry compounds; XML carries normal-speed video-track nested sequences.
    pub(crate) fn left_out_note(&self, what: &str, skipped: usize) -> String {
        let project = self.project();
        let effects = project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter(|c| {
                project
                    .media(c.media)
                    .is_some_and(|m| matches!(m.source, picasso_core::MediaSource::EffectsClip))
            })
            .count();
        let mut note = format!(
            "{what}: {skipped} unsupported generated/compound or over-limit clip(s) left out"
        );
        if effects > 0 {
            note.push_str(&format!(
                " ({effects} effects clip(s): their grade and effects are not carried)"
            ));
        }
        note
    }

    /// The timeline's name as a file name: letters and digits, the rest `_`.
    fn timeline_file_stem(&self) -> String {
        self.project()
            .timeline_name
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect()
    }

    /// File > Export > Timeline: XML, and the Final Cut Pro 7 and Premiere XML render presets
    /// (the same format): asks where, then writes the timeline as an `xmeml` sequence.
    pub(crate) fn export_xml(&mut self, ctx: &egui::Context, premiere: bool) {
        let written = picasso_core::xmeml::to_xmeml(self.project());
        let kind = if premiere {
            "Premiere XML"
        } else {
            "Final Cut Pro 7 XML"
        };
        platform::save_as(
            self.inbox.clone(),
            ctx.clone(),
            format!("{}.xml", self.timeline_file_stem()),
            (kind, vec!["xml"]),
            written.text.into_bytes(),
            false,
        );
        if written.skipped > 0 {
            let note = self.left_out_note(kind, written.skipped);
            self.info(note);
        }
    }

    /// File > Export > Timeline: AAF: asks where, then writes the timeline as an AAF file for
    /// Avid Media Composer, Pro Tools and the like.
    pub(crate) fn export_aaf(&mut self, ctx: &egui::Context) {
        let (exported, unverified) = aaf_for_project(self.project());
        let written = match exported {
            Ok(w) => w,
            Err(e) => {
                self.fail(format!("AAF: {e}"));
                return;
            }
        };
        platform::save_as(
            self.inbox.clone(),
            ctx.clone(),
            format!("{}.aaf", self.timeline_file_stem()),
            ("AAF", vec!["aaf"]),
            written.bytes,
            false,
        );
        let mut notes = Vec::new();
        if written.skipped > 0 {
            notes.push(format!("AAF: {} inactive or unsupported clip/transition item(s) left out; edit timing preserved", written.skipped));
        }
        if written.retimed > 0 {
            notes.push(format!(
                "AAF: {} unsupported audio retime(s) or adjacent video transition(s) could not be preserved",
                written.retimed
            ));
        }
        if unverified > 0 {
            notes.push(format!("AAF: embedded sound could not be verified in {unverified} video file(s); no sound reference was invented"));
        }
        if !notes.is_empty() {
            self.info(notes.join("; "));
        }
    }

    /// Reads another editor's timeline file onto a new timeline: an OpenTimelineIO file, a Final
    /// Cut Pro 7 / Premiere / Resolve XML sequence, or an AAF composition (Avid Media Composer,
    /// Pro Tools, Premiere, Resolve). A large file is read on a thread of its own, so the window
    /// does not wait for it; `import_read_timeline` goes on with what was read.
    pub(crate) fn import_timeline_file(
        &mut self,
        name: &str,
        format: TimelineFile,
        bytes: Vec<u8>,
    ) {
        if bytes.len() > 64 * 1024 * 1024 {
            self.fail("Exchange metadata exceeds 64 MiB");
            return;
        }
        let fps = self.project().fps;
        let size = bytes.len();
        let read = move || match format {
            TimelineFile::Otio => {
                picasso_core::otio::read_otio(&String::from_utf8_lossy(&bytes), fps)
            }
            TimelineFile::Xml => {
                picasso_core::xmeml::read_xmeml(&String::from_utf8_lossy(&bytes), fps)
            }
            TimelineFile::Aaf => picasso_aaf::read_aaf(&bytes, fps),
        };
        #[cfg(not(target_arch = "wasm32"))]
        if size > READ_IN_BACKGROUND {
            self.info(format!("Reading {name}..."));
            let (name, inbox, ctx, epoch) = (
                name.to_string(),
                self.inbox.clone(),
                self.ctx.clone(),
                self.epoch,
            );
            std::thread::spawn(move || {
                let read = read();
                inbox.push(&ctx, Incoming::TimelineRead { name, read, epoch });
            });
            return;
        }
        let _ = size;
        self.import_read_timeline(name, read());
    }

    /// Puts a timeline read from another editor's file on a new timeline. The videos and sounds
    /// it uses that are not in the pool are read in the background first; `finish_otio` goes on
    /// with them.
    pub(crate) fn import_read_timeline(&mut self, name: &str, read: Result<OtioTimeline, String>) {
        let timeline = match read {
            Ok(t) if t.tracks.iter().all(|t| t.clips.is_empty()) => {
                self.fail(format!("{name}: the timeline has no clips to import"));
                return;
            }
            Ok(t) => t,
            Err(e) => {
                self.fail(format!("{name}: {e}"));
                return;
            }
        };
        self.finish_otio(name, timeline, self.epoch);
    }

    /// Build a complete native transaction without accessing any locator in the exchange file.
    fn finish_otio(&mut self, name: &str, timeline: OtioTimeline, epoch: u64) {
        if epoch != self.epoch {
            self.info(format!(
                "{name} was not imported: another project was opened while it was read"
            ));
            return;
        }
        let (mut clips, mut compounds) = (0, 0);
        if let Err(e) = import_budget(&timeline, &mut clips, &mut compounds, 0) {
            self.fail(e);
            return;
        }
        let title = if timeline.name.trim().is_empty() {
            name.rsplit_once('.').map_or(name, |(s, _)| s).to_string()
        } else {
            timeline.name.clone()
        };
        let result = (|| -> Result<_, String> {
            let original = self.project();
            let mut b = TimelineImport {
                original,
                index: MediaLocatorIndex::new(original),
                draft: original.clone(),
                commands: Vec::new(),
                offline: 0,
                generated: 0,
                unresolved: Default::default(),
            };
            let tracks = b.tracks(&timeline, 0)?;
            let wanted = tracks.iter().map(|t| t.clips.len()).sum::<usize>();
            b.run(Command::ImportTimeline {
                name: title,
                tracks,
                markers: timeline.markers.clone(),
            })?;
            b.draft.validate().map_err(|e| e.to_string())?;
            let placed = b.draft.tracks.iter().map(|t| t.clips.len()).sum::<usize>();
            if placed == 0 {
                return Err("No clips could be placed; project unchanged".into());
            }
            Ok((b.commands, b.offline, b.generated, wanted, placed))
        })();
        let (commands, offline, generated, wanted, placed) = match result {
            Ok(r) => r,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        if let Err(e) = self.session.dispatch_all(commands) {
            self.fail(e);
            return;
        }
        self.media_generation += 1;
        self.playhead = 0;
        let mut notes = Vec::new();
        if placed < wanted {
            notes.push(format!("{} could not be placed", wanted - placed));
        }
        if timeline.skipped > 0 {
            notes.push(format!(
                "{} unsupported or over-limit items omitted",
                timeline.skipped
            ));
        }
        if offline > 0 {
            notes.push(format!(
                "{offline} unlinked media references (offline; explicitly relink to local files)"
            ));
        }
        if generated > 0 {
            notes.push(format!("{generated} generated clips"));
        }
        self.info(if notes.is_empty() {
            format!("Imported {placed} clips from {name}")
        } else {
            format!("Imported {placed} clips from {name}; {}", notes.join(", "))
        });
    }
}

/// The actual File > Export > AAF data path: only independently probed local sound streams
/// gain source sound slots. Offline/unsupported assets are reported rather than guessed.
fn aaf_for_project(project: &Project) -> (std::io::Result<picasso_aaf::Written>, usize) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut audible = std::collections::HashSet::new();
        let mut silent = std::collections::HashSet::new();
        let mut unknown = 0;
        let mut probes = std::collections::HashMap::new();
        for id in picasso_aaf::embedded_audio_candidates(project) {
            let Some(MediaSource::Video { path }) = project.media(id).map(|m| &m.source) else {
                continue;
            };
            let result = *probes.entry(path.clone()).or_insert_with(|| {
                match picasso_decode::audio::probe_audio(std::path::Path::new(path)) {
                    Ok(_) => Some(true),
                    Err(picasso_decode::DecodeError::NoAudio) => Some(false),
                    Err(_) => None,
                }
            });
            match result {
                Some(true) => {
                    audible.insert(id);
                }
                Some(false) => {
                    silent.insert(id);
                }
                None => unknown += 1,
            }
        }
        (
            picasso_aaf::to_aaf_with_embedded_audio(project, &audible, &silent),
            unknown,
        )
    }
    #[cfg(target_arch = "wasm32")]
    {
        (
            picasso_aaf::to_aaf(project),
            picasso_aaf::embedded_audio_candidates(project).len(),
        )
    }
}

fn imported_clip(c: &picasso_core::otio::OtioClip, media: MediaId) -> ImportedClip {
    ImportedClip {
        media,
        name: if c.name.trim().is_empty() {
            stem_keep_case(&c.media_name)
        } else {
            c.name.chars().take(200).collect()
        },
        start: c.record,
        source_in: c.source_in,
        duration: c.duration,
        speed: c.speed,
        reverse: c.reverse,
        freeze: c.freeze,
        enabled: c.enabled,
        picture_only: c.picture_only,
        audio_gain_db: c.audio_gain_db,
        transition: c.transition,
    }
}

/// Offline media for a file that is not here: a sound by its extension, or by the track it is
/// on when the name says nothing; a picture otherwise.
fn offline_source(path: String, track: TrackKind) -> MediaSource {
    if platform::is_audio_name(&path)
        || (track == TrackKind::Audio && !platform::is_video_name(&path))
    {
        MediaSource::Audio { path }
    } else if platform::is_path_media(&path) || !is_image_name(&path) {
        MediaSource::Video { path }
    } else {
        MediaSource::Image { path }
    }
}

fn is_image_name(name: &str) -> bool {
    const STILLS: [&str; 10] = [
        "png", "jpg", "jpeg", "tif", "tiff", "bmp", "exr", "dpx", "webp", "gif",
    ];
    let lower = name.to_ascii_lowercase();
    STILLS.iter().any(|e| lower.ends_with(&format!(".{e}")))
}

/// A file name without its folder or extension, as it is written.
fn stem_keep_case(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    file.rsplit_once('.').map_or(file, |(s, _)| s).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn aaf_constant_sound_gain_roundtrips_real_pcm() {
        // Makes its media with the ffmpeg program: nothing to check where it is not installed.
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let root = std::env::temp_dir().join(format!("picasso-aaf-gain-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let wav = root.join("signal.wav");
        // Synthetic test tone only: not a song or copyrighted reference.
        assert!(
            std::process::Command::new("ffmpeg")
                .args([
                    "-y",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=480:sample_rate=48000:duration=2",
                    "-ac",
                    "2",
                    "-c:a",
                    "pcm_s24le"
                ])
                .arg(&wav)
                .status()
                .unwrap()
                .success()
        );
        let mut app = StudioApp::new(&egui::Context::default());
        app.open_path_now(&wav.to_string_lossy());
        app.settle_imports();
        let media = app
            .project()
            .media
            .iter()
            .find(|m| matches!(m.source, MediaSource::Audio { .. }))
            .unwrap()
            .id;
        let track = app
            .project()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .id;
        let Some(picasso_core::Outcome::Clip(clip)) = app.run(Command::AddClip {
            track,
            media,
            start: 5,
            duration: Some(20),
            with_sound: false,
        }) else {
            panic!("clip")
        };
        let mut audio = picasso_core::ClipAudio::default();
        audio.gain_db = -6.0206;
        app.run(Command::SetClipAudio { clip, audio }).unwrap();
        let pool = picasso_audio::AudioPool::new(|| {});
        let source = picasso_audio::Offline(&pool);
        let before = picasso_audio::plan(app.project());
        let at = picasso_audio::frames_to_samples(app.project(), 10);
        let mut expected = vec![0.0; 256];
        assert!(picasso_audio::mix_block(
            &before,
            &source,
            at,
            &mut expected
        ));
        assert!(expected.iter().any(|s| s.abs() > 0.01));
        let (export, unknown) = aaf_for_project(app.project());
        assert_eq!(unknown, 0);
        let written = export.unwrap();
        assert_eq!((written.skipped, written.retimed), (0, 0));
        if let Ok(path) = std::env::var("PICASSO_AAF_GAIN_SAMPLE") {
            std::fs::write(path, &written.bytes).unwrap();
        }
        let prior = app.project().timeline_id;
        app.import_timeline_file("gain.aaf", TimelineFile::Aaf, written.bytes);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while app.project().timeline_id == prior {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.process_inbox();
        }
        let c = app
            .project()
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .next()
            .unwrap();
        assert!((c.audio.gain_db + 6.0206).abs() < 0.0001);
        let mut actual = vec![0.0; 256];
        assert!(picasso_audio::mix_block(
            &picasso_audio::plan(app.project()),
            &source,
            at,
            &mut actual
        ));
        assert!(
            actual
                .iter()
                .zip(&expected)
                .all(|(a, b)| (a - b).abs() < 0.00001)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preconformed_edl_import_places_master_cuts_and_undoes_in_one_step() {
        let mut app = StudioApp::new(&egui::Context::default());
        let before = app.project().timeline_id;
        let Some(picasso_core::Outcome::Media(id)) = app.run(Command::AddMedia {
            name: "master".into(),
            source: MediaSource::Video {
                path: "/missing/master.mov".into(),
            },
            length: Some(200),
            default_duration: 200,
        }) else {
            panic!("media")
        };
        app.run(Command::SetMediaTimecode {
            media: id,
            timecode: Some("01:00:00:00".into()),
        });
        let edl = b"001 A V C 00:00:10:00 00:00:11:00 01:00:01:00 01:00:02:00
002 B V C 00:00:00:00 00:00:01:00 01:00:03:00 01:00:04:00";
        app.import_preconformed_edl("cut.edl", edl, id);
        let n = app.project().fps.nominal();
        assert_eq!(app.project().timeline_name, "cut");
        let clips = &app.project().tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(
            (clips[0].media, clips[0].source_in, clips[1].start),
            (id, n, 2 * n)
        );
        assert_eq!(
            app.project()
                .tracks
                .iter()
                .find(|t| t.kind == TrackKind::Audio)
                .unwrap()
                .clips
                .len(),
            2
        );
        app.session.undo();
        assert_eq!(app.project().timeline_id, before);
        app.import_preconformed_edl(
            "bad.edl",
            b"001 A V C 00:00:00:00 00:00:01:00 01:01:00:00 01:01:01:00",
            id,
        );
        assert_eq!(app.project().timeline_id, before);
    }

    #[test]
    fn bin_round_trip_preserves_references_at_new_rate_with_remapped_ids_and_undo() {
        let mut app = StudioApp::new(&egui::Context::default());
        let mut src = Project::new("source");
        src.fps = picasso_core::Fps::FPS_24;
        Command::AddBin {
            name: "Rushes".into(),
        }
        .apply(&mut src)
        .unwrap();
        let source_bin = src.bins.last().unwrap().id;
        let picasso_core::Outcome::Media(id) = (Command::AddMedia {
            name: "Shot 1".into(),
            source: MediaSource::Video {
                path: "/missing/shot.mov".into(),
            },
            length: Some(48),
            default_duration: 24,
        })
        .apply(&mut src)
        .unwrap() else {
            panic!()
        };
        Command::SetMediaBin {
            media: id,
            bin: Some(source_bin),
        }
        .apply(&mut src)
        .unwrap();
        Command::SetMediaTimecode {
            media: id,
            timecode: Some("01:00:00:12".into()),
        }
        .apply(&mut src)
        .unwrap();
        let (file, skipped) = bin_file(&src, crate::pool::BinView::Bin(source_bin));
        assert_eq!(skipped, 0);
        assert_eq!(file.media.len(), 1);
        let bytes = serde_json::to_vec(&file).unwrap();
        let before = app.project().clone();
        app.import_bin("rushes.picbin", &bytes);
        let bin = app.project().bins.last().unwrap();
        assert_eq!(bin.name, "Rushes");
        let imported = app.project().media.last().unwrap();
        assert_eq!(imported.bin, Some(bin.id));
        assert_eq!(
            imported.source,
            MediaSource::Video {
                path: String::new()
            }
        );
        assert_eq!(imported.length, Some(app.project().fps.frames_in(2.0)));
        assert_eq!(
            imported.timecode.as_deref(),
            Some(
                app.project()
                    .fps
                    .timecode(app.project().fps.frames_in(3600.5))
                    .as_str()
            )
        );
        let mut validated = app.project().clone();
        validated.validate().unwrap();
        app.session.undo();
        assert_eq!(app.project().media, before.media);
        assert_eq!(app.project().bins, before.bins);
        app.import_bin("bad.picbin", b"{} ");
        assert_eq!(app.project().media, before.media);
    }

    #[test]
    fn opening_otio_nested_composition_creates_editable_clip_and_real_frame() {
        use serde_json::json;
        let mut app = StudioApp::new(&egui::Context::default());
        let rate = app.project().fps.as_f64();
        let range = |start, duration| json!({"OTIO_SCHEMA":"TimeRange.1","start_time":{"value":start,"rate":rate},"duration":{"value":duration,"rate":rate}});
        let solid = json!({"OTIO_SCHEMA":"Clip.1","name":"Red","source_range":range(0,30),"media_reference":{"OTIO_SCHEMA":"GeneratorReference.1","name":"Red","generator_kind":"SolidColor","parameters":{"color":[1.0,0.0,0.0]}}});
        let nested = json!({"OTIO_SCHEMA":"Stack.1","name":"Scene","source_range":range(5,20),"children":[{"OTIO_SCHEMA":"Track.1","kind":"Video","children":[solid]}]});
        let document = json!({"OTIO_SCHEMA":"Timeline.1","name":"From another editor","tracks":{"OTIO_SCHEMA":"Stack.1","children":[{"OTIO_SCHEMA":"Track.1","kind":"Video","children":[nested]}]}});
        app.open_bytes("compound.otio", None, document.to_string().into_bytes());
        assert_eq!(app.project().timeline_name, "From another editor");
        let outer = &app.project().tracks[0].clips[0];
        assert_eq!((outer.source_in, outer.duration), (5, 20));
        let MediaSource::Compound { timeline, .. } =
            app.project().media(outer.media).unwrap().source
        else {
            panic!("real compound clip expected")
        };
        assert_eq!(
            app.project().timeline_tracks(timeline).unwrap()[0]
                .clips
                .len(),
            1
        );
        let frame = picasso_render::render_frame(
            app.project(),
            &picasso_render::MediaCache::new(),
            0,
            8,
            8,
        )
        .unwrap();
        assert_eq!(&frame.rgba[0..4], &[255, 0, 0, 255]);
        let mut p = app.project().clone();
        p.validate().unwrap();
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn actual_aaf_export_import_keeps_motion_layers_and_embedded_audio_without_duplication() {
        use picasso_core::{ImportedClip, Outcome};
        // Makes its media with the ffmpeg program: nothing to check where it is not installed.
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let root = std::env::temp_dir().join(format!("picasso-aaf-motion-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        let video = root.join("motion.mp4");
        let wav = root.join("voice.wav");
        assert!(
            std::process::Command::new("ffmpeg")
                .args([
                    "-y",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc=duration=2:size=64x64:rate=24",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=480:sample_rate=48000:duration=2",
                    "-pix_fmt",
                    "yuv420p",
                    "-shortest"
                ])
                .arg(&video)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            std::process::Command::new("ffmpeg")
                .args([
                    "-y",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=720:sample_rate=48000:duration=2",
                    "-ac",
                    "2",
                    "-c:a",
                    "pcm_s24le"
                ])
                .arg(&wav)
                .status()
                .unwrap()
                .success()
        );
        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        app.open_path_now(&video.to_string_lossy());
        app.settle_imports();
        app.open_path_now(&wav.to_string_lossy());
        app.settle_imports();
        let motion = app
            .project()
            .media
            .iter()
            .find(|m| matches!(&m.source, MediaSource::Video { .. }))
            .unwrap()
            .id;
        let voice = app
            .project()
            .media
            .iter()
            .find(|m| matches!(&m.source, MediaSource::Audio { .. }))
            .unwrap()
            .id;
        let c = |media, start, source_in, duration, picture_only| ImportedClip {
            media,
            name: "inner".into(),
            start,
            source_in,
            duration,
            speed: 1.0,
            reverse: false,
            freeze: false,
            enabled: true,
            picture_only,
            audio_gain_db: None,
            transition: None,
        };
        let Outcome::Media(compound) = app
            .run(Command::ImportCompound {
                name: "Actual motion layers".into(),
                tracks: vec![
                    ImportedTrack {
                        kind: TrackKind::Video,
                        muted: false,
                        clips: vec![c(motion, 0, 3, 30, false)],
                    },
                    ImportedTrack {
                        kind: TrackKind::Video,
                        muted: false,
                        clips: vec![c(motion, 12, 4, 12, true)],
                    },
                    ImportedTrack {
                        kind: TrackKind::Audio,
                        muted: false,
                        clips: vec![c(voice, 4, 7, 20, false)],
                    },
                ],
                markers: vec![],
                length: 40,
            })
            .unwrap()
        else {
            panic!("compound")
        };
        let Outcome::Clip(outer) = app
            .run(Command::AddClip {
                track: app.project().tracks[0].id,
                media: compound,
                start: 10,
                duration: Some(18),
                with_sound: false,
            })
            .unwrap()
        else {
            panic!("outer")
        };
        app.run(Command::SlipClip {
            clip: outer,
            source_in: 5,
        })
        .unwrap();
        let frame = picasso_render::render_frame_exact(
            app.project(),
            &app.cache.originals().blocking(),
            18,
            64,
            64,
        )
        .unwrap();
        assert!(frame.1);
        let before = picasso_audio::plan(app.project());
        assert_eq!(before.clips.len(), 2);
        let at = picasso_audio::frames_to_samples(app.project(), 18);
        let pool = picasso_audio::AudioPool::new(|| {});
        let source = picasso_audio::Offline(&pool);
        let mut expected = vec![0.0; 256];
        assert!(picasso_audio::mix_block(
            &before,
            &source,
            at,
            &mut expected
        ));
        assert!(expected.iter().any(|s| s.abs() > 0.01));
        let (exported, unknown) = aaf_for_project(app.project());
        assert_eq!(unknown, 0);
        let written = exported.unwrap();
        assert_eq!((written.skipped, written.retimed), (0, 0));
        if let Ok(path) = std::env::var("PICASSO_AAF_UI_MOTION_SAMPLE") {
            std::fs::write(path, &written.bytes).unwrap();
        }
        let prior = app.project().timeline_id;
        app.import_timeline_file("actual.aaf", TimelineFile::Aaf, written.bytes);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while app.project().timeline_id == prior {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.process_inbox();
        }
        assert_eq!(
            app.project()
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Video && !t.clips.is_empty())
                .count(),
            2
        );
        assert_eq!(
            app.project()
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Audio && !t.clips.is_empty())
                .count(),
            2
        );
        assert!(
            app.project()
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Video)
                .flat_map(|t| &t.clips)
                .all(|c| !c.sound)
        );
        let restored = picasso_audio::plan(app.project());
        assert_eq!(
            restored.clips.len(),
            2,
            "no implicit picture sound duplication"
        );
        let mut actual = vec![0.0; 256];
        assert!(picasso_audio::mix_block(
            &restored,
            &source,
            at,
            &mut actual
        ));
        assert!(
            actual
                .iter()
                .zip(&expected)
                .all(|(a, b)| (a - b).abs() < 0.00001)
        );
        let after = picasso_render::render_frame_exact(
            app.project(),
            &app.cache.originals().blocking(),
            18,
            64,
            64,
        )
        .unwrap();
        assert!(after.1);
        assert_eq!(frame.0.rgba, after.0.rgba);
        app.project().clone().validate().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exported_xml_nested_sequence_reopens_as_editable_compound_and_renders_real_image() {
        let path =
            std::env::temp_dir().join(format!("picasso-xml-nested-{}.png", std::process::id()));
        image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 0, 0, 255]))
            .save(&path)
            .unwrap();
        let mut p = Project::new("XML scene");
        let picasso_core::Outcome::Media(id) = (Command::AddMedia {
            name: "red.png".into(),
            source: MediaSource::Image {
                path: path.to_string_lossy().into_owned(),
            },
            length: None,
            default_duration: 60,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!("media")
        };
        let inner = ImportedClip {
            media: id,
            name: "Picture".into(),
            start: 0,
            source_in: 0,
            duration: 20,
            speed: 1.0,
            reverse: false,
            freeze: false,
            enabled: true,
            picture_only: false,
            audio_gain_db: None,
            transition: None,
        };
        let picasso_core::Outcome::Media(compound) = (Command::ImportCompound {
            name: "Nested shot".into(),
            tracks: vec![ImportedTrack {
                kind: TrackKind::Video,
                muted: false,
                clips: vec![inner],
            }],
            markers: vec![picasso_core::Marker {
                frame: 5,
                name: "Nested note".into(),
                color: 2,
            }],
            length: 30,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!("compound")
        };
        let track = p.tracks[0].id;
        let picasso_core::Outcome::Clip(outer) = (Command::AddClip {
            track,
            media: compound,
            start: 0,
            duration: Some(10),
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!("clip")
        };
        Command::SlipClip {
            clip: outer,
            source_in: 3,
        }
        .apply(&mut p)
        .unwrap();
        let written = picasso_core::xmeml::to_xmeml(&p);
        assert_eq!(written.skipped, 0);
        let mut app = StudioApp::new(&egui::Context::default());
        // The user explicitly selects the local source before importing edit metadata.
        // Foreign timeline locators alone must never authorize an image decode.
        app.import_file(crate::platform::ImportedFile {
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            path: Some(path.to_string_lossy().into_owned()),
            bytes: std::fs::read(&path).unwrap(),
        });
        app.open_bytes("nested.xml", None, written.text.into_bytes());
        let clip = &app.project().tracks[0].clips[0];
        assert_eq!((clip.source_in, clip.duration), (3, 10));
        let MediaSource::Compound { timeline, .. } =
            app.project().media(clip.media).unwrap().source
        else {
            panic!("compound")
        };
        assert_eq!(
            app.project().timeline_tracks(timeline).unwrap()[0]
                .clips
                .len(),
            1
        );
        assert_eq!(
            app.project()
                .timelines
                .iter()
                .find(|t| t.id == timeline)
                .unwrap()
                .markers[0]
                .name,
            "Nested note"
        );
        let frame = picasso_render::render_frame(app.project(), &app.cache, 0, 8, 8).unwrap();
        assert_eq!(&frame.rgba[0..4], &[255, 0, 0, 255]);
        let mut validated = app.project().clone();
        validated.validate().unwrap();
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn untrusted_exchange_locators_remain_offline_until_explicit_pool_mapping_and_undo_is_atomic() {
        use picasso_core::Outcome;
        let dir = std::env::temp_dir().join(format!(
            "picasso-untrusted-interchange-{}",
            std::process::id()
        ));
        std::fs::create_dir(&dir).unwrap();
        let image = dir.join("external.png");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([245, 15, 20, 255]))
            .save(&image)
            .unwrap();
        let mut source = Project::start("Untrusted exchange");
        let path = image.to_string_lossy().into_owned();
        let Outcome::Media(id) = (Command::AddMedia {
            name: "external".into(),
            source: MediaSource::Image { path: path.clone() },
            length: None,
            default_duration: 10,
        })
        .apply(&mut source)
        .unwrap() else {
            panic!()
        };
        let track = source.tracks[0].id;
        Command::AddClip {
            track,
            media: id,
            start: 0,
            duration: Some(10),
            with_sound: false,
        }
        .apply(&mut source)
        .unwrap();
        let formats = [
            (
                "untrusted.otio",
                picasso_core::otio::to_otio(&source).into_bytes(),
            ),
            (
                "untrusted.xml",
                picasso_core::xmeml::to_xmeml(&source).text.into_bytes(),
            ),
            ("untrusted.aaf", picasso_aaf::to_aaf(&source).unwrap().bytes),
        ];
        for (name, bytes) in formats {
            let mut app = StudioApp::new(&egui::Context::default());
            let before = app.project().clone();
            app.open_bytes(name, None, bytes.clone());
            assert_ne!(app.project().timeline_id, before.timeline_id, "{name}");
            let imported = app
                .project()
                .tracks
                .iter()
                .flat_map(|t| &t.clips)
                .next()
                .unwrap();
            let item = app.project().media(imported.media).unwrap();
            assert_eq!(
                path_of(&item.source),
                Some(""),
                "{name}: foreign locator must not be executable later"
            );
            let otio = picasso_core::otio::to_otio(app.project());
            assert!(otio.contains("MissingReference.1"));
            assert!(!otio.contains("file:///"));
            let xml = picasso_core::xmeml::to_xmeml(app.project());
            assert!(xml.skipped > 0);
            assert!(!xml.text.contains("file://localhost/"));
            let aaf = picasso_aaf::to_aaf(app.project()).unwrap();
            assert!(aaf.skipped > 0);

            assert!(app.session.undo());
            assert_eq!(
                app.project(),
                &before,
                "{name}: all added media and timeline undone"
            );
            let Some(Outcome::Media(known)) = app.run(Command::AddMedia {
                name: "external".into(),
                source: MediaSource::Image { path: path.clone() },
                length: None,
                default_duration: 10,
            }) else {
                panic!()
            };
            let count = app.project().media.len();
            app.open_bytes(name, None, bytes);
            let c = app
                .project()
                .tracks
                .iter()
                .flat_map(|t| &t.clips)
                .next()
                .unwrap();
            assert_eq!(
                c.media, known,
                "{name}: existing explicit pool selection reused"
            );
            assert_eq!(app.project().media.len(), count);
        }
        let mut app = StudioApp::new(&egui::Context::default());
        let before = app.project().clone();
        let mut json: serde_json::Value =
            serde_json::from_str(&picasso_core::otio::to_otio(&source)).unwrap();
        json["name"] = serde_json::Value::String("x".repeat(201));
        app.open_bytes("rollback.otio", None, json.to_string().into_bytes());
        assert_eq!(
            app.project(),
            &before,
            "failed timeline command must not leak added media or an undo step"
        );
        assert!(!app.session.undo());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn media_is_matched_by_path_then_name() {
        let mut p = Project::new("t");
        for (name, path) in [("Shot A", r"C:\Media\Shot A.mov"), ("b", "/x/b.wav")] {
            Command::AddMedia {
                name: name.into(),
                source: MediaSource::Video { path: path.into() },
                length: Some(100),
                default_duration: 10,
            }
            .apply(&mut p)
            .unwrap();
        }
        let (a, b) = (p.media[0].id, p.media[1].id);
        assert_eq!(find_media(&p, Some("c:/media/shot a.MOV"), &[]), Some(a));
        assert_eq!(
            find_media(&p, Some("/elsewhere/B.wav"), &["B.wav"]),
            Some(b)
        );
        assert_eq!(find_media(&p, Some("/elsewhere/z.wav"), &["", "z"]), None);
        assert_eq!(stem_keep_case("/a/Shot 1.mov"), "Shot 1");
    }
}
