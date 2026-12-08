//! egui UI for the Android viewer: discovered presenters, a pairing-code
//! keypad, `mirrorwire://` links (typed, or opened from the camera app's QR
//! scan via the Java shell), and the full-screen video view.

use crate::chrome;
use crate::session::{self, Handle};
use eframe::egui;
use mirrorwire_net::discovery::Browser;
use mirrorwire_net::identity::{short_fingerprint, Identity};
use mirrorwire_net::pairing::ConnectInfo;
use mirrorwire_proto::control::DisplayInfo;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::platform::android::activity::AndroidApp;

/// The corner icons and the stats start this far below the top (clear of the status bar).
const CORNER_TOP: f32 = 40.0;

/// Written by the Java shell when a `mirrorwire://` link opens the app.
const PENDING_URI_FILE: &str = "pending_uri.txt";

pub fn run(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("mirrorwire"),
    );
    let data_dir = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/mirrorwire"));
    tracing::info!(
        "MirrorWire Android viewer {} starting, data {}",
        env!("CARGO_PKG_VERSION"),
        data_dir.display()
    );
    let remote_app = app.clone();
    let options = eframe::NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };
    let result = eframe::run_native(
        "MirrorWire",
        options,
        Box::new(move |cc| Ok(Box::new(ViewerApp::new(cc, data_dir, remote_app)?))),
    );
    if let Err(e) = result {
        tracing::error!("eframe: {e}");
    }
}

struct ViewerApp {
    runtime: tokio::runtime::Runtime,
    identity: Option<Arc<Identity>>,
    data_dir: PathBuf,
    browser: Option<Browser>,
    browse_error: Option<String>,
    uri_input: String,
    code: String,
    error: Option<String>,
    session: Option<Handle>,
    target_name: String,
    texture: Option<egui::TextureHandle>,
    picture_size: (u32, u32),
    /// Hide (menu or a tap on the video), Show statistics (saved in `settings.json`) and
    /// PowerPoint mode (the presenter-remote row, on by default here).
    overlay: chrome::Overlay,
    /// Why the Show statistics choice could not be saved (shown in the menu).
    overlay_note: Option<String>,
    /// Pen/finger drives the presenter's pointer (off by default: a tap then toggles the
    /// overlay instead of clicking on the presenter).
    pen_mode: bool,
    /// ☰ menu: show the video, or only a pen surface / the remote buttons (no video).
    view_mode: ViewMode,
    /// What the current presenter session has been told of the choices (video paused, minimum
    /// bitrate, pen); sends them again to each new session.
    choice_sync: mirrorwire_net::choices::ChoiceSync,
    /// ☰ "Minimum bitrate" (kbit/s, 0 = automatic; saved), asked of the presenter's adaptive
    /// bitrate (`min_bitrate`, protocol 13).
    min_bitrate_kbps: u32,
    /// Why the Minimum bitrate could not be saved (shown in the menu).
    min_bitrate_note: Option<String>,
    /// ☰ "Pen only" (saved): while Pen is on, finger and mouse touch is ignored, only the
    /// stylus reaches the presenter. Off by default.
    pen_only: bool,
    /// The rule behind it, shared with the winit pointer hook (see `install_pen_filter`).
    pen_filter: Arc<Mutex<mirrorwire_proto::pen_only::PenOnlyFilter>>,
    /// Stroke state and hover/move coalescing (`mirrorwire_proto::control`).
    sampler: mirrorwire_proto::control::PenSampler,
    /// Last pen/touch force seen while pen mode is on (`None`: the device reports none).
    pen_pressure: Option<u16>,
    /// Finger gestures, key row and soft keyboard of the remote mode (protocol 16).
    remote: crate::remote_ui::RemoteUi,
    last_uri_check: Instant,
    /// Texture of the separately sent cursor, by image id.
    cursor_tex: Option<(u32, egui::TextureHandle)>,
    /// Zero-copy video output; `None` means the CPU path (YUV → RGBA texture).
    gpu: Option<crate::gpu::SharedRenderer>,
    /// Why the GPU path is off (shown in the HUD).
    gpu_off: Option<String>,
    /// The GPU renderer has a picture for this session.
    gpu_picture: bool,
    /// Settings switch: skip the hardware decoders and use FilmCraft.
    force_software: bool,
    /// Which page shows while no session runs.
    page: Page,
    /// Settings › Debug (saved): the home screen shows "Hardware tests".
    debug: bool,
    /// The hardware test checklist, opened on first use.
    checklist: Option<mirrorwire_checklist::Checklist>,
}

/// The pages shown while no session runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    /// Home › ⚙: decoder choice and Debug.
    Settings,
    /// Home › "Hardware tests" (Settings › Debug on).
    Tests,
}

