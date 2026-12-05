//! The key row and the soft keyboard of the remote mode (Pen on, protocol 16): sticky
//! modifiers, and the plan of what to send for a mix of typed text and editing keys. Pure, no
//! egui, tested on the host.
//!
//! **What goes as what.** Characters are `text` messages (the presenter types them with its own
//! mechanism, layout-independent). Editing keys (Backspace, Enter, Tab, Esc, the arrows) are
//! HID key presses, exactly as the physical keyboard of the desktop viewer sends them, so they
//! behave as keys on the presenter (Backspace deletes, Enter submits, arrows move, shortcuts
//! work). A character typed while **Ctrl or Alt** is armed becomes the matching key press with
//! the modifier (Ctrl then `c` is the shortcut Ctrl+C), because a text message cannot carry a
//! shortcut. **Shift** armed turns the next typed character into its upper-case form.
//!
//! **Sticky:** tapping Ctrl, Alt or Shift arms it (the row shows it toggled); it is used for the
//! next key or character only and then released, a second tap disarms it. The modifier goes down
//! right before that key and up right after it, so nothing stays held on the presenter.

use mirrorwire_proto::input::{HidKey, KeyPhase};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    Ctrl,
    Alt,
    Shift,
}

impl Modifier {
    fn key(self) -> HidKey {
        match self {
            Modifier::Ctrl => HidKey::LEFT_CTRL,
            Modifier::Alt => HidKey::LEFT_ALT,
            Modifier::Shift => HidKey::LEFT_SHIFT,
        }
    }
}

/// What the app sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// A `text` message (already within its limits, see `chunk_text`).
    Text(String),
    Key {
        phase: KeyPhase,
        key: HidKey,
    },
}

/// One thing the user did, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// Characters from the soft keyboard (or its IME).
    Text(String),
    /// A key tap: from the key row or an editing key of the soft keyboard.
    Key(HidKey),
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KeyRow {
    ctrl: bool,
    alt: bool,
    shift: bool,
}

impl KeyRow {
    pub fn is_armed(&self, m: Modifier) -> bool {
        match m {
            Modifier::Ctrl => self.ctrl,
            Modifier::Alt => self.alt,
            Modifier::Shift => self.shift,
        }
    }

