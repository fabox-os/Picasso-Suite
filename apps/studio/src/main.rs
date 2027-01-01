//! Picasso Suite: the same app as a desktop program (Windows, Linux, macOS) and as WebAssembly.

// Release builds on Windows start without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_arch = "wasm32"))]
mod graphics_check;

use picasso_ui::StudioApp;

/// The window: `picasso-ui` draws, eframe runs it.
struct Window {
    app: StudioApp,
    /// `PICASSO_SCREENSHOT=<file.png>`: the app saves a picture of its own window and quits.
    #[cfg(not(target_arch = "wasm32"))]
    shot: Option<(std::path::PathBuf, std::time::Instant, bool)>,
    /// `PICASSO_PERF=1`: frame times in ms, printed after 150 frames (`PICASSO_PERF_FRAMES`), then
    /// the window closes.
    #[cfg(not(target_arch = "wasm32"))]
    perf: Option<Perf>,
    /// `PICASSO_PERF=pages`: each page in turn, its first frame (the switch) and its usual
    /// frames, printed when every page was shown twice, then the window closes.
    #[cfg(not(target_arch = "wasm32"))]
    pages: Option<PagePerf>,
}

/// What `PICASSO_PERF=1` has measured: the time the interface took on each frame, and the time
/// from the frame before, which also counts drawing on the graphics card and showing the frame
/// (a frame that takes long there is a stutter the interface's own time does not show).
#[cfg(not(target_arch = "wasm32"))]
struct Perf {
    frames: usize,
    times: Vec<f64>,
    gaps: Vec<f64>,
    last: Option<std::time::Instant>,
}

/// What `PICASSO_PERF=pages` has measured: the frame times of each visit to a page.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct PagePerf {
    frame: usize,
    /// For each visit: the page, the time the interface took on each frame, and the time from
    /// the frame before (drawing on the graphics card and showing it included), in ms.
    visits: Vec<(picasso_ui::Page, Vec<f64>, Vec<f64>)>,
    last: Option<std::time::Instant>,
}

#[cfg(not(target_arch = "wasm32"))]
impl PagePerf {
    const PAGES: [picasso_ui::Page; 8] = [
        picasso_ui::Page::Media,
        picasso_ui::Page::Capture,
        picasso_ui::Page::Cut,
        picasso_ui::Page::Edit,
        picasso_ui::Page::Effects,
        picasso_ui::Page::Color,
        picasso_ui::Page::Audio,
        picasso_ui::Page::Deliver,
    ];
    /// Frames shown of each page per visit.
    const FRAMES: usize = 40;

    /// The page to show this frame; none once every page was visited twice.
    fn page(&mut self) -> Option<picasso_ui::Page> {
        let visit = self.frame / Self::FRAMES;
        if visit >= Self::PAGES.len() * 2 {
            return None;
        }
        if self.frame.is_multiple_of(Self::FRAMES) {
            let page = Self::PAGES[visit % Self::PAGES.len()];
            self.visits.push((page, Vec::new(), Vec::new()));
        }
        self.frame += 1;
        Some(Self::PAGES[visit % Self::PAGES.len()])
    }

    fn print(&self) {
        // The second round: the first one also pays for loading fonts, icons and decoders.
        let worst = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
        for (page, t, gaps) in &self.visits[Self::PAGES.len()..] {
            let mut rest = t[1..].to_vec();
            rest.sort_by(|a, b| a.total_cmp(b));
            println!(
                "{page:?}: switch={:.2}ms next={:.2}ms p50={:.2}ms max={:.2}ms | between frames: switch={:.1}ms max={:.1}ms",
                t[0],
                t.get(1).copied().unwrap_or(0.0),
                rest[rest.len() / 2],
                rest[rest.len() - 1],
                gaps.first().copied().unwrap_or(0.0),
                worst(gaps),
            );
        }
        for (page, t, gaps) in &self.visits[..Self::PAGES.len()] {
            println!(
                "first visit {page:?}: switch={:.2}ms worst frame={:.2}ms | between frames: max={:.1}ms",
                t[0],
                worst(t),
                worst(gaps)
            );
        }
    }
}

