//! Corner controls over the video, the same on every viewer: a column of menu, pen and
//! disconnect icons in the top-right corner, always shown, plus the overlay state they and the
//! hamburger menu drive.
//!
//! The Android viewer has a twin of this file (`crates/mirrorwire-android/src/chrome.rs`);
//! keep the two in step. The icons are plain shapes drawn with the egui painter (no icon
//! font or image files).

use eframe::egui;

/// Side of one corner button, in points (Android's old buttons were 44 high).
pub const BUTTON: f32 = 48.0;
/// Space between two corner buttons.
pub const GAP: f32 = 8.0;
/// Space between the buttons and the right screen edge.
pub const MARGIN: f32 = 8.0;
/// Width the corner column takes, including its margins: keep the stats text left of it.
pub const COLUMN_WIDTH: f32 = BUTTON + 2.0 * MARGIN;

/// What the overlay over the video shows. `hidden` is the Android viewer's tap on the video: it
/// hides the stats HUD and the PowerPoint bar but never the corner icons, and it does not
/// change the saved choices. (The menu's "Hide" is gone: Show statistics and PowerPoint mode
/// do the same, one each.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overlay {
    pub hidden: bool,
    /// The user's "Show statistics" choice (saved in `settings.json`).
    pub show_stats: bool,
    /// "PowerPoint mode": the presenter-remote key row at the bottom.
    pub powerpoint: bool,
}

impl Overlay {
    pub fn stats_visible(&self) -> bool {
        !self.hidden && self.show_stats
    }

    pub fn powerpoint_visible(&self) -> bool {
        !self.hidden && self.powerpoint
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Menu,
    Pen,
    Disconnect,
    /// The start screen's Settings button.
    Gear,
}

impl Icon {
    /// Accessible name and tooltip.
    pub fn name(self) -> &'static str {
        match self {
            Icon::Menu => "Menu",
            Icon::Pen => "Pen",
            Icon::Disconnect => "Disconnect",
            Icon::Gear => "Settings",
        }
    }
}

/// What the corner column did this frame.
pub struct Corner {
    /// The hamburger button: anchor for the menu popup.
    pub menu: egui::Response,
    pub pen_clicked: bool,
    pub disconnect_clicked: bool,
}

/// The corner column in the top-right of `screen`, starting `top` points below its top edge.
pub fn corner(ui: &mut egui::Ui, screen: egui::Rect, top: f32, pen_on: bool) -> Corner {
    let x = screen.right() - MARGIN - BUTTON;
    let at = |i: f32| {
        egui::Rect::from_min_size(
            egui::pos2(x, screen.top() + top + i * (BUTTON + GAP)),
            egui::vec2(BUTTON, BUTTON),
        )
    };
    let menu = icon_button(ui, at(0.0), Icon::Menu, false);
    let pen_clicked = icon_button(ui, at(1.0), Icon::Pen, pen_on).clicked();
    let disconnect_clicked = icon_button(ui, at(2.0), Icon::Disconnect, false).clicked();
    Corner {
        menu,
        pen_clicked,
        disconnect_clicked,
    }
}

/// Left end of the ☰ "Minimum bitrate" slider, in Mbit/s: "Auto", the presenter's own floor
/// (`mirrorwire_proto::rate::FLOOR_KBPS`).
pub const MIN_BITRATE_AUTO_MBPS: u32 = 3;

/// Right end of the slider: the presenter's bitrate setting from `stream_info` (its ceiling;
/// a higher minimum is clamped there anyway), 40 Mbit/s before it is known.
pub fn min_bitrate_max_mbps(stream_kbps: Option<u32>) -> u32 {
    stream_kbps
        .map_or(40, |k| k / 1000)
        .clamp(MIN_BITRATE_AUTO_MBPS + 1, 1000)
}

/// What the slider shows for a minimum (kbit/s, 0 = automatic).
pub fn min_bitrate_label(kbps: u32) -> String {
    if kbps == 0 {
        "Auto".to_owned()
    } else {
        format!("{} Mbit/s", kbps / 1000)
    }
}

/// What the ☰ "Minimum bitrate" slider did this frame.
pub struct MinBitrateSlider {
    /// The change is final (released, clicked or keyed): the moment to save it.
    pub commit: bool,
    /// Where the slider is (for tests).
    #[allow(dead_code)]
    pub rect: egui::Rect,
}