impl ViewerApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        data_dir: PathBuf,
        remote_app: AndroidApp,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        cc.egui_ctx
            .set_pixels_per_point(cc.egui_ctx.pixels_per_point().max(2.0));
        let (gpu, gpu_off) = match cc.gl.as_deref().map(crate::gpu::VideoRenderer::new) {
            Some(Ok(r)) => (Some(r), None),
            Some(Err(e)) => (None, Some(format!("{e:#}"))),
            None => (None, Some("no GL context".into())),
        };
        match &gpu_off {
            None => tracing::info!("video output: GPU (hardware buffers as external textures)"),
            Some(why) => tracing::warn!("video output: CPU copy, GPU path unavailable: {why}"),
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let mut error = None;
        let identity = match Identity::load_or_create(&data_dir) {
            Ok(id) => Some(Arc::new(id)),
            Err(e) => {
                error = Some(format!("Could not create this device's certificate: {e:#}"));
                None
            }
        };
        let show_stats = mirrorwire_net::settings::show_stats_saved(&data_dir);
        let debug = mirrorwire_net::settings::debug_saved(&data_dir);
        let min_bitrate_kbps = mirrorwire_net::settings::min_bitrate_saved(&data_dir);
        let powerpoint = mirrorwire_net::settings::viewer_choice_saved(
            &data_dir,
            mirrorwire_net::settings::ViewerChoice::PowerPoint,
            true,
        );
        let pen_only = mirrorwire_net::settings::viewer_choice_saved(
            &data_dir,
            mirrorwire_net::settings::ViewerChoice::PenOnly,
            false,
        );
        let pen_filter = install_pen_filter();
        let (browser, browse_error) = {
            let _guard = runtime.enter();
            match Browser::start() {
                Ok(b) => (Some(b), None),
                Err(e) => (
                    None,
                    Some(format!("Network discovery (mDNS) unavailable: {e:#}")),
                ),
            }
        };
        Ok(Self {
            runtime,
            identity,
            data_dir,
            browser,
            browse_error,
            uri_input: String::new(),
            code: String::new(),
            error,
            session: None,
            target_name: String::new(),
            texture: None,
            picture_size: (0, 0),
            overlay: chrome::Overlay {
                hidden: false,
                show_stats,
                powerpoint,
            },
            overlay_note: None,
            pen_mode: false,
            pen_only,
            pen_filter,
            view_mode: ViewMode::Video,
            choice_sync: Default::default(),
            min_bitrate_kbps,
            min_bitrate_note: None,
            sampler: mirrorwire_proto::control::PenSampler::default(),
            pen_pressure: None,
            remote: crate::remote_ui::RemoteUi::new(remote_app),
            last_uri_check: Instant::now() - Duration::from_secs(1),
            cursor_tex: None,
            gpu,
            gpu_off,
            gpu_picture: false,
            force_software: false,
            page: Page::Home,
            debug,
            checklist: None,
        })
    }

    fn connect(&mut self, ctx: &egui::Context, mut target: ConnectInfo) {
        let Some(identity) = self.identity.clone() else {
            return;
        };
        if target.pairing_code.is_none() && self.code.len() == 6 {
            target.pairing_code = Some(self.code.clone());
        }
        self.error = None;
        self.clear_picture();
        self.cursor_tex = None;
        self.target_name = target
            .name
            .clone()
            .unwrap_or_else(|| target.addr.to_string());
        let repaint = ctx.clone();
        // Written by the Java shell at start-up (MediaCodecList has no NDK API).
        let decoders =
            std::fs::read_to_string(self.data_dir.join(crate::codec_list::CODEC_LIST_FILE))
                .map(|t| crate::codec_list::parse(&t))
                .unwrap_or_default();
        tracing::info!(
            "H.264 decoders on this device: {}",
            decoders
                .iter()
                .map(|d| format!("{}{}", d.name, if d.hardware { " (hw)" } else { "" }))
                .collect::<Vec<_>>()
                .join(", ")
        );
        self.session = Some(session::spawn(
            self.runtime.handle(),
            identity,
            target,
            "Android".into(),
            {
                let r = ctx.content_rect();
                DisplayInfo::from_points(r.width(), r.height(), ctx.pixels_per_point())
            },
            decoders,
            self.gpu.is_some(),
            self.force_software,
            Arc::new(move || repaint.request_repaint()),
        ));
    }

    fn clear_picture(&mut self) {
        self.texture = None;
        self.gpu_picture = false;
        if let Some(r) = &self.gpu {
            r.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }

    fn disconnect(&mut self) {
        if let Some(s) = self.session.take() {
            s.stop();
        }
        self.clear_picture();
    }

    /// Links opened from outside (QR code scanned with the camera app).
    fn check_pending_uri(&mut self, ctx: &egui::Context) {
        if self.last_uri_check.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.last_uri_check = Instant::now();
        let path = self.data_dir.join(PENDING_URI_FILE);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        let _ = std::fs::remove_file(&path);
        let uri = text.trim();
        if uri.is_empty() || uri.len() > 4096 {
            return;
        }
        match ConnectInfo::parse(uri) {
            Ok(info) => {
                self.disconnect();
                self.connect(ctx, info);
            }
            Err(e) => self.error = Some(format!("That link is not a MirrorWire link: {e:#}")),
        }
    }

    fn home_ui(&mut self, ui: &mut egui::Ui) {
        let size = egui::vec2(48.0, 48.0);
        let rect =
            egui::Rect::from_min_size(ui.max_rect().right_top() - egui::vec2(size.x, 0.0), size);
        if ui.put(rect, egui::Button::new("")).clicked() {
            self.page = Page::Settings;
        }
        let color = ui.visuals().text_color();
        chrome::paint_icon(ui.painter(), rect.shrink(12.0), chrome::Icon::Gear, color);
        ui.heading("MirrorWire viewer");
        ui.add_space(8.0);
        if let Some(err) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, err);
            ui.add_space(6.0);
        }

        ui.label("Pairing code (shown on the presenter):");
        ui.horizontal(|ui| {
            let shown: String = (0..6)
                .map(|i| self.code.chars().nth(i).unwrap_or('_'))
                .collect();
            ui.label(egui::RichText::new(shown).monospace().size(28.0));
        });
        keypad(ui, &mut self.code);
        ui.weak("Only needed the first time; the presenter then remembers this device.");
        ui.separator();

        ui.label("Presenters on this network:");
        let found: Vec<_> = self
            .browser
            .as_mut()
            .map(|b| b.poll().to_vec())
            .unwrap_or_default();
        if let Some(e) = &self.browse_error {
            ui.colored_label(egui::Color32::from_rgb(230, 160, 40), e);
        } else if found.is_empty() {
            ui.weak("Searching… (phone and presenter must be on the same Wi-Fi)");
        }
        let mut pick = None;
        for p in &found {
            let label = format!(
                "{}  ·  {}{}",
                p.name,
                p.addr,
                p.resolution
                    .as_deref()
                    .map(|r| format!("  ·  {r}"))
                    .unwrap_or_default()
            );
            let label = match p.version_problem() {
                Some(note) => format!("{label}\n{note}"),
                None => label,
            };
            if ui
                .add(egui::Button::new(label).min_size(egui::vec2(ui.available_width(), 48.0)))
                .clicked()
            {
                pick = Some(ConnectInfo {
                    addr: p.addr,
                    addrs: p.addrs.clone(),
                    fingerprint: p.fingerprint.clone(),
                    pairing_code: None,
                    name: Some(p.name.clone()),
                });
            }
        }
        if let Some(target) = pick {
            let ctx = ui.ctx().clone();
            self.connect(&ctx, target);
        }
        ui.separator();

        ui.label("Or a mirrorwire:// link:");
        ui.add(
            egui::TextEdit::singleline(&mut self.uri_input)
                .desired_width(f32::INFINITY)
                .hint_text("mirrorwire://…"),
        );
        if ui
            .add(egui::Button::new("Connect to link").min_size(egui::vec2(200.0, 44.0)))
            .clicked()
        {
            match ConnectInfo::parse(self.uri_input.trim()) {
                Ok(info) => {
                    let ctx = ui.ctx().clone();
                    self.connect(&ctx, info);
                }
                Err(e) => self.error = Some(format!("Not a MirrorWire link: {e:#}")),
            }
        }
        ui.weak("Tip: scan the presenter's QR code with the camera app; the link opens MirrorWire directly.");
        ui.separator();
        if let Some(id) = &self.identity {
            ui.weak(format!(
                "This device: {}",
                short_fingerprint(&id.fingerprint())
            ));
        }
        ui.weak(format!(
            "MirrorWire {}  ·  logs: adb logcat -s mirrorwire",
            env!("CARGO_PKG_VERSION")
        ));
        if self.debug {
            ui.add_space(8.0);
            if ui
                .add(egui::Button::new("Hardware tests").min_size(egui::vec2(200.0, 44.0)))
                .clicked()
            {
                self.page = Page::Tests;
            }
        }
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        if ui
            .add(egui::Button::new("Back").min_size(egui::vec2(120.0, 44.0)))
            .clicked()
        {
            self.page = Page::Home;
        }
        ui.heading("Settings");
        ui.add_space(8.0);
        ui.checkbox(
            &mut self.force_software,
            "Software decoder (FilmCraft) instead of the hardware one",
        );
        ui.separator();
        if ui
            .checkbox(&mut self.debug, "Debug: show the hardware test checklist")
            .changed()
        {
            if let Err(e) = mirrorwire_net::settings::save_debug(&self.data_dir, self.debug) {
                self.error = Some(format!("Could not save the debug choice: {e:#}"));
            }
        }
        if let Some(err) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, err);
        }
    }

    fn tests_ui(&mut self, ui: &mut egui::Ui) {
        if ui
            .add(egui::Button::new("Back").min_size(egui::vec2(120.0, 44.0)))
            .clicked()
        {
            self.page = Page::Home;
            return;
        }
        let dir = self.data_dir.clone();
        self.checklist
            .get_or_insert_with(|| mirrorwire_checklist::Checklist::open(&dir))
            .ui(ui);
    }

    fn connecting_ui(&mut self, ui: &mut egui::Ui, status: &session::Status) {
        ui.heading(format!("Connecting to {}…", self.target_name));
        let progress = status.trace.snapshot();
        for step in &progress.steps {
            use mirrorwire_net::diag::StepState;
            ui.horizontal(|ui| {
                match step.state {
                    StepState::Pending => drop(ui.label("·")),
                    StepState::Active => drop(ui.label("…")),
                    StepState::Ok => {
                        chrome::step_mark(ui, true, egui::Color32::from_rgb(0, 180, 80))
                    }
                    StepState::Failed => chrome::step_mark(ui, false, egui::Color32::LIGHT_RED),
                }
                ui.label(format!("{}  {}", step.id.label(), step.detail));
            });
        }
        if let Some(err) = &status.error {
            ui.colored_label(egui::Color32::LIGHT_RED, err);
        }
        if let Some(advice) = &progress.advice {
            ui.weak(advice);
        }
        if ui
            .add(egui::Button::new("Back").min_size(egui::vec2(160.0, 44.0)))
            .clicked()
        {
            if let Some(err) = status.error.clone() {
                self.error = Some(err);
            }
            self.disconnect();
        }
    }

    fn video_ui(&mut self, ui: &mut egui::Ui, status: &session::Status) {
        // Tell the presenter what we chose (again for every new session, after a reconnect).
        self.sync_choices(status);
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let mut picture_rect: Option<egui::Rect> = None;
        if self.view_mode == ViewMode::Pen {
            picture_rect = pen_surface(ui, rect, status);
        } else if self.view_mode == ViewMode::Remote {
            // Buttons come after the full-area interaction below, so they get the taps.
        } else if self.texture.is_some() || self.gpu_picture {
            let (w, h) = (
                self.picture_size.0.max(1) as f32,
                self.picture_size.1.max(1) as f32,
            );
            let scale = (rect.width() / w).min(rect.height() / h);
            let size = egui::vec2(w * scale, h * scale);
            let img_rect = egui::Rect::from_center_size(rect.center(), size);
            picture_rect = Some(img_rect);
            match (&self.texture, &self.gpu) {
                (Some(tex), _) => {
                    ui.painter().image(
                        tex.id(),
                        img_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                (None, Some(r)) => {
                    let r = r.clone();
                    let callback = eframe::egui_glow::CallbackFn::new(move |_info, painter| {
                        r.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .paint(painter.gl());
                    });
                    ui.painter().add(egui::PaintCallback {
                        rect: img_rect,
                        callback: Arc::new(callback),
                    });
                }
                (None, None) => {}
            }
            if status.cursor_mode == Some(mirrorwire_proto::control::CursorMode::Separate) {
                let current = status
                    .cursor
                    .as_ref()
                    .and_then(|c| c.lock().unwrap_or_else(|e| e.into_inner()).current());
                if let Some((p, img)) = current {
                    self.draw_cursor(ui, &p, &img, img_rect);
                }
            }
        } else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Waiting for the first picture…",
                egui::FontId::proportional(18.0),
                egui::Color32::GRAY,
            );
        }
        if let Some(text) = &status.reconnecting {
            // The last frame stays as a backdrop, dimmed, with what is going on (same wording
            // as the desktop viewer; the attempt line comes from the shared retry loop).
            ui.painter()
                .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(170));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(20.0),
                egui::Color32::WHITE,
            );
        }
        let menu_id = egui::Id::unique("mirrorwire_overlay_menu");
        // Read before the popup runs this frame: the tap that dismisses the menu must not also
        // hide the overlay or press the pen on the presenter.
        let menu_was_open = egui::Popup::is_id_open(ui.ctx(), menu_id);
        let response = ui.interact(
            rect,
            ui.scope_id().with("video"),
            egui::Sense::click_and_drag(),
        );
        if response.clicked() && !self.pen_mode && !menu_was_open {
            self.overlay.hidden = !self.overlay.hidden;
        }
        // While the menu is open the finger works (it is the menu's); otherwise only in the
        // corner column. A finger that is down when this comes on is released on the presenter.
        let finger_pending = self.apply_pen_filter(
            ui.ctx(),
            self.pen_mode && self.pen_only && !menu_was_open,
            Some(chrome::corner_zone(rect, CORNER_TOP)),
        );
        if finger_pending {
            if let Some(tx) = &status.control {
                if self.sampler.cancel() {
                    let _ = tx.send(mirrorwire_proto::control::Control::Pointer {
                        phase: mirrorwire_proto::control::PointerPhase::Up,
                        button: mirrorwire_proto::input::PointerButton::Left,
                        x: 0,
                        y: 0,
                        pressure: None,
                    });
                }
            }
        }
        // Remote mode (Pen on): finger gestures and keys (protocol 16). A finger gesture owns the
        // pointer while it lasts; the stylus and a mouse keep the immediate pointer below.
        let row_rect = if self.pen_mode && self.view_mode != ViewMode::Remote {
            self.remote.row_ui(ui, rect, status)
        } else {
            egui::Rect::NOTHING
        };
        let mut fingers_own = false;
        if self.pen_mode && !menu_was_open && !finger_pending {
            let blocked = [row_rect, chrome::corner_zone(rect, CORNER_TOP)];
            fingers_own = self
                .remote
                .fingers(ui.ctx(), picture_rect, status, &blocked);
            self.remote.keys(ui.ctx(), status);
        } else if !self.pen_mode {
            self.remote.reset(status);
        }
        if !finger_pending && !fingers_own && (!menu_was_open || self.sampler.is_down()) {
            self.send_pen(ui.ctx(), &response, picture_rect, status);
        }
        self.draw_pen_mark(ui.ctx(), ui, &response, picture_rect);
        if self.view_mode == ViewMode::Remote {
            remote_only_buttons(ui, rect, status);
        }
        let hud_pos = rect.left_top() + egui::vec2(8.0, CORNER_TOP);
        let mut warning_pos = hud_pos;
        if self.overlay.stats_visible() {
            let stream = status.stream.as_ref();
            let text = format!(
                "{}x{}  {:.1} fps  {:.2} Mbit/s  presenter encodes with {}\n{}\ndecode {:.1} ms  to RGBA {:.1} ms  lost {}\npicture age {:.0} ms  reader behind {:.0} ms  out of order {}\n{}\n{}\ncursor {}\n{}\ntap: hide / show  ·  menu: top right",
                stream.map(|s| s.width).unwrap_or(0),
                stream.map(|s| s.height).unwrap_or(0),
                status.fps,
                status.mbps,
                stream.map(|s| s.encoder.as_str()).unwrap_or("?"),
                match &self.gpu_off {
                    Some(why) => format!("{} (GPU output off: {why})", status.decoder),
                    None => status.decoder.clone(),
                },
                status.decode_ms,
                status.convert_ms,
                status.lost,
                status.picture_age_ms,
                status.reader_behind_ms,
                status.out_of_order,
                status.pipeline.line(),
                status.bottleneck,
                status.cursor_mode.map_or("?", |m| m.as_str()),
                status.link.line(),
            );
            let galley = ui.painter().layout(
                text,
                egui::FontId::monospace(12.0),
                egui::Color32::from_rgb(0, 255, 120),
                (rect.width() - chrome::COLUMN_WIDTH - 16.0).max(80.0),
            );
            warning_pos = hud_pos + egui::vec2(0.0, galley.size().y + 8.0);
            ui.painter()
                .galley(hud_pos, galley, egui::Color32::from_rgb(0, 255, 120));
        }
        // Failures stay visible with the stats off or the overlay hidden (AGENTS.md §1.8).
        let gpu_error = self
            .gpu
            .as_ref()
            .and_then(|r| r.lock().unwrap_or_else(|e| e.into_inner()).error.clone());
        if let Some(warning) = gpu_error
            .or_else(|| status.pipeline.stall())
            .or_else(|| stale_picture_warning(status))
        {
            let warn = ui.painter().layout(
                warning,
                egui::FontId::proportional(15.0),
                egui::Color32::from_rgb(255, 90, 90),
                (rect.width() - chrome::COLUMN_WIDTH - 16.0).max(80.0),
            );
            ui.painter().rect_filled(
                egui::Rect::from_min_size(warning_pos, warn.size()).expand(4.0),
                4.0,
                egui::Color32::from_black_alpha(200),
            );
            ui.painter()
                .galley(warning_pos, warn, egui::Color32::from_rgb(255, 90, 90));
        }
        if self.view_mode != ViewMode::Remote && self.overlay.powerpoint_visible() {
            // Presenter remote: one tap = one key on the presenter (protocol 15 key messages).
            let keys = SLIDE_KEYS;
            let (bw, bh, gap) = (150.0, 64.0, 8.0);
            let row_w = bw * keys.len() as f32 + gap * (keys.len() as f32 - 1.0);
            let row_x = (rect.center().x - row_w / 2.0).max(rect.left() + 4.0);
            for (i, (label, key)) in keys.into_iter().enumerate() {
                let lift = if row_rect.width() > 0.0 {
                    row_rect.height()
                } else {
                    0.0
                };
                let r = egui::Rect::from_min_size(
                    egui::pos2(
                        row_x + i as f32 * (bw + gap),
                        rect.bottom() - bh - 24.0 - lift,
                    ),
                    egui::vec2(bw, bh),
                );
                let label = egui::RichText::new(label).size(22.0);
                if ui.put(r, egui::Button::new(label)).clicked() {
                    tap_key(status, key);
                }
            }
        }
        // Corner icons: always shown, also when the rest of the overlay is hidden.
        let corner = chrome::corner(ui, rect, CORNER_TOP, self.pen_mode);
        let mut toggle_pen = corner.pen_clicked;
        let mut chosen_mode = None;
        let mut pen_mode = self.pen_mode;
        let (mut wacom, mut remote_only) = (
            self.view_mode == ViewMode::Pen,
            self.view_mode == ViewMode::Remote,
        );
        let mut overlay = self.overlay;
        let mut stats_changed = false;
        let mut powerpoint_changed = false;
        let mut pen_only = self.pen_only;
        let mut pen_only_changed = false;
        let mut min_bitrate = self.min_bitrate_kbps;
        let mut save_min_bitrate = false;
        let min_bitrate_max =
            chrome::min_bitrate_max_mbps(status.stream.as_ref().map(|s| s.bitrate_kbps));
        egui::Popup::menu(&corner.menu)
            .id(menu_id)
            .align(egui::RectAlign::LEFT_START)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(260.0);
                ui.style_mut().spacing.interact_size.y = 44.0;
                ui.style_mut().spacing.icon_width = 24.0;
                let text = |t: &str| egui::RichText::new(t).size(20.0);
                toggle_pen |= ui.checkbox(&mut pen_mode, text("Pen")).changed();
                pen_only_changed = ui
                    .checkbox(&mut pen_only, text("Pen only (ignore fingers)"))
                    .changed();
                if self.pen_mode {
                    ui.checkbox(&mut self.remote.row_open, text("Key row and keyboard"));
                }
                powerpoint_changed = ui
                    .checkbox(&mut overlay.powerpoint, text("PowerPoint mode"))
                    .changed();
                stats_changed = ui
                    .checkbox(&mut overlay.show_stats, text("Show statistics"))
                    .changed();
                if let Some(note) = &self.overlay_note {
                    ui.colored_label(egui::Color32::LIGHT_RED, note);
                }
                ui.separator();
                // The presenter sends and encodes no video in these two (protocol 12).
                if ui
                    .checkbox(&mut wacom, text("Wacom pen (no video)"))
                    .changed()
                {
                    chosen_mode = Some(if wacom {
                        ViewMode::Pen
                    } else {
                        ViewMode::Video
                    });
                }
                if ui
                    .checkbox(&mut remote_only, text("PowerPoint remote only (no video)"))
                    .changed()
                {
                    chosen_mode = Some(if remote_only {
                        ViewMode::Remote
                    } else {
                        ViewMode::Video
                    });
                }
                ui.separator();
                // A wide, tall slider for a finger.
                ui.style_mut().spacing.slider_width = 220.0;
                ui.style_mut().spacing.slider_rail_height = 10.0;
                save_min_bitrate =
                    chrome::min_bitrate_slider(ui, &mut min_bitrate, min_bitrate_max, 20.0).commit;
                if let Some(note) = &self.min_bitrate_note {
                    ui.colored_label(egui::Color32::LIGHT_RED, note);
                }
            });
        if let Some(mode) = chosen_mode {
            self.set_view_mode(mode, status);
        } else if toggle_pen {
            // "Wacom pen (no video)" has the pen on by definition: its toggle leaves the mode.
            if self.view_mode == ViewMode::Pen {
                self.set_view_mode(ViewMode::Video, status);
            } else {
                self.set_pen(!self.pen_mode, status);
            }
        }
        self.overlay = overlay;
        // Sent at the top of the next frame; saved once the slider is let go.
        self.min_bitrate_kbps = min_bitrate;
        if save_min_bitrate {
            self.min_bitrate_note =
                mirrorwire_net::settings::save_min_bitrate(&self.data_dir, min_bitrate)
                    .err()
                    .map(|e| {
                        tracing::warn!("saving Minimum bitrate: {e:#}");
                        format!("Could not save this choice: {e:#}")
                    });
        }
        if pen_only_changed {
            self.pen_only = pen_only;
            self.overlay_note = mirrorwire_net::settings::save_viewer_choice(
                &self.data_dir,
                mirrorwire_net::settings::ViewerChoice::PenOnly,
                pen_only,
            )
            .err()
            .map(|e| {
                tracing::warn!("saving Pen only: {e:#}");
                format!("Could not save this choice: {e:#}")
            });
        }
        if powerpoint_changed {
            self.overlay_note = mirrorwire_net::settings::save_viewer_choice(
                &self.data_dir,
                mirrorwire_net::settings::ViewerChoice::PowerPoint,
                overlay.powerpoint,
            )
            .err()
            .map(|e| {
                tracing::warn!("saving PowerPoint mode: {e:#}");
                format!("Could not save this choice: {e:#}")
            });
        }
        if stats_changed {
            self.overlay_note =
                mirrorwire_net::settings::save_show_stats(&self.data_dir, overlay.show_stats)
                    .err()
                    .map(|e| {
                        tracing::warn!("saving Show statistics: {e:#}");
                        format!("Could not save this choice: {e:#}")
                    });
        }
        if corner.disconnect_clicked {
            self.disconnect();
        }
    }
}

