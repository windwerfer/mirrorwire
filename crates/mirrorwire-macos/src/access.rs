//! Screen Recording permission (TCC) as the window explains it. The system calls live in
//! `sys.rs`; this maps what they report to a state and a readable message (AGENTS.md 1.8: a
//! failure must be visible in the GUI, with the next step named).

/// What ScreenCaptureKit said when the stream or the content query failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SckFailure {
    /// `SCStreamErrorUserDeclined`: the user (or the system) refused the capture.
    UserDeclined,
    /// The system refused to start the capture (`-3802`) on every attempt, including the
    /// conservative retry; carries the real error text. Not a permission problem.
    StartRefused(String),
    /// Anything else; the text is the system's own description.
    Other(String),
}

/// Where the Screen Recording permission stands for this process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenAccess {
    /// Permitted and capturing works.
    Granted,
    /// Not granted yet. The system alert has been shown (once), or was shown earlier.
    NotGranted,
    /// Granted in System Settings, but this running process still cannot capture: macOS only
    /// applies a new Screen Recording grant to a process started afterwards.
    NeedsRestart,
    /// Permission looks fine but the capture still failed; carries the system's text.
    CaptureFailed(String),
    /// Every start attempt, including the conservative retry, was refused with `-3802`.
    /// Typically unsupported or patched hardware; carries the real error text.
    StartRefused(String),
}

/// Combine the (non-prompting) preflight answer with what the first capture attempt returned.
///
/// `preflight` is `CGPreflightScreenCaptureAccess()`; `failure` is the ScreenCaptureKit error
/// of the content query or the stream start, if there was one.
pub fn access_from(preflight: bool, failure: Option<SckFailure>) -> ScreenAccess {
    match (preflight, failure) {
        (false, _) => ScreenAccess::NotGranted,
        (true, None) => ScreenAccess::Granted,
        (true, Some(SckFailure::UserDeclined)) => ScreenAccess::NeedsRestart,
        (true, Some(SckFailure::Other(text))) => ScreenAccess::CaptureFailed(text),
        (true, Some(SckFailure::StartRefused(text))) => ScreenAccess::StartRefused(text),
    }
}

impl ScreenAccess {
    /// Text for the presenter window; `None` when all is well.
    pub fn message(&self) -> Option<String> {
        self.message_with_log("~/Library/Logs/MirrorWire/mirrorwire.log")
    }

    /// As [`message`](Self::message), naming `log` as the file with the details.
    pub fn message_with_log(&self, log: &str) -> Option<String> {
        match self {
            ScreenAccess::Granted => None,
            ScreenAccess::NotGranted => Some(
                "MirrorWire needs Screen Recording permission. Open System Settings > Privacy & \
                 Security > Screen Recording, switch MirrorWire on, then quit and reopen \
                 MirrorWire."
                    .to_string(),
            ),
            ScreenAccess::NeedsRestart => Some(
                "Screen Recording is switched on for MirrorWire, but macOS only applies it to \
                 an app that starts afterwards. Quit and reopen MirrorWire, then press \
                 Presenter again. If it still fails, switch MirrorWire off and on again in \
                 System Settings > Privacy & Security > Screen Recording."
                    .to_string(),
            ),
            // Preflight says the permission is granted, so do not blame it: show the real error.
            ScreenAccess::CaptureFailed(text) => Some(format!(
                "The screen capture could not start: {text}. macOS reports Screen Recording as \
                 granted, so this is probably not a permission problem. Details are in the log: \
                 {log}"
            )),
            ScreenAccess::StartRefused(text) => Some(format!(
                "Screen capture could not start on this Mac: {text}. macOS refused to start it \
                 even with the most conservative settings, although Screen Recording is \
                 granted. This can happen on unsupported or patched hardware, for example a Mac \
                 patched with OpenCore Legacy Patcher, which MirrorWire does not support. \
                 Details are in the log: {log}"
            )),
        }
    }

    pub fn is_granted(&self) -> bool {
        *self == ScreenAccess::Granted
    }
}

/// A wait for the first captured frame that ran out: say why that is probably the case.
pub fn no_frames_message(seconds: u64) -> String {
    format!(
        "No screen picture arrived within {seconds} s. Check System Settings > Privacy & \
         Security > Screen Recording (MirrorWire must be on; then quit and reopen MirrorWire), \
         and that the display is awake."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_preflight_means_not_granted_whatever_the_stream_said() {
        assert_eq!(access_from(false, None), ScreenAccess::NotGranted);
        assert_eq!(
            access_from(false, Some(SckFailure::UserDeclined)),
            ScreenAccess::NotGranted
        );
        assert_eq!(
            access_from(false, Some(SckFailure::Other("x".into()))),
            ScreenAccess::NotGranted
        );
    }

    #[test]
    fn refused_start_with_permission_granted_is_not_a_permission_message() {
        assert_eq!(
            access_from(true, Some(SckFailure::StartRefused("t".into()))),
            ScreenAccess::StartRefused("t".into())
        );
        assert_eq!(
            access_from(false, Some(SckFailure::StartRefused("t".into()))),
            ScreenAccess::NotGranted
        );
    }

    #[test]
    fn granted_and_declined_after_the_grant_needs_a_restart() {
        assert_eq!(access_from(true, None), ScreenAccess::Granted);
        assert_eq!(
            access_from(true, Some(SckFailure::UserDeclined)),
            ScreenAccess::NeedsRestart
        );
        assert_eq!(
            access_from(true, Some(SckFailure::Other("boom".into()))),
            ScreenAccess::CaptureFailed("boom".into())
        );
    }

    #[test]
    fn every_problem_state_has_a_message_that_names_the_next_step() {
        assert_eq!(ScreenAccess::Granted.message(), None);
        let not = ScreenAccess::NotGranted.message().unwrap_or_default();
        assert!(
            not.contains("Screen Recording") && not.contains("quit and reopen"),
            "{not}"
        );
        let restart = ScreenAccess::NeedsRestart.message().unwrap_or_default();
        assert!(restart.contains("Quit and reopen"), "{restart}");
        let failed = ScreenAccess::CaptureFailed("stream broke".into())
            .message()
            .unwrap_or_default();
        assert!(
            failed.contains("stream broke") && failed.contains("Details are in the log"),
            "{failed}"
        );
        assert!(!failed.contains("quit and reopen"), "{failed}");
        let with = ScreenAccess::CaptureFailed("x".into())
            .message_with_log("/tmp/a.log")
            .unwrap_or_default();
        assert!(with.ends_with("/tmp/a.log"), "{with}");
        let refused = ScreenAccess::StartRefused("Stream failed to start (code -3802)".into())
            .message_with_log("/tmp/a.log")
            .unwrap_or_default();
        for part in [
            "could not start on this Mac",
            "unsupported or patched hardware",
            "OpenCore Legacy Patcher",
            "-3802",
            "/tmp/a.log",
        ] {
            assert!(refused.contains(part), "{refused}");
        }
        assert!(!refused.contains("System Settings"), "{refused}");
        assert!(!refused.contains("quit and reopen"), "{refused}");
        assert!(no_frames_message(5).contains("5 s"));
    }
}
