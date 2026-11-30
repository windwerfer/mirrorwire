//! "Pen only" for the viewers' pen mode: which touches may reach the viewer's UI, so a palm or
//! finger resting on the glass cannot move the presenter's cursor, click or start a stroke while
//! the stylus writes. One copy of the rule; the Android viewer asks it from a hook in its winit
//! (every Android `MotionEvent` pointer has a tool type). No network format involved.
//!
//! A touch's fate is decided when it starts and kept until it ends, so a finger that was
//! ignored never half-appears later (when the filter is switched off mid-touch) and a finger
//! that was forwarded is ended cleanly when the filter is switched on mid-touch ([`Release`]).

use std::collections::{HashMap, HashSet};

/// Where a pointer is in its life (the Android `MotionEvent` actions, reduced).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Start,
    Move,
    End,
    Cancel,
}

/// A forwarded finger that must be ended now: the viewer delivers a touch-up at `(x, y)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Release {
    pub id: u64,
    pub x: f32,
    pub y: f32,
}

/// What to do with one pointer event.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Verdict {
    /// Deliver the event itself.
    pub pass: bool,
    /// Deliver these touch-ups first (fingers forwarded before the filter was switched on).
    pub release: Vec<Release>,
}

/// More pointers than any screen has; a hostile or buggy event stream cannot grow the tables
/// beyond this.
const MAX_TRACKED: usize = 64;

#[derive(Debug, Default)]
pub struct PenOnlyFilter {
    enabled: bool,
    /// Fingers (or mice) still allowed to start a touch here: `(left, top, right, bottom)` in
    /// the event's own unit. The viewer's corner buttons: with the pen missing there must still
    /// be a way to reach the menu and switch this off.
    free_zone: Option<(f32, f32, f32, f32)>,
    /// Forwarded touches that are not a pen: last position, and whether they started in the
    /// free zone (those are never released by the rule).
    forwarded_other: HashMap<u64, (f32, f32, bool)>,
    /// Forwarded pen touches (never released by the filter).
    forwarded_pen: HashSet<u64>,
    /// Touches dropped at their start, until they end.
    ignored: HashSet<u64>,
}

impl PenOnlyFilter {
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Switch the rule on or off. Returns whether a non-pen touch is being forwarded right
    /// now: the viewer must then release its presenter button (`PenSampler::cancel`); the
    /// touch itself is ended by the next [`Verdict::release`].
    pub fn set_enabled(&mut self, on: bool) -> bool {
        self.enabled = on;
        on && self.forwarded_other.values().any(|t| !t.2)
    }

    /// The area where a non-pen touch may still start (`None`: nowhere).
    pub fn set_free_zone(&mut self, zone: Option<(f32, f32, f32, f32)>) {
        self.free_zone = zone;
    }

    /// Should hover (no contact) from this tool be delivered?
    pub fn hover(&self, pen: bool) -> bool {
        !self.enabled || pen
    }

