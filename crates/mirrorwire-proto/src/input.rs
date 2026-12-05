//! Remote input types of protocol 15: which key, which button, how far a scroll went.
//!
//! **Keys are physical.** A key is named by its USB HID usage ID on the Keyboard/Keypad page
//! (0x07, "HID Usage Tables"), the number that names the key's *position* on a keyboard
//! regardless of the layout (`0x1D` is the key a US layout labels `Z`; a German layout prints
//! `Y` on it). The viewer reports the physical key, the presenter's own keyboard layout turns
//! it into a character, exactly as if the user sat at the presenter. Modifiers are keys too
//! (`0xE0..=0xE7`): a shortcut is Ctrl down, C down, C up, Ctrl up, so there is no separate
//! modifier field that could disagree with the key events. Every presenter maps the usage to
//! its own native code with a pure table (Linux evdev, Windows scan code, macOS virtual
//! keycode). Details and reasoning: `docs/agents/protocol.md` and decisions.md D29.
//!
//! Nothing here uses `unsafe` or indexes untrusted data: a usage that is not in the accepted
//! set is refused by [`HidKey::new`].

use serde::{Deserialize, Serialize};

/// A key the presenter accepts: a HID Keyboard/Keypad-page usage in `0x04..=0x65` (letters,
/// digits, Enter, Esc, Backspace, Tab, Space, punctuation, F1-F12, PrintScreen..Pause, the
/// navigation block, the keypad, the ISO `<>|` key, Menu) or `0xE0..=0xE7` (the eight
/// modifiers). Not accepted: usage 0 to 3 (no event, error roll-over), `0x66` (Power) and
/// everything above `0x65` except the modifiers (F13-F24, international and language keys,
/// locking keys), so a viewer cannot ask for a power button or keys no presenter maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HidKey(u8);

impl HidKey {
    pub const RIGHT_ARROW: HidKey = HidKey(0x4F);
    pub const LEFT_ARROW: HidKey = HidKey(0x50);
    pub const SPACE: HidKey = HidKey(0x2C);
    pub const ESCAPE: HidKey = HidKey(0x29);
    pub const LEFT_CTRL: HidKey = HidKey(0xE0);
    pub const LEFT_SHIFT: HidKey = HidKey(0xE1);
    pub const LEFT_ALT: HidKey = HidKey(0xE2);
    pub const LEFT_GUI: HidKey = HidKey(0xE3);

    /// `Some` for an accepted usage (see the type's documentation).
    pub const fn new(usage: u8) -> Option<Self> {
        if matches!(usage, 0x04..=0x65 | 0xE0..=0xE7) {
            Some(Self(usage))
        } else {
            None
        }
    }

    pub const fn usage(self) -> u8 {
        self.0
    }

    /// Ctrl, Shift, Alt or GUI (Super, Windows, Command), left or right.
    pub const fn is_modifier(self) -> bool {
        self.0 >= 0xE0
    }

    /// Every accepted key, in usage order (for table tests).
    pub fn all() -> impl Iterator<Item = HidKey> {
        (0..=u8::MAX).filter_map(HidKey::new)
    }
}

/// Most keys a presenter keeps pressed at once for one viewer (a chord plus modifiers is
/// five or six); a press beyond that is refused.
pub const MAX_HELD_KEYS: usize = 16;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KeyPhase {
    Down,
    Up,
}

/// Which button a [`crate::control::Control::Pointer`] `down`/`up` presses. `move` carries
/// `left` by convention and the presenter ignores it there (a drag follows the buttons that
/// are held).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    Left,
    Right,
    Middle,
}

/// One wheel notch in scroll units. 120 is the unit of Windows' `WHEEL_DELTA`, Linux's
/// high-resolution wheel and the web's wheel events, so a free-spinning wheel or a touchpad
/// is a smaller amount and a notch is exactly 120.
pub const SCROLL_NOTCH: i32 = 120;
/// Largest scroll of one message and axis, in scroll units (ten notches). The presenter
/// clamps to it, so a hostile viewer cannot spin a page for minutes with one message.
pub const MAX_SCROLL_UNITS: i16 = 1200;

/// Scroll units per line of a line-based wheel event, and per point of a smooth (touchpad)
/// event: a notch is three lines, a touchpad needs 40 points for one notch.
const UNITS_PER_LINE: f32 = 40.0;
const UNITS_PER_POINT: f32 = 3.0;

/// Clamp one axis of a scroll message to the accepted magnitude.
pub fn clamp_scroll(units: i16) -> i16 {
    units.clamp(-MAX_SCROLL_UNITS, MAX_SCROLL_UNITS)
}

/// Collects the viewer's scroll events (lines or points, egui's sign: positive = content moves
/// up/left, i.e. scrolling *up*) into whole scroll units for [`crate::control::Control::Scroll`]
/// (positive = down/right). The fractional part stays for the next call, so a slow touchpad
/// still adds up. Shared by the desktop and the Android viewer.
#[derive(Debug, Default)]
pub struct ScrollSampler {
    x: f32,
    y: f32,
}

impl ScrollSampler {
    /// A line-based wheel event (`dx`, `dy` in lines).
    pub fn push_lines(&mut self, dx: f32, dy: f32) {
        self.push(dx * UNITS_PER_LINE, dy * UNITS_PER_LINE);
    }

