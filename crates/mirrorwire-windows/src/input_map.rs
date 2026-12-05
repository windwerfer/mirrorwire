//! Which Windows input a remote input becomes (W2, plan section 5). Pure and tested on every
//! platform; `input.rs` (the thread) and `sys/input.rs` (the one `SendInput` call) execute the
//! result. The semantics mirror the Linux presenter: a pointer `Down` presses the event's
//! button (left, right, middle), `Move` moves (dragging while pressed), `Up` releases; keys go
//! down and up as the viewer sends them; scroll becomes whole wheel notches.

use crate::coords::{normalise_virtual, virtual_desktop, wire_to_virtual_desktop};
use crate::key_map::{win_key, WinKey};
use crate::monitor::{MonitorId, MonitorInfo, Rect};
use crate::window::WindowState;
use mirrorwire_proto::control::PointerPhase;
use mirrorwire_proto::input::{clamp_scroll, HidKey, KeyPhase, PointerButton, SCROLL_NOTCH};

/// A mouse button `SendInput` can press: `LEFTDOWN/UP`, `RIGHTDOWN/UP`, `MIDDLEDOWN/UP`
/// (Microsoft Learn, MOUSEINPUT). X buttons are not on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

impl MouseButton {
    const ALL: [MouseButton; 3] = [MouseButton::Left, MouseButton::Right, MouseButton::Middle];
}

impl From<PointerButton> for MouseButton {
    fn from(button: PointerButton) -> Self {
        match button {
            PointerButton::Left => MouseButton::Left,
            PointerButton::Right => MouseButton::Right,
            PointerButton::Middle => MouseButton::Middle,
        }
    }
}

/// One button changing state (a flag is a *change*, not a held state, per MOUSEINPUT).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonChange {
    pub button: MouseButton,
    pub down: bool,
}

/// One input event for `SendInput`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    /// `MOUSEEVENTF_MOVE | ABSOLUTE | VIRTUALDESK` at the normalised point, optionally with a
    /// button change in the same event (the flags are bits, so the button happens at the new
    /// position, which is what a drag needs).
    Pointer {
        x: i32,
        y: i32,
        change: Option<ButtonChange>,
    },
    /// `MOUSEEVENTF_WHEEL` (or `HWHEEL`) with `mouseData` = `delta`, a multiple of
    /// `WHEEL_DELTA` (120). Windows' sign: positive = forward (away from the user, up) and to
    /// the right.
    Wheel { horizontal: bool, delta: i32 },
    /// `KEYBDINPUT` for a physical key (`key_map`).
    Key { key: WinKey, release: bool },
    /// `KEYBDINPUT` with `KEYEVENTF_UNICODE`: `wScan` is one UTF-16 code unit, `wVk` 0.
    /// Typed text (protocol 16); a character outside the BMP is two of these.
    Unit { unit: u16, release: bool },
}

/// The events that type `text` (protocol 16): each UTF-16 code unit goes down and up in turn
/// (`KEYEVENTF_UNICODE`; a surrogate pair is two units, high first), except that `\n` and `\t`
/// are the Enter and Tab keys, because an application reads those as keys, not as characters.
/// Nothing stays held.
pub fn text_events(text: &str) -> Vec<InputEvent> {
    const ENTER: HidKey = HidKey::ENTER;
    const TAB: HidKey = HidKey::TAB;
    let mut events = Vec::new();
    let mut push = |down: InputEvent, up: InputEvent| {
        events.push(down);
        events.push(up);
    };
    for c in text.chars() {
        let key = match c {
            '\n' => Some(ENTER),
            '\t' => Some(TAB),
            _ => None,
        };
        if let Some(key) = key {
            let key = win_key(key);
            push(
                InputEvent::Key {
                    key,
                    release: false,
                },
                InputEvent::Key { key, release: true },
            );
        } else if !c.is_control() {
            let mut buf = [0u16; 2];
            for &unit in c.encode_utf16(&mut buf).iter() {
                push(
                    InputEvent::Unit {
                        unit,
                        release: false,
                    },
                    InputEvent::Unit {
                        unit,
                        release: true,
                    },
                );
            }
        }
    }
    events
}

