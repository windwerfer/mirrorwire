//! Which Windows input a remote input becomes (W2, plan section 5). Pure and tested on every
//! platform; `input.rs` (the thread) and `sys/input.rs` (the one `SendInput` call) execute the
//! result. The semantics mirror the Linux and macOS presenters: a pointer `Down` presses the
//! left button, `Move` moves (dragging while pressed), `Up` releases; a key is a tap.

use crate::coords::{normalise_virtual, virtual_desktop, wire_to_virtual_desktop};
use crate::monitor::{MonitorId, MonitorInfo};
use mirrorwire_proto::control::PointerPhase;
use mirrorwire_proto::input::HidKey;

/// The left button change that rides on a pointer event (`LEFTDOWN` / `LEFTUP` flag).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Down,
    Up,
}

/// One input event for `SendInput`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    /// `MOUSEEVENTF_MOVE | ABSOLUTE | VIRTUALDESK` at the normalised point, optionally with a
    /// left button change in the same event (the flags are bits, so the button happens at the
    /// new position, which is what a drag needs).
    Pointer {
        x: i32,
        y: i32,
        button: Option<Button>,
    },
    /// `KEYBDINPUT` by virtual-key code.
    Key {
        vk: u16,
        /// `KEYEVENTF_EXTENDEDKEY`.
        extended: bool,
        /// `KEYEVENTF_KEYUP`.
        release: bool,
    },
}

/// Tracks whether the left button is held, so a stray release (its press was dropped) sends
/// nothing and `PenMode(false)` or a closing source can release a button that is still down.
#[derive(Debug, Default)]
pub struct PointerState {
    held: bool,
    /// Last normalised position sent, where a forced release happens.
    last: (i32, i32),
}

impl PointerState {
    /// The event for a pointer phase at the already-normalised point; `None` for a release
    /// that has no press.
    pub fn event_for(&mut self, phase: PointerPhase, x: i32, y: i32) -> Option<InputEvent> {
        let button = match phase {
            PointerPhase::Down => {
                self.held = true;
                Some(Button::Down)
            }
            PointerPhase::Move => None,
            PointerPhase::Up if self.held => {
                self.held = false;
                Some(Button::Up)
            }
            PointerPhase::Up => return None,
        };
        self.last = (x, y);
        Some(InputEvent::Pointer { x, y, button })
    }

    /// The release to send when input ends while the button is down.
    pub fn force_release(&mut self) -> Option<InputEvent> {
        std::mem::take(&mut self.held).then_some(InputEvent::Pointer {
            x: self.last.0,
            y: self.last.1,
            button: Some(Button::Up),
        })
    }

    pub fn is_held(&self) -> bool {
        self.held
    }
}

/// Virtual-key codes (winuser.h `VK_RIGHT` 0x27, `VK_LEFT` 0x25, `VK_SPACE` 0x20, `VK_ESCAPE`
/// 0x1B; values as in the `windows` crate's bindings of that header).
const VK_LEFT: u16 = 0x25;
const VK_RIGHT: u16 = 0x27;
const VK_SPACE: u16 = 0x20;
const VK_ESCAPE: u16 = 0x1B;

/// A key tap: press then release, sent in one `SendInput` call so nothing intermingles.
/// The arrows carry `KEYEVENTF_EXTENDEDKEY`: Microsoft lists the arrow keys "in the clusters to
/// the left of the numeric keypad" among the extended keys (Keyboard Input Overview,
/// "Extended-Key Flag"); Space and Escape are not extended.
///
/// Protocol 15 names any physical key; until the full mapping (plan W3) only the four keys of
/// the slide remote are mapped, any other key is `None`.
pub fn key_tap(key: HidKey) -> Option<[InputEvent; 2]> {
    let (vk, extended) = match key {
        HidKey::RIGHT_ARROW => (VK_RIGHT, true),
        HidKey::LEFT_ARROW => (VK_LEFT, true),
        HidKey::SPACE => (VK_SPACE, false),
        HidKey::ESCAPE => (VK_ESCAPE, false),
        _ => return None,
    };
    Some([false, true].map(|release| InputEvent::Key {
        vk,
        extended,
        release,
    }))
}

