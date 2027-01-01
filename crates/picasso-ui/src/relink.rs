//! Relinking media whose files moved: finding them again in a folder and pointing the project
//! at them.
//!
//! A file is matched by its name, and only when exactly one file under the chosen folder has
//! it: relinking to the wrong take is worse than not relinking, so a name that appears twice is
//! reported rather than guessed. Every match is one undo step, and the pictures are read again
//! from the files that were found, so what plays and what the pool shows is the new file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::Context;
use picasso_core::{Command, MediaId, MediaSource};

use crate::app::StudioApp;
use crate::platform::{self, Incoming};

/// The most files looked at under the chosen folder, and how deep it is walked.
const MAX_FILES: usize = 200_000;
const MAX_DEPTH: usize = 8;

/// A media item whose file is not where the project says it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Missing {
    pub media: MediaId,
    /// The item's name in the pool, for the report.
    pub name: String,
    /// The path the project remembers.
    pub path: String,
    /// Whether it is sound, so the file found is read the same way.
    pub audio: bool,
}

/// A file found for a media item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FoundFile {
    pub media: MediaId,
    pub path: String,
    pub audio: bool,
}

/// What a search of a folder found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Search {
    pub found: Vec<FoundFile>,
    /// Names no file under the folder has.
    pub absent: Vec<String>,
    /// Names more than one file has: not guessed.
    pub ambiguous: Vec<String>,
}

impl StudioApp {
    /// Asks for a folder to look for the media whose files are gone.
    pub(crate) fn relink_missing(&mut self, ctx: &Context) {
        let missing = self.missing_media();
        if missing.is_empty() {
            self.info("Every media file is where the project says it is");
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            self.fail(format!(
                "relinking needs the desktop app ({} file(s) moved)",
                missing.len()
            ));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.info(format!(
                "Looking for {} file(s) that moved: choose the folder to search",
                missing.len()
            ));
            platform::pick_relink_folder(self.inbox.clone(), ctx.clone());
        }
    }

    /// The media whose file is not on this computer.
    pub(crate) fn missing_media(&self) -> Vec<Missing> {
        self.project()
            .media
            .iter()
            .filter_map(|m| {
                let path = match &m.source {
                    MediaSource::Video { path }
                    | MediaSource::Audio { path }
                    | MediaSource::Image { path } => path,
                    _ => return None,
                };
                #[cfg(not(target_arch = "wasm32"))]
                let exists = !path.trim().is_empty()
                    && picasso_decode::refuse_path(path).is_none()
                    && std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file());
                #[cfg(target_arch = "wasm32")]
                let exists = false;
                if exists {
                    return None;
                }
                Some(Missing {
                    media: m.id,
                    name: m.name.clone(),
                    path: path.clone(),
                    audio: matches!(m.source, MediaSource::Audio { .. }),
                })
            })
            .collect()
    }

    /// A folder was chosen: looks through it in the background.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn search_for_media(&mut self, folder: String) {
        let missing = self.missing_media();
        if missing.is_empty() {
            return;
        }
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let search = find(&missing, Path::new(&folder));
            // What each file says about itself, so the pool shows the new file, not the old one.
            let facts: Vec<(MediaId, Option<crate::projectfile::MediaMetadata>)> = search
                .found
                .iter()
                .map(|f| (f.media, crate::app::probe_file(&f.path, f.audio).ok()))
                .collect();
            inbox.push(
                &ctx,
                Incoming::Relinked {
                    found: search.found,
                    absent: search.absent,
                    ambiguous: search.ambiguous,
                    facts,
                    folder,
                },
            );
        });
    }

    /// The search came back: points the media at what was found, as one undo step.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn apply_relink(
        &mut self,
        found: Vec<FoundFile>,
        absent: Vec<String>,
        ambiguous: Vec<String>,
        facts: Vec<(MediaId, Option<crate::projectfile::MediaMetadata>)>,
        folder: String,
    ) {
        if !found.is_empty() {
            let commands: Vec<Command> = found
                .iter()
                .map(|f| Command::RelinkMedia {
                    media: f.media,
                    path: f.path.clone(),
                })
                .collect();
            if let Err(e) = self.session.dispatch_all(commands) {
                self.fail(format!("could not relink: {e}"));
                return;
            }
            // What the decoders and the picture cache hold is the old file — and a file that
            // was not there is remembered as not there. Start them again, as opening the
            // project does, and read the pictures from where they are now.
            self.cache = crate::video::new_cache(&self.ctx);
            self.reload_media();
            for f in &found {
                self.media_facts.remove(&f.media);
            }
            for (media, read) in facts {
                if let Some(read) = read {
                    self.media_facts.insert(media, read);
                }
            }
        }
        let mut note = if found.is_empty() {
            format!("Nothing was relinked from {folder}")
        } else {
            format!("Relinked {} file(s) from {folder}", found.len())
        };
        if !ambiguous.is_empty() {
            note.push_str(&format!(
                "; {} name(s) are in more than one file and were not guessed",
                ambiguous.len()
            ));
        }
        if !absent.is_empty() {
            note.push_str(&format!("; {} not found", absent.len()));
        }
        if found.is_empty() {
            self.fail(note);
        } else {
            self.info(note);
        }
    }
}

