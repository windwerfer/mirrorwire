//! Limits and bookkeeping for the remote input a viewer sends (protocol 15), applied on the
//! presenter's control reader before anything reaches the injector. A paired viewer is
//! trusted, but a stuck or hostile one must not flood the presenter's keyboard, pin a key
//! down for ever or press unbounded keys (AGENTS.md rule 1.9).

use mirrorwire_proto::control::PointerPhase;
use mirrorwire_proto::input::{HidKey, KeyPhase, PointerButton, TypedText, MAX_HELD_KEYS};
use std::time::{Duration, Instant};

/// A budget per second, counted in one-second windows.
#[derive(Default)]
struct Window {
    start: Option<Instant>,
    count: u32,
}

impl Window {
    /// Count one event; `false` once `limit` events happened in this second.
    fn take(&mut self, now: Instant, limit: u32) -> bool {
        match self.start {
            Some(t) if now.duration_since(t) < Duration::from_secs(1) => {}
            _ => {
                self.start = Some(now);
                self.count = 0;
            }
        }
        self.count = self.count.saturating_add(1);
        self.count <= limit
    }
}

/// Everything one viewer holds down on the presenter, plus the key and scroll rate limits.
/// `key` and `scroll` return whether the event may go on; releases are never refused (a key
/// stuck down is worse than a burst of ups, and an up without a down is dropped by the
/// injectors, which only release what they pressed).
#[derive(Default)]
pub struct InputGate {
    key_downs: Window,
    scrolls: Window,
    texts: Window,
    /// Characters accepted in the current `texts` window.
    text_chars: u32,
    held_keys: Vec<HidKey>,
    held_buttons: Vec<PointerButton>,
    /// Refused or invalid events, for the log line.
    pub refused: u64,
}

impl InputGate {
    /// Key presses per second (typing at 20 keys/s is fast; shortcuts add a few modifiers).
    pub const KEY_DOWNS_PER_SECOND: u32 = 60;
    /// Scroll messages per second (the viewer sends at most about 60).
    pub const SCROLLS_PER_SECOND: u32 = 60;
    /// `text` messages per second (protocol 16): a soft keyboard sends one per word or tap.
    pub const TEXTS_PER_SECOND: u32 = 20;
    /// Typed characters per second over all `text` messages (fast typing is about 15; a
    /// swiped word or a paste arrives at once, so the budget is a few messages' worth).
    pub const TEXT_CHARS_PER_SECOND: u32 = 256;

    /// A key event from the wire. `None`: drop it (unknown usage, too many keys held, rate
    /// exceeded); `Some` is the validated key.
    pub fn key(&mut self, phase: KeyPhase, usage: u8, now: Instant) -> Option<HidKey> {
        let Some(key) = HidKey::new(usage) else {
            self.refused += 1;
            return None;
        };
        match phase {
            KeyPhase::Up => {
                self.held_keys.retain(|k| *k != key);
                Some(key)
            }
            KeyPhase::Down => {
                if !self.key_downs.take(now, Self::KEY_DOWNS_PER_SECOND) {
                    self.refused += 1;
                    return None;
                }
                if !self.held_keys.contains(&key) {
                    if self.held_keys.len() >= MAX_HELD_KEYS {
                        self.refused += 1;
                        return None;
                    }
                    self.held_keys.push(key);
                }
                Some(key)
            }
        }
    }

    /// Whether a scroll message may go on.
    pub fn scroll(&mut self, now: Instant) -> bool {
        let ok = self.scrolls.take(now, Self::SCROLLS_PER_SECOND);
        if !ok {
            self.refused += 1;
        }
        ok
    }

    /// A `text` message from the wire (protocol 16). `None`: drop it (empty, too long, a
    /// character that is not allowed, or over the per-second message or character budget);
    /// the budget is only spent by messages that pass the content checks.
    pub fn text(&mut self, text: &str, now: Instant) -> Option<TypedText> {
        let Some(typed) = TypedText::new(text) else {
            self.refused += 1;
            return None;
        };
        if !self.texts.take(now, Self::TEXTS_PER_SECOND) {
            self.refused += 1;
            return None;
        }
        // `take` restarts the window; its count of one marks the first message of a second.
        if self.texts.count == 1 {
            self.text_chars = 0;
        }
        let chars = typed.chars() as u32;
        if self.text_chars.saturating_add(chars) > Self::TEXT_CHARS_PER_SECOND {
            self.refused += 1;
            return None;
        }
        self.text_chars += chars;
        Some(typed)
    }

    /// Note a pointer button edge that passed the pointer gate.
    pub fn button(&mut self, phase: PointerPhase, button: PointerButton) {
        match phase {
            PointerPhase::Down => {
                if !self.held_buttons.contains(&button) {
                    self.held_buttons.push(button);
                }
            }
            PointerPhase::Up => self.held_buttons.retain(|b| *b != button),
            PointerPhase::Move => {}
        }
    }

