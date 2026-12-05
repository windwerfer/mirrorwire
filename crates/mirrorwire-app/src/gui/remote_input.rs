//! The desktop viewer's side of protocol 15: turns egui's events into key, scroll and
//! right/middle-button messages while the Pen button is on. Pure functions over egui's event
//! values, so the mapping is tested without a window.
//!
//! Keys are sent as **physical** keys (USB HID usage, protocol.md): egui's `physical_key` is
//! the key's position, not the character. Characters typed through an IME, dead keys or the
//! compose key are *not* forwarded (no text path exists on the wire); the keys that make
//! them are. System shortcuts the compositor grabs (Super, Alt+Tab, Ctrl+Alt+Del, the
//! media keys) never reach the viewer and cannot be forwarded.

use eframe::egui;
use mirrorwire_proto::control::{Control, PointerPhase};
use mirrorwire_proto::input::{HidKey, KeyPhase, PointerButton, ScrollSampler};

/// The USB HID usage of an egui key (physical position, US-layout names), `None` for keys
/// without one (browser keys, F13 and up, the clipboard keys).
pub fn usage_for(key: egui::Key) -> Option<HidKey> {
    use egui::Key as K;
    let usage: u8 = match key {
        K::A => 0x04,
        K::B => 0x05,
        K::C => 0x06,
        K::D => 0x07,
        K::E => 0x08,
        K::F => 0x09,
        K::G => 0x0A,
        K::H => 0x0B,
        K::I => 0x0C,
        K::J => 0x0D,
        K::K => 0x0E,
        K::L => 0x0F,
        K::M => 0x10,
        K::N => 0x11,
        K::O => 0x12,
        K::P => 0x13,
        K::Q => 0x14,
        K::R => 0x15,
        K::S => 0x16,
        K::T => 0x17,
        K::U => 0x18,
        K::V => 0x19,
        K::W => 0x1A,
        K::X => 0x1B,
        K::Y => 0x1C,
        K::Z => 0x1D,
        K::Num1 => 0x1E,
        K::Num2 => 0x1F,
        K::Num3 => 0x20,
        K::Num4 => 0x21,
        K::Num5 => 0x22,
        K::Num6 => 0x23,
        K::Num7 => 0x24,
        K::Num8 => 0x25,
        K::Num9 => 0x26,
        K::Num0 => 0x27,
        K::Enter => 0x28,
        K::Escape => 0x29,
        K::Backspace => 0x2A,
        K::Tab => 0x2B,
        K::Space => 0x2C,
        K::Minus => 0x2D,
        K::Equals => 0x2E,
        K::OpenBracket => 0x2F,
        K::CloseBracket => 0x30,
        K::Backslash => 0x31,
        K::Semicolon => 0x33,
        K::Quote => 0x34,
        K::Backtick => 0x35,
        K::Comma => 0x36,
        K::Period => 0x37,
        K::Slash => 0x38,
        K::CapsLock => 0x39,
        K::F1 => 0x3A,
        K::F2 => 0x3B,
        K::F3 => 0x3C,
        K::F4 => 0x3D,
        K::F5 => 0x3E,
        K::F6 => 0x3F,
        K::F7 => 0x40,
        K::F8 => 0x41,
        K::F9 => 0x42,
        K::F10 => 0x43,
        K::F11 => 0x44,
        K::F12 => 0x45,
        K::PrintScreen => 0x46,
        K::ScrollLock => 0x47,
        K::Pause => 0x48,
        K::Insert => 0x49,
        K::Home => 0x4A,
        K::PageUp => 0x4B,
        K::Delete => 0x4C,
        K::End => 0x4D,
        K::PageDown => 0x4E,
        K::ArrowRight => 0x4F,
        K::ArrowLeft => 0x50,
        K::ArrowDown => 0x51,
        K::ArrowUp => 0x52,
        K::NumLock => 0x53,
        // egui reports the keypad's + as Plus (the only keypad key with its own name); the
        // other keypad keys arrive as the main block's digits and operators.
        K::Plus => 0x57,
        K::IntlBackslash => 0x64,
        K::Menu => 0x65,
        K::ControlLeft => 0xE0,
        K::ShiftLeft => 0xE1,
        K::AltLeft => 0xE2,
        K::SuperLeft => 0xE3,
        K::ControlRight => 0xE4,
        K::ShiftRight => 0xE5,
        K::AltRight => 0xE6,
        K::SuperRight => 0xE7,
        _ => return None,
    };
    HidKey::new(usage)
}