/// Where a wire point lands: the captured monitor looked up by id in a fresh monitor list, then
/// normalised over the virtual desktop. `None` when the monitor is gone (unplugged, asleep):
/// input is dropped, never sent to another place (plan 5.3, rule 1.9).
pub fn pointer_target(
    monitors: &[MonitorInfo],
    captured: &MonitorId,
    x: u16,
    y: u16,
) -> Option<(i32, i32)> {
    let monitor = monitors.iter().find(|m| &m.id == captured)?;
    if monitor.rect.width == 0 || monitor.rect.height == 0 {
        return None;
    }
    let desktop = virtual_desktop(monitors)?;
    Some(normalise_virtual(
        wire_to_virtual_desktop(monitor.rect, x, y),
        desktop,
    ))
}

/// The window line for blocked input (AGENTS.md 1.8). A hint: Windows does not say why
/// `SendInput` took fewer events than sent ("neither GetLastError nor the return value will
/// indicate the failure was caused by UIPI blocking"), and an elevated foreground window is the
/// usual reason.
pub const BLOCKED_MESSAGE: &str =
    "Hint: input may be blocked by a window running as administrator. Windows does not let a \
     normal program send clicks or keys into an elevated window (Task Manager as administrator, \
     an installer's permission prompt). Click or switch to a normal window and it works again; \
     to control elevated windows, start MirrorWire as administrator. Video is not affected.";

/// The window line when the shared monitor cannot be mapped.
pub const MONITOR_GONE_MESSAGE: &str =
    "Pen input is paused: the shared monitor is no longer available (turned off or unplugged). \
     It resumes when the monitor is back.";

/// Decides when the UIPI hint shows and clears, from `SendInput`'s answers.
#[derive(Debug, Default)]
pub struct BlockedHint {
    shown: bool,
}

impl BlockedHint {
    /// `sent` events handed to `SendInput`, `accepted` returned. `Some(true)` = show the line,
    /// `Some(false)` = clear it, `None` = unchanged.
    pub fn observe(&mut self, sent: usize, accepted: usize) -> Option<bool> {
        let blocked = accepted < sent;
        (std::mem::replace(&mut self.shown, blocked) != blocked).then_some(blocked)
    }
}