/// The ☰ menu's "Minimum bitrate" slider. `kbps` is the viewer's minimum (0 = automatic, what
/// `min_bitrate` sends).
pub fn min_bitrate_slider(
    ui: &mut egui::Ui,
    kbps: &mut u32,
    max_mbps: u32,
    text_size: f32,
) -> MinBitrateSlider {
    ui.label(egui::RichText::new("Minimum bitrate").size(text_size));
    let mut mbps = if *kbps == 0 {
        MIN_BITRATE_AUTO_MBPS
    } else {
        (*kbps / 1000).clamp(MIN_BITRATE_AUTO_MBPS, max_mbps)
    };
    let response = ui
        .add(
            egui::Slider::new(&mut mbps, MIN_BITRATE_AUTO_MBPS..=max_mbps)
                .step_by(1.0)
                .custom_formatter(|v, _| {
                    let mbps = v.round() as u32;
                    min_bitrate_label(if mbps <= MIN_BITRATE_AUTO_MBPS {
                        0
                    } else {
                        mbps * 1000
                    })
                }),
        )
        .on_hover_text(
            "The presenter's adaptive bitrate never goes below this. Higher: a sharper \
             picture. Too high for the network: stutter and lost frames. Auto: the \
             presenter decides alone. No effect when its adaptive bitrate is off.",
        );
    // Only a move by the user changes it: a saved value above this presenter's setting stays
    // (the presenter clamps it).
    let changed = response.changed();
    if changed {
        *kbps = if mbps <= MIN_BITRATE_AUTO_MBPS {
            0
        } else {
            mbps * 1000
        };
    }
    MinBitrateSlider {
        commit: response.drag_stopped() || (changed && !response.dragged()),
        rect: response.rect,
    }
}

/// The mark in front of a connect step: a painted check (done) or cross (failed). egui's
/// built-in fonts have no ✓/✗, so text marks showed as empty boxes.
pub fn step_mark(ui: &mut egui::Ui, ok: bool, color: egui::Color32) {
    let side = ui.text_style_height(&egui::TextStyle::Body);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    let r = rect.shrink(side * 0.15);
    let p = |x: f32, y: f32| r.min + egui::vec2(x * r.width(), y * r.height());
    let stroke = egui::Stroke::new((side * 0.12).max(1.5), color);
    let painter = ui.painter();
    if ok {
        painter.add(egui::Shape::line(
            vec![p(0.0, 0.55), p(0.38, 0.9), p(1.0, 0.1)],
            stroke,
        ));
    } else {
        painter.line_segment([p(0.1, 0.1), p(0.9, 0.9)], stroke);
        painter.line_segment([p(0.9, 0.1), p(0.1, 0.9)], stroke);
    }
}

/// One square icon button over the video, with an accessible name and a tooltip.
pub fn icon_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    icon: Icon,
    selected: bool,
) -> egui::Response {
    let response = ui.interact(
        rect,
        ui.scope_id().with(("corner", icon.name())),
        egui::Sense::click(),
    );
    response.widget_info(|| match icon {
        Icon::Pen => egui::WidgetInfo::selected(egui::Role::Button, true, selected, icon.name()),
        _ => egui::WidgetInfo::labeled(egui::Role::Button, true, icon.name()),
    });
    let fill = if selected {
        ui.visuals().selection.bg_fill
    } else if response.is_pointer_button_down_on() {
        egui::Color32::from_gray(90)
    } else if response.hovered() {
        egui::Color32::from_rgba_unmultiplied(60, 60, 60, 220)
    } else {
        egui::Color32::from_black_alpha(170)
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        8.0,
        fill,
        egui::Stroke::new(1.0, egui::Color32::from_gray(120)),
        egui::StrokeKind::Inside,
    );
    let color = match icon {
        Icon::Disconnect => egui::Color32::from_rgb(255, 120, 120),
        _ => egui::Color32::WHITE,
    };
    paint_icon(painter, rect.shrink(BUTTON * 0.22), icon, color);
    response.on_hover_text(icon.name())
}

