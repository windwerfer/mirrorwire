//! Typed text (protocol 16, `text`) to X11 keysyms, the numbers the xdg-desktop-portal
//! RemoteDesktop `NotifyKeyboardKeysym` call takes. Pure, no portal needed.
//!
//! The portal has no "type this string" call; per its specification the only text-like input is
//! a keysym press and release. Keysym values follow the X Window System Protocol, appendix
//! "Keysym Encoding": Latin-1 characters (U+0020..=U+007E and U+00A0..=U+00FF) are their own
//! keysym, every other Unicode character is `0x0100_0000 + code point`, and Return and Tab are
//! the function-key keysyms `0xFF0D` and `0xFF09`. Whether the compositor can produce a given
//! keysym when the user's layout has no key for it is up to the compositor and the focused
//! application: **not verified on hardware** (HANDOFF, decisions D30).

const KEYSYM_RETURN: i32 = 0xFF0D;
const KEYSYM_TAB: i32 = 0xFF09;
const UNICODE_BASE: i32 = 0x0100_0000;

/// The keysym for one typed character, or `None` for a character the protocol never carries
/// (control characters other than `\n` and `\t`).
pub fn keysym(c: char) -> Option<i32> {
    let u = i32::try_from(u32::from(c)).ok()?;
    match c {
        '\n' => Some(KEYSYM_RETURN),
        '\t' => Some(KEYSYM_TAB),
        '\u{20}'..='\u{7E}' | '\u{A0}'..='\u{FF}' => Some(u),
        _ if c.is_control() => None,
        // At most 0x0100_0000 + 0x10_FFFF: fits an i32.
        _ => Some(UNICODE_BASE + u),
    }
}

/// The keysyms to press (each pressed and released in turn) for `text`, in order; characters
/// without one are skipped.
pub fn keysyms(text: &str) -> impl Iterator<Item = i32> + '_ {
    text.chars().filter_map(keysym)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin1_is_its_own_keysym() {
        assert_eq!(keysym('a'), Some(0x61));
        assert_eq!(keysym(' '), Some(0x20));
        assert_eq!(keysym('~'), Some(0x7E));
        assert_eq!(keysym('ä'), Some(0xE4));
        assert_eq!(keysym('ß'), Some(0xDF));
        assert_eq!(keysym('\u{A0}'), Some(0xA0));
        assert_eq!(keysym('ÿ'), Some(0xFF));
    }

    #[test]
    fn everything_else_is_unicode_plus_the_base() {
        assert_eq!(keysym('€'), Some(0x0100_20AC));
        assert_eq!(keysym('Ā'), Some(0x0100_0100));
        assert_eq!(keysym('😀'), Some(0x0101_F600));
        assert_eq!(keysym('\u{10FFFF}'), Some(0x0110_FFFF));
    }

    #[test]
    fn newline_and_tab_are_function_keys_and_other_controls_are_skipped() {
        assert_eq!(keysym('\n'), Some(0xFF0D));
        assert_eq!(keysym('\t'), Some(0xFF09));
        for c in ['\0', '\r', '\u{1B}', '\u{7F}', '\u{85}', '\u{9F}'] {
            assert_eq!(keysym(c), None, "{c:?}");
        }
        assert_eq!(keysyms("a\u{1B}b").collect::<Vec<_>>(), [0x61, 0x62]);
    }

    #[test]
    fn a_whole_message_keeps_its_order_and_repeats() {
        assert_eq!(
            keysyms("llä😀").collect::<Vec<_>>(),
            [0x6C, 0x6C, 0xE4, 0x0101_F600]
        );
    }
}
