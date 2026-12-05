//! HID usage -> Windows key (W3, plan section 6): a pure table, tested on every platform.
//!
//! A protocol 15 key is a *physical* key (USB HID usage, Keyboard/Keypad page). Windows names
//! physical keys by scan code, so the key is sent with `KEYEVENTF_SCANCODE` and the presenter's
//! own keyboard layout decides which character it types (German `z`/`y`, AltGr, dead keys),
//! exactly as if the user sat at the presenter.
//!
//! Source: Microsoft Learn, "Keyboard Input Overview", section "Scan Codes" (the table of HID
//! usage -> "Scan 1 Make" as presently recognised by Windows) and "Extended-Key Flag"
//! (<https://learn.microsoft.com/en-us/windows/win32/inputdev/about-keyboard-input>). A make
//! code `0xE0xx` is scan `xx` with `KEYEVENTF_EXTENDEDKEY`. Two keys are the exception and go
//! by virtual-key code (`KeyCode::Vk`) because that table does not give one unambiguous single
//! scan code for them: Pause (`E1 1D 45`, a three byte sequence) and Num Lock (`0x45`, the same
//! scan code as Pause without the flag; the page says it "is not considered an extended key").

use mirrorwire_proto::input::HidKey;

/// How a key is named to `SendInput`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCode {
    /// `wScan` with `KEYEVENTF_SCANCODE` (`wVk` is 0).
    Scan(u8),
    /// `wVk`, no scan code.
    Vk(u16),
}

/// A key as Windows names it: the code plus `KEYEVENTF_EXTENDEDKEY` (the `0xE0` prefix).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WinKey {
    pub code: KeyCode,
    pub extended: bool,
}

const fn plain(scan: u8) -> WinKey {
    WinKey {
        code: KeyCode::Scan(scan),
        extended: false,
    }
}

const fn ext(scan: u8) -> WinKey {
    WinKey {
        code: KeyCode::Scan(scan),
        extended: true,
    }
}

/// winuser.h `VK_PAUSE` and `VK_NUMLOCK`.
const VK_PAUSE: u16 = 0x13;
const VK_NUMLOCK: u16 = 0x90;

/// `table[index]`, 0 (no key) outside it.
fn at(table: &[u8], index: u8) -> u8 {
    table.get(usize::from(index)).copied().unwrap_or(0)
}