/// Draw `icon` inside the square `r`.
pub fn paint_icon(painter: &egui::Painter, r: egui::Rect, icon: Icon, color: egui::Color32) {
    let s = r.width().min(r.height());
    let p = |x: f32, y: f32| r.min + egui::vec2(x * s, y * s);
    let stroke = egui::Stroke::new((s * 0.11).max(2.0), color);
    match icon {
        Icon::Menu => {
            for y in [0.18, 0.5, 0.82] {
                painter.line_segment([p(0.05, y), p(0.95, y)], stroke);
            }
        }
        Icon::Pen => {
            // A pencil from the bottom-left (tip) to the top-right.
            let d = egui::vec2(1.0, -1.0).normalized();
            let n = egui::vec2(1.0, 1.0).normalized() * (s * 0.13);
            let tip = p(0.08, 0.92);
            let len = s * 1.2;
            let tip_base = tip + d * (s * 0.3);
            let body_start = tip + d * (s * 0.38);
            let end = tip + d * len;
            painter.add(egui::Shape::convex_polygon(
                vec![tip, tip_base + n, tip_base - n],
                color,
                egui::Stroke::NONE,
            ));
            painter.add(egui::Shape::convex_polygon(
                vec![body_start + n, end + n, end - n, body_start - n],
                color,
                egui::Stroke::NONE,
            ));
        }
        Icon::Disconnect => {
            // A power symbol: a ring open at the top and a bar through the gap.
            let center = p(0.5, 0.55);
            let radius = s * 0.42;
            let gap = 40f32.to_radians();
            let start = -std::f32::consts::FRAC_PI_2 + gap;
            let sweep = std::f32::consts::TAU - 2.0 * gap;
            let points: Vec<egui::Pos2> = (0..=32)
                .map(|i| {
                    let a = start + sweep * i as f32 / 32.0;
                    center + egui::vec2(a.cos(), a.sin()) * radius
                })
                .collect();
            painter.add(egui::Shape::line(points, stroke));
            painter.line_segment([p(0.5, 0.0), p(0.5, 0.5)], stroke);
        }
        Icon::Gear => {
            // A ring with eight teeth and a hole.
            let center = p(0.5, 0.5);
            let tooth = egui::Stroke::new(s * 0.16, color);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = egui::vec2(a.cos(), a.sin());
                painter.line_segment([center + d * (s * 0.3), center + d * (s * 0.48)], tooth);
            }
            painter.circle_stroke(center, s * 0.3, stroke);
            painter.circle_stroke(center, s * 0.1, stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_bitrate_range_and_labels() {
        assert_eq!(min_bitrate_max_mbps(None), 40);
        assert_eq!(min_bitrate_max_mbps(Some(25_000)), 25);
        // A presenter set to (almost) the floor still gets a usable slider.
        assert_eq!(min_bitrate_max_mbps(Some(1_000)), MIN_BITRATE_AUTO_MBPS + 1);
        assert_eq!(min_bitrate_max_mbps(Some(u32::MAX)), 1000);
        assert_eq!(min_bitrate_label(0), "Auto");
        assert_eq!(min_bitrate_label(12_000), "12 Mbit/s");
    }

    #[test]
    fn hide_keeps_choices_and_only_hides() {
        let mut o = Overlay {
            hidden: false,
            show_stats: true,
            powerpoint: true,
        };
        assert!(o.stats_visible() && o.powerpoint_visible());
        o.hidden = true;
        assert!(!o.stats_visible() && !o.powerpoint_visible());
        assert!(o.show_stats && o.powerpoint);
        o.hidden = false;
        o.show_stats = false;
        assert!(!o.stats_visible() && o.powerpoint_visible());
    }

    /// One headless egui frame (no window, no GL): egui runs UI code on a plain `Context`.
    fn frame(
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        mut ui_fn: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| ui_fn(ui));
        // Nothing uploads textures here; egui panics if the delta is dropped unhandled.
        out.textures_delta.clear();
        out
    }

    fn click_at(pos: egui::Pos2) -> Vec<egui::Event> {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), button(true), button(false)]
    }

    #[test]
    fn drawing_the_slider_keeps_the_value_and_a_click_at_the_left_is_auto() {
        let ctx = egui::Context::default();
        // A saved minimum above this presenter's setting is not rewritten by just showing it.
        let mut kbps = 50_000;
        let mut rect = egui::Rect::NOTHING;
        frame(&ctx, vec![], |ui| {
            let s = min_bitrate_slider(ui, &mut kbps, 25, 14.0);
            assert!(!s.commit);
            rect = s.rect;
        });
        assert_eq!(kbps, 50_000);
        // Pressing at the far left of the rail picks Auto; letting go makes it final (saved).
        let pos = egui::pos2(rect.left() + 1.0, rect.center().y);
        let mut press = click_at(pos);
        let release = press.pop().unwrap();
        let mut got = Vec::new();
        for events in [press, vec![release]] {
            frame(&ctx, events, |ui| {
                let s = min_bitrate_slider(ui, &mut kbps, 25, 14.0);
                got.push((kbps, s.commit));
            });
        }
        assert_eq!(got, [(0, false), (0, true)]);
    }

    /// Every non-ASCII character in the GUI's code (outside comments) is in egui's built-in
    /// fonts: the app ships no others, so a missing one is drawn as an empty box (the start
    /// screen's ✏ was one). Draw such a symbol with the painter instead (`paint_icon`).
    #[test]
    fn every_symbol_the_gui_writes_is_in_the_built_in_fonts() {
        let sources = [
            ("chrome.rs", include_str!("chrome.rs")),
            ("miracast.rs", include_str!("miracast.rs")),
            ("mod.rs", include_str!("mod.rs")),
            ("pen.rs", include_str!("pen.rs")),
            ("present.rs", include_str!("present.rs")),
            ("scan.rs", include_str!("scan.rs")),
            ("video.rs", include_str!("video.rs")),
            ("widgets.rs", include_str!("widgets.rs")),
            // The Android viewer uses the same egui fonts.
            (
                "android app.rs",
                include_str!("../../../mirrorwire-android/src/app.rs"),
            ),
            (
                "android chrome.rs",
                include_str!("../../../mirrorwire-android/src/chrome.rs"),
            ),
        ];
        let ctx = egui::Context::default();
        frame(&ctx, vec![], |_| {});
        let font = egui::FontId::proportional(14.0);
        let mut missing = Vec::new();
        for (file, text) in sources {
            for (n, line) in text.lines().enumerate() {
                let code = line.trim_start();
                if code.starts_with("//") || code.starts_with("///") {
                    continue;
                }
                // Not this test's own list of examples.
                let code = code.split(" // ").next().unwrap_or(code);
                for c in code.chars().filter(|c| !c.is_ascii()) {
                    if !ctx.fonts_mut(|f| f.has_glyph(&font, c)) {
                        missing.push(format!("{file}:{}: {c:?} (U+{:04X})", n + 1, c as u32));
                    }
                }
            }
        }
        assert!(
            missing.is_empty(),
            "no glyph in egui's fonts:\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn icon_names_are_the_accessible_labels() {
        assert_eq!(Icon::Menu.name(), "Menu");
        assert_eq!(Icon::Pen.name(), "Pen");
        assert_eq!(Icon::Disconnect.name(), "Disconnect");
    }

    #[test]
    fn the_corner_column_stacks_three_buttons_at_the_right_edge() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let ctx = egui::Context::default();
        let mut menu_rect = None;
        let out = frame(&ctx, vec![], |ui| {
            menu_rect = Some(corner(ui, screen, 20.0, false).menu.rect);
        });
        let r = menu_rect.unwrap();
        assert_eq!(r.size(), egui::vec2(BUTTON, BUTTON));
        assert_eq!(r.right(), 800.0 - MARGIN);
        assert_eq!(r.top(), 20.0);
        assert_eq!(COLUMN_WIDTH, BUTTON + 2.0 * MARGIN);
        // Three rounded boxes and the icon shapes were painted.
        assert!(!out.shapes.is_empty());
    }

    #[test]
    fn clicking_a_corner_button_reports_only_that_button() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let centre = |i: f32| {
            egui::pos2(
                screen.right() - MARGIN - BUTTON / 2.0,
                8.0 + BUTTON / 2.0 + i * (BUTTON + GAP),
            )
        };
        for (i, want_pen, want_disc) in
            [(0.0, false, false), (1.0, true, false), (2.0, false, true)]
        {
            let ctx = egui::Context::default();
            // First frame lays the widgets out, the click lands on the second.
            frame(&ctx, vec![], |ui| {
                corner(ui, screen, 8.0, false);
            });
            let mut menu_clicked = false;
            let (mut pen, mut disc) = (false, false);
            frame(&ctx, click_at(centre(i)), |ui| {
                let c = corner(ui, screen, 8.0, i == 1.0);
                menu_clicked = c.menu.clicked();
                pen = c.pen_clicked;
                disc = c.disconnect_clicked;
            });
            assert_eq!(menu_clicked, i == 0.0, "menu for button {i}");
            assert_eq!((pen, disc), (want_pen, want_disc), "button {i}");
        }
    }

    #[test]
    fn every_icon_paints_something_inside_its_square() {
        let ctx = egui::Context::default();
        for icon in [Icon::Menu, Icon::Pen, Icon::Disconnect] {
            let out = frame(&ctx, vec![], |ui| {
                let r = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(40.0, 40.0));
                paint_icon(ui.painter(), r, icon, egui::Color32::WHITE);
            });
            assert!(
                out.shapes
                    .iter()
                    .any(|s| !matches!(s.shape, egui::Shape::Noop)),
                "{icon:?}"
            );
        }
    }
}
