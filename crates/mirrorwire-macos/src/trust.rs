//! Accessibility permission for pen and remote keys (M2, plan section 5.2): the policy and the
//! messages. The system calls are in `sys.rs`; here is only what to do with their answers.
//!
//! The permission is asked for on the first pen/key use of a run, never at startup, so a
//! view-only user is never asked. While it is missing, input is dropped, not queued (a click
//! that arrives ten seconds late is worse than none).

use std::sync::Arc;
use std::time::{Duration, Instant};

/// Receives the window line about input (`Some` = show it, `None` = clear it). Must not block.
pub type ProblemSink = Arc<dyn Fn(Option<String>) + Send + Sync>;

/// How long a "trusted" answer is reused before asking the system again (revocation shows up
/// within this time).
pub const TRUSTED_RECHECK: Duration = Duration::from_secs(1);
/// How long a "not trusted" answer is reused: short, so a grant in System Settings takes
/// effect almost at once without calling the system 120 times a second.
pub const UNTRUSTED_RECHECK: Duration = Duration::from_millis(500);

/// What to do with one input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Check {
    /// Deliver the input (`true`) or drop it.
    pub deliver: bool,
    /// Show the system's Accessibility prompt now (first untrusted use in this run only).
    pub prompt_now: bool,
    /// The permission state changed since the last check (or was learned for the first time):
    /// update the window message (`Some(false)` = show it, `Some(true)` = clear it).
    pub changed_to: Option<bool>,
}

#[derive(Debug, Default)]
pub struct InputGate {
    last: Option<(Instant, bool)>,
    prompted: bool,
    dropped: u64,
}

impl InputGate {
    /// Decide for one input at `now`. `is_trusted` asks the system (only when the cached
    /// answer is stale).
    pub fn check(&mut self, now: Instant, is_trusted: impl FnOnce() -> bool) -> Check {
        let (trusted, changed_to) = match self.last {
            Some((at, t)) if now.saturating_duration_since(at) < recheck(t) => (t, None),
            previous => {
                let t = is_trusted();
                self.last = Some((now, t));
                let changed = previous.map(|(_, p)| p) != Some(t);
                (t, changed.then_some(t))
            }
        };
        let prompt_now = !trusted && !std::mem::replace(&mut self.prompted, true);
        if !trusted {
            self.dropped += 1;
        }
        Check {
            deliver: trusted,
            prompt_now,
            changed_to,
        }
    }

    /// Inputs dropped so far because the permission was missing.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

fn recheck(trusted: bool) -> Duration {
    if trusted {
        TRUSTED_RECHECK
    } else {
        UNTRUSTED_RECHECK
    }
}

/// The window line while Accessibility is missing (AGENTS.md 1.8).
pub const NOT_TRUSTED_MESSAGE: &str =
    "Pen and remote keys need the Accessibility permission. Open System Settings > Privacy & \
     Security > Accessibility and switch MirrorWire on. If it is already on and input still \
     does not arrive, quit and reopen MirrorWire (macOS can apply the permission only to an \
     app that starts afterwards). A new, ad-hoc signed MirrorWire build can reset this \
     permission: switch it off and on again after an update. Video keeps working without it; \
     pen and key input is dropped until then.";

/// The window line when the captured display cannot be mapped any more.
pub const DISPLAY_GONE_MESSAGE: &str =
    "Pen input is paused: the captured display is no longer available (unplugged or asleep). \
     It resumes when the display is back.";

#[cfg(test)]
mod tests {
    use super::*;

    fn t(secs_ms: u64) -> Instant {
        // A fixed base so tests use exact offsets.
        static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *BASE.get_or_init(Instant::now) + Duration::from_millis(secs_ms)
    }

    #[test]
    fn untrusted_drops_and_prompts_exactly_once() {
        let mut g = InputGate::default();
        let a = g.check(t(0), || false);
        assert!(!a.deliver && a.prompt_now && a.changed_to == Some(false));
        let b = g.check(t(10), || panic!("cached answer must be reused"));
        assert!(!b.deliver && !b.prompt_now && b.changed_to.is_none());
        // Stale and still untrusted: asks the system again, no second prompt, no change.
        let c = g.check(t(600), || false);
        assert!(!c.deliver && !c.prompt_now && c.changed_to.is_none());
        assert_eq!(g.dropped(), 3);
    }

    #[test]
    fn granting_clears_the_message_and_delivers() {
        let mut g = InputGate::default();
        g.check(t(0), || false);
        let ok = g.check(t(600), || true);
        assert!(ok.deliver && !ok.prompt_now && ok.changed_to == Some(true));
        assert_eq!(g.dropped(), 1);
    }

    #[test]
    fn first_use_with_permission_never_prompts() {
        let mut g = InputGate::default();
        let a = g.check(t(0), || true);
        assert!(a.deliver && !a.prompt_now);
        assert_eq!(a.changed_to, Some(true));
    }

    #[test]
    fn revocation_is_noticed_after_the_recheck_time() {
        let mut g = InputGate::default();
        g.check(t(0), || true);
        assert!(g.check(t(900), || panic!("still cached")).deliver);
        let gone = g.check(t(1001), || false);
        assert!(!gone.deliver && gone.changed_to == Some(false));
        // It was never prompted before, so the prompt shows now (first untrusted use).
        assert!(gone.prompt_now);
    }

    #[test]
    fn messages_name_the_settings_path_restart_and_signature_reset() {
        let m = NOT_TRUSTED_MESSAGE;
        for needle in [
            "System Settings",
            "Privacy & Security",
            "Accessibility",
            "quit and reopen",
            "ad-hoc",
            "Video keeps working",
        ] {
            assert!(m.contains(needle), "missing {needle:?}");
        }
        assert!(DISPLAY_GONE_MESSAGE.contains("display"));
    }
}
