//! Finger gestures for the remote mode (Pen on, protocol 16): a pure state machine, no egui, no
//! clock of its own, so it is tested on the host. The app feeds it touch events and a time and
//! turns the [`Action`]s into protocol messages.
//!
//! * **Tap**: press and release of the left button at the touch point, sent when the finger
//!   lifts. A finger never presses before it has either moved or lifted, because a second
//!   finger may still arrive (a scroll must not click first).
//! * **Drag**: once the finger moved more than [`SLOP`] points the left button goes down at the
//!   point where the touch began, then follows the finger; lifting releases it.
//! * **Long press** (finger still for [`LONG_PRESS`] seconds): one right click at that point.
//!   Chosen over a two-finger tap because a two-finger tap cannot be told from the start of a
//!   scroll until the fingers lift, which would delay every scroll or fire clicks mid-scroll.
//! * **Two fingers moving**: scroll by the movement of their midpoint, the way a phone scrolls
//!   (content follows the fingers). Nothing is pressed.
//! * A third finger, and a finger that stays after the others lifted, are ignored until they
//!   lift, so the end of a scroll never clicks.
//!
//! The stylus does not come here: it keeps the immediate pointer of protocol 10 to 15.

/// Points a finger may wander before a touch is a drag (Android's touch slop is about 8 dp).
pub const SLOP: f32 = 12.0;
/// Seconds of stillness that make a long press (right click).
pub const LONG_PRESS: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

impl Pt {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    fn dist(self, o: Pt) -> f32 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Start,
    Move,
    End,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    pub id: u64,
    pub phase: Phase,
    pub pos: Pt,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// Move the presenter's pointer here and press the left button.
    Press(Pt),
    /// Move the pointer (left button held).
    MoveTo(Pt),
    /// Release the left button at this point.
    Release(Pt),
    /// Move the pointer here, press and release the right button.
    RightClick(Pt),
    /// Scroll by this much screen movement of the fingers' midpoint (points, screen
    /// orientation: positive `y` = the fingers moved down). Feed it to
    /// `mirrorwire_proto::input::ScrollSampler::push_points`.
    Scroll { dx: f32, dy: f32 },
}

#[derive(Debug, Clone, PartialEq)]
enum State {
    Idle,
    /// One finger, nothing sent yet.
    Pending {
        id: u64,
        start: Pt,
        since: f64,
    },
    /// Left button held, finger `id` moves it.
    Dragging {
        id: u64,
    },
    /// Two fingers scrolling.
    Scrolling {
        a: (u64, Pt),
        b: (u64, Pt),
    },
    /// Fingers that must lift before anything counts again (after a long press, a scroll, a
    /// third finger).
    Waiting {
        ids: Vec<u64>,
    },
}

#[derive(Debug)]
pub struct Classifier {
    state: State,
    /// Where the last point of the dragging finger was (for a release on cancel).
    last: Pt,
}

impl Default for Classifier {
    fn default() -> Self {
        Self {
            state: State::Idle,
            last: Pt::new(0.0, 0.0),
        }
    }
}

impl Classifier {
    /// Is the left button held on the presenter because of this classifier?
    pub fn is_dragging(&self) -> bool {
        matches!(self.state, State::Dragging { .. })
    }

    /// Is any finger being tracked?
    pub fn is_active(&self) -> bool {
        self.state != State::Idle
    }

    /// When [`Self::tick`] next has something to do (the long-press moment), in the caller's
    /// clock; the app uses it to schedule a repaint on a still screen.
    pub fn deadline(&self) -> Option<f64> {
        match self.state {
            State::Pending { since, .. } => Some(since + LONG_PRESS),
            _ => None,
        }
    }

    /// Time passes without a touch event.
    pub fn tick(&mut self, now: f64) -> Vec<Action> {
        if let State::Pending { id, start, since } = self.state {
            if now - since >= LONG_PRESS {
                self.state = State::Waiting { ids: vec![id] };
                return vec![Action::RightClick(start)];
            }
        }
        Vec::new()
    }

