//! The Picasso Suite interface (egui).
//!
//! [`StudioApp`] is the whole window: give it the root `Ui` of a frame with [`StudioApp::ui`].
//! The crate does not depend on eframe, so the native app and the WebAssembly build share it.
//! Every change to the project goes through a command of `picasso-core`.

mod actions;
mod app;
#[cfg(not(target_arch = "wasm32"))]
mod asset_catalog;
#[cfg(not(target_arch = "wasm32"))]
mod asset_library;
mod autosave;
mod capture;
mod chrome;
#[cfg(not(target_arch = "wasm32"))]
mod clone_tool;
mod clip_more;
mod color_page;
mod credits;
mod cut;
mod deliver;
mod deliver_clips;
mod deliver_form;
mod dialog;
mod edit_page;
mod warp_overlay;
mod motion_tracking;
mod raster_tracking;
mod effects;
mod effects_library;
mod openfx_ui;
mod decibel;
mod exit_prompt;
mod fps_prompt;
mod icons;
mod interchange;
mod imf_delivery;
mod i18n;
#[cfg(test)]
mod shots;
mod keyboard;
mod auto_subtitles;
mod voice_dip;
mod beat_markers;
mod beat_looks;
mod keyframes_ui;
mod layouts;
mod media;
mod media_management;
mod media_notes;
mod menu;
mod menu_extra;
mod menu_more;
mod monitor;
mod multicam_ui;
mod panels;
mod platform;
mod pool;
mod prefs;
mod project_manager;
mod proxy;
#[cfg(not(target_arch = "wasm32"))]
pub mod session_log;
mod projectfile;
mod queue;
#[cfg(any(test,target_arch="wasm32"))]
mod web_sequence;
mod recording;
mod relink;
mod composer;
mod render_cache;
#[cfg(not(target_arch = "wasm32"))]
mod render_presets;
#[cfg(not(target_arch = "wasm32"))]
mod effect_presets;
#[cfg(not(target_arch = "wasm32"))]
mod effect_bundle;
#[cfg(not(target_arch = "wasm32"))]
mod resolve;
mod sound;
mod source_viewer;
mod subtitles;
mod theme;
mod timeline;
mod trim_editor;
mod workspace_tools;
#[cfg(not(target_arch = "wasm32"))]
mod edit_handoff_ui;
mod waveform_align;
mod track_fx;
mod video_layout;
#[cfg(not(target_arch = "wasm32"))]
mod update;
mod video;
mod viewer;
mod wheel;
mod widgets;

pub use app::{Page, StudioApp};
pub use exit_prompt::allow_exit;

/// A Markdown report of every menu entry and whether it works yet.
pub fn menu_status_markdown() -> String {
    menu::status_markdown()
}

#[cfg(not(target_arch = "wasm32"))]
pub use update::{update_from_file, version_line};