/// What the viewer has pressed on the presenter and the scroll it has not sent yet.
#[derive(Default)]
pub struct RemoteInputState {
    held: Vec<HidKey>,
    scroll: ScrollSampler,
    /// Right and middle button: held, and the position of the press (a release without a
    /// pointer position, e.g. after a tap, goes where the button went down).
    buttons: [(bool, (u16, u16)); 2],
}

fn key_msg(phase: KeyPhase, key: HidKey) -> Control {
    Control::Key {
        phase,
        usage: key.usage(),
    }
}

impl RemoteInputState {
    /// Keyboard events of one frame (call only while the Pen button is on, the window has
    /// focus and no menu is open). Auto-repeat is not sent: the presenter's desktop repeats a
    /// held key itself.
    pub fn keys(&mut self, events: &[egui::Event]) -> Vec<Control> {
        let mut out = Vec::new();
        for event in events {
            match event {
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    ..
                } => {
                    if *repeat {
                        continue;
                    }
                    let Some(hid) = usage_for(physical_key.unwrap_or(*key)) else {
                        continue;
                    };
                    if *pressed {
                        if !self.held.contains(&hid) {
                            self.held.push(hid);
                            out.push(key_msg(KeyPhase::Down, hid));
                        }
                    } else if self.held.contains(&hid) {
                        self.held.retain(|k| *k != hid);
                        out.push(key_msg(KeyPhase::Up, hid));
                    }
                }
                // egui turns Ctrl+C/X/V into these and emits no key event for the letter: the
                // held Ctrl was sent as a key, so tapping the letter completes the shortcut.
                egui::Event::Copy => tap(&mut out, 0x06),
                egui::Event::Cut => tap(&mut out, 0x1B),
                egui::Event::Paste(_) | egui::Event::PasteImage(_) => tap(&mut out, 0x19),
                // Focus lost: key releases may never arrive.
                egui::Event::WindowFocused(false) => out.extend(self.release_keys()),
                _ => {}
            }
        }
        out
    }

    /// Wheel events of one frame. `over` says whether the pointer is on the picture. Returns
    /// one `scroll` message when at least one scroll unit has collected.
    pub fn scroll(&mut self, events: &[egui::Event], over: bool) -> Option<Control> {
        for event in events {
            if let egui::Event::MouseWheel { unit, delta, .. } = event {
                if !over {
                    continue;
                }
                match unit {
                    egui::MouseWheelUnit::Line => self.scroll.push_lines(delta.x, delta.y),
                    // A page is about ten lines.
                    egui::MouseWheelUnit::Page => {
                        self.scroll.push_lines(delta.x * 10.0, delta.y * 10.0)
                    }
                    egui::MouseWheelUnit::Point => self.scroll.push_points(delta.x, delta.y),
                }
            }
        }
        self.scroll
            .take()
            .map(|(dx, dy)| Control::Scroll { dx, dy })
    }

    /// Right and middle button, from egui's pointer state: `pressed`/`down` per button
    /// `[secondary, middle]`. A press needs the pointer over the picture; the release is sent
    /// wherever the pointer is (and where it went down when no position is known).
    pub fn buttons(
        &mut self,
        pos: Option<(u16, u16)>,
        over: bool,
        pressed: [bool; 2],
        down: [bool; 2],
    ) -> Vec<Control> {
        const WHICH: [PointerButton; 2] = [PointerButton::Right, PointerButton::Middle];
        let mut out = Vec::new();
        for (((slot, which), pressed), down) in
            self.buttons.iter_mut().zip(WHICH).zip(pressed).zip(down)
        {
            let (held, at) = *slot;
            if !held && pressed && over {
                if let Some((x, y)) = pos {
                    *slot = (true, (x, y));
                    out.push(pointer(PointerPhase::Down, which, x, y));
                }
            } else if held && !down {
                let (x, y) = pos.unwrap_or(at);
                slot.0 = false;
                out.push(pointer(PointerPhase::Up, which, x, y));
            }
        }
        out
    }

    /// Let go of every key (focus lost, Pen switched off).
    pub fn release_keys(&mut self) -> Vec<Control> {
        std::mem::take(&mut self.held)
            .into_iter()
            .map(|k| key_msg(KeyPhase::Up, k))
            .collect()
    }

    /// Let go of everything this state holds: keys and the two buttons, and forget a
    /// half-collected scroll.
    pub fn release_all(&mut self) -> Vec<Control> {
        let mut out = self.release_keys();
        for (slot, which) in self
            .buttons
            .iter_mut()
            .zip([PointerButton::Right, PointerButton::Middle])
        {
            let (held, (x, y)) = std::mem::take(slot);
            if held {
                out.push(pointer(PointerPhase::Up, which, x, y));
            }
        }
        self.scroll.clear();
        out
    }
}