    /// One touch event at time `now` (seconds, any monotonic origin).
    pub fn touch(&mut self, t: Touch, now: f64) -> Vec<Action> {
        let mut out = self.tick(now);
        let state = std::mem::replace(&mut self.state, State::Idle);
        self.state = match (state, t.phase) {
            (State::Idle, Phase::Start) => State::Pending {
                id: t.id,
                start: t.pos,
                since: now,
            },
            (State::Idle, _) => State::Idle,

            (State::Pending { id, start, since }, Phase::Move) if id == t.id => {
                if start.dist(t.pos) > SLOP {
                    out.push(Action::Press(start));
                    out.push(Action::MoveTo(t.pos));
                    self.last = t.pos;
                    State::Dragging { id }
                } else {
                    State::Pending { id, start, since }
                }
            }
            (State::Pending { id, start, .. }, Phase::End) if id == t.id => {
                out.push(Action::Press(start));
                out.push(Action::Release(start));
                State::Idle
            }
            (State::Pending { id, .. }, Phase::Cancel) if id == t.id => State::Idle,
            (State::Pending { id, start, .. }, Phase::Start) => State::Scrolling {
                a: (id, start),
                b: (t.id, t.pos),
            },

            (State::Dragging { id }, Phase::Move) if id == t.id => {
                self.last = t.pos;
                out.push(Action::MoveTo(t.pos));
                State::Dragging { id }
            }
            (State::Dragging { id }, Phase::End | Phase::Cancel) if id == t.id => {
                out.push(Action::Release(t.pos));
                State::Idle
            }
            (State::Dragging { id }, Phase::Start) => {
                // A second finger: this was a scroll after all. Let go where the first is.
                out.push(Action::Release(self.last));
                State::Scrolling {
                    a: (id, self.last),
                    b: (t.id, t.pos),
                }
            }

            (State::Scrolling { a, b }, Phase::Move) if t.id == a.0 || t.id == b.0 => {
                let (na, nb) = if t.id == a.0 {
                    ((a.0, t.pos), b)
                } else {
                    (a, (b.0, t.pos))
                };
                let (dx, dy) = (
                    ((na.1.x + nb.1.x) - (a.1.x + b.1.x)) / 2.0,
                    ((na.1.y + nb.1.y) - (a.1.y + b.1.y)) / 2.0,
                );
                if dx != 0.0 || dy != 0.0 {
                    out.push(Action::Scroll { dx, dy });
                }
                State::Scrolling { a: na, b: nb }
            }
            (State::Scrolling { a, b }, Phase::End | Phase::Cancel)
                if t.id == a.0 || t.id == b.0 =>
            {
                State::Waiting {
                    ids: vec![if t.id == a.0 { b.0 } else { a.0 }],
                }
            }
            (State::Scrolling { a, b }, Phase::Start) => State::Waiting {
                // A third finger: ignored, and it ends the scroll's meaning.
                ids: vec![a.0, b.0, t.id],
            },

            (State::Waiting { mut ids }, phase) => {
                match phase {
                    Phase::Start => {
                        if !ids.contains(&t.id) && ids.len() < 8 {
                            ids.push(t.id);
                        }
                    }
                    Phase::End | Phase::Cancel => ids.retain(|i| *i != t.id),
                    Phase::Move => {}
                }
                if ids.is_empty() {
                    State::Idle
                } else {
                    State::Waiting { ids }
                }
            }
            // An event of a finger this state does not follow: ignore it.
            (s, _) => s,
        };
        out
    }