/// Looks for each missing file under `folder`, by name.
pub(crate) fn find(missing: &[Missing], folder: &Path) -> Search {
    let by_name = index(folder);
    let mut search = Search::default();
    // A name two media items share cannot be told apart by it: one file with that name would
    // stand for both takes, so neither is relinked.
    let mut shared: HashMap<String, usize> = HashMap::new();
    for item in missing {
        if let Some(key) = missing_key(item) {
            *shared.entry(key).or_default() += 1;
        }
    }
    for item in missing {
        let Some(key) = missing_key(item) else {
            search.absent.push(item.name.clone());
            continue;
        };
        if shared.get(&key).copied().unwrap_or(0) > 1 {
            search.ambiguous.push(item.name.clone());
            continue;
        }
        let Some(candidates) = by_name.get(&key) else {
            search.absent.push(item.name.clone());
            continue;
        };
        // One file with that name, and of the kind the media is.
        let mut usable = candidates
            .iter()
            .filter(|p| fits(item.audio, p))
            .cloned()
            .collect::<Vec<_>>();
        usable.sort();
        match usable.len() {
            1 => search.found.push(FoundFile {
                media: item.media,
                path: usable[0].to_string_lossy().into_owned(),
                audio: item.audio,
            }),
            0 => search.absent.push(item.name.clone()),
            _ => search.ambiguous.push(item.name.clone()),
        }
    }
    search
}

/// Empty locators are deliberately offline. The display name may contain a safe basename
/// from an imported exchange file; it is only a comparison key inside the chosen folder.
fn missing_key(item: &Missing) -> Option<String> {
    if !item.path.is_empty() {
        return name_key(&item.path);
    }
    if item.name.is_empty()
        || item.name.contains(['/', '\\', ':'])
        || item.name.chars().any(char::is_control)
        || matches!(item.name.as_str(), "." | "..")
    {
        return None;
    }
    name_key(&item.name)
}
/// The lowercase file name of a path, which is what a relink matches on.
fn name_key(path: &str) -> Option<String> {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
}

