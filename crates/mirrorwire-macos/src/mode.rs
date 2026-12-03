//! Mirror only on macOS (decision D27, plan section 6): there is no public API for a virtual
//! display, so Extend cannot work. Pure rule, used by the settings code and the window.

use mirrorwire_media::source::CaptureMode;

/// Shown next to the disabled Extend choice.
pub const EXTEND_UNAVAILABLE: &str =
    "Extend is not available on macOS (it has no public API for a virtual display). This Mac \
     mirrors its screen.";

/// The mode to use: Mirror on macOS whatever was asked, the request elsewhere.
pub fn effective_mode(requested: CaptureMode, mirror_only: bool) -> CaptureMode {
    if mirror_only {
        CaptureMode::Mirror
    } else {
        requested
    }
}

/// The note to show when a request had to be changed, `None` when it is honoured.
pub fn mode_note(requested: CaptureMode, mirror_only: bool) -> Option<&'static str> {
    (mirror_only && requested == CaptureMode::Extend).then_some(EXTEND_UNAVAILABLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_only_forces_mirror_and_says_why() {
        assert_eq!(
            effective_mode(CaptureMode::Extend, true),
            CaptureMode::Mirror
        );
        assert_eq!(
            effective_mode(CaptureMode::Mirror, true),
            CaptureMode::Mirror
        );
        assert!(mode_note(CaptureMode::Extend, true).is_some());
        assert_eq!(mode_note(CaptureMode::Mirror, true), None);
    }

    #[test]
    fn elsewhere_the_request_is_kept() {
        assert_eq!(
            effective_mode(CaptureMode::Extend, false),
            CaptureMode::Extend
        );
        assert_eq!(mode_note(CaptureMode::Extend, false), None);
    }
}
