//! USB HID usage (protocol 15's key identity) to Linux evdev key code, the number the
//! RemoteDesktop portal's `NotifyKeyboardKeycode` takes. Pure table, no portal needed.
//!
//! Why keycodes and not keysyms (`NotifyKeyboardKeysym`): the viewer reports the *physical*
//! key, the presenter's keymap decides the character (like sitting at the presenter), and a
//! keycode is exactly that. With a keysym the compositor has to find a key that produces the
//! symbol, which breaks for modifiers and shortcuts and ignores the user's layout. The values
//! are the Linux input event codes (`linux/input-event-codes.h`, a public kernel UAPI header,
//! the same numbers the portal documents as "evdev keycode"); the HID side is the USB HID
//! Usage Tables, Keyboard/Keypad page 0x07.

use mirrorwire_proto::input::HidKey;

/// The evdev code of `key`; `None` for a usage the table does not know (cannot happen for a
/// [`HidKey`], the test pins that).
pub fn evdev(key: HidKey) -> Option<u16> {
    let u = key.usage();
    Some(match u {
        // a..z
        0x04..=0x1D => {
            const LETTERS: [u16; 26] = [
                30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22,
                47, 17, 45, 21, 44,
            ];
            *LETTERS.get(usize::from(u - 0x04))?
        }
        // 1..9 are KEY_1..KEY_9 (2..10), 0 is KEY_0 (11)
        0x1E..=0x26 => u16::from(u - 0x1E) + 2,
        0x27 => 11,
        0x28 => 28, // Enter
        0x29 => 1,  // Escape
        0x2A => 14, // Backspace
        0x2B => 15, // Tab
        0x2C => 57, // Space
        0x2D => 12, // -
        0x2E => 13, // =
        0x2F => 26, // [
        0x30 => 27, // ]
        // `\` and the ISO "Non-US #" key share KEY_BACKSLASH in the kernel's own HID table.
        0x31 | 0x32 => 43,
        0x33 => 39,                              // ;
        0x34 => 40,                              // '
        0x35 => 41,                              // `
        0x36 => 51,                              // ,
        0x37 => 52,                              // .
        0x38 => 53,                              // /
        0x39 => 58,                              // Caps Lock
        0x3A..=0x43 => u16::from(u - 0x3A) + 59, // F1..F10
        0x44 => 87,                              // F11
        0x45 => 88,                              // F12
        0x46 => 99,                              // Print Screen (KEY_SYSRQ)
        0x47 => 70,                              // Scroll Lock
        0x48 => 119,                             // Pause
        0x49 => 110,                             // Insert
        0x4A => 102,                             // Home
        0x4B => 104,                             // Page Up
        0x4C => 111,                             // Delete
        0x4D => 107,                             // End
        0x4E => 109,                             // Page Down
        0x4F => 106,                             // Right
        0x50 => 105,                             // Left
        0x51 => 108,                             // Down
        0x52 => 103,                             // Up
        0x53 => 69,                              // Num Lock
        0x54 => 98,                              // KP /
        0x55 => 55,                              // KP *
        0x56 => 74,                              // KP -
        0x57 => 78,                              // KP +
        0x58 => 96,                              // KP Enter
        // KP 1..9 are laid out 1 2 3 / 4 5 6 / 7 8 9 in the kernel's numbering.
        0x59 => 79,
        0x5A => 80,
        0x5B => 81,
        0x5C => 75,
        0x5D => 76,
        0x5E => 77,
        0x5F => 71,
        0x60 => 72,
        0x61 => 73,
        0x62 => 82,  // KP 0
        0x63 => 83,  // KP .
        0x64 => 86,  // the ISO `<>|` key (KEY_102ND)
        0x65 => 127, // Menu (KEY_COMPOSE)
        0xE0 => 29,  // Left Ctrl
        0xE1 => 42,  // Left Shift
        0xE2 => 56,  // Left Alt
        0xE3 => 125, // Left GUI (KEY_LEFTMETA)
        0xE4 => 97,  // Right Ctrl
        0xE5 => 54,  // Right Shift
        0xE6 => 100, // Right Alt (AltGr on most layouts)
        0xE7 => 126, // Right GUI
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn code(usage: u8) -> u16 {
        evdev(HidKey::new(usage).unwrap()).unwrap()
    }

    #[test]
    fn every_accepted_key_has_a_code_and_only_one_alias_exists() {
        let mut seen: HashMap<u16, u8> = HashMap::new();
        for key in HidKey::all() {
            let c = evdev(key).unwrap_or_else(|| panic!("no code for {:#x}", key.usage()));
            if let Some(other) = seen.insert(c, key.usage()) {
                assert_eq!((other, key.usage()), (0x31, 0x32), "duplicate code {c}");
            }
        }
    }

    /// Spot checks against the kernel's input-event-codes.h (not derived from this table).
    #[test]
    fn known_codes() {
        assert_eq!(code(0x04), 30, "A");
        assert_eq!(
            code(0x1D),
            44,
            "HID Z (a German keyboard prints Y here) is KEY_Z"
        );
        assert_eq!(code(0x1C), 21, "HID Y is KEY_Y");
        assert_eq!(code(0x14), 16, "Q");
        assert_eq!(code(0x10), 50, "M");
        assert_eq!(code(0x1E), 2, "1");
        assert_eq!(code(0x26), 10, "9");
        assert_eq!(code(0x27), 11, "0");
        assert_eq!(code(0x28), 28, "Enter");
        assert_eq!(code(0x29), 1, "Esc");
        assert_eq!(code(0x2A), 14, "Backspace");
        assert_eq!(code(0x2C), 57, "Space");
        assert_eq!(code(0x3A), 59, "F1");
        assert_eq!(code(0x43), 68, "F10");
        assert_eq!(code(0x45), 88, "F12");
        assert_eq!(code(0x4F), 106, "Right");
        assert_eq!(code(0x50), 105, "Left");
        assert_eq!(code(0x51), 108, "Down");
        assert_eq!(code(0x52), 103, "Up");
        assert_eq!(code(0x59), 79, "KP1");
        assert_eq!(code(0x61), 73, "KP9");
        assert_eq!(code(0x62), 82, "KP0");
        assert_eq!(code(0x64), 86, "ISO <>|");
        assert_eq!(code(0xE0), 29, "Left Ctrl");
        assert_eq!(code(0xE1), 42, "Left Shift");
        assert_eq!(code(0xE2), 56, "Left Alt");
        assert_eq!(code(0xE3), 125, "Left Super");
        assert_eq!(code(0xE6), 100, "Right Alt");
    }

    #[test]
    fn the_four_slide_keys_keep_their_old_keys() {
        // Protocol 14 tapped keysyms Right/Left/Space/Escape; the same physical keys now.
        assert_eq!(evdev(HidKey::RIGHT_ARROW), Some(106));
        assert_eq!(evdev(HidKey::LEFT_ARROW), Some(105));
        assert_eq!(evdev(HidKey::SPACE), Some(57));
        assert_eq!(evdev(HidKey::ESCAPE), Some(1));
    }
}