/// Hook the rule into winit: every pointer of every touch event passes it first (its tool
/// type is only known there). The returned filter starts off (everything passes).
fn install_pen_filter() -> Arc<Mutex<mirrorwire_proto::pen_only::PenOnlyFilter>> {
    use mirrorwire_proto::pen_only::{Edge, PenOnlyFilter};
    use winit::event::TouchPhase;
    use winit::platform::android::{PointerRelease, PointerSample, PointerVerdict};
    let filter = Arc::new(Mutex::new(PenOnlyFilter::default()));
    let hook = filter.clone();
    winit::platform::android::set_pointer_filter(Some(Box::new(move |s: PointerSample| {
        let mut f = hook.lock().unwrap_or_else(|e| e.into_inner());
        let edge = match s.phase {
            None => {
                return PointerVerdict {
                    pass: f.hover(s.stylus),
                    release: Vec::new(),
                }
            }
            Some(TouchPhase::Started) => {
                crate::remote_ui::LAST_TOUCH_IS_STYLUS
                    .store(s.stylus, std::sync::atomic::Ordering::Relaxed);
                Edge::Start
            }
            Some(TouchPhase::Moved) => Edge::Move,
            Some(TouchPhase::Ended) => Edge::End,
            Some(TouchPhase::Cancelled) => Edge::Cancel,
        };
        let v = f.touch(s.id, s.stylus, edge, s.x, s.y);
        PointerVerdict {
            pass: v.pass,
            release: v
                .release
                .into_iter()
                .map(|r| PointerRelease {
                    id: r.id,
                    x: r.x,
                    y: r.y,
                })
                .collect(),
        }
    })));
    filter
}

