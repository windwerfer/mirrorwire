//! What each capture start attempt asks ScreenCaptureKit for, and when a failed start is
//! retried. Pure logic (tested on every platform); `sys.rs` applies the result.
//!
//! Attempt 1 is the normal picture (sRGB output, capped at the default size). If the system
//! refuses it with `SCStreamErrorFailedToStart` (-3802) the one retry uses the most
//! conservative settings that are still useful; any other failure except the permission
//! answer is retried once without sRGB (the previous behaviour).

use crate::size::{capture_size, frame_interval};

/// `SCStreamErrorFailedToStart` (Apple: "an error message that indicates the stream failed to
/// start").
pub const FAILED_TO_START: i64 = -3802;
/// `SCStreamErrorUserDeclined`.
pub const USER_DECLINED: i64 = -3801;
/// `kCVPixelFormatType_32BGRA`.
pub const PIXEL_FORMAT_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
/// Widest picture of the conservative retry.
pub const CONSERVATIVE_CAP: (u32, u32) = (1920, 1080);
/// Frame rate ceiling of the conservative retry.
pub const CONSERVATIVE_FPS: u32 = 60;

/// Which settings an attempt uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attempt {
    /// sRGB output, normal size.
    Standard,
    /// Normal size, the system's own colour space.
    PlainColour,
    /// BGRA, at most 1920x1080 and 60 fps, default colour settings.
    Conservative,
}

impl Attempt {
    pub fn name(self) -> &'static str {
        match self {
            Attempt::Standard => "standard (sRGB)",
            Attempt::PlainColour => "plain colour space",
            Attempt::Conservative => "conservative",
        }
    }
}

/// Every value set on the `SCStreamConfiguration` (and logged on failure).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartConfig {
    pub width: u32,
    pub height: u32,
    pub pixel_format: u32,
    /// `minimumFrameInterval` as `CMTime` value / timescale.
    pub interval: (i64, i32),
    pub shows_cursor: bool,
    pub scales_to_fit: bool,
    /// `colorSpaceName` = sRGB; otherwise left at the system default.
    pub srgb: bool,
}

impl StartConfig {
    /// One line with every field, for the log. `queue_depth` is what the configuration object
    /// reported after setup (we never set it, so it is the system default).
    pub fn describe(&self, queue_depth: i64) -> String {
        format!(
            "{}x{} pixelFormat '{}' minimumFrameInterval {}/{} showsCursor {} scalesToFit {} \
             colorSpace {} queueDepth {} (system default)",
            self.width,
            self.height,
            fourcc(self.pixel_format),
            self.interval.0,
            self.interval.1,
            self.shows_cursor,
            self.scales_to_fit,
            if self.srgb { "sRGB" } else { "system default" },
            queue_depth,
        )
    }
}

fn fourcc(v: u32) -> String {
    v.to_be_bytes()
        .iter()
        .map(|b| {
            if b.is_ascii_graphic() {
                char::from(*b)
            } else {
                '?'
            }
        })
        .collect()
}

/// The configuration for `attempt` on a display of `native` pixels.
pub fn config_for(
    attempt: Attempt,
    native: (u32, u32),
    cap: Option<(u32, u32)>,
    fps: u32,
    shows_cursor: bool,
) -> StartConfig {
    let (size, fps) = match attempt {
        Attempt::Conservative => (
            capture_size(native, Some(CONSERVATIVE_CAP)),
            fps.min(CONSERVATIVE_FPS),
        ),
        _ => (capture_size(native, cap), fps),
    };
    StartConfig {
        width: size.0,
        height: size.1,
        pixel_format: PIXEL_FORMAT_BGRA,
        interval: frame_interval(fps),
        shows_cursor,
        scales_to_fit: true,
        srgb: attempt == Attempt::Standard,
    }
}