    /// One touch event of pointer `id` at `(x, y)`; `pen` is true for a stylus or its eraser.
    pub fn touch(&mut self, id: u64, pen: bool, edge: Edge, x: f32, y: f32) -> Verdict {
        if self.forwarded_other.len() + self.forwarded_pen.len() + self.ignored.len() > MAX_TRACKED
        {
            // Lost track (events were dropped somewhere): start over rather than leak.
            self.forwarded_other.clear();
            self.forwarded_pen.clear();
            self.ignored.clear();
        }
        let ends = matches!(edge, Edge::End | Edge::Cancel);
        // Already decided?
        if self.ignored.contains(&id) {
            if ends {
                self.ignored.remove(&id);
            }
            return Verdict::default();
        }
        let mut release = Vec::new();
        // Fingers forwarded before the rule came on are ended once, at their last position.
        if self.enabled {
            let stale: Vec<u64> = self
                .forwarded_other
                .iter()
                .filter(|(_, t)| !t.2)
                .map(|(k, _)| *k)
                .collect();
            for other in stale {
                if let Some((x, y, _)) = self.forwarded_other.remove(&other) {
                    release.push(Release { id: other, x, y });
                    if other != id || !ends {
                        self.ignored.insert(other);
                    }
                }
            }
            if release.iter().any(|r| r.id == id) {
                // This very event belongs to a finger just released: it is dropped.
                return Verdict {
                    pass: false,
                    release,
                };
            }
        }
        let known = self.forwarded_other.contains_key(&id) || self.forwarded_pen.contains(&id);
        let free = !known && self.in_free_zone(x, y);
        // An unknown id is judged like a start, also in mid-touch (events from before we looked).
        let allowed = pen || !self.enabled || known || free;
        if !allowed {
            if !ends {
                self.ignored.insert(id);
            }
            return Verdict {
                pass: false,
                release,
            };
        }
        if ends {
            self.forwarded_other.remove(&id);
            self.forwarded_pen.remove(&id);
        } else if pen {
            self.forwarded_pen.insert(id);
        } else {
            let was_free = self.forwarded_other.get(&id).is_some_and(|t| t.2);
            self.forwarded_other.insert(id, (x, y, free || was_free));
        }
        Verdict {
            pass: true,
            release,
        }
    }