impl Window {
    fn new(app: StudioApp) -> Self {
        Self {
            app,
            #[cfg(not(target_arch = "wasm32"))]
            shot: std::env::var_os("PICASSO_SCREENSHOT")
                .map(|p| (p.into(), std::time::Instant::now(), false)),
            #[cfg(not(target_arch = "wasm32"))]
            perf: std::env::var_os("PICASSO_PERF")
                .filter(|v| v != "pages")
                .map(|_| Perf {
                    frames: std::env::var("PICASSO_PERF_FRAMES")
                        .ok()
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(150usize)
                        .max(40),
                    times: Vec::new(),
                    gaps: Vec::new(),
                    last: None,
                }),
            #[cfg(not(target_arch = "wasm32"))]
            pages: std::env::var_os("PICASSO_PERF")
                .filter(|v| v == "pages")
                .map(|_| PagePerf::default()),
        }
    }

    /// Asks for the picture after a few frames, saves it when it arrives, then closes the window.
    #[cfg(not(target_arch = "wasm32"))]
    fn take_screenshot(&mut self, ctx: &eframe::egui::Context) {
        use eframe::egui::{Event, UserData, ViewportCommand};
        let Some((path, started, requested)) = &mut self.shot else {
            return;
        };
        ctx.request_repaint();
        // A moment for background work (decoding, waveforms) to finish first.
        if !*requested && started.elapsed() > std::time::Duration::from_secs(2) {
            *requested = true;
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let [w, h] = image.size;
            let saved = image::RgbaImage::from_raw(
                w as u32,
                h as u32,
                image.pixels.iter().flat_map(|c| c.to_array()).collect(),
            )
            .map(|img| img.save(&*path));
            if !matches!(saved, Some(Ok(()))) {
                eprintln!("could not save the screenshot to {}", path.display());
            }
            picasso_ui::allow_exit();
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(not(target_arch = "wasm32"))]
        let page = self.pages.as_mut().map(PagePerf::page);
        #[cfg(not(target_arch = "wasm32"))]
        // The first round's first page also answers "Change Project Frame Rate?" (Enter), so
        // clips given on the command line are imported without a click.
        if self
            .pages
            .as_ref()
            .is_some_and(|p| p.frame < PagePerf::FRAMES)
        {
            ui.ctx().input_mut(|i| {
                i.events.push(eframe::egui::Event::Key {
                    key: eframe::egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                })
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        match page {
            Some(Some(page)) => self.app.set_page(page),
            Some(None) => {
                if let Some(pages) = self.pages.take() {
                    pages.print();
                }
                picasso_ui::allow_exit();
                ui.ctx()
                    .send_viewport_cmd(eframe::egui::ViewportCommand::Close);
            }
            None => {}
        }
        #[cfg(not(target_arch = "wasm32"))]
        let started = std::time::Instant::now();
        self.app.ui(ui);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(pages) = &mut self.pages {
            let now = std::time::Instant::now();
            let gap = pages.last.map(|l| (now - l).as_secs_f64() * 1000.0);
            pages.last = Some(now);
            if let Some((_, t, gaps)) = pages.visits.last_mut() {
                t.push(started.elapsed().as_secs_f64() * 1000.0);
                gaps.extend(gap);
            }
            ui.ctx().request_repaint();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(perf) = &mut self.perf {
                let now = std::time::Instant::now();
                perf.times.push(started.elapsed().as_secs_f64() * 1000.0);
                if let Some(last) = perf.last {
                    perf.gaps.push((now - last).as_secs_f64() * 1000.0);
                }
                perf.last = Some(now);
                ui.ctx().request_repaint();
                if perf.times.len() == perf.frames {
                    // The first 30 frames open the window and import; they are left out.
                    let mut t = perf.times.split_off(30);
                    t.sort_by(|a, b| a.total_cmp(b));
                    let avg = t.iter().sum::<f64>() / t.len() as f64;
                    println!(
                        "frames={} avg={avg:.2}ms p50={:.2}ms p95={:.2}ms max={:.2}ms",
                        t.len(),
                        t[t.len() / 2],
                        t[t.len() * 95 / 100],
                        t[t.len() - 1]
                    );
                    let mut g = perf.gaps.split_off(30.min(perf.gaps.len()));
                    g.sort_by(|a, b| a.total_cmp(b));
                    if !g.is_empty() {
                        println!(
                            "between frames: p50={:.1}ms p95={:.1}ms max={:.1}ms over 50ms={}",
                            g[g.len() / 2],
                            g[g.len() * 95 / 100],
                            g[g.len() - 1],
                            g.iter().filter(|&&x| x > 50.0).count()
                        );
                    }
                    picasso_ui::allow_exit();
                    ui.ctx()
                        .send_viewport_cmd(eframe::egui::ViewportCommand::Close);
                }
            }
            self.take_screenshot(&ui.ctx().clone());
        }
    }
}

/// The window's first size in points; `PICASSO_WINDOW_SIZE=1872x999` overrides it (for screenshots, with `PICASSO_SCREENSHOT=<file.png>`).
#[cfg(not(target_arch = "wasm32"))]
fn window_size() -> [f32; 2] {
    std::env::var("PICASSO_WINDOW_SIZE")
        .ok()
        .and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some([w.parse().ok()?, h.parse().ok()?])
        })
        .unwrap_or([1500.0, 800.0])
}

/// The window and taskbar picture; a plain window picture is used if it cannot be decoded.
#[cfg(not(target_arch = "wasm32"))]
fn app_icon() -> eframe::egui::IconData {
    let bytes = include_bytes!("../../../assets/icon.png");
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let rgba = img.into_rgba8();
            let (width, height) = rgba.dimensions();
            eframe::egui::IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            }
        }
        Err(_) => eframe::egui::IconData::default(),
    }
}