impl ViewerApp {
    /// Tell the winit hook whether finger touch is to be ignored now, and where a finger still
    /// works (`zone`, in points). Returns true while a finger that was down before the rule
    /// came on has not been released yet (it ends with its next event): no pointer input is
    /// sent meanwhile, and the caller releases the presenter's button.
    fn apply_pen_filter(
        &mut self,
        ctx: &egui::Context,
        wanted: bool,
        zone: Option<egui::Rect>,
    ) -> bool {
        let ppp = ctx.pixels_per_point();
        let mut f = self.pen_filter.lock().unwrap_or_else(|e| e.into_inner());
        f.set_free_zone(zone.map(|z| {
            (
                z.left() * ppp,
                z.top() * ppp,
                z.right() * ppp,
                z.bottom() * ppp,
            )
        }));
        f.set_enabled(wanted)
    }

    /// Pen on or off; the presenter is told at once (protocol 12) so it asks its desktop for
    /// pointer permission now, not on the first stroke.
    fn set_pen(&mut self, on: bool, status: &session::Status) {
        if on == self.pen_mode {
            return;
        }
        self.pen_mode = on;
        // At once (before any stroke of this frame), not on the next frame.
        self.sync_choices(status);
    }

    /// Send the session choices the current presenter session does not know yet (after a
    /// reconnect that includes Pen: the new presenter asks its desktop for pointer permission
    /// again).
    fn sync_choices(&mut self, status: &session::Status) {
        let want = mirrorwire_net::choices::Choices {
            video_paused: self.view_mode != ViewMode::Video,
            min_bitrate_kbps: self.min_bitrate_kbps,
            pen_mode: self.pen_mode,
        };
        self.choice_sync.sync(status.control.as_ref(), want);
    }