    fn in_free_zone(&self, x: f32, y: f32) -> bool {
        self.free_zone
            .is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Edge::*;

    const FINGER: bool = false;
    const PEN: bool = true;

    fn on() -> PenOnlyFilter {
        let mut f = PenOnlyFilter::default();
        f.set_enabled(true);
        f
    }

    fn passes(f: &mut PenOnlyFilter, id: u64, pen: bool, e: Edge) -> bool {
        f.touch(id, pen, e, 10.0, 10.0).pass
    }

    #[test]
    fn off_passes_everything_like_before() {
        let mut f = PenOnlyFilter::default();
        for (id, pen) in [(0, FINGER), (1, PEN)] {
            assert!(passes(&mut f, id, pen, Start));
            assert!(passes(&mut f, id, pen, Move));
            assert!(passes(&mut f, id, pen, End));
        }
        assert!(f.hover(FINGER) && f.hover(PEN));
    }

    #[test]
    fn a_finger_is_ignored_and_the_stylus_is_forwarded() {
        let mut f = on();
        assert!(!passes(&mut f, 0, FINGER, Start));
        assert!(!passes(&mut f, 0, FINGER, Move));
        assert!(!passes(&mut f, 0, FINGER, End));
        assert!(passes(&mut f, 1, PEN, Start));
        assert!(passes(&mut f, 1, PEN, Move));
        assert!(passes(&mut f, 1, PEN, End));
    }

    #[test]
    fn hover_from_a_finger_or_mouse_is_dropped_the_pens_is_sent() {
        let f = on();
        assert!(!f.hover(FINGER));
        assert!(f.hover(PEN));
    }

    #[test]
    fn a_palm_resting_first_does_not_stop_the_pen_drawing() {
        let mut f = on();
        // The palm lands first (pointer 0), several fingers follow, then the stylus.
        assert!(!passes(&mut f, 0, FINGER, Start));
        assert!(!passes(&mut f, 2, FINGER, Start));
        assert!(passes(&mut f, 1, PEN, Start));
        for _ in 0..5 {
            assert!(!passes(&mut f, 0, FINGER, Move));
            assert!(passes(&mut f, 1, PEN, Move));
            assert!(!passes(&mut f, 2, FINGER, Move));
        }
        assert!(passes(&mut f, 1, PEN, End));
        assert!(!passes(&mut f, 0, FINGER, End));
        assert!(!passes(&mut f, 2, FINGER, Cancel));
    }

    #[test]
    fn a_finger_already_down_is_released_when_the_rule_comes_on() {
        let mut f = PenOnlyFilter::default();
        assert!(f.touch(3, FINGER, Start, 40.0, 50.0).pass);
        assert!(f.touch(3, FINGER, Move, 41.0, 52.0).pass);
        assert!(f.set_enabled(true), "the viewer must release its button");
        // The finger's next event ends it at its last position and is itself dropped.
        let v = f.touch(3, FINGER, Move, 60.0, 70.0);
        assert!(!v.pass);
        assert_eq!(
            v.release,
            vec![Release {
                id: 3,
                x: 41.0,
                y: 52.0
            }]
        );
        // Nothing more from it, also not when it lifts, and it is released only once.
        assert_eq!(f.touch(3, FINGER, Move, 61.0, 70.0), Verdict::default());
        assert_eq!(f.touch(3, FINGER, End, 61.0, 70.0), Verdict::default());
        assert!(!f.set_enabled(true));
    }

    #[test]
    fn a_finger_that_lifts_right_after_the_switch_is_released_too() {
        let mut f = PenOnlyFilter::default();
        assert!(f.touch(3, FINGER, Start, 40.0, 50.0).pass);
        assert!(f.set_enabled(true));
        let v = f.touch(3, FINGER, End, 40.0, 50.0);
        assert!(!v.pass);
        assert_eq!(v.release.len(), 1);
        // The id is free again: a new finger with it is judged anew (ignored).
        assert!(!passes(&mut f, 3, FINGER, Start));
    }

    #[test]
    fn another_pointers_event_releases_the_waiting_finger() {
        let mut f = PenOnlyFilter::default();
        assert!(f.touch(0, FINGER, Start, 5.0, 6.0).pass);
        f.set_enabled(true);
        let v = f.touch(1, PEN, Start, 100.0, 100.0);
        assert!(v.pass, "the pen is not held up");
        assert_eq!(v.release.len(), 1);
        assert_eq!(v.release[0].id, 0);
    }

    #[test]
    fn a_pen_stroke_survives_the_switch_in_either_direction() {
        let mut f = PenOnlyFilter::default();
        assert!(passes(&mut f, 1, PEN, Start));
        assert!(!f.set_enabled(true), "no finger is down");
        let v = f.touch(1, PEN, Move, 1.0, 1.0);
        assert!(v.pass && v.release.is_empty());
        f.set_enabled(false);
        assert!(passes(&mut f, 1, PEN, End));
    }

    #[test]
    fn a_finger_ignored_at_its_start_stays_ignored_when_the_rule_goes_off() {
        let mut f = on();
        assert!(!passes(&mut f, 0, FINGER, Start));
        f.set_enabled(false);
        // Without a Start it would reach the UI as a stray move/up.
        assert!(!passes(&mut f, 0, FINGER, Move));
        assert!(!passes(&mut f, 0, FINGER, End));
        assert!(passes(&mut f, 0, FINGER, Start), "the next touch is normal");
    }

    #[test]
    fn the_free_zone_keeps_the_menu_reachable_with_a_finger() {
        let mut f = on();
        f.set_free_zone(Some((90.0, 0.0, 110.0, 30.0)));
        assert!(!f.touch(0, FINGER, Start, 50.0, 10.0).pass);
        let tap = f.touch(1, FINGER, Start, 100.0, 10.0);
        assert!(tap.pass && tap.release.is_empty());
        // A free finger is not released by the rule, and a pen event does not release it.
        assert!(f.touch(1, FINGER, Move, 100.0, 12.0).pass);
        let v = f.touch(2, PEN, Start, 1.0, 1.0);
        assert!(v.pass && v.release.is_empty());
        assert!(f.touch(1, FINGER, End, 100.0, 12.0).pass);
        assert!(!f.set_enabled(true));
    }

    #[test]
    fn lost_track_cannot_grow_without_bound() {
        let mut f = on();
        for id in 0..10_000 {
            f.touch(id, FINGER, Start, 0.0, 0.0);
        }
        assert!(f.ignored.len() <= MAX_TRACKED + 1);
    }
}
