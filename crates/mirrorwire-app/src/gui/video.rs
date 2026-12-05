//! The video screen of the viewer window (moved out of `gui/mod.rs`).

use super::*;

/// The corner icons start this far below the top edge.
const MARGIN_TOP: f32 = 8.0;

impl MirrorApp {
    pub(super) fn video_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(handle) = &self.watching else { return };
        let mut latest = None;
        while let Ok(f) = handle.frames.try_recv() {
            latest = Some(f);
        }
        if let Some(f) = latest {
            self.display_latency_ms = mirrorwire_net::transport::ms(
                mirrorwire_proto::clock::now_us(),
                f.capture_us_viewer,
            );
            match f.picture {
                Picture::Rgba(rgba) => {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [f.width as usize, f.height as usize],
                        &rgba,
                    );
                    let filter = if self.pixel_exact {
                        egui::TextureOptions::NEAREST
                    } else {
                        egui::TextureOptions::LINEAR
                    };
                    match &mut self.texture {
                        Some(tex) => tex.set(image, filter),
                        None => self.texture = Some(ctx.load_texture("video", image, filter)),
                    }
                    self.yuv = None;
                }
                Picture::Yuv(img) => {
                    self.yuv = Some(Arc::new(img));
                    self.texture = None;
                }
            }
        }
        let status = handle.status.lock_ok().clone();
        // Tell the presenter what we chose (again for every new session, after a reconnect).
        self.sync_choices(&status);

        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let ppp = ui.ctx().pixels_per_point();
        let mut scale_info = String::new();
        let mut picture_rect: Option<egui::Rect> = None;
        let (tex_w, tex_h) = if let Some(tex) = &self.texture {
            (tex.size()[0] as f32, tex.size()[1] as f32)
        } else if let Some(yuv) = &self.yuv {
            (yuv.width as f32, yuv.height as f32)
        } else {
            (0.0, 0.0)
        };
        if self.view_mode == ViewMode::Pen {
            picture_rect = pen_surface(ui, rect, &status);
        }
        if self.view_mode == ViewMode::Video && tex_w > 0.0 && tex_h > 0.0 {
            let native_pts = egui::vec2(tex_w / ppp, tex_h / ppp);
            let draw_size = if self.pixel_exact {
                native_pts
            } else {
                let fit = (rect.width() / native_pts.x).min(rect.height() / native_pts.y);
                native_pts * fit
            };
            let draw = egui::Rect::from_center_size(rect.center(), draw_size);
            picture_rect = Some(draw);
            if let Some(yuv) = &self.yuv {
                ui.painter().add(
                    YuvPaint::new(yuv.clone(), self.yuv_gpu.clone(), self.pixel_exact)
                        .callback(draw),
                );
            } else if let Some(tex) = &self.texture {
                ui.painter().image(
                    tex.id(),
                    draw,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
            if status.cursor_mode == Some(CursorMode::Separate) {
                if let Some(cursor) = &status.cursor {
                    let current = cursor.lock_ok().current();
                    if let Some((p, img)) = current {
                        self.draw_cursor(ui, &p, &img, draw);
                    }
                }
            }
            let drawn_px = draw_size * ppp;
            let sx = drawn_px.x / tex_w;
            let sy = drawn_px.y / tex_h;
            let convert = if self.yuv.is_some() {
                "GL YUV shader"
            } else {
                "CPU RGBA"
            };
            scale_info = format!(
                "texture {tex_w:.0}x{tex_h:.0}  window {:.0}x{:.0} px  ppp {ppp:.2}  scale {sx:.2}x/{sy:.2}x  {}  {convert}",
                rect.width() * ppp,
                rect.height() * ppp,
                if self.pixel_exact { "1:1 nearest" } else { "fit linear" },
            );
        }
        let updates = status
            .cursor
            .as_ref()
            .map(|c| c.lock_ok().updates)
            .unwrap_or(0);
        let elapsed = self.cursor_rate.0.elapsed().as_secs_f64();
        if elapsed >= 1.0 {
            self.cursor_rate = (
                Instant::now(),
                updates,
                updates.saturating_sub(self.cursor_rate.1) as f64 / elapsed,
            );
        }
        let cursor_line = match status.cursor_mode {
            Some(CursorMode::Separate) => {
                format!("cursor separate ({:.0} updates/s)", self.cursor_rate.2)
            }
            Some(CursorMode::Embedded) => "cursor embedded (in video)".to_owned(),
            Some(CursorMode::Hidden) => "cursor hidden".to_owned(),
            None => "cursor ?".to_owned(),
        };
        let menu_id = egui::Id::unique("mirrorwire_overlay_menu");
        // Read before the popup runs this frame: Esc then only closes the menu, and the click
        // that dismisses it does not also reach the presenter as a pen press.
        let menu_was_open = egui::Popup::is_id_open(&ctx, menu_id);
        if self.overlay.stats_visible() {
            let stream = status.stream.as_ref();
            let text = format!(
                "{}x{}  source {:.1} fps  {:.2} Mbit/s  {} ({})  {}\n{}  decode {:.2} ms  {}  capture->texture {:.1} ms\nwindow: {}\n{}\n{}\n{}\n{}\nmenu (top right)  S: stats  R: PowerPoint mode  1: 1:1 pixels  F / double-click: fullscreen  Esc: disconnect",
                status.native_width.max(stream.map(|s| s.width).unwrap_or(0)),
                status.native_height.max(stream.map(|s| s.height).unwrap_or(0)),
                status.source_fps,
                status.bitrate_mbps,
                stream.map(|s| s.codec.as_str()).unwrap_or("h264"),
                stream.map(|s| s.encoder.as_str()).unwrap_or("?"),
                cursor_line,
                status.decoder,
                status.decode_ms,
                self.renderer.label(),
                self.display_latency_ms,
                self.display_server.as_deref().unwrap_or("?"),
                status.last_second,
                status.link.line(),
                status.bottleneck,
                scale_info,
            );
            let galley = ui.painter().layout(
                text,
                egui::FontId::monospace(12.0),
                egui::Color32::from_rgb(0, 255, 120),
                (rect.width() - chrome::COLUMN_WIDTH - 16.0).max(80.0),
            );
            ui.painter().galley(
                rect.left_top() + egui::vec2(8.0, 8.0),
                galley,
                egui::Color32::from_rgb(0, 255, 120),
            );
        }

        if let Some(text) = &status.reconnecting {
            // The last frame stays as a backdrop, dimmed, with what is going on.
            ui.painter()
                .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(170));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(22.0),
                egui::Color32::WHITE,
            );
        }

        if self.view_mode == ViewMode::Remote {
            remote_only_buttons(&ctx, &status);
        } else if self.overlay.powerpoint_visible() {
            egui::Area::new(egui::Id::unique("remote_buttons"))
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -16.0))
                .show(&ctx, |ui| {
                    ui.horizontal(|ui| {
                        for (label, key) in SLIDE_KEYS {
                            let button = egui::Button::new(egui::RichText::new(label).size(22.0))
                                .min_size(egui::vec2(110.0, 52.0));
                            if ui.add(button).clicked() {
                                tap_key(&status, key);
                            }
                        }
                    });
                });
        }
        let response = ui.interact(
            rect,
            ui.scope_id().with("video"),
            egui::Sense::click_and_drag(),
        );
        if !menu_was_open || self.sampler.is_down() {
            self.send_pen(&ctx, &response, picture_rect, &status);
        }
        self.send_remote_input(&ctx, &response, picture_rect, &status, menu_was_open);
        self.draw_pen_mark(&ctx, ui, &response, picture_rect);
        // Never call Response methods inside `ctx.input(..)`: on a click,
        // `double_clicked()` takes the context lock again, and a nested read
        // lock deadlocks as soon as the decode thread is waiting to write
        // (`request_repaint`). That froze the iMac viewer on a click.
        let double_clicked = response.double_clicked() && !self.pen_mode && !menu_was_open;
        let (mut toggle_fs, mut toggle_stats, mut toggle_1to1, esc, mut toggle_remote) =
            ctx.input(|i| {
                // While Pen is on, the keyboard belongs to the presenter (protocol 15): the
                // viewer's one-key shortcuts (F, S, 1, R, Esc) are off, the menu and the corner
                // icons still work.
                let local = !self.pen_mode;
                (
                    local && i.key_pressed(egui::Key::F) || double_clicked,
                    local && i.key_pressed(egui::Key::S),
                    local && i.key_pressed(egui::Key::Num1),
                    local && i.key_pressed(egui::Key::Escape),
                    local && i.key_pressed(egui::Key::R),
                )
            });
        let mut leave = esc && !menu_was_open;

        // Corner icons: drawn last so they sit above the video's click area, and shown even
        // when the rest of the overlay is hidden.
        let corner = chrome::corner(ui, rect, MARGIN_TOP, self.pen_mode);
        let mut toggle_pen = corner.pen_clicked;
        let mut chosen_mode = None;
        leave |= corner.disconnect_clicked;
        let mut pen_mode = self.pen_mode;
        let (mut wacom, mut remote_only) = (
            self.view_mode == ViewMode::Pen,
            self.view_mode == ViewMode::Remote,
        );
        let (mut show_stats, mut powerpoint) = (self.overlay.show_stats, self.overlay.powerpoint);
        let (mut pixel_exact, mut fullscreen) = (self.pixel_exact, self.fullscreen);
        let mut min_bitrate = self.min_bitrate_kbps;
        let mut save_min_bitrate = false;
        let min_bitrate_max =
            chrome::min_bitrate_max_mbps(status.stream.as_ref().map(|s| s.bitrate_kbps));
        egui::Popup::menu(&corner.menu)
            .id(menu_id)
            .align(egui::RectAlign::LEFT_START)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(240.0);
                ui.style_mut().spacing.interact_size.y = 32.0;
                toggle_pen |= ui.checkbox(&mut pen_mode, "Pen").changed();
                toggle_remote |= ui
                    .checkbox(&mut powerpoint, "PowerPoint mode (R)")
                    .changed();
                toggle_stats |= ui
                    .checkbox(&mut show_stats, "Show statistics (S)")
                    .changed();
                if let Some(note) = &self.overlay_note {
                    ui.colored_label(egui::Color32::LIGHT_RED, note);
                }
                ui.separator();
                // The presenter sends and encodes no video in these two (protocol 12).
                if ui.checkbox(&mut wacom, "Wacom pen (no video)").changed() {
                    chosen_mode = Some(if wacom {
                        ViewMode::Pen
                    } else {
                        ViewMode::Video
                    });
                }
                if ui
                    .checkbox(&mut remote_only, "PowerPoint remote only (no video)")
                    .changed()
                {
                    chosen_mode = Some(if remote_only {
                        ViewMode::Remote
                    } else {
                        ViewMode::Video
                    });
                }
                ui.separator();
                toggle_1to1 |= ui
                    .checkbox(&mut pixel_exact, "1:1 pixel-exact display (1)")
                    .changed();
                toggle_fs |= ui
                    .checkbox(&mut fullscreen, "Fullscreen (F / double-click)")
                    .changed();
                ui.separator();
                let text_size = egui::TextStyle::Body.resolve(ui.style()).size;
                save_min_bitrate =
                    chrome::min_bitrate_slider(ui, &mut min_bitrate, min_bitrate_max, text_size)
                        .commit;
                if let Some(note) = &self.min_bitrate_note {
                    ui.colored_label(egui::Color32::LIGHT_RED, note);
                }
            });
        // Sent by the block at the top of the next frame; saved once the slider is let go.
        self.min_bitrate_kbps = min_bitrate;
        if save_min_bitrate {
            self.min_bitrate_note =
                mirrorwire_net::settings::save_min_bitrate(&self.config_dir, min_bitrate)
                    .err()
                    .map(|e| {
                        tracing::warn!("saving Minimum bitrate: {e:#}");
                        format!("Could not save this choice: {e:#}")
                    });
        }
        if let Some(mode) = chosen_mode {
            self.set_view_mode(mode, &status);
        } else if toggle_pen {
            // "Wacom pen (no video)" has the pen on by definition: its toggle leaves the mode.
            if self.view_mode == ViewMode::Pen {
                self.set_view_mode(ViewMode::Video, &status);
            } else {
                self.set_pen(!self.pen_mode, &status);
            }
        }
        use mirrorwire_net::settings::ViewerChoice;
        if toggle_remote {
            self.overlay.powerpoint = !self.overlay.powerpoint;
            self.save_choice(ViewerChoice::PowerPoint, self.overlay.powerpoint);
        }
        if toggle_stats {
            self.overlay.show_stats = !self.overlay.show_stats;
            self.overlay_note = mirrorwire_net::settings::save_show_stats(
                &self.config_dir,
                self.overlay.show_stats,
            )
            .err()
            .map(|e| {
                tracing::warn!("saving Show statistics: {e:#}");
                format!("Could not save this choice: {e:#}")
            });
        }
        if toggle_1to1 {
            self.pixel_exact = !self.pixel_exact;
            self.save_choice(ViewerChoice::PixelExact, self.pixel_exact);
        }
        if toggle_fs {
            self.fullscreen = !self.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            self.save_choice(ViewerChoice::Fullscreen, self.fullscreen);
        }
        let failed = status.error.clone();
        if leave || failed.is_some() && self.has_picture() && !status.connected {
            self.error = failed;
            self.disconnect(&ctx);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }

    /// Pen on or off; the presenter is told at once (protocol 12) so it asks its desktop for
    /// pointer permission now, not on the first stroke.
    fn set_pen(&mut self, on: bool, status: &crate::viewer::ViewerStatus) {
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
    fn sync_choices(&mut self, status: &crate::viewer::ViewerStatus) {
        let want = mirrorwire_net::choices::Choices {
            video_paused: self.view_mode != ViewMode::Video,
            min_bitrate_kbps: self.min_bitrate_kbps,
            pen_mode: self.pen_mode,
        };
        self.choice_sync.sync(status.control.as_ref(), want);
    }

    /// Switch the video area's mode. The pen is on exactly in "Wacom pen" mode (switching
    /// into it asks the presenter's desktop for pointer permission, protocol 12).
    fn set_view_mode(&mut self, mode: ViewMode, status: &crate::viewer::ViewerStatus) {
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

    /// Keys, wheel and the right and middle button as the presenter's input (Pen on only,
    /// protocol 15). Keys go while the window has focus and no menu is open; everything is
    /// released again when Pen goes off or the focus is lost.
    fn send_remote_input(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        picture: Option<egui::Rect>,
        status: &crate::viewer::ViewerStatus,
        menu_open: bool,
    ) {
        use mirrorwire_proto::control::pointer_in_rect;
        let Some(tx) = &status.control else { return };
        let send = |msgs: Vec<mirrorwire_proto::control::Control>| {
            for m in msgs {
                let _ = tx.send(m);
            }
        };
        if !self.pen_mode {
            send(self.remote.release_all());
            return;
        }
        let over = response.contains_pointer() && !menu_open;
        let (events, pos, pressed, down) = ctx.input(|i| {
            let b = [egui::PointerButton::Secondary, egui::PointerButton::Middle];
            (
                i.raw.events.clone(),
                i.pointer.interact_pos().or(i.pointer.latest_pos()),
                b.map(|b| i.pointer.button_pressed(b)),
                b.map(|b| i.pointer.button_down(b)),
            )
        });
        if !menu_open {
            send(self.remote.keys(&events));
        }
        if let Some(m) = self.remote.scroll(&events, over) {
            send(vec![m]);
        }
        let wire = picture.zip(pos).and_then(|(pic, p)| {
            pointer_in_rect(p.x, p.y, (pic.left(), pic.top(), pic.width(), pic.height()))
        });
        send(self.remote.buttons(wire, over, pressed, down));
    }

    /// Pen/touch/mouse as the presenter's pointer (pen mode only): down/up on the reliable
    /// control stream, moves coalesced to about 60 per second.
    fn send_pen(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        picture: Option<egui::Rect>,
        status: &crate::viewer::ViewerStatus,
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
        let pos = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
        let (pressed, released) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released() || !i.pointer.primary_down(),
            )
        });
        // No position is fine while a stroke runs: after a short tap egui has forgotten it, and
        // the sampler must still send the release.
        if pos.is_none() && !self.sampler.is_down() {
            return;
        }
        let over = response.contains_pointer();
        if !over && !self.sampler.is_down() {
            return;
        }
        let wire = pos.and_then(|pos| {
            pointer_in_rect(
                pos.x,
                pos.y,
                (pic.left(), pic.top(), pic.width(), pic.height()),
            )
        });
        // Also with the tip up (hover): the presenter's cursor follows a pen in proximity.
        let Some((phase, x, y)) = self
            .sampler
            .step(wire, over, pressed, released, Instant::now())
        else {
            // A move held back by the 16 ms gate must still go out when the gate ends, not
            // only at the next 16 ms housekeeping repaint (hover moved in steps, t355u).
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

    /// The presenter's cursor as a textured quad over the video, mapped
    /// through the same rectangle the video is drawn in.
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

/// "Wacom pen (no video)": an empty surface in the presenter's aspect ratio that stands for its
/// whole screen. Returns it as the rectangle pen positions are mapped through.
fn pen_surface(
    ui: &egui::Ui,
    area: egui::Rect,
    status: &crate::viewer::ViewerStatus,
) -> Option<egui::Rect> {
    let stream = status.stream.as_ref();
    let w = status
        .native_width
        .max(stream.map(|s| s.width).unwrap_or(0));
    let h = status
        .native_height
        .max(stream.map(|s| s.height).unwrap_or(0));
    // Leave room for the ☰ button above and the hint below.
    let inner = area.shrink2(egui::vec2(16.0, 56.0));
    let (l, t, fw, fh) = mirrorwire_proto::control::fit_rect(
        (inner.left(), inner.top(), inner.width(), inner.height()),
        w,
        h,
    )?;
    let surface = egui::Rect::from_min_size(egui::pos2(l, t), egui::vec2(fw, fh));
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
        format!("Wacom pen: this area is the presenter's screen ({w}x{h}). No video is sent."),
        egui::FontId::proportional(15.0),
        egui::Color32::from_gray(160),
    );
    Some(surface)
}

