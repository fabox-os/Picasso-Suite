#![allow(dead_code)]
// A focused native compile harness for the real Inspector module. Full UI
// compilation additionally needs the unavailable FFmpeg development packages.
mod app {
    use picasso_core::{ClipId, Command, Project, Session};
    pub struct StudioApp {
        pub(crate) session: Session,
        pub(crate) cache: picasso_render::MediaCache,
        pub(crate) openfx_ui: crate::openfx_ui::OpenFxUi,
        pub(crate) ctx: egui::Context,
        pub(crate) epoch: u64,
        pub(crate) playhead: u64,
        pub(crate) media_generation: u64,
        pub(crate) playing: bool,
        pub(crate) inbox: crate::platform::Inbox,
        pub(crate) selection: Option<ClipId>,
    }
    impl StudioApp {
        pub fn new(ctx: &egui::Context) -> Self {
            let state = crate::openfx_ui::OpenFxUi::new(0);
            let cache =
                picasso_render::MediaCache::default().with_openfx_processor(state.host.clone());
            Self {
                session: Session::new(Project::demo()),
                cache,
                openfx_ui: state,
                ctx: ctx.clone(),
                epoch: 0,
                playhead: 0,
                media_generation: 0,
                playing: false,
                inbox: crate::platform::Inbox,
                selection: None,
            }
        }
        pub fn project(&self) -> &Project {
            self.session.project()
        }
        pub fn info(&mut self, _: impl Into<String>) {}
        pub fn fail(&mut self, _: impl std::fmt::Display) {}
        pub fn run(&mut self, c: Command) -> Option<picasso_core::Outcome> {
            self.session.dispatch(c).ok()
        }
        pub fn run_gesture(&mut self, ctx: &egui::Context, c: Command) {
            let dragging = ctx.input(|i| i.pointer.any_down() || i.pointer.any_released());
            let _ = if dragging {
                self.session.dispatch_gesture(c)
            } else {
                self.session.dispatch(c)
            };
        }
        pub fn current_clip(&self) -> Option<ClipId> {
            self.selection
        }
        pub fn export_cache(&self) -> picasso_render::MediaCache {
            self.cache.clone()
        }
        pub fn finish_pool_picture(&mut self, _: Vec<u8>, _: u64) {}
        pub fn finish_gallery_picture(
            &mut self,
            _: picasso_core::ColorGrade,
            _: Vec<picasso_core::ColorGrade>,
            _: Vec<u8>,
            _: u64,
        ) {
        }
    }
}
mod platform {
    #[derive(Clone)]
    pub struct Inbox;
    pub fn save_as(
        _: Inbox,
        _: egui::Context,
        _: String,
        _: (&str, Vec<&str>),
        _: Vec<u8>,
        _: bool,
    ) {
    }
}
#[path = "../../../crates/picasso-ui/src/openfx_ui.rs"]
mod openfx_ui;