    /// Switch the video area's mode. The pen is on exactly in "Wacom pen" mode (switching into
    /// it asks the presenter's desktop for pointer permission, protocol 12).
    fn set_view_mode(&mut self, mode: ViewMode, status: &session::Status) {
        if mode == self.view_mode {
            return;
        }
        let pen = mode == ViewMode::Pen;
        let pen_changed = pen != self.pen_mode && (pen || self.view_mode == ViewMode::Pen);
        self.view_mode = mode;
        if pen_changed {
            self.set_pen(pen, status);
        }
    }

    /// Finger/pen as the presenter's pointer (pen mode only): down/up on the reliable control
    /// stream, moves coalesced to about 60 per second.
    fn send_pen(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        picture: Option<egui::Rect>,
        status: &session::Status,
    ) {
        use mirrorwire_proto::control::{
            pointer_in_rect, pressure_from_force, Control, PointerPhase,
        };
        let Some(tx) = &status.control else { return };
        let Some(pic) = picture else { return };
        if !self.pen_mode {
            if self.sampler.cancel() {
                // Leaving pen mode mid-press: release so the presenter button is not stuck.
                let _ = tx.send(Control::Pointer {
                    phase: PointerPhase::Up,
                    button: mirrorwire_proto::input::PointerButton::Left,
                    x: 0,
                    y: 0,
                    pressure: None,
                });
            }
            return;
        }
        // Latest pen/touch force this frame (protocol 11); a mouse has none. Read every frame
        // (also when a move is coalesced away) and kept, because touch events do not arrive
        // with every repaint.
        let force = ctx.input(|i| {
            i.raw.events.iter().rev().find_map(|e| match e {
                egui::Event::Touch { force, .. } => Some(*force),
                _ => None,
            })
        });
        if let Some(f) = force {
            self.pen_pressure = pressure_from_force(f);
        }
        // No position is fine: after a short tap egui has forgotten it, and the sampler must
        // still send the release.
        let pos = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
        let (pressed, down) =
            ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
        let wire = pos.and_then(|pos| {
            pointer_in_rect(
                pos.x,
                pos.y,
                (pic.left(), pic.top(), pic.width(), pic.height()),
            )
        });
        // Also with the tip up (hover) once the platform reports it as a pointer position:
        // the presenter's cursor follows a pen in proximity.
        let Some((phase, x, y)) = self.sampler.step(
            wire,
            response.contains_pointer(),
            pressed,
            !down,
            Instant::now(),
        ) else {
            // A move held back by the 16 ms gate must still go out when the gate ends, also on
            // a still screen where no video frame repaints (hover moved in steps, t355u).
            if let Some(d) = self.sampler.retry_after(Instant::now()) {
                ctx.request_repaint_after(d);
            }
            return;
        };
        let pressure = self.pen_pressure;
        if phase == PointerPhase::Up {
            self.pen_pressure = None;
        }
        let _ = tx.send(Control::Pointer {
            phase,
            button: mirrorwire_proto::input::PointerButton::Left,
            x,
            y,
            // Tip up (hover): no contact, so pressure 0, not the last stroke's reading.
            pressure: if phase == PointerPhase::Move && !self.sampler.is_down() {
                Some(0)
            } else {
                pressure
            },
        });
    }