/// How the window is drawn: with DirectX 12 on Windows, the system's own graphics interface
/// (wgpu would otherwise pick Vulkan there). Linux keeps Vulkan and macOS Metal. Setting
/// `WGPU_BACKEND` still chooses another one.
#[cfg(not(target_arch = "wasm32"))]
fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    let mut options = eframe::egui_wgpu::WgpuConfiguration::default();
    if cfg!(windows) && eframe::wgpu::Backends::from_env().is_none() {
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup {
            setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
        }
    }
    options
}

/// The name people know a graphics interface by.
#[cfg(not(target_arch = "wasm32"))]
fn api_name(backend: eframe::wgpu::Backend) -> String {
    match backend {
        eframe::wgpu::Backend::Dx12 => "DirectX 12".to_string(),
        eframe::wgpu::Backend::Vulkan => "Vulkan".to_string(),
        eframe::wgpu::Backend::Metal => "Metal".to_string(),
        eframe::wgpu::Backend::Gl => "OpenGL".to_string(),
        other => format!("{other:?}"),
    }
}

/// On a Wayland desktop, opens the window through XWayland when it is there: winit 0.30 does
/// not take files dropped on a Wayland window, so the media pool could not receive them.
/// `PICASSO_WAYLAND=1` keeps the native Wayland window. winit is told, rather than
/// `WAYLAND_DISPLAY` removed, so the programs started from here (the browser, the installer)
/// still find the Wayland desktop.
#[cfg(target_os = "linux")]
fn prefer_x11_for_drops(mut options: eframe::NativeOptions) -> eframe::NativeOptions {
    use winit::platform::x11::EventLoopBuilderExtX11 as _;

    if std::env::var_os("PICASSO_WAYLAND").is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var_os("DISPLAY").is_some()
    {
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_x11();
        }));
    }
    options
}

