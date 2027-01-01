//! Opening DaVinci Resolve files (desktop only): projects (`.drp`), timelines (`.drt`), bins
//! (`.drb`) and XML exports, read by the `picasso-drp` crate.
//!
//! The new project takes the Resolve project's settings and offline media names. Its untrusted
//! XML/ZIP locators are never opened; the user explicitly relinks local media afterwards.

use crate::app::StudioApp;
use crate::platform::Incoming;

impl StudioApp {
    /// Opens a Resolve file read into `bytes`; `name` is its file name. The archive is unpacked
    /// and read on a thread of its own (a big project takes a good while, and the window must
    /// go on drawing); `finish_resolve` goes on when the answer arrives.
    pub(crate) fn open_resolve(&mut self, name: &str, bytes: Vec<u8>) {
        self.info(format!("Reading {name}..."));
        let (name, inbox, ctx) = (name.to_string(), self.inbox.clone(), self.ctx.clone());
        let epoch = self.epoch;
        std::thread::spawn(move || {
            let read = picasso_drp::read(&bytes).map_err(|e| e.to_string());
            inbox.push(&ctx, Incoming::Resolved { name, read, epoch });
        });
    }

    /// The Resolve file read in the background arrived: a new project from its settings, with
    /// the media it lists. If another project was opened while it was read (`epoch` is no longer
    /// the app's), that one stays: replacing it would throw away what the user turned to.
    pub(crate) fn finish_resolve(
        &mut self,
        name: &str,
        read: Result<picasso_drp::DrpProject, String>,
        epoch: u64,
    ) {
        if epoch != self.epoch {
            self.info(format!(
                "{name} was not opened: another project was opened while it was read"
            ));
            return;
        }
        let drp = match read {
            Ok(drp) => drp,
            Err(e) => {
                self.fail(format!("{name}: {e}"));
                return;
            }
        };
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        let mut project = picasso_drp::to_project(&drp, stem);
        if let Err(e) = project.validate() {
            self.fail(e);
            return;
        }
        let missing = project.media.len();
        self.replace_session(project, None);
        self.manager.open = false;
        self.session.mark_saved();
        self.info(if missing==0{format!("Opened {name}: it lists no media files")}else{format!("Opened {name}: {missing} offline media references. Choose Relink Missing Media to authorize local files.")});
    }
}
