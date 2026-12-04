//! Can this PC present? Windows.Graphics.Capture with the cursor switch needs Windows 10
//! version 2004 (build 19041) (decision D28). The same exe runs as a viewer on older Windows 10,
//! so the answer is a runtime decision, never a build flag. Pure logic: the facts are read in
//! `sys/`.
//!
//! Version source: `RtlGetVersion` (ntdll). Unlike `GetVersionEx` it is not changed by
//! application-compatibility shims or a missing manifest, so it reports the real build. The
//! gate additionally checks that the OS really has the API we call
//! (`ApiInformation.IsPropertyPresent` for `GraphicsCaptureSession.IsCursorCaptureEnabled`) and
//! that `GraphicsCaptureSession.IsSupported()` is true: the build number is for the message,
//! the API checks are the truth.

use std::fmt;

/// The oldest Windows build that can present (Windows 10 2004).
pub const MIN_BUILD: u32 = 19041;

/// A Windows version as `RtlGetVersion` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinVersion {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
}

impl fmt::Display for WinVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{} build {}", self.major, self.minor, self.build)
    }
}

/// What the OS told us (all read in `sys/`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// `None` when `RtlGetVersion` failed (then only the API checks decide).
    pub version: Option<WinVersion>,
    /// `IsPropertyPresent(GraphicsCaptureSession, IsCursorCaptureEnabled)`.
    pub cursor_api: bool,
    /// `GraphicsCaptureSession::IsSupported()`.
    pub capture_supported: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentGate {
    /// This PC can capture its screen.
    Available,
    /// Windows is older than build 19041 (or lacks the capture API): viewer only.
    TooOld(Option<WinVersion>),
    /// The build is new enough but Windows says capture is not supported (e.g. no usable
    /// graphics adapter in this session).
    Unsupported,
    /// Not Windows (the Linux and macOS builds carry the same code as a stub).
    NotWindows,
}

impl PresentGate {
    pub fn available(self) -> bool {
        self == PresentGate::Available
    }

    /// The line shown in the window when the Presenter button is off; `None` when it is on.
    pub fn message(self) -> Option<String> {
        match self {
            PresentGate::Available | PresentGate::NotWindows => None,
            PresentGate::TooOld(v) => {
                let has = match v {
                    Some(v) => format!("this PC has build {}", v.build),
                    None => "this PC's Windows version could not be read".to_string(),
                };
                Some(format!(
                    "Sharing this PC's screen needs Windows 10 version 2004 (build {MIN_BUILD}) \
                     or newer ({has}). You can still use it as a viewer."
                ))
            }
            PresentGate::Unsupported => Some(
                "Windows says screen capture is not supported on this PC right now (it needs \
                 a graphics adapter and a normal desktop session). You can still use it as a \
                 viewer."
                    .to_string(),
            ),
        }
    }
}

/// Decide from the facts the OS reported.
pub fn gate_for(facts: Facts) -> PresentGate {
    let build_ok = facts.version.is_none_or(|v| v.build >= MIN_BUILD);
    if !build_ok || !facts.cursor_api {
        PresentGate::TooOld(facts.version)
    } else if !facts.capture_supported {
        PresentGate::Unsupported
    } else {
        PresentGate::Available
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(build: u32) -> Option<WinVersion> {
        Some(WinVersion {
            major: 10,
            minor: 0,
            build,
        })
    }

    fn facts(build: u32, cursor_api: bool, capture_supported: bool) -> Facts {
        Facts {
            version: v(build),
            cursor_api,
            capture_supported,
        }
    }

    #[test]
    fn the_gate_opens_at_19041_and_not_before() {
        assert_eq!(gate_for(facts(19041, true, true)), PresentGate::Available);
        assert_eq!(gate_for(facts(22631, true, true)), PresentGate::Available);
        assert_eq!(
            gate_for(facts(19040, true, true)),
            PresentGate::TooOld(v(19040))
        );
        assert_eq!(
            gate_for(facts(18363, false, true)),
            PresentGate::TooOld(v(18363))
        );
    }

    #[test]
    fn the_api_check_wins_over_the_build_number() {
        // A new build number but no cursor API: still too old.
        assert_eq!(
            gate_for(facts(22000, false, true)),
            PresentGate::TooOld(v(22000))
        );
        // An unreadable version is decided by the API checks alone.
        let unknown = Facts {
            version: None,
            cursor_api: true,
            capture_supported: true,
        };
        assert_eq!(gate_for(unknown), PresentGate::Available);
        let unknown_old = Facts {
            cursor_api: false,
            ..unknown
        };
        assert_eq!(gate_for(unknown_old), PresentGate::TooOld(None));
    }

    #[test]
    fn a_new_build_without_capture_support_is_not_called_too_old() {
        let g = gate_for(facts(22631, true, false));
        assert_eq!(g, PresentGate::Unsupported);
        assert!(!g.message().unwrap_or_default().contains("2004"));
    }

    #[test]
    fn the_message_names_both_builds_and_keeps_the_viewer() {
        let msg = gate_for(facts(18363, true, true))
            .message()
            .unwrap_or_default();
        assert_eq!(
            msg,
            "Sharing this PC's screen needs Windows 10 version 2004 (build 19041) or newer \
             (this PC has build 18363). You can still use it as a viewer."
        );
        let unknown = gate_for(Facts {
            version: None,
            cursor_api: false,
            capture_supported: false,
        })
        .message()
        .unwrap_or_default();
        assert!(unknown.contains("could not be read"), "{unknown}");
        assert_eq!(PresentGate::Available.message(), None);
        assert!(!PresentGate::NotWindows.available());
        assert_eq!(PresentGate::NotWindows.message(), None);
    }
}