/// Native filters run in a disposable copy of the exact app executable, before any window,
/// audio, graphics or normal project loading. No plugin path is accepted from a project file.
#[cfg(not(target_arch = "wasm32"))]
fn dispatch_openfx_worker() {
    let mut args = std::env::args_os().skip(1);
    let Some(action) = args.next() else { return };
    #[cfg(all(target_os="linux",target_arch="x86_64"))]
    if action=="--face-matte-worker" {
        let (Some(directory),None)=(args.next(),args.next()) else { std::process::exit(2); };
        let success=picasso_segment::face_worker_entry(std::path::Path::new(&directory)).is_ok();
        std::process::exit(if success{0}else{1});
    }
    if action=="--segment-worker" {
        let (Some(directory),None)=(args.next(),args.next()) else {
            eprintln!("Invalid foreground worker arguments");
            std::process::exit(2);
        };
        let success=picasso_segment::worker_entry(std::path::Path::new(&directory)).is_ok();
        std::process::exit(if success{0}else{1});
    }
    if action != "--ofx-worker" && action != "--ofx-cpu-worker" {
        return;
    }
    let (Some(binary), Some(output), None) = (args.next(), args.next(), args.next()) else {
        eprintln!("Invalid OpenFX worker arguments");
        std::process::exit(2);
    };
    let (binary, output) = (std::path::Path::new(&binary), std::path::Path::new(&output));
    let result = if action == "--ofx-worker" {
        picasso_ofx::worker_entry(binary, output)
    } else {
        picasso_ofx::cpu::cpu_worker_entry(binary, output)
    };
    if let Err(error) = result {
        eprintln!("OpenFX worker: {error}");
        std::process::exit(1);
    }
    std::process::exit(0);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    dispatch_openfx_worker();
    if std::env::args().any(|a| a == "--menu-status") {
        println!("{}", picasso_ui::menu_status_markdown());
        return Ok(());
    }
    if std::env::args().any(|a| a == "--version") {
        println!("{}", picasso_ui::version_line());
        return Ok(());
    }
    // `--update-from <package>`: installs a release package over this copy, as Check for Updates
    // does with the one it downloads (the release workflow tries the updater with it).
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--update-from") {
        let Some(package) = args.get(i + 1) else {
            eprintln!("--update-from needs the package file");
            std::process::exit(2);
        };
        match picasso_ui::update_from_file(std::path::Path::new(package)) {
            Ok(done) => {
                println!("{done}");
                return Ok(());
            }
            Err(e) => {
                eprintln!("the update did not work: {e}");
                std::process::exit(1);
            }
        }
    }
    // `--graphics-check`: which graphics cards draw (for bug reports), without opening a window.
    if std::env::args().any(|a| a == "--graphics-check") {
        std::process::exit(i32::from(!graphics_check::run()));
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Picasso Suite")
            // Wayland's app id and X11's WM_CLASS: the Linux desktop entry has this name, so the
            // dock shows the icon and groups the window with its launcher.
            .with_app_id("io.github.fabox_os.PicassoSuite")
            .with_inner_size(window_size())
            .with_min_inner_size([936.0, 500.0])
            .with_decorations(false)
            .with_drag_and_drop(true)
            .with_icon(app_icon()),
        wgpu_options: wgpu_options(),
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    let options = prefer_x11_for_drops(options);
    // This session's log, kept in memory (Help > Export Log File saves it).
    picasso_ui::session_log::start();
    StudioApp::start_hardware_check();
    let result = eframe::run_native(
        "Picasso Suite",
        options,
        Box::new(|cc| {
            let mut app = StudioApp::new(&cc.egui_ctx);
            // Which graphics card draws the window: a software renderer makes playback slow.
            if let Some(render_state) = &cc.wgpu_render_state {
                let info = render_state.adapter.get_info();
                let api = api_name(info.backend);
                let software = info.device_type == eframe::wgpu::DeviceType::Cpu;
                println!("Graphics: {} ({api}, {:?})", info.name, info.device_type);
                picasso_ui::session_log::note(
                    "INFO",
                    &format!(
                        "Graphics: {} ({api}, {:?}, driver {} {})",
                        info.name, info.device_type, info.driver, info.driver_info
                    ),
                );
                app.set_graphics(&info.name, &api, software);
            }
            // `picasso-suite [--place [--play]] [--page=audio] <file>...` opens projects and
            // imports media; `--play` starts playback once the files are on the timeline.
            let args: Vec<String> = std::env::args().skip(1).collect();
            let place = args.iter().any(|a| a == "--place");
            for path in args.iter().filter(|a| !a.starts_with("--")) {
                app.open_path(path, place);
            }
            if args.iter().any(|a| a == "--play") {
                app.play_when_placed();
            }
            if let Some(page) = args.iter().find_map(|a| a.strip_prefix("--page=")) {
                app.show_page(page);
            }
            if args.iter().any(|a| a == "--review-window") { app.open_review_workspace(); }
            if args.iter().any(|a| a == "--clean-feed") { app.open_clean_feed(); }
            // Files or a page on the command line go straight to the editor.
            if args.iter().any(|a| a == "--projects") {
                app.show_project_manager();
            } else if !args.is_empty() {
                app.hide_project_manager();
            }
            Ok(Box::new(Window::new(app)))
        }),
    );
    StudioApp::finish_hardware_check();
    if let Err(e) = &result {
        picasso_ui::session_log::note("ERROR", &format!("the window could not run: {e}"));
    }
    result
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast as _;

    // Messages from the renderer and the app go to the browser's console.
    eframe::WebLogger::init(log::LevelFilter::Info).ok();

    wasm_bindgen_futures::spawn_local(async {
        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        let canvas = document
            .get_element_by_id("picasso_canvas")
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok());
        let Some(canvas) = canvas else { return };
        let started = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| Ok(Box::new(Window::new(StudioApp::new(&cc.egui_ctx))))),
            )
            .await;
        // Replace the loading text with what went wrong, if anything did.
        if let Some(loading) = document.get_element_by_id("loading") {
            match started {
                Ok(()) => loading.remove(),
                Err(_) => loading
                    .set_inner_html("Picasso Suite could not start: this browser needs WebGL2."),
            }
        }
    });
}