/// Tracks which buttons are held, so a stray release (its press was dropped) sends nothing and
/// `PenMode(false)`, a viewer that left or a closing source can release what is still down.
#[derive(Debug, Default)]
pub struct PointerState {
    left: bool,
    right: bool,
    middle: bool,
    /// Last normalised position sent, where a forced release happens.
    last: (i32, i32),
}

impl PointerState {
    fn slot(&mut self, button: MouseButton) -> &mut bool {
        match button {
            MouseButton::Left => &mut self.left,
            MouseButton::Right => &mut self.right,
            MouseButton::Middle => &mut self.middle,
        }
    }

    /// The event for a pointer phase at the already-normalised point; `None` for a release
    /// that has no press. `button` matters for `Down` and `Up`; a `Move` drags with whatever is
    /// held (the wire carries `left` there and it is ignored).
    pub fn event_for(
        &mut self,
        phase: PointerPhase,
        button: PointerButton,
        x: i32,
        y: i32,
    ) -> Option<InputEvent> {
        let button = MouseButton::from(button);
        let change = match phase {
            PointerPhase::Down => {
                *self.slot(button) = true;
                Some(ButtonChange { button, down: true })
            }
            PointerPhase::Move => None,
            PointerPhase::Up if *self.slot(button) => {
                *self.slot(button) = false;
                Some(ButtonChange {
                    button,
                    down: false,
                })
            }
            PointerPhase::Up => return None,
        };
        self.last = (x, y);
        Some(InputEvent::Pointer { x, y, change })
    }

    /// The releases to send when input ends while buttons are down (one event per button, at
    /// the last position).
    pub fn force_release(&mut self) -> Vec<InputEvent> {
        let (x, y) = self.last;
        MouseButton::ALL
            .into_iter()
            .filter(|b| std::mem::take(self.slot(*b)))
            .map(|button| InputEvent::Pointer {
                x,
                y,
                change: Some(ButtonChange {
                    button,
                    down: false,
                }),
            })
            .collect()
    }

    pub fn is_held(&self, button: MouseButton) -> bool {
        match button {
            MouseButton::Left => self.left,
            MouseButton::Right => self.right,
            MouseButton::Middle => self.middle,
        }
    }
}

/// Turns scroll units (120 = one notch, positive = down / right) into wheel events of whole
/// notches. `mouseData` is "one wheel click is defined as WHEEL_DELTA, which is 120"
/// (MOUSEINPUT), so the sub-notch remainder is kept per axis for the next message: a slow
/// touchpad still adds up to a notch.
#[derive(Debug, Default)]
pub struct WheelState {
    x: i32,
    y: i32,
}

impl WheelState {
    /// Add one scroll message; the wheel events for the whole notches now complete (vertical
    /// first). The wire's down is Windows' backward (negative), right is positive.
    pub fn push(&mut self, dx: i16, dy: i16) -> Vec<InputEvent> {
        let (dx, dy) = (clamp_scroll(dx), clamp_scroll(dy));
        self.x += i32::from(dx);
        self.y += i32::from(dy);
        let mut events = Vec::new();
        let notch_units = |acc: &mut i32| {
            let whole = *acc / SCROLL_NOTCH;
            *acc -= whole * SCROLL_NOTCH;
            whole * SCROLL_NOTCH
        };
        let down = notch_units(&mut self.y);
        if down != 0 {
            events.push(InputEvent::Wheel {
                horizontal: false,
                delta: -down,
            });
        }
        let right = notch_units(&mut self.x);
        if right != 0 {
            events.push(InputEvent::Wheel {
                horizontal: true,
                delta: right,
            });
        }
        events
    }

