//! Can this Mac present? ScreenCaptureKit exists from macOS 12.3 (decision D27). The binary
//! itself runs on older systems (10.13 x86_64, 11 arm64) as a viewer, so the answer is a runtime
//! decision, never a build flag. Pure logic: the OS version is read in `sys.rs`.

use std::fmt;

/// A macOS version as reported by `NSProcessInfo.operatingSystemVersion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MacVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl MacVersion {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// A process built against an old SDK sees macOS 11 and later as "10.16". Ours is not, but
    /// the mapping costs nothing and keeps the gate right if that ever changes.
    fn normalised(self) -> Self {
        if self.major == 10 && self.minor >= 16 {
            Self::new(11, self.minor - 16, self.patch)
        } else {
            self
        }
    }
}

impl fmt::Display for MacVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.patch == 0 {
            write!(f, "{}.{}", self.major, self.minor)
        } else {
            write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
        }
    }
}

/// The first macOS with ScreenCaptureKit.
pub const MIN_PRESENT: MacVersion = MacVersion::new(12, 3, 0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentGate {
    /// This Mac can capture its screen.
    Available,
    /// macOS is older than 12.3: viewer only.
    TooOld(MacVersion),
    /// Not a Mac (the Linux and Windows builds carry the same code as a stub).
    NotMacos,
}

impl PresentGate {
    pub fn available(self) -> bool {
        self == PresentGate::Available
    }

    /// The line shown in the window when the Presenter button is off; `None` when it is on.
    pub fn message(self) -> Option<String> {
        match self {
            PresentGate::Available => None,
            PresentGate::TooOld(v) => Some(format!(
                "Sharing this Mac's screen needs macOS {MIN_PRESENT} or newer (this Mac has \
                 macOS {v}). You can still use it as a viewer."
            )),
            PresentGate::NotMacos => None,
        }
    }
}

/// Decide from the version the OS reported.
pub fn gate_for(version: MacVersion) -> PresentGate {
    let version = version.normalised();
    if version >= MIN_PRESENT {
        PresentGate::Available
    } else {
        PresentGate::TooOld(version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_opens_at_12_3_and_not_before() {
        assert_eq!(gate_for(MacVersion::new(12, 3, 0)), PresentGate::Available);
        assert_eq!(gate_for(MacVersion::new(12, 3, 1)), PresentGate::Available);
        assert_eq!(gate_for(MacVersion::new(13, 7, 8)), PresentGate::Available);
        assert_eq!(gate_for(MacVersion::new(15, 0, 0)), PresentGate::Available);
        let old = MacVersion::new(12, 2, 1);
        assert_eq!(gate_for(old), PresentGate::TooOld(old));
        let high_sierra = MacVersion::new(10, 13, 6);
        assert_eq!(gate_for(high_sierra), PresentGate::TooOld(high_sierra));
        let big_sur = MacVersion::new(11, 7, 10);
        assert_eq!(gate_for(big_sur), PresentGate::TooOld(big_sur));
    }

    #[test]
    fn an_old_sdk_report_of_10_16_is_macos_11() {
        // 10.16 is macOS 11.0 as an old-SDK process sees it: too old for ScreenCaptureKit.
        assert_eq!(
            gate_for(MacVersion::new(10, 16, 0)),
            PresentGate::TooOld(MacVersion::new(11, 0, 0))
        );
    }

    #[test]
    fn the_message_names_both_versions_and_keeps_the_viewer() {
        let msg = gate_for(MacVersion::new(10, 13, 6))
            .message()
            .unwrap_or_default();
        assert!(msg.contains("macOS 12.3 or newer"), "{msg}");
        assert!(msg.contains("macOS 10.13.6"), "{msg}");
        assert!(msg.contains("viewer"), "{msg}");
        assert_eq!(PresentGate::Available.message(), None);
        assert!(!PresentGate::NotMacos.available());
    }
}