/// The Windows key for an accepted HID usage. Total over [`HidKey`] (a test walks
/// `HidKey::all()`).
pub fn win_key(key: HidKey) -> WinKey {
    /// Scan codes of usages 0x04..=0x1D (A to Z).
    const LETTERS: [u8; 26] = [
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18,
        0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
    ];
    /// Scan codes of the keypad usages 0x59..=0x62 (1 to 9, then 0).
    const KEYPAD_DIGITS: [u8; 10] = [0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x52];
    let u = key.usage();
    match u {
        0x04..=0x1D => plain(at(&LETTERS, u - 0x04)),
        0x1E..=0x27 => plain(u - 0x1E + 0x02),
        0x28 => plain(0x1C), // Enter
        0x29 => plain(0x01), // Escape
        0x2A => plain(0x0E), // Backspace
        0x2B => plain(0x0F), // Tab
        0x2C => plain(0x39), // Space
        0x2D => plain(0x0C), // - _
        0x2E => plain(0x0D), // = +
        0x2F => plain(0x1A), // [
        0x30 => plain(0x1B), // ]
        0x31 => plain(0x2B), // \ |
        0x32 => plain(0x2B), // Non-US # ~ (the same scan code in Microsoft's table)
        0x33 => plain(0x27), // ;
        0x34 => plain(0x28), // '
        0x35 => plain(0x29), // `
        0x36 => plain(0x33), // ,
        0x37 => plain(0x34), // .
        0x38 => plain(0x35), // /
        0x39 => plain(0x3A), // Caps Lock
        0x3A..=0x43 => plain(u - 0x3A + 0x3B),
        0x44 => plain(0x57), // F11
        0x45 => plain(0x58), // F12
        0x46 => ext(0x37),   // Print Screen
        0x47 => plain(0x46), // Scroll Lock
        0x48 => WinKey {
            code: KeyCode::Vk(VK_PAUSE),
            extended: false,
        },
        0x49 => ext(0x52), // Insert
        0x4A => ext(0x47), // Home
        0x4B => ext(0x49), // Page Up
        0x4C => ext(0x53), // Delete
        0x4D => ext(0x4F), // End
        0x4E => ext(0x51), // Page Down
        0x4F => ext(0x4D), // Right
        0x50 => ext(0x4B), // Left
        0x51 => ext(0x50), // Down
        0x52 => ext(0x48), // Up
        0x53 => WinKey {
            code: KeyCode::Vk(VK_NUMLOCK),
            extended: false,
        },
        0x54 => ext(0x35),   // keypad /
        0x55 => plain(0x37), // keypad *
        0x56 => plain(0x4A), // keypad -
        0x57 => plain(0x4E), // keypad +
        0x58 => ext(0x1C),   // keypad Enter
        0x59..=0x62 => plain(at(&KEYPAD_DIGITS, u - 0x59)),
        0x63 => plain(0x53), // keypad .
        0x64 => plain(0x56), // Non-US \ | (the ISO key next to left Shift)
        0x65 => ext(0x5D),   // Application (menu)
        0xE0 => plain(0x1D), // Left Ctrl
        0xE1 => plain(0x2A), // Left Shift
        0xE2 => plain(0x38), // Left Alt
        0xE3 => ext(0x5B),   // Left Windows
        0xE4 => ext(0x1D),   // Right Ctrl
        0xE5 => plain(0x36), // Right Shift
        0xE6 => ext(0x38),   // Right Alt (AltGr on layouts that have it)
        0xE7 => ext(0x5C),   // Right Windows
        // `HidKey::new` accepts nothing else. A usage added there without a row here is a
        // missing key, caught by `every_accepted_key_is_mapped`; at run time it is the
        // harmless "no key" scan code 0, which Windows ignores.
        _ => plain(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn key(usage: u8) -> WinKey {
        win_key(HidKey::new(usage).unwrap())
    }

    #[test]
    fn every_accepted_key_is_mapped_to_a_real_code() {
        let mut n = 0;
        for k in HidKey::all() {
            n += 1;
            assert_ne!(
                win_key(k).code,
                KeyCode::Scan(0),
                "usage {:#04x}",
                k.usage()
            );
        }
        assert_eq!(n, 0x62 + 8, "0x04..=0x65 is 98 keys, plus 8 modifiers");
    }

    #[test]
    fn only_the_iso_hash_and_backslash_share_a_code() {
        let mut seen: HashMap<WinKey, u8> = HashMap::new();
        for k in HidKey::all() {
            if let Some(other) = seen.insert(win_key(k), k.usage()) {
                assert_eq!(
                    (other, k.usage()),
                    (0x31, 0x32),
                    "{other:#x} and {:#x}",
                    k.usage()
                );
            }
        }
    }

    #[test]
    fn letters_digits_and_the_main_block_match_microsofts_table() {
        // Spot checks against the table rows, in the order of the page.
        assert_eq!(key(0x04), plain(0x1E)); // A
        assert_eq!(key(0x1D), plain(0x2C)); // Z (the key a German layout prints Y on)
        assert_eq!(key(0x1C), plain(0x15)); // Y (prints Z on a German layout)
        assert_eq!(key(0x1E), plain(0x02)); // 1
        assert_eq!(key(0x27), plain(0x0B)); // 0
        assert_eq!(key(0x28), plain(0x1C)); // Enter
        assert_eq!(key(0x2A), plain(0x0E)); // Backspace
        assert_eq!(key(0x2C), plain(0x39)); // Space
        assert_eq!(key(0x35), plain(0x29)); // grave
        assert_eq!(key(0x3A), plain(0x3B)); // F1
        assert_eq!(key(0x43), plain(0x44)); // F10
        assert_eq!(key(0x44), plain(0x57)); // F11
        assert_eq!(key(0x45), plain(0x58)); // F12
        assert_eq!(key(0x64), plain(0x56)); // the ISO <>| key
    }

    #[test]
    fn the_letters_follow_the_qwerty_rows() {
        let row = |first: u8, letters: &str| {
            for (i, c) in letters.chars().enumerate() {
                let usage = 0x04 + (c as u8 - b'a');
                assert_eq!(key(usage), plain(first + i as u8), "{c}");
            }
        };
        row(0x10, "qwertyuiop"); // 0x10..=0x19
        row(0x1E, "asdfghjkl"); // 0x1E..=0x26
        row(0x2C, "zxcvbnm"); // 0x2C..=0x32
    }

    #[test]
    fn navigation_arrows_keypad_enter_and_right_hand_keys_are_extended() {
        for usage in [
            0x46, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x52, 0x54, 0x58, 0x65,
            0xE3, 0xE4, 0xE6, 0xE7,
        ] {
            assert!(key(usage).extended, "{usage:#04x}");
        }
        assert_eq!(key(0x4F), ext(0x4D)); // Right
        assert_eq!(key(0x50), ext(0x4B)); // Left
        assert_eq!(key(0x51), ext(0x50)); // Down
        assert_eq!(key(0x52), ext(0x48)); // Up
        assert_eq!(key(0x4C), ext(0x53)); // Delete
        assert_eq!(key(0xE6), ext(0x38)); // Right Alt = AltGr
    }

    #[test]
    fn the_keypad_is_not_extended_except_slash_and_enter() {
        assert_eq!(key(0x55), plain(0x37)); // *
        assert_eq!(key(0x56), plain(0x4A)); // -
        assert_eq!(key(0x57), plain(0x4E)); // +
        assert_eq!(key(0x59), plain(0x4F)); // 1
        assert_eq!(key(0x5D), plain(0x4C)); // 5
        assert_eq!(key(0x61), plain(0x49)); // 9
        assert_eq!(key(0x62), plain(0x52)); // 0
        assert_eq!(key(0x63), plain(0x53)); // .
                                            // Same scan codes as the navigation block, told apart by the extended flag only.
        assert_eq!(key(0x4D), ext(0x4F));
        assert_ne!(key(0x4D), key(0x59));
    }

    #[test]
    fn modifiers_are_keys_with_their_own_codes() {
        assert_eq!(key(0xE0), plain(0x1D));
        assert_eq!(key(0xE1), plain(0x2A));
        assert_eq!(key(0xE2), plain(0x38));
        assert_eq!(key(0xE3), ext(0x5B));
        assert_eq!(key(0xE4), ext(0x1D));
        assert_eq!(key(0xE5), plain(0x36));
        assert_eq!(key(0xE6), ext(0x38));
        assert_eq!(key(0xE7), ext(0x5C));
    }

    #[test]
    fn pause_and_num_lock_go_by_virtual_key() {
        assert_eq!(key(0x48).code, KeyCode::Vk(0x13));
        assert_eq!(key(0x53).code, KeyCode::Vk(0x90));
    }

    #[test]
    fn the_four_slide_keys_are_the_same_physical_keys_as_before() {
        assert_eq!(win_key(HidKey::RIGHT_ARROW), ext(0x4D));
        assert_eq!(win_key(HidKey::LEFT_ARROW), ext(0x4B));
        assert_eq!(win_key(HidKey::SPACE), plain(0x39));
        assert_eq!(win_key(HidKey::ESCAPE), plain(0x01));
    }
}