    /// Everything is over (pen mode left, the view closed): the release to send, if the left
    /// button is held.
    pub fn cancel(&mut self) -> Vec<Action> {
        let held = self.is_dragging();
        self.state = State::Idle;
        if held {
            vec![Action::Release(self.last)]
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: u64, phase: Phase, x: f32, y: f32) -> Touch {
        Touch {
            id,
            phase,
            pos: Pt::new(x, y),
        }
    }

    #[test]
    fn a_tap_clicks_when_the_finger_lifts() {
        let mut c = Classifier::default();
        assert!(c.touch(t(1, Phase::Start, 50.0, 60.0), 0.0).is_empty());
        let out = c.touch(t(1, Phase::End, 52.0, 61.0), 0.1);
        let p = Pt::new(50.0, 60.0);
        assert_eq!(out, [Action::Press(p), Action::Release(p)]);
        assert!(!c.is_active());
    }

    #[test]
    fn a_drag_presses_where_it_began_and_follows() {
        let mut c = Classifier::default();
        c.touch(t(1, Phase::Start, 10.0, 10.0), 0.0);
        assert!(c.touch(t(1, Phase::Move, 15.0, 10.0), 0.05).is_empty());
        let out = c.touch(t(1, Phase::Move, 40.0, 10.0), 0.1);
        assert_eq!(
            out,
            [
                Action::Press(Pt::new(10.0, 10.0)),
                Action::MoveTo(Pt::new(40.0, 10.0))
            ]
        );
        assert!(c.is_dragging());
        assert_eq!(
            c.touch(t(1, Phase::Move, 50.0, 20.0), 0.2),
            [Action::MoveTo(Pt::new(50.0, 20.0))]
        );
        assert_eq!(
            c.touch(t(1, Phase::End, 50.0, 20.0), 0.3),
            [Action::Release(Pt::new(50.0, 20.0))]
        );
        assert!(!c.is_active());
    }

    #[test]
    fn a_long_still_press_is_one_right_click_and_nothing_else() {
        let mut c = Classifier::default();
        c.touch(t(1, Phase::Start, 5.0, 5.0), 0.0);
        assert_eq!(c.deadline(), Some(LONG_PRESS));
        assert!(c.tick(0.4).is_empty());
        assert_eq!(c.tick(0.5), [Action::RightClick(Pt::new(5.0, 5.0))]);
        assert_eq!(c.deadline(), None);
        // Moving and lifting afterwards does nothing.
        assert!(c.touch(t(1, Phase::Move, 90.0, 5.0), 0.6).is_empty());
        assert!(c.touch(t(1, Phase::End, 90.0, 5.0), 0.7).is_empty());
        assert!(!c.is_active());
    }

    #[test]
    fn a_late_event_also_fires_the_long_press_first() {
        // The app may be asleep on a still screen: the next event carries the time.
        let mut c = Classifier::default();
        c.touch(t(1, Phase::Start, 5.0, 5.0), 0.0);
        let out = c.touch(t(1, Phase::End, 5.0, 5.0), 0.9);
        assert_eq!(out, [Action::RightClick(Pt::new(5.0, 5.0))]);
    }

    #[test]
    fn two_fingers_scroll_without_pressing_and_the_end_never_clicks() {
        let mut c = Classifier::default();
        c.touch(t(1, Phase::Start, 100.0, 200.0), 0.0);
        assert!(c.touch(t(2, Phase::Start, 140.0, 200.0), 0.05).is_empty());
        // Both fingers move 10 points up: the midpoint moves up by 10, in two steps of 5.
        let a = c.touch(t(1, Phase::Move, 100.0, 190.0), 0.1);
        let b = c.touch(t(2, Phase::Move, 140.0, 190.0), 0.1);
        assert_eq!(a, [Action::Scroll { dx: 0.0, dy: -5.0 }]);
        assert_eq!(b, [Action::Scroll { dx: 0.0, dy: -5.0 }]);
        assert!(c.touch(t(1, Phase::End, 100.0, 190.0), 0.2).is_empty());
        // The finger that stays does not click or drag.
        assert!(c.touch(t(2, Phase::Move, 140.0, 100.0), 0.25).is_empty());
        assert!(c.touch(t(2, Phase::End, 140.0, 100.0), 0.3).is_empty());
        assert!(!c.is_active());
    }

    #[test]
    fn a_second_finger_during_a_drag_lets_the_button_go() {
        let mut c = Classifier::default();
        c.touch(t(1, Phase::Start, 0.0, 0.0), 0.0);
        c.touch(t(1, Phase::Move, 50.0, 0.0), 0.1);
        let out = c.touch(t(2, Phase::Start, 200.0, 0.0), 0.2);
        assert_eq!(out, [Action::Release(Pt::new(50.0, 0.0))]);
        assert!(!c.is_dragging());
    }

    #[test]
    fn a_third_finger_and_cancel_are_harmless() {
        let mut c = Classifier::default();
        c.touch(t(1, Phase::Start, 0.0, 0.0), 0.0);
        c.touch(t(2, Phase::Start, 50.0, 0.0), 0.0);
        assert!(c.touch(t(3, Phase::Start, 90.0, 0.0), 0.0).is_empty());
        assert!(c.touch(t(3, Phase::Move, 90.0, 90.0), 0.1).is_empty());
        for id in [1, 2, 3] {
            assert!(c.touch(t(id, Phase::End, 0.0, 0.0), 0.2).is_empty());
        }
        assert!(!c.is_active());
        // A cancel while dragging releases once; a cancel when idle sends nothing.
        c.touch(t(1, Phase::Start, 0.0, 0.0), 1.0);
        c.touch(t(1, Phase::Move, 30.0, 0.0), 1.1);
        assert_eq!(c.cancel(), [Action::Release(Pt::new(30.0, 0.0))]);
        assert!(c.cancel().is_empty());
        // Events of unknown fingers while idle are dropped.
        assert!(c.touch(t(9, Phase::Move, 1.0, 1.0), 2.0).is_empty());
        assert!(c.touch(t(9, Phase::End, 1.0, 1.0), 2.0).is_empty());
        assert!(!c.is_active());
    }

    #[test]
    fn the_waiting_table_is_bounded() {
        let mut c = Classifier::default();
        c.touch(t(1, Phase::Start, 0.0, 0.0), 0.0);
        c.touch(t(2, Phase::Start, 0.0, 0.0), 0.0);
        for id in 3..1000 {
            c.touch(t(id, Phase::Start, 0.0, 0.0), 0.0);
        }
        match &c.state {
            State::Waiting { ids } => assert!(ids.len() <= 8),
            other => panic!("{other:?}"),
        }
    }
}
