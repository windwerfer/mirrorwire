//! Mirror only on Windows (decision D28): Extend needs an indirect display driver (admin install
//! and driver signing), which conflicts with D1, so it is deferred. Pure rule, used by the
//! settings code and the window.

use mirrorwire_media::source::CaptureMode;

/// Shown next to the disabled Extend choice.
pub const EXTEND_UNAVAILABLE: &str =
    "Extend is not available on Windows yet (a virtual display needs a driver install). This \
     PC mirrors one of its monitors.";

/// The mode to use: Mirror on Windows whatever was asked, the request elsewhere.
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
    fn other_platforms_keep_the_request() {
        assert_eq!(
            effective_mode(CaptureMode::Extend, false),
            CaptureMode::Extend
        );
        assert_eq!(mode_note(CaptureMode::Extend, false), None);
    }
}
