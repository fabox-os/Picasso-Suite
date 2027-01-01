//! The editable editorial metadata form; decoder measurements remain read-only.
use crate::app::StudioApp;
use egui::Context;
use picasso_core::{Command, MediaId, MediaNotes};

impl StudioApp {
    pub(crate) fn media_notes_target(&self) -> Option<MediaId> {
        self.selected_media
            .filter(|id| self.project().media(*id).is_some())
            .or_else(|| {
                self.target_clip()
                    .and_then(|id| self.project().clip(id).map(|(_, c)| c.media))
            })
    }

    pub(crate) fn open_media_notes(&mut self) {
        let Some(id) = self.media_notes_target() else {
            self.fail("Select a media item first");
            return;
        };
        let notes = self
            .project()
            .media_notes
            .get(&id)
            .cloned()
            .unwrap_or_default();
        self.extra.media_notes = Some((id, notes));
    }

    pub(crate) fn media_notes_window(&mut self, ctx: &Context) {
        let Some((id, mut notes)) = self.extra.media_notes.take() else {
            return;
        };
        let Some(item) = self.project().media(id) else {
            return;
        };
        let name = item.name.clone();
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Edit Media Metadata")
            .id(egui::Id::new("media_notes"))
            .open(&mut open).collapsible(false).resizable(true).default_width(430.0)
            .show(ctx, |ui| {
                ui.heading(name);
                ui.weak("Editorial information, saved with the project. Original media remains unchanged.");
                ui.add_space(8.0);
                egui::Grid::new("media_notes_fields").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                    for (label, value, limit) in [
                        ("Reel", &mut notes.reel, 128), ("Scene", &mut notes.scene, 128),
                        ("Take", &mut notes.take,128), ("Camera", &mut notes.camera,128),
                        ("Keywords", &mut notes.keywords,512),
                    ] {
                        ui.label(label);
                        ui.add(egui::TextEdit::singleline(value).char_limit(limit).desired_width(270.0)); ui.end_row();
                    }
                });
                ui.label("Description / notes");
                ui.add(egui::TextEdit::multiline(&mut notes.description).char_limit(4096).desired_rows(5).desired_width(f32::INFINITY));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() { apply = true; }
                    if ui.button("Cancel").clicked() { cancel = true; }
                    if ui.button("Clear fields").clicked() { notes = MediaNotes::default(); }
                });
            });
        if apply {
            let notes = notes.sanitized();
            let old = self
                .project()
                .media_notes
                .get(&id)
                .cloned()
                .unwrap_or_default();
            if old != notes
                && self
                    .run(Command::SetMediaNotes { media: id, notes })
                    .is_some()
            {
                self.info("Editorial metadata updated");
            }
        } else if open && !cancel {
            self.extra.media_notes = Some((id, notes));
        }
    }
}
