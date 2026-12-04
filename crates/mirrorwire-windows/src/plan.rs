//! The start plan: from what the presenter asks for and the monitors Windows lists, decide
//! which backend, which monitor and how the cursor is handled, before anything is created.
//! Pure and backend-neutral; the capture code only executes the plan.
//!
//! `CaptureBackend` is the seam of plan section 3.4: Windows.Graphics.Capture is the only
//! backend today. A borderless DXGI Desktop Duplication backend (optional milestone W8) adds a
//! variant here and an implementation of `capture::Backend`; the monitor model, the coordinate
//! mapping and the texture-to-encoder handoff stay as they are.

use crate::monitor::{choose, MonitorId, MonitorInfo};
use mirrorwire_media::source::CursorCapture;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureBackend {
    /// Windows.Graphics.Capture: monitors (and windows, W4), draws a yellow border.
    Wgc,
}

impl CaptureBackend {
    pub fn label(self) -> &'static str {
        match self {
            CaptureBackend::Wgc => "Windows.Graphics.Capture",
        }
    }

    /// What the user sees on the shared PC because of this backend (shown in the window).
    pub fn screen_note(self) -> Option<&'static str> {
        match self {
            CaptureBackend::Wgc => Some(
                "Windows draws a yellow border around the monitor that is being shared; that is \
                 normal and it is not in the picture the viewer gets.",
            ),
        }
    }
}

/// What the presenter asks of the capture.
#[derive(Debug, Clone)]
pub struct CaptureRequest {
    pub cursor: CursorCapture,
    /// The monitor saved in settings, if any.
    pub monitor: Option<MonitorId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartPlan {
    pub backend: CaptureBackend,
    pub monitor: MonitorInfo,
    /// The OS draws the cursor into the frames (`IsCursorCaptureEnabled`).
    pub cursor_in_frame: bool,
    /// What the viewer is told: `Metadata` is not available yet and becomes `Embedded`.
    pub cursor_capture: CursorCapture,
    pub cursor_note: Option<String>,
    /// Lines for the window (a replaced monitor, the border).
    pub notes: Vec<String>,
}

pub const NO_MONITOR: &str = "Windows lists no monitor that can be shared. Is the screen \
     turned off or locked? Try again when the desktop is showing.";

pub const CURSOR_AS_COORDINATES_UNAVAILABLE: &str =
    "Cursor as coordinates is not available on Windows yet; the cursor is drawn into the picture";

/// Which backend a request uses. One today; the place where a second one is chosen later.
pub fn choose_backend(_request: &CaptureRequest) -> CaptureBackend {
    CaptureBackend::Wgc
}

/// Decide everything that does not need the OS.
pub fn plan(request: &CaptureRequest, monitors: &[MonitorInfo]) -> Result<StartPlan, String> {
    let backend = choose_backend(request);
    let choice =
        choose(monitors, request.monitor.as_ref()).ok_or_else(|| NO_MONITOR.to_string())?;
    let (cursor_capture, cursor_note) = match request.cursor {
        CursorCapture::Metadata => (
            CursorCapture::Embedded,
            Some(CURSOR_AS_COORDINATES_UNAVAILABLE.to_string()),
        ),
        other => (other, None),
    };
    let mut notes = Vec::new();
    notes.extend(choice.note);
    notes.extend(backend.screen_note().map(str::to_string));
    Ok(StartPlan {
        backend,
        monitor: choice.monitor.clone(),
        cursor_in_frame: cursor_capture == CursorCapture::Embedded,
        cursor_capture,
        cursor_note,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::test_monitor;

    fn monitors() -> Vec<MonitorInfo> {
        vec![
            test_monitor("DISPLAY1", 0, 0, 1920, 1080, true),
            test_monitor("DISPLAY2", 1920, 0, 1920, 1080, false),
        ]
    }

    fn req(cursor: CursorCapture, monitor: Option<&str>) -> CaptureRequest {
        CaptureRequest {
            cursor,
            monitor: monitor.map(|m| MonitorId(m.to_string())),
        }
    }

    #[test]
    fn the_default_plan_is_wgc_on_the_main_monitor_with_the_cursor_drawn() {
        let p = plan(&req(CursorCapture::Embedded, None), &monitors()).unwrap();
        assert_eq!(p.backend, CaptureBackend::Wgc);
        assert!(p.monitor.primary && p.cursor_in_frame);
        assert_eq!(p.cursor_note, None);
        assert!(p.notes.iter().any(|n| n.contains("yellow border")));
    }

    #[test]
    fn hidden_turns_the_cursor_off() {
        let p = plan(&req(CursorCapture::Hidden, None), &monitors()).unwrap();
        assert!(!p.cursor_in_frame);
        assert_eq!(p.cursor_capture, CursorCapture::Hidden);
    }

    #[test]
    fn cursor_as_coordinates_is_reported_unavailable_and_embedded() {
        let p = plan(&req(CursorCapture::Metadata, None), &monitors()).unwrap();
        assert_eq!(p.cursor_capture, CursorCapture::Embedded);
        assert!(p.cursor_in_frame);
        assert_eq!(
            p.cursor_note.as_deref(),
            Some(CURSOR_AS_COORDINATES_UNAVAILABLE)
        );
    }

    #[test]
    fn a_saved_second_monitor_is_chosen_and_a_missing_one_is_explained() {
        let p = plan(
            &req(CursorCapture::Embedded, Some(r"\\.\DISPLAY2")),
            &monitors(),
        )
        .unwrap();
        assert!(!p.monitor.primary);
        let p = plan(
            &req(CursorCapture::Embedded, Some(r"\\.\DISPLAY9")),
            &monitors(),
        )
        .unwrap();
        assert!(p.monitor.primary);
        assert!(p.notes.iter().any(|n| n.contains("DISPLAY9")));
    }

    #[test]
    fn no_monitor_is_a_readable_error() {
        let e = plan(&req(CursorCapture::Embedded, None), &[]).unwrap_err();
        assert_eq!(e, NO_MONITOR);
    }
}
