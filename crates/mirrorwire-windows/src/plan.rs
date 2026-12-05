//! The start plan: from what the presenter asks for and the monitors Windows lists, decide
//! which backend, which monitor and how the cursor is handled, before anything is created.
//! Pure and backend-neutral; the capture code only executes the plan.
//!
//! `CaptureBackend` is the seam of plan section 3.4: Windows.Graphics.Capture is the only
//! backend today. A borderless DXGI Desktop Duplication backend (optional milestone W8) adds a
//! variant here and an implementation of `capture::Backend`; the monitor model, the coordinate
//! mapping and the texture-to-encoder handoff stay as they are.

use crate::monitor::MonitorInfo;
use crate::target::{resolve, Planned, SavedTarget};
use crate::window::WindowInfo;
use mirrorwire_media::source::CursorCapture;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureBackend {
    /// Windows.Graphics.Capture: monitors and windows (W4), draws a yellow border.
    Wgc,
}

impl CaptureBackend {
    pub fn label(self) -> &'static str {
        match self {
            CaptureBackend::Wgc => "Windows.Graphics.Capture",
        }
    }

    /// Can this backend capture one window? WGC can; a DXGI Desktop Duplication backend
    /// (W8) is monitor-only and answers `false`, so `choose_backend` never gives it a window.
    pub fn captures_windows(self) -> bool {
        match self {
            CaptureBackend::Wgc => true,
        }
    }

    /// What the user sees on the shared PC because of this backend (shown in the window).
    pub fn screen_note(self, target: &Planned) -> Option<&'static str> {
        match (self, target) {
            (CaptureBackend::Wgc, Planned::Monitor(_)) => Some(
                "Windows draws a yellow border around the monitor that is being shared; that is \
                 normal and it is not in the picture the viewer gets.",
            ),
            (CaptureBackend::Wgc, Planned::Window(_)) => Some(
                "Windows draws a yellow border around the window that is being shared; that is \
                 normal and it is not in the picture the viewer gets. Pen and keys act on the \
                 screen where the window is: another window in front of it gets them instead.",
            ),
        }
    }
}