    /// A smooth event in points (touchpad, touch).
    pub fn push_points(&mut self, dx: f32, dy: f32) {
        self.push(dx * UNITS_PER_POINT, dy * UNITS_PER_POINT);
    }

    fn push(&mut self, dx: f32, dy: f32) {
        // Not finite input is dropped; the sign flips from egui's to the wire's.
        if dx.is_finite() && dy.is_finite() {
            self.x -= dx;
            self.y -= dy;
        }
    }

    /// The whole units collected so far, or `None` when nothing reaches one unit. Clamped to
    /// [`MAX_SCROLL_UNITS`] per axis; what the clamp cuts off is dropped, not carried.
    pub fn take(&mut self) -> Option<(i16, i16)> {
        let whole = |v: &mut f32| {
            let units = v
                .trunc()
                .clamp(-f32::from(MAX_SCROLL_UNITS), f32::from(MAX_SCROLL_UNITS));
            *v = if v.abs() > f32::from(MAX_SCROLL_UNITS) {
                0.0
            } else {
                *v - units
            };
            units as i16
        };
        let (dx, dy) = (whole(&mut self.x), whole(&mut self.y));
        (dx != 0 || dy != 0).then_some((dx, dy))
    }

    /// Forget a half-collected scroll (focus lost, pen mode left).
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Turns scroll units into whole notches for a presenter whose API takes steps (the Linux
/// portal's `NotifyPointerAxisDiscrete`). The remainder below one notch waits for more; it is
/// dropped when the direction reverses, so a back-and-forth never adds up to a phantom step.
#[derive(Debug, Default)]
pub struct NotchAccumulator {
    rest: i32,
}

impl NotchAccumulator {
    /// Add `units`; returns the whole notches now complete (negative = up/left).
    pub fn push(&mut self, units: i16) -> i32 {
        let units = i32::from(clamp_scroll(units));
        if units != 0 && self.rest != 0 && (units < 0) != (self.rest < 0) {
            self.rest = 0;
        }
        self.rest += units;
        let notches = self.rest / SCROLL_NOTCH;
        self.rest -= notches * SCROLL_NOTCH;
        notches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_keys_are_exactly_the_documented_ranges() {
        let all: Vec<u8> = HidKey::all().map(HidKey::usage).collect();
        assert_eq!(all.len(), (0x65 - 0x04 + 1) + 8);
        for usage in 0..=u8::MAX {
            let ok = (0x04..=0x65).contains(&usage) || (0xE0..=0xE7).contains(&usage);
            assert_eq!(HidKey::new(usage).is_some(), ok, "usage {usage:#x}");
        }
        assert!(HidKey::new(0x66).is_none(), "Power is never accepted");
        assert!(HidKey::LEFT_CTRL.is_modifier() && !HidKey::SPACE.is_modifier());
        for k in [
            HidKey::RIGHT_ARROW,
            HidKey::LEFT_ARROW,
            HidKey::SPACE,
            HidKey::ESCAPE,
            HidKey::LEFT_SHIFT,
            HidKey::LEFT_ALT,
            HidKey::LEFT_GUI,
        ] {
            assert_eq!(HidKey::new(k.usage()), Some(k));
        }
    }

    #[test]
    fn sampler_collects_fractions_and_flips_the_sign() {
        let mut s = ScrollSampler::default();
        // One wheel notch (one line, egui: positive = up) is 40 units down-negative.
        s.push_lines(0.0, 1.0);
        assert_eq!(s.take(), Some((0, -40)));
        assert_eq!(s.take(), None);
        // A slow touchpad: 0.4 points per event, 3 units per point: 1.2 units each.
        let mut sent = 0i32;
        for _ in 0..10 {
            s.push_points(0.0, -0.4);
            sent += s.take().map_or(0, |(_, y)| i32::from(y));
        }
        assert_eq!(sent, 12, "no fraction is lost");
        s.push_lines(2.0, 0.0);
        assert_eq!(s.take(), Some((-80, 0)));
    }

    #[test]
    fn sampler_clamps_and_ignores_garbage() {
        let mut s = ScrollSampler::default();
        s.push_lines(f32::NAN, 1.0);
        s.push_lines(f32::INFINITY, 1.0);
        assert_eq!(s.take(), None);
        s.push_lines(0.0, -1.0e9);
        assert_eq!(s.take(), Some((0, MAX_SCROLL_UNITS)));
        assert_eq!(s.take(), None, "the cut-off part is not carried over");
        s.push_lines(0.0, 1.0e9);
        assert_eq!(s.take(), Some((0, -MAX_SCROLL_UNITS)));
    }

    #[test]
    fn notches_add_up_and_a_reversal_drops_the_rest() {
        let mut n = NotchAccumulator::default();
        assert_eq!(n.push(120), 1);
        assert_eq!(n.push(100), 0);
        assert_eq!(n.push(100), 1, "200 units: one notch, 80 left");
        assert_eq!(n.push(-30), 0, "reversal: the 80 are dropped");
        assert_eq!(n.push(-100), -1, "-130: one notch up");
        assert_eq!(n.push(i16::MAX), 10, "clamped to ten notches");
        assert_eq!(n.push(i16::MIN), -10);
    }
}