fn tap(out: &mut Vec<Control>, usage: u8) {
    if let Some(k) = HidKey::new(usage) {
        out.push(key_msg(KeyPhase::Down, k));
        out.push(key_msg(KeyPhase::Up, k));
    }
}

fn pointer(phase: PointerPhase, button: PointerButton, x: u16, y: u16) -> Control {
    Control::Pointer {
        phase,
        button,
        x,
        y,
        pressure: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: egui::Key, physical: Option<egui::Key>, pressed: bool, repeat: bool) -> egui::Event {
        egui::Event::Key {
            key: k,
            physical_key: physical,
            pressed,
            repeat,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn k(phase: KeyPhase, usage: u8) -> Control {
        Control::Key { phase, usage }
    }

    #[test]
    fn every_mapped_key_is_accepted_by_the_presenter_and_unique() {
        let mut seen = std::collections::HashSet::new();
        let mut n = 0;
        for key in egui::Key::ALL {
            if let Some(h) = usage_for(*key) {
                assert!(seen.insert(h), "{key:?} maps to a usage another key has");
                n += 1;
            }
        }
        assert_eq!(n, 90, "the mapped key count changed");
        // Keys that must not map.
        assert_eq!(usage_for(egui::Key::BrowserBack), None);
        assert_eq!(usage_for(egui::Key::F13), None);
    }

    /// Layout independence: the viewer sends the position (physical key), whatever character
    /// its own layout prints there. A German keyboard's Y key is egui `physical_key` Z.
    #[test]
    fn the_physical_key_wins_over_the_character() {
        let mut s = RemoteInputState::default();
        let out = s.keys(&[key(egui::Key::Y, Some(egui::Key::Z), true, false)]);
        assert_eq!(out, vec![k(KeyPhase::Down, 0x1D)]);
        let out = s.keys(&[key(egui::Key::Y, Some(egui::Key::Z), false, false)]);
        assert_eq!(out, vec![k(KeyPhase::Up, 0x1D)]);
        // No physical key (some platforms): the logical one.
        let out = s.keys(&[key(egui::Key::Enter, None, true, false)]);
        assert_eq!(out, vec![k(KeyPhase::Down, 0x28)]);
    }

    #[test]
    fn repeat_is_not_sent_and_a_release_needs_a_press() {
        let mut s = RemoteInputState::default();
        let a = egui::Key::A;
        assert_eq!(s.keys(&[key(a, Some(a), true, false)]).len(), 1);
        assert!(s.keys(&[key(a, Some(a), true, true)]).is_empty());
        assert!(
            s.keys(&[key(a, Some(a), true, false)]).is_empty(),
            "already down"
        );
        assert_eq!(s.keys(&[key(a, Some(a), false, false)]).len(), 1);
        assert!(s.keys(&[key(a, Some(a), false, false)]).is_empty());
    }

    #[test]
    fn a_shortcut_is_modifier_down_key_down_up_modifier_up() {
        let mut s = RemoteInputState::default();
        let ctrl = egui::Key::ControlLeft;
        let out = s.keys(&[
            key(ctrl, Some(ctrl), true, false),
            key(egui::Key::T, Some(egui::Key::T), true, false),
            key(egui::Key::T, Some(egui::Key::T), false, false),
            key(ctrl, Some(ctrl), false, false),
        ]);
        assert_eq!(
            out,
            vec![
                k(KeyPhase::Down, 0xE0),
                k(KeyPhase::Down, 0x17),
                k(KeyPhase::Up, 0x17),
                k(KeyPhase::Up, 0xE0)
            ]
        );
    }

    #[test]
    fn clipboard_shortcuts_complete_after_ctrl() {
        let mut s = RemoteInputState::default();
        assert_eq!(
            s.keys(&[egui::Event::Copy]),
            vec![k(KeyPhase::Down, 0x06), k(KeyPhase::Up, 0x06)]
        );
        assert_eq!(s.keys(&[egui::Event::Paste("x".into())]).len(), 2);
    }

    #[test]
    fn losing_focus_or_leaving_pen_releases_every_key() {
        let mut s = RemoteInputState::default();
        let shift = egui::Key::ShiftLeft;
        s.keys(&[
            key(shift, Some(shift), true, false),
            key(egui::Key::A, Some(egui::Key::A), true, false),
        ]);
        let out = s.keys(&[egui::Event::WindowFocused(false)]);
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|c| matches!(
            c,
            Control::Key {
                phase: KeyPhase::Up,
                ..
            }
        )));
        assert!(s.release_all().is_empty(), "nothing left to release");
        s.keys(&[key(shift, Some(shift), true, false)]);
        assert_eq!(s.release_all(), vec![k(KeyPhase::Up, 0xE1)]);
    }

    fn wheel(unit: egui::MouseWheelUnit, dx: f32, dy: f32) -> egui::Event {
        egui::Event::MouseWheel {
            unit,
            delta: egui::vec2(dx, dy),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn wheel_becomes_scroll_units_with_the_wire_sign() {
        let mut s = RemoteInputState::default();
        // One notch up (egui: positive y = up) is three lines of 40 units, negative on the wire.
        assert_eq!(
            s.scroll(&[wheel(egui::MouseWheelUnit::Line, 0.0, 3.0)], true),
            Some(Control::Scroll { dx: 0, dy: -120 })
        );
        assert_eq!(
            s.scroll(&[wheel(egui::MouseWheelUnit::Line, -1.0, -3.0)], true),
            Some(Control::Scroll { dx: 40, dy: 120 })
        );
        // Off the picture: nothing.
        assert_eq!(
            s.scroll(&[wheel(egui::MouseWheelUnit::Line, 0.0, 3.0)], false),
            None
        );
        assert_eq!(s.scroll(&[], true), None);
    }

    #[test]
    fn right_and_middle_press_and_release_with_positions() {
        let mut s = RemoteInputState::default();
        let out = s.buttons(Some((10, 20)), true, [true, false], [true, false]);
        assert_eq!(
            out,
            vec![pointer(PointerPhase::Down, PointerButton::Right, 10, 20)]
        );
        // Held: nothing new while it stays down.
        assert!(s
            .buttons(Some((11, 21)), true, [false, false], [true, false])
            .is_empty());
        // Released with no position (a tap): goes where it went down.
        let out = s.buttons(None, false, [false, false], [false, false]);
        assert_eq!(
            out,
            vec![pointer(PointerPhase::Up, PointerButton::Right, 10, 20)]
        );
        // A press outside the picture is not sent.
        assert!(s
            .buttons(Some((1, 1)), false, [false, true], [false, true])
            .is_empty());
        let out = s.buttons(Some((5, 6)), true, [false, true], [false, true]);
        assert_eq!(
            out,
            vec![pointer(PointerPhase::Down, PointerButton::Middle, 5, 6)]
        );
        assert_eq!(
            s.release_all(),
            vec![pointer(PointerPhase::Up, PointerButton::Middle, 5, 6)]
        );
    }
}