    pub fn toggle(&mut self, m: Modifier) {
        let slot = match m {
            Modifier::Ctrl => &mut self.ctrl,
            Modifier::Alt => &mut self.alt,
            Modifier::Shift => &mut self.shift,
        };
        *slot = !*slot;
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Armed modifiers, in the order they go down.
    fn armed(&self) -> Vec<HidKey> {
        [Modifier::Ctrl, Modifier::Alt, Modifier::Shift]
            .into_iter()
            .filter(|m| self.is_armed(*m))
            .map(Modifier::key)
            .collect()
    }

    /// A key tap with whatever is armed around it; the modifiers are used up.
    fn tap(&mut self, key: HidKey, out: &mut Vec<Out>) {
        let mods = self.armed();
        self.clear();
        for m in &mods {
            out.push(Out::Key {
                phase: KeyPhase::Down,
                key: *m,
            });
        }
        out.push(Out::Key {
            phase: KeyPhase::Down,
            key,
        });
        out.push(Out::Key {
            phase: KeyPhase::Up,
            key,
        });
        for m in mods.iter().rev() {
            out.push(Out::Key {
                phase: KeyPhase::Up,
                key: *m,
            });
        }
    }

    /// Turn what the user did into what to send. Adjacent text is merged (one `text` message
    /// per run, before the viewer splits it to the wire limit); order is kept.
    pub fn plan(&mut self, inputs: &[Input]) -> Vec<Out> {
        let mut out: Vec<Out> = Vec::new();
        let push_text = |out: &mut Vec<Out>, s: &str| {
            if s.is_empty() {
                return;
            }
            match out.last_mut() {
                Some(Out::Text(t)) => t.push_str(s),
                _ => out.push(Out::Text(s.to_owned())),
            }
        };
        for input in inputs {
            match input {
                Input::Key(key) => self.tap(*key, &mut out),
                Input::Text(text) => {
                    let mut chars = text.chars();
                    // A modifier applies to the first character only.
                    let (ctrl_alt, shift) = (self.ctrl || self.alt, self.shift);
                    let Some(first) = chars.next() else { continue };
                    let rest = chars.as_str();
                    if ctrl_alt {
                        match ascii_key(first) {
                            Some((key, shifted)) => {
                                if shifted {
                                    self.shift = true;
                                }
                                self.tap(key, &mut out);
                            }
                            // No key for it: type it plainly, and drop the armed modifiers
                            // (a shortcut that cannot be made must not stay armed).
                            None => {
                                self.clear();
                                push_text(&mut out, &first.to_string());
                            }
                        }
                    } else if shift {
                        self.clear();
                        push_text(&mut out, &first.to_uppercase().collect::<String>());
                    } else {
                        push_text(&mut out, &first.to_string());
                    }
                    push_text(&mut out, rest);
                }
            }
        }
        out
    }
}

/// The key that types `c` on a US layout: letters, digits, space. `true` = with Shift (an
/// upper-case letter). Used only to build shortcuts (Ctrl+C); everything else is text.
fn ascii_key(c: char) -> Option<(HidKey, bool)> {
    let (usage, shifted) = match c {
        'a'..='z' => (0x04 + (c as u8 - b'a'), false),
        'A'..='Z' => (0x04 + (c as u8 - b'A'), true),
        '1'..='9' => (0x1E + (c as u8 - b'1'), false),
        '0' => (0x27, false),
        ' ' => (0x2C, false),
        _ => return None,
    };
    HidKey::new(usage).map(|k| (k, shifted))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(phase: KeyPhase, k: HidKey) -> Out {
        Out::Key { phase, key: k }
    }

    #[test]
    fn plain_text_stays_text_and_runs_are_merged_in_order() {
        let mut r = KeyRow::default();
        let out = r.plan(&[
            Input::Text("Grü".into()),
            Input::Text("ße 😀".into()),
            Input::Key(HidKey::BACKSPACE),
            Input::Text("x".into()),
        ]);
        assert_eq!(
            out,
            [
                Out::Text("Grüße 😀".into()),
                key(KeyPhase::Down, HidKey::BACKSPACE),
                key(KeyPhase::Up, HidKey::BACKSPACE),
                Out::Text("x".into()),
            ]
        );
    }

    #[test]
    fn a_modifier_is_one_shot_around_a_key_and_nothing_stays_held() {
        let mut r = KeyRow::default();
        r.toggle(Modifier::Ctrl);
        r.toggle(Modifier::Shift);
        assert!(r.is_armed(Modifier::Ctrl) && r.is_armed(Modifier::Shift));
        let out = r.plan(&[Input::Key(HidKey::TAB)]);
        assert_eq!(
            out,
            [
                key(KeyPhase::Down, HidKey::LEFT_CTRL),
                key(KeyPhase::Down, HidKey::LEFT_SHIFT),
                key(KeyPhase::Down, HidKey::TAB),
                key(KeyPhase::Up, HidKey::TAB),
                key(KeyPhase::Up, HidKey::LEFT_SHIFT),
                key(KeyPhase::Up, HidKey::LEFT_CTRL),
            ]
        );
        assert_eq!(r, KeyRow::default(), "used up");
        // Every down has its up.
        let downs = out
            .iter()
            .filter(|o| {
                matches!(
                    o,
                    Out::Key {
                        phase: KeyPhase::Down,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(downs * 2, out.len());
    }

    #[test]
    fn a_second_tap_disarms() {
        let mut r = KeyRow::default();
        r.toggle(Modifier::Alt);
        r.toggle(Modifier::Alt);
        assert_eq!(r, KeyRow::default());
        assert_eq!(r.plan(&[Input::Key(HidKey::ESCAPE)]).len(), 2);
    }

    #[test]
    fn ctrl_and_a_typed_letter_is_the_shortcut_and_the_rest_is_text() {
        let mut r = KeyRow::default();
        r.toggle(Modifier::Ctrl);
        let out = r.plan(&[Input::Text("cd".into())]);
        let c = HidKey::new(0x06).unwrap();
        assert_eq!(
            out,
            [
                key(KeyPhase::Down, HidKey::LEFT_CTRL),
                key(KeyPhase::Down, c),
                key(KeyPhase::Up, c),
                key(KeyPhase::Up, HidKey::LEFT_CTRL),
                Out::Text("d".into()),
            ]
        );
        // A character with no key: typed plainly, the modifier is dropped, not left armed.
        r.toggle(Modifier::Ctrl);
        assert_eq!(r.plan(&[Input::Text("ä".into())]), [Out::Text("ä".into())]);
        assert_eq!(r, KeyRow::default());
    }

    #[test]
    fn shift_makes_the_next_character_upper_case_once() {
        let mut r = KeyRow::default();
        r.toggle(Modifier::Shift);
        assert_eq!(
            r.plan(&[Input::Text("ßab".into())]),
            [Out::Text("SSab".into())]
        );
        // Ctrl+Shift+T: an upper-case letter under Ctrl adds Shift.
        r.toggle(Modifier::Ctrl);
        let out = r.plan(&[Input::Text("T".into())]);
        assert!(out.contains(&key(KeyPhase::Down, HidKey::LEFT_SHIFT)));
        assert!(out.contains(&key(KeyPhase::Down, HidKey::LEFT_CTRL)));
        assert_eq!(r, KeyRow::default());
    }

    #[test]
    fn the_us_letter_table_is_right() {
        assert_eq!(ascii_key('a').map(|(k, _)| k.usage()), Some(0x04));
        assert_eq!(ascii_key('Z'), Some((HidKey::new(0x1D).unwrap(), true)));
        assert_eq!(ascii_key('1').map(|(k, _)| k.usage()), Some(0x1E));
        assert_eq!(ascii_key('0').map(|(k, _)| k.usage()), Some(0x27));
        assert_eq!(ascii_key(' '), Some((HidKey::SPACE, false)));
        assert_eq!(ascii_key('ä'), None);
        assert_eq!(ascii_key('\n'), None);
    }

    #[test]
    fn empty_input_plans_nothing() {
        let mut r = KeyRow::default();
        assert!(r.plan(&[]).is_empty());
        assert!(r.plan(&[Input::Text(String::new())]).is_empty());
    }
}