/// What the presenter asks of the capture.
#[derive(Debug, Clone)]
pub struct CaptureRequest {
    pub cursor: CursorCapture,
    /// The monitor or window saved in settings, if any.
    pub target: Option<SavedTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartPlan {
    pub backend: CaptureBackend,
    /// What is shared: the saved target, or the main monitor with a note.
    pub target: Planned,
    /// The OS draws the cursor into the frames (`IsCursorCaptureEnabled`).
    pub cursor_in_frame: bool,
    /// What the viewer is told: `Metadata` is not available yet and becomes `Embedded`.
    pub cursor_capture: CursorCapture,
    pub cursor_note: Option<String>,
    /// Lines for the window (a replaced target, the border).
    pub notes: Vec<String>,
}

pub const NO_MONITOR: &str = "Windows lists no monitor that can be shared. Is the screen \
     turned off or locked? Try again when the desktop is showing.";

pub const CURSOR_AS_COORDINATES_UNAVAILABLE: &str =
    "Cursor as coordinates is not available on Windows yet; the cursor is drawn into the picture";

/// Which backend a target needs. One today; the place where a second one is chosen later (a
/// window always goes to a backend with `captures_windows`).
pub fn choose_backend(_request: &CaptureRequest, _target: &Planned) -> CaptureBackend {
    CaptureBackend::Wgc
}

/// Decide everything that does not need the OS.
pub fn plan(
    request: &CaptureRequest,
    monitors: &[MonitorInfo],
    windows: &[WindowInfo],
) -> Result<StartPlan, String> {
    let choice = resolve(monitors, windows, request.target.as_ref())
        .ok_or_else(|| NO_MONITOR.to_string())?;
    let backend = choose_backend(request, &choice.target);
    if matches!(choice.target, Planned::Window(_)) && !backend.captures_windows() {
        return Err(format!(
            "{} cannot capture a single window; pick a monitor.",
            backend.label()
        ));
    }
    let (cursor_capture, cursor_note) = match request.cursor {
        CursorCapture::Metadata => (
            CursorCapture::Embedded,
            Some(CURSOR_AS_COORDINATES_UNAVAILABLE.to_string()),
        ),
        other => (other, None),
    };
    let mut notes = Vec::new();
    notes.extend(choice.note);
    notes.extend(backend.screen_note(&choice.target).map(str::to_string));
    Ok(StartPlan {
        backend,
        target: choice.target,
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
    use crate::window::{accept, test_raw, WindowKey};

    fn monitors() -> Vec<MonitorInfo> {
        vec![
            test_monitor("DISPLAY1", 0, 0, 1920, 1080, true),
            test_monitor("DISPLAY2", 1920, 0, 1920, 1080, false),
        ]
    }

    fn req(cursor: CursorCapture, monitor: Option<&str>) -> CaptureRequest {
        CaptureRequest {
            cursor,
            target: monitor.map(|m| SavedTarget::Monitor(crate::MonitorId(m.to_string()))),
        }
    }

    fn is_main(p: &StartPlan) -> bool {
        matches!(&p.target, Planned::Monitor(m) if m.primary)
    }

    #[test]
    fn the_default_plan_is_wgc_on_the_main_monitor_with_the_cursor_drawn() {
        let p = plan(&req(CursorCapture::Embedded, None), &monitors(), &[]).unwrap();
        assert_eq!(p.backend, CaptureBackend::Wgc);
        assert!(is_main(&p) && p.cursor_in_frame);
        assert_eq!(p.cursor_note, None);
        assert!(p.notes.iter().any(|n| n.contains("yellow border")));
    }

    #[test]
    fn hidden_turns_the_cursor_off() {
        let p = plan(&req(CursorCapture::Hidden, None), &monitors(), &[]).unwrap();
        assert!(!p.cursor_in_frame);
        assert_eq!(p.cursor_capture, CursorCapture::Hidden);
    }

    #[test]
    fn cursor_as_coordinates_is_reported_unavailable_and_embedded() {
        let p = plan(&req(CursorCapture::Metadata, None), &monitors(), &[]).unwrap();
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
            &[],
        )
        .unwrap();
        assert!(!is_main(&p));
        let p = plan(
            &req(CursorCapture::Embedded, Some(r"\\.\DISPLAY9")),
            &monitors(),
            &[],
        )
        .unwrap();
        assert!(is_main(&p));
        assert!(p.notes.iter().any(|n| n.contains("DISPLAY9")));
    }

    #[test]
    fn no_monitor_is_a_readable_error() {
        let e = plan(&req(CursorCapture::Embedded, None), &[], &[]).unwrap_err();
        assert_eq!(e, NO_MONITOR);
    }

    #[test]
    fn a_saved_window_is_planned_with_its_own_border_note() {
        let w = accept(test_raw(4, "Notepad", "Doc")).unwrap();
        let r = CaptureRequest {
            cursor: CursorCapture::Embedded,
            target: Some(SavedTarget::Window(WindowKey {
                class: "Notepad".into(),
                title: "Doc".into(),
            })),
        };
        let p = plan(&r, &monitors(), &[w]).unwrap();
        assert!(matches!(&p.target, Planned::Window(w) if w.handle == 4));
        assert!(p.backend.captures_windows());
        let notes = p.notes.join(" ");
        assert!(notes.contains("around the window"), "{notes}");
        assert!(notes.contains("another window in front"), "{notes}");
    }

    #[test]
    fn a_missing_window_plans_the_main_monitor_with_a_note() {
        let r = CaptureRequest {
            cursor: CursorCapture::Embedded,
            target: Some(SavedTarget::Window(WindowKey {
                class: "Notepad".into(),
                title: "Gone".into(),
            })),
        };
        let p = plan(&r, &monitors(), &[]).unwrap();
        assert!(is_main(&p));
        assert!(p.notes.iter().any(|n| n.contains("Gone")));
    }
}