    /// The viewer's own pen dot at the input position of this frame (pen mode only): drawn at
    /// once, with no round trip through the presenter (inject, capture, encode, network, decode).
    /// The presenter's cursor, which arrives later, is drawn dimmed in pen mode.
    fn draw_pen_mark(
        &self,
        ctx: &egui::Context,
        ui: &egui::Ui,
        response: &egui::Response,
        picture: Option<egui::Rect>,
    ) {
        let Some(pic) = picture else { return };
        let pos = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
        let Some((x, y)) = mirrorwire_proto::control::local_pen_mark(
            self.pen_mode,
            pos.map(|p| (p.x, p.y)),
            response.contains_pointer(),
            self.sampler.is_down(),
            (pic.left(), pic.top(), pic.width(), pic.height()),
        ) else {
            return;
        };
        let c = egui::pos2(x, y);
        let painter = ui.painter().with_clip_rect(pic);
        painter.circle_filled(
            c,
            7.0,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 140),
        );
        painter.circle_stroke(
            c,
            7.0,
            egui::Stroke::new(2.0, egui::Color32::from_rgb(20, 20, 20)),
        );
    }

    /// The presenter's cursor as a textured quad over the video (same
    /// mapping as the desktop viewer). Drawn inside this app's own surface,
    /// so no overlay permission is involved.
    fn draw_cursor(
        &mut self,
        ui: &egui::Ui,
        p: &mirrorwire_proto::cursor::PointerUpdate,
        img: &mirrorwire_proto::cursor::CursorImage,
        video: egui::Rect,
    ) {
        let rect = mirrorwire_proto::cursor::RectF {
            x: video.min.x,
            y: video.min.y,
            w: video.width(),
            h: video.height(),
        };
        let Some(r) = mirrorwire_proto::cursor::cursor_rect(p, img, rect) else {
            return;
        };
        if self.cursor_tex.as_ref().is_none_or(|(id, _)| *id != img.id) {
            let image = egui::ColorImage::from_rgba_premultiplied(
                [img.width as usize, img.height as usize],
                &img.rgba,
            );
            let tex = ui
                .ctx()
                .load_texture("cursor", image, egui::TextureOptions::LINEAR);
            self.cursor_tex = Some((img.id, tex));
        }
        if let Some((_, tex)) = &self.cursor_tex {
            ui.painter().with_clip_rect(video).image(
                tex.id(),
                egui::Rect::from_min_size(egui::pos2(r.x, r.y), egui::vec2(r.w, r.h)),
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                if self.pen_mode {
                    egui::Color32::from_white_alpha(90)
                } else {
                    egui::Color32::WHITE
                },
            );
        }
    }
}