/// True when the system refused to start the capture on every attempt that ran, always with
/// `SCStreamErrorFailedToStart`, and a retry really happened (two or more attempts). Then the
/// configuration is not the cause and the window must not blame the permission.
pub fn refused_on_every_attempt(codes: &[Option<i64>]) -> bool {
    codes.len() >= 2 && codes.iter().all(|c| *c == Some(FAILED_TO_START))
}

/// The attempt to make after `done` failed with `code`, or `None` to give up. At most one retry;
/// the permission answer (-3801) is never retried (a new grant needs a restart).
pub fn next_attempt(done: Attempt, code: Option<i64>) -> Option<Attempt> {
    if done != Attempt::Standard || code == Some(USER_DECLINED) {
        return None;
    }
    Some(if code == Some(FAILED_TO_START) {
        Attempt::Conservative
    } else {
        Attempt::PlainColour
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_is_srgb_at_the_default_cap() {
        let c = config_for(Attempt::Standard, (5120, 2880), None, 60, true);
        assert_eq!((c.width, c.height), (2560, 1440));
        assert!(c.srgb && c.shows_cursor && c.scales_to_fit);
        assert_eq!(c.pixel_format, PIXEL_FORMAT_BGRA);
        assert_eq!(c.interval, (1, 60));
    }

    #[test]
    fn conservative_is_even_at_most_1920_wide_60fps_default_colour() {
        let c = config_for(Attempt::Conservative, (5120, 2880), None, 120, false);
        assert_eq!((c.width, c.height), (1920, 1080));
        assert!(!c.srgb);
        assert_eq!(c.interval, (1, 60));
        let odd = config_for(Attempt::Conservative, (2879, 1799), None, 30, true);
        assert!(odd.width <= 1920 && odd.width.is_multiple_of(2) && odd.height.is_multiple_of(2));
        assert_eq!(odd.interval, (1, 30));
        // Never an upscale.
        let small = config_for(Attempt::Conservative, (1280, 800), None, 60, true);
        assert_eq!((small.width, small.height), (1280, 800));
    }

    #[test]
    fn plain_colour_keeps_the_size_and_drops_srgb() {
        let c = config_for(Attempt::PlainColour, (5120, 2880), None, 60, true);
        assert_eq!((c.width, c.height), (2560, 1440));
        assert!(!c.srgb);
    }

    #[test]
    fn retry_decision() {
        assert_eq!(
            next_attempt(Attempt::Standard, Some(FAILED_TO_START)),
            Some(Attempt::Conservative)
        );
        assert_eq!(
            next_attempt(Attempt::Standard, Some(-1)),
            Some(Attempt::PlainColour)
        );
        assert_eq!(
            next_attempt(Attempt::Standard, None),
            Some(Attempt::PlainColour)
        );
        assert_eq!(next_attempt(Attempt::Standard, Some(USER_DECLINED)), None);
        // Only one retry, whatever failed.
        assert_eq!(
            next_attempt(Attempt::Conservative, Some(FAILED_TO_START)),
            None
        );
        assert_eq!(
            next_attempt(Attempt::PlainColour, Some(FAILED_TO_START)),
            None
        );
    }

    #[test]
    fn refused_only_when_every_attempt_gave_3802() {
        let f = Some(FAILED_TO_START);
        assert!(refused_on_every_attempt(&[f, f]));
        assert!(!refused_on_every_attempt(&[f]));
        assert!(!refused_on_every_attempt(&[]));
        assert!(!refused_on_every_attempt(&[f, Some(-1)]));
        assert!(!refused_on_every_attempt(&[f, None]));
        assert!(!refused_on_every_attempt(&[Some(-1), f]));
        assert!(!refused_on_every_attempt(&[f, Some(USER_DECLINED)]));
    }

    #[test]
    fn the_description_names_every_field() {
        let d = config_for(Attempt::Standard, (1920, 1080), None, 60, true).describe(8);
        for part in [
            "1920x1080",
            "'BGRA'",
            "1/60",
            "showsCursor true",
            "sRGB",
            "queueDepth 8",
        ] {
            assert!(d.contains(part), "{d}");
        }
    }
}