    /// Forget a half-collected notch (pen off, viewer left).
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Tracks the keys that are down, so a release whose press was dropped sends nothing, and a
/// viewer that left (or Pen off, or a closing source) cannot leave a key or a modifier stuck.
#[derive(Debug, Default)]
pub struct KeyState {
    held: Vec<HidKey>,
}

impl KeyState {
    /// The event for a key phase, `None` for a release of a key that is not down. A repeated
    /// press of a held key is sent again (the desktop repeats it).
    pub fn event_for(&mut self, phase: KeyPhase, key: HidKey) -> Option<InputEvent> {
        match phase {
            KeyPhase::Down => {
                if !self.held.contains(&key) {
                    self.held.push(key);
                }
                Some(InputEvent::Key {
                    key: win_key(key),
                    release: false,
                })
            }
            KeyPhase::Up => {
                let at = self.held.iter().position(|k| *k == key)?;
                self.held.remove(at);
                Some(InputEvent::Key {
                    key: win_key(key),
                    release: true,
                })
            }
        }
    }

    /// Releases of every held key, last pressed first (modifiers go up after the keys they
    /// modified).
    pub fn force_release(&mut self) -> Vec<InputEvent> {
        self.held
            .drain(..)
            .rev()
            .map(|key| InputEvent::Key {
                key: win_key(key),
                release: true,
            })
            .collect()
    }

    pub fn is_held(&self, key: HidKey) -> bool {
        self.held.contains(&key)
    }
}

/// What the pen and keys are mapped onto: the shared monitor, or (W4) the shared window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputTarget {
    Monitor(MonitorId),
    /// The `HWND` value of the shared window.
    Window(isize),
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
    pointer_in_rect(monitors, monitor.rect, x, y)
}

/// Where a wire point lands inside `rect` (a monitor, or the shared window's rectangle),
/// normalised over the virtual desktop of `monitors`. `None` for an empty rectangle or no
/// monitors. A window partly off the desktop maps points onto the nearest desktop pixel.
///
/// **Unverified on hardware (W4):** whether `rect` is exactly what Windows.Graphics.Capture
/// delivers for the window. `sys` passes the visible frame (`DWMWA_EXTENDED_FRAME_BOUNDS`), not
/// `GetWindowRect`, which can include the invisible resize border; if the picture and the rect
/// differ by a few pixels the hardware test will show it (the log prints both sizes).
pub fn pointer_in_rect(monitors: &[MonitorInfo], rect: Rect, x: u16, y: u16) -> Option<(i32, i32)> {
    if rect.width == 0 || rect.height == 0 {
        return None;
    }
    let desktop = virtual_desktop(monitors)?;
    Some(normalise_virtual(
        wire_to_virtual_desktop(rect, x, y),
        desktop,
    ))
}