impl eframe::App for ViewerApp {
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let (Some(r), Some(gl)) = (&self.gpu, gl) {
            r.lock().unwrap_or_else(|e| e.into_inner()).destroy(gl);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.check_pending_uri(&ctx);
        let status = self.session.as_ref().map(|s| s.status());
        if let Some(s) = &self.session {
            if let Ok(mut img) = s.frames.try_recv() {
                let gpu_picture = match (img.gpu.take(), img.yuv.take(), &self.gpu) {
                    (Some(frame), _, Some(r)) => {
                        r.lock().unwrap_or_else(|e| e.into_inner()).push(frame);
                        true
                    }
                    (_, Some(planes), Some(r)) => {
                        r.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push_planes(planes);
                        true
                    }
                    _ => false,
                };
                if gpu_picture {
                    self.picture_size = (img.width, img.height);
                    self.gpu_picture = true;
                    s.counters
                        .presented
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                } else {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [img.width as usize, img.height as usize],
                        &img.rgba,
                    );
                    self.picture_size = (img.width, img.height);
                    match &mut self.texture {
                        Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                        None => {
                            self.texture =
                                Some(ctx.load_texture("video", image, egui::TextureOptions::LINEAR))
                        }
                    }
                    let _ = s.recycle.try_send(img.rgba);
                    s.counters
                        .presented
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
        match status {
            Some(st) if crate::reconnect::shows_video(st.connected, st.reconnecting.is_some()) => {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| self.video_ui(ui, &st));
            }
            Some(st) => {
                self.apply_pen_filter(&ctx, false, None);
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.add_space(32.0); // status bar
                    self.connecting_ui(ui, &st)
                });
            }
            None => {
                self.apply_pen_filter(&ctx, false, None);
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.add_space(32.0); // status bar
                    match self.page {
                        Page::Home => {
                            egui::ScrollArea::vertical().show(ui, |ui| self.home_ui(ui));
                        }
                        Page::Settings => self.settings_ui(ui),
                        Page::Tests => self.tests_ui(ui),
                    }
                });
            }
        }
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

