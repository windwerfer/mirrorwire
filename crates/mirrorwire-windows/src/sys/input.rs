//! Site 6 (W2): `SendInput`, the only call that injects input.

use crate::input_map::{Button, InputEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, MOUSE_EVENT_FLAGS,
    VIRTUAL_KEY,
};

/// At most this many events per call (a key tap is 2); more is a bug, not input.
const MAX_EVENTS: usize = 8;

fn to_input(event: InputEvent) -> INPUT {
    match event {
        InputEvent::Pointer { x, y, button } => {
            let mut flags: MOUSE_EVENT_FLAGS =
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
            match button {
                Some(Button::Down) => flags |= MOUSEEVENTF_LEFTDOWN,
                Some(Button::Up) => flags |= MOUSEEVENTF_LEFTUP,
                None => {}
            }
            INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: x,
                        dy: y,
                        mouseData: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        }
        InputEvent::Key {
            vk,
            extended,
            release,
        } => {
            let mut flags = KEYBD_EVENT_FLAGS(0);
            if extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            if release {
                flags |= KEYEVENTF_KEYUP;
            }
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(vk),
                        wScan: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        }
    }
}

/// Inject the events in order in one call and return how many Windows accepted. Fewer than
/// sent means blocked, usually by UIPI (an elevated foreground window); Windows says no more.
pub fn send(events: &[InputEvent]) -> usize {
    let inputs: Vec<INPUT> = events
        .iter()
        .take(MAX_EVENTS)
        .map(|e| to_input(*e))
        .collect();
    if inputs.is_empty() {
        return 0;
    }
    let size = i32::try_from(std::mem::size_of::<INPUT>()).unwrap_or(i32::MAX);
    // SAFETY: `inputs` is a live slice of fully initialised `INPUT` structs (the union member
    // matches `type`), and `size` is `size_of::<INPUT>()` as the function requires; the call
    // reads the slice and copies it into the input stream, it keeps no pointer.
    let accepted = unsafe { SendInput(&inputs, size) };
    accepted as usize
}