/// The rectangle input maps onto for a window in `state`, `None` while it is gone or
/// minimised (input is dropped and the window says so).
pub fn window_input_rect(state: WindowState) -> Option<Rect> {
    match state {
        WindowState::Open(rect) => Some(rect),
        WindowState::Gone | WindowState::Minimised => None,
    }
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

/// The window line when the shared window cannot be mapped (W4).
pub const WINDOW_GONE_MESSAGE: &str =
    "Pen input is paused: the shared window is minimised or closed. It resumes when the window \
     is restored.";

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

    fn ptr(x: i32, y: i32, change: Option<(MouseButton, bool)>) -> Option<InputEvent> {
        Some(InputEvent::Pointer {
            x,
            y,
            change: change.map(|(button, down)| ButtonChange { button, down }),
        })
    }

    const LEFT: PointerButton = PointerButton::Left;
    const RIGHT: PointerButton = PointerButton::Right;
    const MIDDLE: PointerButton = PointerButton::Middle;

    #[test]
    fn a_drag_is_down_then_moves_with_the_button_held_then_up() {
        let mut s = PointerState::default();
        assert_eq!(s.event_for(PointerPhase::Move, LEFT, 1, 2), ptr(1, 2, None));
        assert_eq!(
            s.event_for(PointerPhase::Down, LEFT, 3, 4),
            ptr(3, 4, Some((MouseButton::Left, true)))
        );
        assert!(s.is_held(MouseButton::Left));
        assert_eq!(s.event_for(PointerPhase::Move, LEFT, 5, 6), ptr(5, 6, None));
        assert_eq!(
            s.event_for(PointerPhase::Up, LEFT, 7, 8),
            ptr(7, 8, Some((MouseButton::Left, false)))
        );
        assert!(!s.is_held(MouseButton::Left));
    }

    #[test]
    fn right_and_middle_press_and_release_their_own_button() {
        let mut s = PointerState::default();
        assert_eq!(
            s.event_for(PointerPhase::Down, RIGHT, 1, 1),
            ptr(1, 1, Some((MouseButton::Right, true)))
        );
        assert!(s.is_held(MouseButton::Right) && !s.is_held(MouseButton::Left));
        // A release of another button that is not down sends nothing.
        assert_eq!(s.event_for(PointerPhase::Up, MIDDLE, 2, 2), None);
        assert_eq!(
            s.event_for(PointerPhase::Up, RIGHT, 2, 2),
            ptr(2, 2, Some((MouseButton::Right, false)))
        );
        assert_eq!(
            s.event_for(PointerPhase::Down, MIDDLE, 3, 3),
            ptr(3, 3, Some((MouseButton::Middle, true)))
        );
        // A move carries `left` on the wire but must not change anything about the middle.
        assert_eq!(s.event_for(PointerPhase::Move, LEFT, 4, 4), ptr(4, 4, None));
        assert!(s.is_held(MouseButton::Middle) && !s.is_held(MouseButton::Left));
    }

    #[test]
    fn a_release_without_a_press_sends_nothing() {
        let mut s = PointerState::default();
        assert_eq!(s.event_for(PointerPhase::Up, LEFT, 0, 0), None);
        assert!(s.force_release().is_empty());
    }

    #[test]
    fn every_held_button_is_released_where_it_last_was() {
        let mut s = PointerState::default();
        s.event_for(PointerPhase::Down, LEFT, 10, 20);
        s.event_for(PointerPhase::Down, RIGHT, 10, 20);
        s.event_for(PointerPhase::Move, LEFT, 30, 40);
        assert_eq!(
            s.force_release(),
            vec![
                ptr(30, 40, Some((MouseButton::Left, false))).unwrap(),
                ptr(30, 40, Some((MouseButton::Right, false))).unwrap(),
            ]
        );
        assert!(s.force_release().is_empty());
        assert!(!s.is_held(MouseButton::Left) && !s.is_held(MouseButton::Right));
    }

    fn wheel(horizontal: bool, delta: i32) -> InputEvent {
        InputEvent::Wheel { horizontal, delta }
    }

    #[test]
    fn scrolling_down_is_a_negative_wheel_and_right_is_positive() {
        let mut w = WheelState::default();
        assert_eq!(w.push(0, 120), vec![wheel(false, -120)]);
        assert_eq!(w.push(0, -240), vec![wheel(false, 240)]);
        assert_eq!(w.push(120, 0), vec![wheel(true, 120)]);
        assert_eq!(w.push(-360, 0), vec![wheel(true, -360)]);
        assert_eq!(w.push(120, 120), vec![wheel(false, -120), wheel(true, 120)]);
    }

    #[test]
    fn a_fraction_of_a_notch_waits_per_axis_and_adds_up() {
        let mut w = WheelState::default();
        assert!(w.push(0, 40).is_empty());
        assert!(w.push(50, 40).is_empty());
        // 40 + 40 + 40 = 120 on y; x has only 50 + 50.
        assert_eq!(w.push(50, 40), vec![wheel(false, -120)]);
        assert_eq!(w.push(20, 0), vec![wheel(true, 120)]);
        // Nothing is left over on either axis.
        assert!(w.push(0, 0).is_empty());
    }

    #[test]
    fn a_remainder_keeps_its_sign_and_does_not_leak_between_directions() {
        let mut w = WheelState::default();
        assert_eq!(w.push(0, 150), vec![wheel(false, -120)]); // 30 left
        assert!(w.push(0, -20).is_empty()); // 10 left
        assert!(w.push(0, -20).is_empty()); // -10 left
        assert_eq!(w.push(0, -110), vec![wheel(false, 120)]); // -120 -> one notch up
        w.push(0, 100);
        w.clear();
        assert!(w.push(0, 100).is_empty());
    }

    #[test]
    fn a_huge_scroll_is_clamped_to_ten_notches() {
        let mut w = WheelState::default();
        assert_eq!(w.push(0, i16::MAX), vec![wheel(false, -1200)]);
        assert_eq!(w.push(i16::MIN, 0), vec![wheel(true, -1200)]);
    }

    #[test]
    fn every_wheel_delta_is_a_multiple_of_wheel_delta() {
        let mut w = WheelState::default();
        for (dx, dy) in [(7, 13), (-91, 118), (119, -121), (1200, -1200), (3, 3)] {
            for e in w.push(dx, dy) {
                let InputEvent::Wheel { delta, .. } = e else {
                    panic!("{e:?}")
                };
                assert!(delta != 0 && delta % 120 == 0, "{delta}");
            }
        }
    }

    fn a_key(usage: u8) -> HidKey {
        HidKey::new(usage).unwrap()
    }

    fn key_ev(usage: u8, release: bool) -> InputEvent {
        InputEvent::Key {
            key: win_key(a_key(usage)),
            release,
        }
    }

    #[test]
    fn a_chord_is_modifier_down_key_down_key_up_modifier_up() {
        let mut k = KeyState::default();
        let (ctrl, c) = (0xE0, 0x06);
        assert_eq!(
            k.event_for(KeyPhase::Down, a_key(ctrl)),
            Some(key_ev(ctrl, false))
        );
        assert_eq!(
            k.event_for(KeyPhase::Down, a_key(c)),
            Some(key_ev(c, false))
        );
        assert!(k.is_held(a_key(ctrl)) && k.is_held(a_key(c)));
        assert_eq!(k.event_for(KeyPhase::Up, a_key(c)), Some(key_ev(c, true)));
        assert_eq!(
            k.event_for(KeyPhase::Up, a_key(ctrl)),
            Some(key_ev(ctrl, true))
        );
        assert!(k.force_release().is_empty());
    }

    #[test]
    fn a_key_release_without_a_press_sends_nothing() {
        let mut k = KeyState::default();
        assert_eq!(k.event_for(KeyPhase::Up, a_key(0x04)), None);
    }

    #[test]
    fn a_repeated_press_is_sent_again_and_released_once() {
        let mut k = KeyState::default();
        assert!(k.event_for(KeyPhase::Down, a_key(0x2A)).is_some());
        assert!(k.event_for(KeyPhase::Down, a_key(0x2A)).is_some());
        assert_eq!(k.force_release(), vec![key_ev(0x2A, true)]);
    }

    #[test]
    fn leaving_with_keys_held_releases_them_all_last_pressed_first() {
        let mut k = KeyState::default();
        for usage in [0xE1, 0xE2, 0x4F] {
            k.event_for(KeyPhase::Down, a_key(usage));
        }
        assert_eq!(
            k.force_release(),
            vec![key_ev(0x4F, true), key_ev(0xE2, true), key_ev(0xE1, true)]
        );
        assert!(!k.is_held(a_key(0xE1)));
        assert!(k.force_release().is_empty());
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

    #[test]
    fn pointer_in_a_window_covers_exactly_the_window_rectangle() {
        let m = [mon("\\\\.\\DISPLAY1", 0, 0, 1920, 1080, true)];
        let window = Rect {
            x: 960,
            y: 540,
            width: 801,
            height: 401,
        };
        // Wire 0 is the window's first pixel (960, 540), 65535 its last (1760, 940).
        let first = pointer_in_rect(&m, window, 0, 0).unwrap();
        let last = pointer_in_rect(&m, window, 65535, 65535).unwrap();
        assert_eq!(
            first,
            normalise_virtual((960, 540), virtual_desktop(&m).unwrap())
        );
        assert_eq!(
            last,
            normalise_virtual((1760, 940), virtual_desktop(&m).unwrap())
        );
        // The middle of the picture is the middle of the window.
        let mid = pointer_in_rect(&m, window, 32768, 32768).unwrap();
        assert_eq!(
            mid,
            normalise_virtual((1360, 740), virtual_desktop(&m).unwrap())
        );
    }

    #[test]
    fn a_window_on_a_second_monitor_with_a_negative_origin_maps_there() {
        let m = [
            mon("\\\\.\\DISPLAY1", 0, 0, 1920, 1080, true),
            mon("\\\\.\\DISPLAY2", -1280, -400, 1280, 1024, false),
        ];
        let window = Rect {
            x: -1000,
            y: -300,
            width: 400,
            height: 300,
        };
        let desktop = virtual_desktop(&m).unwrap();
        assert_eq!(
            pointer_in_rect(&m, window, 0, 0),
            Some(normalise_virtual((-1000, -300), desktop))
        );
        assert_eq!(
            pointer_in_rect(&m, window, 65535, 65535),
            Some(normalise_virtual((-601, -1), desktop))
        );
    }

    #[test]
    fn a_window_partly_off_the_desktop_never_leaves_it() {
        let m = [mon("\\\\.\\DISPLAY1", 0, 0, 1920, 1080, true)];
        let window = Rect {
            x: 1800,
            y: 1000,
            width: 400,
            height: 300,
        };
        let (nx, ny) = pointer_in_rect(&m, window, 65535, 65535).unwrap();
        assert_eq!((nx, ny), (65535, 65535));
    }

    #[test]
    fn an_empty_window_rectangle_or_no_monitor_drops_the_input() {
        let m = [mon("\\\\.\\DISPLAY1", 0, 0, 1920, 1080, true)];
        let empty = Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 10,
        };
        assert_eq!(pointer_in_rect(&m, empty, 1, 1), None);
        let some = Rect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        assert_eq!(pointer_in_rect(&[], some, 1, 1), None);
    }

    #[test]
    fn only_an_open_window_takes_input() {
        let r = Rect {
            x: 1,
            y: 2,
            width: 3,
            height: 4,
        };
        assert_eq!(window_input_rect(WindowState::Open(r)), Some(r));
        assert_eq!(window_input_rect(WindowState::Minimised), None);
        assert_eq!(window_input_rect(WindowState::Gone), None);
        assert!(WINDOW_GONE_MESSAGE.contains("window"));
    }

    #[test]
    fn text_is_utf16_units_down_and_up_with_enter_and_tab_as_keys() {
        let unit = |u: u16| {
            [
                InputEvent::Unit {
                    unit: u,
                    release: false,
                },
                InputEvent::Unit {
                    unit: u,
                    release: true,
                },
            ]
        };
        assert_eq!(text_events("aä"), [unit(0x61), unit(0xE4)].concat());
        // U+1F600 is the surrogate pair D83D DE00: two events pairs, high first.
        assert_eq!(text_events("😀"), [unit(0xD83D), unit(0xDE00)].concat());
        assert_eq!(text_events("ll"), [unit(0x6C), unit(0x6C)].concat());
        let enter = win_key(HidKey::ENTER);
        assert_eq!(
            text_events("\n")[..],
            [
                InputEvent::Key {
                    key: enter,
                    release: false
                },
                InputEvent::Key {
                    key: enter,
                    release: true
                }
            ]
        );
        assert_eq!(text_events("\t").len(), 2);
        assert!(matches!(text_events("\t")[0], InputEvent::Key { .. }));
        // Other controls are never typed; a whole message stays bounded: 64 astral
        // characters are 64 * 2 units * 2 events.
        assert!(text_events("\x1b\0\r").is_empty());
        assert_eq!(text_events(&"😀".repeat(64)).len(), 256);
    }
}