/// Big on-screen digits: soft keyboards are unreliable in a NativeActivity.
fn keypad(ui: &mut egui::Ui, code: &mut String) {
    let size = egui::vec2(72.0, 52.0);
    egui::Grid::new("keypad")
        .spacing(egui::vec2(8.0, 8.0))
        .show(ui, |ui| {
            for row in [
                ["1", "2", "3"],
                ["4", "5", "6"],
                ["7", "8", "9"],
                // "Del", not ⌫: egui's built-in fonts have no ⌫ (it showed as a box).
                ["Del", "0", "C"],
            ] {
                for key in row {
                    if ui
                        .add(egui::Button::new(egui::RichText::new(key).size(22.0)).min_size(size))
                        .clicked()
                    {
                        match key {
                            "Del" => {
                                code.pop();
                            }
                            "C" => code.clear(),
                            d if code.len() < 6 => code.push_str(d),
                            _ => {}
                        }
                    }
                }
                ui.end_row();
            }
        });
}

/// Counters can move while the screen shows an old picture (MTK tablet,
/// 2026-11-15: 20 fps "shown", the mirrored clock minutes behind). The
/// picture's own timestamp tells.
fn stale_picture_warning(status: &session::Status) -> Option<String> {
    (status.first_frame && status.picture_age_ms > 2000.0).then(|| {
        format!(
            "The picture on screen is {:.1} s old: the decoder hands out stale images (reader behind {:.1} s).",
            status.picture_age_ms / 1000.0,
            status.reader_behind_ms / 1000.0
        )
    })
}

/// What the video area shows (☰ menu). The no-video modes ask the presenter to stop encoding
/// (`video_paused`, protocol 12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewMode {
    Video,
    /// "Wacom pen (no video)": an empty surface in the presenter's aspect ratio; pen on.
    Pen,
    /// "PowerPoint remote only (no video)": large remote buttons.
    Remote,
}

/// "Wacom pen (no video)": an empty surface in the presenter's aspect ratio that stands for its
/// whole screen. Returns it as the rectangle pen positions are mapped through.
fn pen_surface(ui: &egui::Ui, area: egui::Rect, status: &session::Status) -> Option<egui::Rect> {
    let stream = status.stream.as_ref()?;
    // Leave room for the ☰ button above and the hint below.
    let inner = area.shrink2(egui::vec2(16.0, 56.0));
    let (l, t, w, h) = mirrorwire_proto::control::fit_rect(
        (inner.left(), inner.top(), inner.width(), inner.height()),
        stream.width,
        stream.height,
    )?;
    let surface = egui::Rect::from_min_size(egui::pos2(l, t), egui::vec2(w, h));
    let painter = ui.painter();
    painter.rect_filled(surface, 6.0, egui::Color32::from_gray(28));
    painter.rect_stroke(
        surface,
        6.0,
        egui::Stroke::new(2.0, egui::Color32::from_gray(90)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        surface.center_bottom() + egui::vec2(0.0, 22.0),
        egui::Align2::CENTER_CENTER,
        format!(
            "Wacom pen: this area is the presenter's screen ({}x{}). No video is sent.",
            stream.width, stream.height
        ),
        egui::FontId::proportional(15.0),
        egui::Color32::from_gray(160),
    );
    Some(surface)
}

/// The presenter-remote buttons: label and the physical key each taps (protocol 15).
const SLIDE_KEYS: [(&str, mirrorwire_proto::input::HidKey); 4] = [
    ("Previous", mirrorwire_proto::input::HidKey::LEFT_ARROW),
    ("Next", mirrorwire_proto::input::HidKey::RIGHT_ARROW),
    ("Click", mirrorwire_proto::input::HidKey::SPACE),
    ("Escape", mirrorwire_proto::input::HidKey::ESCAPE),
];

/// One tap of a key on the presenter: press and release.
fn tap_key(status: &session::Status, key: mirrorwire_proto::input::HidKey) {
    use mirrorwire_proto::control::Control;
    use mirrorwire_proto::input::KeyPhase;
    if let Some(tx) = &status.control {
        for phase in [KeyPhase::Down, KeyPhase::Up] {
            let _ = tx.send(Control::Key {
                phase,
                usage: key.usage(),
            });
        }
    }
}

/// "PowerPoint remote only (no video)": the four remote keys as large buttons.
fn remote_only_buttons(ui: &mut egui::Ui, area: egui::Rect, status: &session::Status) {
    let [(l0, previous), (l1, next), (l2, click), (l3, escape)] = SLIDE_KEYS;
    let c = area.center();
    let (big, small, gap) = (egui::vec2(280.0, 200.0), egui::vec2(280.0, 80.0), 16.0);
    let rows = [
        (
            (l0, previous),
            egui::pos2(c.x - big.x - gap / 2.0, c.y - big.y),
            big,
            36.0,
        ),
        (
            (l1, next),
            egui::pos2(c.x + gap / 2.0, c.y - big.y),
            big,
            36.0,
        ),
        (
            (l2, click),
            egui::pos2(c.x - small.x - gap / 2.0, c.y + gap),
            small,
            24.0,
        ),
        (
            (l3, escape),
            egui::pos2(c.x + gap / 2.0, c.y + gap),
            small,
            24.0,
        ),
    ];
    for ((label, key), min, size, text) in rows {
        let r = egui::Rect::from_min_size(min, size);
        if ui
            .put(r, egui::Button::new(egui::RichText::new(label).size(text)))
            .clicked()
        {
            tap_key(status, key);
        }
    }
}