    /// Does the viewer still hold anything down (so the injector must be told to release)?
    pub fn anything_held(&self) -> bool {
        !self.held_keys.is_empty() || !self.held_buttons.is_empty()
    }

    pub fn held_keys(&self) -> usize {
        self.held_keys.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u8 = 0x04;

    #[test]
    fn unknown_usages_are_dropped_and_counted() {
        let mut g = InputGate::default();
        let t = Instant::now();
        for usage in [0, 1, 3, 0x66, 0x68, 0xA5, 0xDF, 0xE8, 0xFF] {
            assert_eq!(g.key(KeyPhase::Down, usage, t), None, "{usage:#x}");
        }
        assert_eq!(g.refused, 9);
        assert!(!g.anything_held());
        assert_eq!(g.key(KeyPhase::Down, A, t), HidKey::new(A));
    }

    #[test]
    fn key_presses_are_rate_limited_but_releases_never() {
        let mut g = InputGate::default();
        let t0 = Instant::now();
        let allowed = (0..500)
            .filter(|i| {
                let usage = 0x04 + (i % 10) as u8;
                let ok = g.key(KeyPhase::Down, usage, t0).is_some();
                g.key(KeyPhase::Up, usage, t0);
                ok
            })
            .count();
        assert_eq!(allowed, InputGate::KEY_DOWNS_PER_SECOND as usize);
        assert!(g
            .key(KeyPhase::Down, A, t0 + Duration::from_millis(1001))
            .is_some());
        assert!((0..500).all(|_| g.key(KeyPhase::Up, A, t0).is_some()));
    }

    #[test]
    fn no_more_than_the_held_cap_and_a_release_frees_a_slot() {
        let mut g = InputGate::default();
        // Spread over seconds so the rate limit is not what stops it.
        let mut t = Instant::now();
        for i in 0..MAX_HELD_KEYS as u8 {
            t += Duration::from_secs(2);
            assert!(g.key(KeyPhase::Down, 0x04 + i, t).is_some());
        }
        assert_eq!(g.held_keys(), MAX_HELD_KEYS);
        t += Duration::from_secs(2);
        assert_eq!(
            g.key(KeyPhase::Down, 0x30, t),
            None,
            "the 17th key is refused"
        );
        // A repeated press of a key already held is not a new key.
        assert!(g.key(KeyPhase::Down, 0x04, t).is_some());
        g.key(KeyPhase::Up, 0x04, t);
        assert!(g.key(KeyPhase::Down, 0x30, t).is_some());
    }

    #[test]
    fn scroll_is_rate_limited() {
        let mut g = InputGate::default();
        let t0 = Instant::now();
        assert_eq!(
            (0..500).filter(|_| g.scroll(t0)).count(),
            InputGate::SCROLLS_PER_SECOND as usize
        );
        assert!(g.scroll(t0 + Duration::from_millis(1001)));
    }

    #[test]
    fn held_state_follows_downs_and_ups() {
        let mut g = InputGate::default();
        let t = Instant::now();
        assert!(!g.anything_held());
        g.key(KeyPhase::Down, 0xE0, t);
        assert!(g.anything_held());
        g.key(KeyPhase::Up, 0xE0, t);
        assert!(!g.anything_held());
        g.button(PointerPhase::Down, PointerButton::Right);
        g.button(PointerPhase::Move, PointerButton::Left);
        assert!(g.anything_held());
        g.button(PointerPhase::Up, PointerButton::Right);
        assert!(!g.anything_held());
    }

    #[test]
    fn text_is_validated_and_rate_limited_by_messages_and_characters() {
        let mut g = InputGate::default();
        let t0 = Instant::now();
        for bad in ["", "a\0", "\x1b[0m", &"x".repeat(65)] {
            assert!(g.text(bad, t0).is_none(), "{bad:?}");
        }
        assert_eq!(g.refused, 4);
        // Bad messages do not use up the budget.
        let ok = (0..500).filter(|_| g.text("ä", t0).is_some()).count();
        assert_eq!(ok, InputGate::TEXTS_PER_SECOND as usize);
        assert!(g.text("ä", t0 + Duration::from_millis(1001)).is_some());
        // Character budget: full 64-character messages stop after 256 characters.
        let full = "a".repeat(64);
        let t1 = t0 + Duration::from_secs(5);
        let ok = (0..10).filter(|_| g.text(&full, t1).is_some()).count();
        assert_eq!(ok, 4);
        assert!(g.text("a", t1).is_none());
        assert!(g.text(&full, t1 + Duration::from_millis(1001)).is_some());
        assert!(!g.anything_held(), "text holds nothing");
    }
}
