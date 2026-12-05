//! The presenter's "Share" list (W4, Windows): monitors first, then the open windows, with a
//! filter box and a refresh button. Plain egui over neutral rows, so it is checked on every
//! platform; `share.rs` (Windows only) turns `mirrorwire-windows` entries into rows and acts on
//! the answer. The list is refreshed on demand (a window list that changes under the cursor is
//! hard to click).

use eframe::egui;

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PickerRow {
    /// The saved form (`SavedTarget::to_setting`), what `set_target` receives.
    pub id: String,
    pub label: String,
    /// Hover text (the window class); empty for none.
    pub hover: String,
    /// Why the row cannot be chosen right now (a minimised window), if so.
    pub disabled: Option<&'static str>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum PickerAction {
    Refresh,
    Choose(String),
}

/// Draw the list; `selected` is the id of the row being shared. The rows are already filtered
/// by the caller for the current `filter`.
pub(super) fn picker_ui(
    ui: &mut egui::Ui,
    rows: &[PickerRow],
    selected: Option<&str>,
    filter: &mut String,
) -> Option<PickerAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label("Share");
        if ui
            .button("Refresh")
            .on_hover_text("List the monitors and open windows again")
            .clicked()
        {
            action = Some(PickerAction::Refresh);
        }
        ui.add(
            egui::TextEdit::singleline(filter)
                .hint_text("Filter windows")
                .desired_width(160.0),
        );
    });
    egui::ScrollArea::vertical()
        .id_salt("share-list")
        .max_height(170.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for row in rows {
                let is_selected = selected == Some(row.id.as_str());
                let mut response = ui.add_enabled(
                    row.disabled.is_none(),
                    egui::Button::selectable(is_selected, row.label.as_str()),
                );
                if let Some(why) = row.disabled {
                    response = response.on_disabled_hover_text(why);
                } else if !row.hover.is_empty() {
                    response = response.on_hover_text(row.hover.as_str());
                }
                if response.clicked() && !is_selected {
                    action = Some(PickerAction::Choose(row.id.clone()));
                }
            }
            if rows.is_empty() {
                ui.weak("Nothing to share found. Press Refresh.");
            }
        });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str) -> PickerRow {
        PickerRow {
            id: id.into(),
            label: id.into(),
            hover: String::new(),
            disabled: None,
        }
    }

    /// The widget draws without panicking for an empty list, a selected row and a disabled
    /// row, and reports nothing while nobody clicks.
    #[test]
    fn draws_every_kind_of_row_and_reports_no_action_without_a_click() {
        let ctx = egui::Context::default();
        let mut filter = String::new();
        let mut disabled = row("c");
        disabled.disabled = Some("Minimised");
        let rows = [row("a"), row("b"), disabled];
        for list in [&rows[..], &[][..]] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(picker_ui(ui, list, Some("b"), &mut filter), None);
            });
            out.textures_delta.clear();
        }
    }
}
