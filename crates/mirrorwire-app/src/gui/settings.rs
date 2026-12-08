//! Start screen › ⚙ Settings (the rarely needed choices, formerly "Advanced") and, with Debug
//! on, the owner's hardware test checklist (`mirrorwire-checklist`).

use super::*;

impl MirrorApp {
    /// The ⚙ in the start screen's top-right corner.
    pub(super) fn settings_button(&mut self, ui: &mut egui::Ui) {
        let size = egui::vec2(36.0, 36.0);
        let rect =
            egui::Rect::from_min_size(ui.max_rect().right_top() + egui::vec2(-size.x, 0.0), size);
        let response = ui.put(rect, egui::Button::new(""));
        let color = ui.visuals().text_color();
        chrome::paint_icon(
            ui.painter(),
            rect.shrink(size.x * 0.2),
            chrome::Icon::Gear,
            color,
        );
        if response.on_hover_text("Settings").clicked() {
            self.screen = Screen::Settings;
        }
    }

    /// Below every other start-screen button, only with Settings › Debug on.
    pub(super) fn debug_buttons(&mut self, ui: &mut egui::Ui) {
        if self.debug && ui.button("Hardware tests").clicked() {
            self.screen = Screen::Tests;
        }
    }

    pub(super) fn settings_ui(&mut self, ui: &mut egui::Ui) {
        if ui.button("Back").clicked() {
            self.screen = Screen::Home;
            return;
        }
        ui.heading("Settings");
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label("Presenter UDP port:");
            if ui
                .add(egui::DragValue::new(&mut self.present_port).range(1..=65535))
                .changed()
            {
                if let Err(e) =
                    mirrorwire_net::settings::save_port(&self.config_dir, self.present_port)
                {
                    tracing::warn!("could not save port: {e:#}");
                }
            }
        });
        ui.weak("The viewer finds this port automatically (mDNS, QR and the link all include it).");
        self.filmcraft_setting(ui);
        ui.add_space(16.0);
        ui.separator();
        if ui
            .checkbox(&mut self.debug, "Debug: show the hardware test checklist")
            .changed()
        {
            if let Err(e) = mirrorwire_net::settings::save_debug(&self.config_dir, self.debug) {
                tracing::warn!("could not save the debug choice: {e:#}");
                self.error = Some(format!("Could not save the debug choice: {e:#}"));
            }
        }
        if let Some(err) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, err);
        }
    }

    pub(super) fn tests_ui(&mut self, ui: &mut egui::Ui) {
        if ui.button("Back").clicked() {
            self.screen = Screen::Home;
            return;
        }
        let dir = self.config_dir.clone();
        self.checklist
            .get_or_insert_with(|| mirrorwire_checklist::Checklist::open(&dir))
            .ui(ui);
    }
}