/// The presenter-remote buttons (PowerPoint mode): label and the physical key each taps.
const SLIDE_KEYS: [(&str, mirrorwire_proto::input::HidKey); 4] = [
    ("Previous", mirrorwire_proto::input::HidKey::LEFT_ARROW),
    ("Next", mirrorwire_proto::input::HidKey::RIGHT_ARROW),
    ("Click", mirrorwire_proto::input::HidKey::SPACE),
    ("Escape", mirrorwire_proto::input::HidKey::ESCAPE),
];

/// One tap of a key on the presenter: press and release.
fn tap_key(status: &crate::viewer::ViewerStatus, key: mirrorwire_proto::input::HidKey) {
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
fn remote_only_buttons(ctx: &egui::Context, status: &crate::viewer::ViewerStatus) {
    let [previous, next, click, escape] = SLIDE_KEYS;
    egui::Area::new(egui::Id::unique("remote_only"))
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("PowerPoint remote (no video)")
                        .size(20.0)
                        .color(egui::Color32::from_gray(170)),
                );
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    for (label, key) in [previous, next] {
                        let b = egui::Button::new(egui::RichText::new(label).size(36.0))
                            .min_size(egui::vec2(260.0, 180.0));
                        if ui.add(b).clicked() {
                            tap_key(status, key);
                        }
                    }
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    for (label, key) in [click, escape] {
                        let b = egui::Button::new(egui::RichText::new(label).size(24.0))
                            .min_size(egui::vec2(260.0, 72.0));
                        if ui.add(b).clicked() {
                            tap_key(status, key);
                        }
                    }
                });
            });
        });
}

