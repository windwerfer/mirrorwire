//! Which macOS event a remote input becomes (M2). Pure and tested everywhere; `input.rs`
//! turns the result into `CGEvent`s. The semantics mirror the Linux presenter (`remote.rs`):
//! a pointer `Down` presses the left button, `Move` moves (dragging while pressed), `Up`
//! releases; a key is a tap (press and release).

use mirrorwire_proto::control::PointerPhase;
use mirrorwire_proto::input::HidKey;

/// The pointer event to post.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerEvent {
    /// `mouseMoved`: no button held.
    Moved,
    /// `leftMouseDown`.
    LeftDown,
    /// `leftMouseDragged`: a move while the button is held.
    LeftDragged,
    /// `leftMouseUp`.
    LeftUp,
}

/// Tracks whether the left button is held, so a move becomes a drag and a stray release (one
/// whose press was dropped, e.g. before Accessibility was granted) posts nothing.
#[derive(Debug, Default)]
pub struct PointerState {
    held: bool,
}

impl PointerState {
    pub fn event_for(&mut self, phase: PointerPhase) -> Option<PointerEvent> {
        match phase {
            PointerPhase::Down => {
                self.held = true;
                Some(PointerEvent::LeftDown)
            }
            PointerPhase::Move if self.held => Some(PointerEvent::LeftDragged),
            PointerPhase::Move => Some(PointerEvent::Moved),
            PointerPhase::Up if self.held => {
                self.held = false;
                Some(PointerEvent::LeftUp)
            }
            PointerPhase::Up => None,
        }
    }

    /// Input was dropped (permission missing): forget a held button.
    pub fn reset(&mut self) {
        self.held = false;
    }

    pub fn is_held(&self) -> bool {
        self.held
    }
}

/// The macOS virtual keycode (`kVK_*` in Apple's `Events.h`, ANSI-independent codes for these
/// four non-character keys) of a remote key. Not verified on hardware yet (HANDOFF).
///
/// Protocol 15 names any physical key; the macOS mapping of the rest is its own later
/// milestone (D28), so every key but the slide remote's four is `None` here.
pub fn keycode(key: HidKey) -> Option<u16> {
    Some(match key {
        HidKey::RIGHT_ARROW => 0x7C, // kVK_RightArrow
        HidKey::LEFT_ARROW => 0x7B,  // kVK_LeftArrow
        HidKey::SPACE => 0x31,       // kVK_Space
        HidKey::ESCAPE => 0x35,      // kVK_Escape
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_is_a_drag_only_while_pressed() {
        let mut s = PointerState::default();
        assert_eq!(s.event_for(PointerPhase::Move), Some(PointerEvent::Moved));
        assert_eq!(
            s.event_for(PointerPhase::Down),
            Some(PointerEvent::LeftDown)
        );
        assert!(s.is_held());
        assert_eq!(
            s.event_for(PointerPhase::Move),
            Some(PointerEvent::LeftDragged)
        );
        assert_eq!(s.event_for(PointerPhase::Up), Some(PointerEvent::LeftUp));
        assert!(!s.is_held());
        assert_eq!(s.event_for(PointerPhase::Move), Some(PointerEvent::Moved));
    }

    #[test]
    fn a_release_without_a_press_posts_nothing() {
        let mut s = PointerState::default();
        assert_eq!(s.event_for(PointerPhase::Up), None);
        s.event_for(PointerPhase::Down);
        s.reset();
        assert_eq!(s.event_for(PointerPhase::Up), None);
    }

    #[test]
    fn the_four_keys_have_distinct_apple_keycodes() {
        let four = [
            HidKey::RIGHT_ARROW,
            HidKey::LEFT_ARROW,
            HidKey::SPACE,
            HidKey::ESCAPE,
        ];
        let codes: std::collections::HashSet<u16> =
            four.iter().map(|k| keycode(*k).unwrap()).collect();
        assert_eq!(codes.len(), 4);
        assert_eq!(keycode(HidKey::RIGHT_ARROW), Some(124));
        assert_eq!(keycode(HidKey::LEFT_ARROW), Some(123));
        assert_eq!(keycode(HidKey::SPACE), Some(49));
        assert_eq!(keycode(HidKey::ESCAPE), Some(53));
        // Everything else waits for the macOS protocol 15 milestone.
        assert_eq!(keycode(HidKey::new(0x04).unwrap()), None);
    }
}
