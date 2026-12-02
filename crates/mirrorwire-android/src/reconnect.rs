//! What the Android viewer does when the presenter ends the session (it restarted): the same
//! retry loop and rules as the desktop viewer (`mirrorwire_net::reconnect`), and the two
//! decisions of the window that are plain logic, so they are tested on the host.

use mirrorwire_net::reconnect::ReconnectPolicy;

/// The Android viewer always reconnects (the desktop GUI too; only the headless `view`
/// command does not): 1 s between attempts, up to 5 min.
pub fn policy() -> Option<ReconnectPolicy> {
    Some(ReconnectPolicy::default())
}

/// Which screen the window shows: the video (last frame, dimmed while reconnecting) or the
/// connecting panel. A reconnecting viewer stays on the video.
pub fn shows_video(connected: bool, reconnecting: bool) -> bool {
    connected || reconnecting
}

/// Whether a closed session is the presenter's doing (worth reconnecting) or ours: the
/// decoder stopping is a local failure and reconnecting would only repeat it.
pub fn presenter_ended(close_reason: Option<&str>) -> bool {
    close_reason.is_some_and(|r| r != DECODER_STOPPED)
}

/// The close reason when the decode thread went away.
pub const DECODER_STOPPED: &str = "decoder stopped";

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The presenter's cursor is an overlay: a pointer datagram repaints at once and skips the
    /// video path (the code only compiles on Android, so this reads the source).
    #[test]
    fn a_pointer_datagram_repaints_without_waiting_for_a_video_frame() {
        let code = include_str!("session.rs");
        let at = code
            .find("if session.handle_pointer_datagram(")
            .expect("pointer branch");
        let branch = &code[at..at + 200];
        let repaint = branch.find("repaint()").expect("repaint call");
        let skip = branch.find("continue;").expect("skips video reassembly");
        assert!(repaint < skip);
    }

    #[test]
    fn the_android_viewer_reconnects_every_second_for_five_minutes() {
        let p = policy().expect("reconnect is on");
        assert_eq!(p.window, Duration::from_secs(300));
        assert_eq!(p.interval, Duration::from_secs(1));
    }

    #[test]
    fn a_reconnecting_viewer_keeps_the_video_screen() {
        assert!(shows_video(true, false));
        assert!(shows_video(false, true), "last frame under the overlay");
        assert!(!shows_video(false, false));
    }

    #[test]
    fn only_a_closed_connection_is_a_presenter_that_ended() {
        assert!(presenter_ended(Some("connection lost: timed out")));
        assert!(!presenter_ended(Some(DECODER_STOPPED)));
        assert!(!presenter_ended(None), "the user's stop");
    }

    /// The window's per-session choices (pen, no video, minimum bitrate) go only through the
    /// shared `ChoiceSync`, so a reconnect sends them again. `app.rs` only compiles on
    /// Android, so this reads its source (desktop twin: `mirrorwire-app/src/gui/video.rs`).
    #[test]
    fn the_session_choices_go_through_the_shared_sync() {
        let code = include_str!("app.rs");
        for direct in [
            "Control::PenMode",
            "Control::VideoPaused",
            "Control::MinBitrate",
        ] {
            assert!(!code.contains(direct), "direct send of {direct}");
        }
        assert!(code.contains("self.choice_sync.sync("));
        assert!(code.matches("self.sync_choices(").count() >= 2);
    }

    /// The local pen dot is drawn from the input position through the shared helper, after the
    /// pen is sent, and does not read the presenter's cursor or a video frame.
    #[test]
    fn the_local_pen_dot_is_drawn_from_input_only() {
        let src = include_str!("app.rs");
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