#[cfg(test)]
mod tests {
    /// Both viewers send their per-session choices only through `ChoiceSync` (so a reconnect
    /// re-sends them); a direct `PenMode`/`VideoPaused`/`MinBitrate` send here would bring
    /// the bug back. The Android twin of this test is in `mirrorwire-android/src/app.rs`.
    #[test]
    fn the_session_choices_go_through_the_shared_sync() {
        let src = include_str!("video.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        for direct in [
            "Control::PenMode",
            "Control::VideoPaused",
            "Control::MinBitrate",
        ] {
            assert!(!code.contains(direct), "direct send of {direct}");
        }
        assert!(code.contains("self.choice_sync.sync("));
        // Every frame, and at once when Pen changes.
        assert!(code.matches("self.sync_choices(").count() >= 2);
    }

    /// The local pen dot is drawn from the input position through the shared helper, after the
    /// pen is sent, and does not read the presenter's cursor or a video frame.
    #[test]
    fn the_local_pen_dot_is_drawn_from_input_only() {
        let src = include_str!("video.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        assert!(code.contains("self.draw_pen_mark("));
        let body = code.split("fn draw_pen_mark(").nth(1).unwrap();
        // Up to the next item (its doc comment); no line-ending assumptions (Windows CRLF).
        let body = body.split("/// The presenter's cursor").next().unwrap();
        assert!(body.contains("local_pen_mark("));
        for stale in ["cursor", "texture", "status"] {
            assert!(!body.contains(stale), "pen dot depends on {stale}");
        }
    }
}
