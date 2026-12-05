//! Windows presenter: the "Share" list of monitors and windows (W4). The state, the conversion
//! from `mirrorwire-windows` entries to picker rows and the reaction to a click. The drawing is
//! `target_picker.rs`.

use super::target_picker::{picker_ui, PickerAction, PickerRow};
use super::*;
use mirrorwire_windows::{entries, MonitorInfo, SavedTarget, WindowInfo};

/// What the last refresh found, and the filter text.
#[derive(Default)]
pub(super) struct ShareList {
    monitors: Vec<MonitorInfo>,
    windows: Vec<WindowInfo>,
    filter: String,
    loaded: bool,
}

impl ShareList {
    fn refresh(&mut self) {
        self.monitors = mirrorwire_windows::monitors();
        self.windows = mirrorwire_windows::shareable_windows();
        self.loaded = true;
    }
}

/// The picker under the quality controls. `target` is the saved text of the monitor or window
/// being shared (`None` = the main monitor).
pub(super) fn share_ui(ui: &mut egui::Ui, app: &mut MirrorApp, target: Option<&str>) {
    if !app.share.loaded {
        app.share.refresh();
    }
    let rows: Vec<PickerRow> = entries(&app.share.monitors, &app.share.windows, &app.share.filter)
        .into_iter()
        .map(|e| PickerRow {
            id: e.target.to_setting(),
            label: e.label,
            hover: e.detail,
            disabled: e
                .minimised
                .then_some(mirrorwire_windows::window::MINIMISED_HOVER),
        })
        .collect();
    // Nothing saved means the main monitor is being shared.
    let main = app
        .share
        .monitors
        .iter()
        .find(|m| m.primary)
        .or(app.share.monitors.first())
        .map(|m| SavedTarget::Monitor(m.id.clone()).to_setting());
    let selected = target.map(str::to_owned).or(main);
    match picker_ui(ui, &rows, selected.as_deref(), &mut app.share.filter) {
        Some(PickerAction::Refresh) => app.share.refresh(),
        Some(PickerAction::Choose(id)) => {
            if let Some(h) = &app.presenting {
                h.set_target(Some(id));
            }
            // The list is old by the time the capture has restarted.
            app.share.refresh();
        }
        None => {}
    }
}
