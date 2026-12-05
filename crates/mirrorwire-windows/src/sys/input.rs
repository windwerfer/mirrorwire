//! Site 6 (W2, widened in W3 without a new `unsafe`): `SendInput`, the only call that injects
//! input: pointer, buttons, wheel, keys, typed Unicode text (W3, protocol 16: no new `unsafe`).

use crate::input_map::{InputEvent, MouseButton};
use crate::key_map::KeyCode;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, MOUSE_EVENT_FLAGS,
    VIRTUAL_KEY,
};

/// At most this many events per call: sixteen held keys and three buttons released together
/// (the presenter's limits) with room to spare; more is a bug, not input.
const MAX_EVENTS: usize = 32;

fn mouse(dx: i32, dy: i32, mouse_data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                // A DWORD; a negative wheel amount is its two's complement (MOUSEINPUT).
                mouseData: mouse_data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn to_input(event: InputEvent) -> INPUT {
    match event {
        InputEvent::Pointer { x, y, change } => {
            let mut flags: MOUSE_EVENT_FLAGS =
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
            if let Some(change) = change {
                flags |= match (change.button, change.down) {
                    (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
                    (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
                    (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
                    (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
                    (MouseButton::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
                    (MouseButton::Middle, false) => MOUSEEVENTF_MIDDLEUP,
                };
            }
            mouse(x, y, 0, flags)
        }
        // Without MOVE/ABSOLUTE: the wheel acts at the pointer where it is.
        InputEvent::Wheel { horizontal, delta } => mouse(
            0,
            0,
            delta,
            if horizontal {
                MOUSEEVENTF_HWHEEL
            } else {
                MOUSEEVENTF_WHEEL
            },
        ),
        // `KEYEVENTF_UNICODE`: `wScan` is a UTF-16 code unit and `wVk` must be 0 (KEYBDINPUT).
        InputEvent::Unit { unit, release } => {
            let mut flags = KEYEVENTF_UNICODE;
            if release {
                flags |= KEYEVENTF_KEYUP;
            }
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: unit,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        }
        InputEvent::Key { key, release } => {
            let mut flags = KEYBD_EVENT_FLAGS(0);
            let (vk, scan) = match key.code {
                // `KEYEVENTF_SCANCODE`: `wScan` names the physical key, `wVk` is ignored.
                KeyCode::Scan(scan) => {
                    flags |= KEYEVENTF_SCANCODE;
                    (0, u16::from(scan))
                }
                KeyCode::Vk(vk) => (vk, 0),
            };
            if key.extended {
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
                        wScan: scan,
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