/// Every file under `folder`, by lowercase file name.
fn index(folder: &Path) -> HashMap<String, Vec<PathBuf>> {
    let mut by_name: HashMap<String, Vec<PathBuf>> = HashMap::new();
    if !std::fs::symlink_metadata(folder).is_ok_and(|m| m.file_type().is_dir()) {
        return by_name;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if picasso_decode::refuse_path(&folder.to_string_lossy()).is_some() {
        return by_name;
    }
    let mut stack = vec![(folder.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_DEPTH || seen >= MAX_FILES {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if seen >= MAX_FILES {
                break;
            }
            seen += 1; // Bound all entries, including directories and rejected links.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push((entry.path(), depth + 1));
            } else if kind.is_file() {
                if let Some(name) = entry.file_name().to_str() {
                    by_name
                        .entry(name.to_lowercase())
                        .or_default()
                        .push(entry.path());
                }
            }
        }
    }
    by_name
}

/// Whether `path` can stand in for a media item: the same kind of file.
fn fits(audio: bool, path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let is_video = platform::is_video_name(&name);
    let is_audio = platform::is_audio_name(&name);
    if audio {
        is_audio
    } else if is_video {
        true
    } else {
        // A picture, or a file this program has no list for.
        !is_audio
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::Outcome;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("picasso-relink-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn missing(id: u64, path: &str) -> Missing {
        Missing {
            media: MediaId(id),
            name: format!("shot {id}"),
            path: path.to_string(),
            audio: false,
        }
    }

    #[test]
    fn a_file_with_the_same_name_in_another_folder_is_found() {
        let dir = scratch("found");
        std::fs::create_dir_all(dir.join("day 2/cards")).unwrap();
        std::fs::write(dir.join("day 2/cards/A001.mov"), b"x").unwrap();
        let search = find(&[missing(1, "/old/cards/A001.mov")], &dir);
        // Compared as paths: where the separators are `\` the text of them differs from `/`.
        assert_eq!(search.found.len(), 1);
        assert_eq!(
            (search.found[0].media, search.found[0].audio),
            (MediaId(1), false)
        );
        assert_eq!(
            PathBuf::from(&search.found[0].path),
            dir.join("day 2/cards/A001.mov")
        );
        assert!(search.absent.is_empty() && search.ambiguous.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_in_more_than_one_file_is_not_guessed() {
        let dir = scratch("ambiguous");
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        std::fs::write(dir.join("a/A001.mov"), b"x").unwrap();
        std::fs::write(dir.join("b/A001.mov"), b"y").unwrap();
        let search = find(&[missing(1, "/old/A001.mov")], &dir);
        assert!(search.found.is_empty(), "two takes are not one");
        assert_eq!(search.ambiguous, vec!["shot 1".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_media_items_with_one_name_are_not_both_pointed_at_one_file() {
        let dir = scratch("shared");
        std::fs::write(dir.join("A001.mov"), b"x").unwrap();
        // Two takes, both called A001.mov: one file cannot stand for both.
        let search = find(
            &[missing(1, "/card1/A001.mov"), missing(2, "/card2/A001.mov")],
            &dir,
        );
        assert!(
            search.found.is_empty(),
            "one file cannot stand for two takes"
        );
        assert_eq!(search.ambiguous.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_of_another_kind_does_not_take_a_media_items_place() {
        let dir = scratch("kind");
        std::fs::write(dir.join("A001.mov"), b"x").unwrap();
        // The media is sound; a video of the same name is not its file.
        let mut sound = missing(1, "/old/A001.wav");
        sound.audio = true;
        let search = find(&[sound], &dir);
        assert!(search.found.is_empty());
        assert_eq!(search.absent, vec!["shot 1".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_found_is_reported_by_name() {
        let dir = scratch("none");
        let search = find(
            &[missing(1, "/old/A001.mov"), missing(2, "/old/A002.mov")],
            &dir,
        );
        assert!(search.found.is_empty());
        assert_eq!(search.absent.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relinking_points_the_project_at_the_file_and_can_be_undone() {
        use picasso_core::Outcome;

        let dir = scratch("apply");
        let folder = dir.join("moved");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("A001.mov");
        std::fs::write(&file, b"x").unwrap();

        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        // A media item whose file is not where the project says it is.
        let media = match app.run(Command::AddMedia {
            name: "A001".into(),
            source: MediaSource::Video {
                path: "/gone/cards/A001.mov".into(),
            },
            length: Some(100),
            default_duration: 50,
        }) {
            Some(Outcome::Media(id)) => id,
            _ => panic!("the media was not added"),
        };
        assert_eq!(app.missing_media().len(), 1, "the file is gone");

        let search = find(&app.missing_media(), &folder);
        assert_eq!(search.found.len(), 1, "the file is found again");
        app.apply_relink(
            search.found,
            search.absent,
            search.ambiguous,
            Vec::new(),
            folder.to_string_lossy().into_owned(),
        );

        let path = match &app.project().media(media).unwrap().source {
            MediaSource::Video { path } => path.clone(),
            _ => panic!("the media changed kind"),
        };
        assert_eq!(path, file.to_string_lossy(), "the project points at it");
        assert!(app.missing_media().is_empty(), "nothing is missing now");

        // One undo step puts the old path back.
        assert!(app.session.undo());
        let old = match &app.project().media(media).unwrap().source {
            MediaSource::Video { path } => path.clone(),
            _ => panic!("the media changed kind"),
        };
        assert_eq!(old, "/gone/cards/A001.mov");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_background_search_relinks_through_the_inbox() {
        use picasso_core::Outcome;

        let dir = scratch("background");
        let folder = dir.join("found");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("A001.mov");
        std::fs::write(&file, b"x").unwrap();

        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        let media = match app.run(Command::AddMedia {
            name: "A001".into(),
            source: MediaSource::Video {
                path: "/gone/cards/A001.mov".into(),
            },
            length: Some(100),
            default_duration: 50,
        }) {
            Some(Outcome::Media(id)) => id,
            _ => panic!("the media was not added"),
        };
        // The folder is chosen, and the search runs on its own thread.
        app.search_for_media(folder.to_string_lossy().into_owned());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline {
            app.process_inbox();
            let path = match &app.project().media(media).unwrap().source {
                MediaSource::Video { path } => path.clone(),
                _ => panic!("the media changed kind"),
            };
            if path == file.to_string_lossy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let path = match &app.project().media(media).unwrap().source {
            MediaSource::Video { path } => path.clone(),
            _ => panic!("the media changed kind"),
        };
        assert_eq!(path, file.to_string_lossy(), "the inbox relinked it");
        assert!(
            app.status.text.contains("Relinked"),
            "and said so: {}",
            app.status.text
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relinking_reads_the_picture_back_from_the_file_it_found() {
        let dir = scratch("picture");
        let moved = dir.join("moved");
        std::fs::create_dir_all(&moved).unwrap();
        let png = moved.join("pic.png");
        let frame = picasso_render::Frame {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        std::fs::write(&png, picasso_render::encode_png(&frame).unwrap()).unwrap();

        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        let gone = dir.join("gone/pic.png");
        let Some(Outcome::Media(id)) = app.run(Command::AddMedia {
            name: "pic".into(),
            source: MediaSource::Image {
                path: gone.to_string_lossy().into_owned(),
            },
            length: None,
            default_duration: 120,
        }) else {
            panic!("the media was not added");
        };
        assert!(!app.cache.contains(id), "the file is not there to read");
        assert_eq!(app.missing_media().len(), 1);

        app.apply_relink(
            vec![FoundFile {
                media: id,
                path: png.to_string_lossy().into_owned(),
                audio: false,
            }],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            moved.to_string_lossy().into_owned(),
        );

        assert!(app.missing_media().is_empty(), "the project points at it");
        // Without this the pool, the timeline and the monitor keep drawing the offline
        // pattern over a file that is right there.
        assert!(app.cache.contains(id), "and the picture is read back");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relink_with_nothing_missing_says_so_and_asks_for_no_folder() {
        let ctx = egui::Context::default();
        let mut app = StudioApp::new(&ctx);
        assert!(app.project().media.is_empty());
        app.relink_missing(&ctx);
        assert!(!app.status.error);
        assert_eq!(
            app.status.text,
            "Every media file is where the project says it is"
        );
    }
}

#[cfg(test)]
mod offline_security_tests {
    use super::*;
    #[test]
    fn offline_basename_relinks_only_under_explicit_folder_and_symlink_is_not_followed() {
        let root = std::env::temp_dir().join(format!("picasso-safe-relink-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let chosen = root.join("chosen");
        std::fs::create_dir(&chosen).unwrap();
        let external = root.join("outside.mov");
        std::fs::write(&external, b"local synthetic").unwrap();
        let known = chosen.join("inside.mov");
        std::fs::write(&known, b"local synthetic").unwrap();
        let items = [
            Missing {
                media: picasso_core::MediaId(1),
                name: "inside.mov".into(),
                path: String::new(),
                audio: false,
            },
            Missing {
                media: picasso_core::MediaId(2),
                name: "../outside.mov".into(),
                path: String::new(),
                audio: false,
            },
        ];
        let result = find(&items, &chosen);
        assert_eq!(result.found.len(), 1);
        assert_eq!(result.found[0].path, known.to_string_lossy());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&external, chosen.join("outside.mov")).unwrap();
            let item = Missing {
                media: picasso_core::MediaId(3),
                name: "outside.mov".into(),
                path: String::new(),
                audio: false,
            };
            assert!(find(&[item], &chosen).found.is_empty());
        }
        assert_eq!(std::fs::read(&external).unwrap(), b"local synthetic");
        std::fs::remove_dir_all(root).unwrap();
    }
}