/// Receives the window line about input (`Some` = show, `None` = clear). Must not block.
pub type ProblemSink = std::sync::Arc<dyn Fn(Option<String>) + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::Rect;

    fn mon(name: &str, x: i32, y: i32, w: u32, h: u32, primary: bool) -> MonitorInfo {
        MonitorInfo {
            id: MonitorId(name.to_string()),
            rect: Rect {
                x,
                y,
                width: w,
                height: h,
            },
            primary,
            scale_percent: Some(100),
            handle: 0,
        }
    }

    fn ptr(x: i32, y: i32, button: Option<Button>) -> Option<InputEvent> {
        Some(InputEvent::Pointer { x, y, button })
    }

    #[test]
    fn a_drag_is_down_then_moves_with_the_button_held_then_up() {
        let mut s = PointerState::default();
        assert_eq!(s.event_for(PointerPhase::Move, 1, 2), ptr(1, 2, None));
        assert_eq!(
            s.event_for(PointerPhase::Down, 3, 4),
            ptr(3, 4, Some(Button::Down))
        );
        assert!(s.is_held());
        assert_eq!(s.event_for(PointerPhase::Move, 5, 6), ptr(5, 6, None));
        assert_eq!(
            s.event_for(PointerPhase::Up, 7, 8),
            ptr(7, 8, Some(Button::Up))
        );
        assert!(!s.is_held());
    }

    #[test]
    fn a_release_without_a_press_sends_nothing() {
        let mut s = PointerState::default();
        assert_eq!(s.event_for(PointerPhase::Up, 0, 0), None);
        assert_eq!(s.force_release(), None);
    }

    #[test]
    fn a_held_button_is_released_where_it_last_was() {
        let mut s = PointerState::default();
        s.event_for(PointerPhase::Down, 10, 20);
        s.event_for(PointerPhase::Move, 30, 40);
        assert_eq!(s.force_release(), ptr(30, 40, Some(Button::Up)));
        assert_eq!(s.force_release(), None);
    }

    #[test]
    fn the_four_keys_are_a_press_and_a_release_and_only_arrows_are_extended() {
        let key = |vk, extended, release| InputEvent::Key {
            vk,
            extended,
            release,
        };
        assert_eq!(
            key_tap(HidKey::RIGHT_ARROW).unwrap(),
            [key(0x27, true, false), key(0x27, true, true)]
        );
        assert_eq!(
            key_tap(HidKey::LEFT_ARROW).unwrap(),
            [key(0x25, true, false), key(0x25, true, true)]
        );
        assert_eq!(
            key_tap(HidKey::SPACE).unwrap(),
            [key(0x20, false, false), key(0x20, false, true)]
        );
        assert_eq!(
            key_tap(HidKey::ESCAPE).unwrap(),
            [key(0x1B, false, false), key(0x1B, false, true)]
        );
    }

    #[test]
    fn other_keys_are_not_mapped_before_w3() {
        assert_eq!(key_tap(HidKey::new(0x04).unwrap()), None);
        assert_eq!(key_tap(HidKey::LEFT_CTRL), None);
    }

    #[test]
    fn pointer_on_the_primary_only_desktop_spans_0_to_65535() {
        let m = [mon("\\\\.\\DISPLAY1", 0, 0, 1920, 1080, true)];
        let id = &m[0].id;
        assert_eq!(pointer_target(&m, id, 0, 0), Some((0, 0)));
        assert_eq!(pointer_target(&m, id, 65535, 65535), Some((65535, 65535)));
    }

    #[test]
    fn pointer_on_a_second_monitor_stays_on_it() {
        // Secondary left of and above the primary: negative origin.
        let m = [
            mon("\\\\.\\DISPLAY1", 0, 0, 1920, 1080, true),
            mon("\\\\.\\DISPLAY2", -1280, -400, 1280, 1024, false),
        ];
        let (nx0, ny0) = pointer_target(&m, &m[1].id, 0, 0).unwrap();
        assert_eq!((nx0, ny0), (0, 0)); // the desktop's top-left is this monitor's top-left
        let (nx1, _) = pointer_target(&m, &m[1].id, 65535, 65535).unwrap();
        // Its right edge is pixel -1 of a 3200 wide desktop starting at -1280.
        assert!((26200..=26300).contains(&nx1), "{nx1}");
        // The primary's far corner is the desktop's far corner.
        assert_eq!(
            pointer_target(&m, &m[0].id, 65535, 65535),
            Some((65535, 65535))
        );
    }

    #[test]
    fn a_missing_or_empty_monitor_drops_the_input() {
        let m = [mon("\\\\.\\DISPLAY1", 0, 0, 1920, 1080, true)];
        assert_eq!(
            pointer_target(&m, &MonitorId("\\\\.\\DISPLAY9".into()), 1, 1),
            None
        );
        assert_eq!(pointer_target(&[], &m[0].id, 1, 1), None);
        let z = [mon("Z", 0, 0, 0, 0, true)];
        assert_eq!(pointer_target(&z, &z[0].id, 1, 1), None);
    }

    #[test]
    fn the_blocked_hint_shows_once_and_clears_when_input_works_again() {
        let mut h = BlockedHint::default();
        assert_eq!(h.observe(2, 2), None);
        assert_eq!(h.observe(2, 0), Some(true));
        assert_eq!(h.observe(1, 0), None);
        assert_eq!(h.observe(2, 1), None);
        assert_eq!(h.observe(1, 1), Some(false));
        assert_eq!(h.observe(1, 1), None);
    }

    #[test]
    fn the_messages_say_what_to_do() {
        assert!(BLOCKED_MESSAGE.starts_with("Hint:"));
        assert!(BLOCKED_MESSAGE.contains("administrator"));
        assert!(MONITOR_GONE_MESSAGE.contains("monitor"));
    }
}
