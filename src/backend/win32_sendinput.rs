//! Production Win32 `SendInput` backend (strictly relative mouse + hardware scan codes).

use std::collections::BTreeSet;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    SendInput,
};

use super::{BackendError, InputBackend, KeyCode, MouseButton};

/// Standard Windows scroll delta per wheel notch.
const WHEEL_DELTA: i32 = 120;

/// Win32 `SendInput` implementation emitting strictly relative mouse movements
/// and hardware scan-code keyboard events.
#[derive(Debug, Default)]
pub struct Win32SendInputBackend {
    held_buttons: BTreeSet<MouseButton>,
    held_keys: BTreeSet<KeyCode>,
}

impl Win32SendInputBackend {
    /// Creates a new `Win32SendInputBackend` with no inputs held.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn send_inputs(inputs: &[INPUT]) -> Result<(), BackendError> {
        if inputs.is_empty() {
            return Ok(());
        }
        // SAFETY: `inputs` is a valid slice of initialized `INPUT` structs with exact element size.
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        } as usize;
        if sent != inputs.len() {
            return Err(BackendError::SendInputFailed {
                sent,
                expected: inputs.len(),
                message: std::io::Error::last_os_error().to_string(),
            });
        }
        Ok(())
    }

    fn mouse_input(mi: MOUSEINPUT) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi },
        }
    }

    fn keyboard_input(key: KeyCode, down: bool) -> INPUT {
        let (scan_code, extended) = key.scan_code();
        let mut flags = KEYEVENTF_SCANCODE;
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: scan_code,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }
}

impl InputBackend for Win32SendInputBackend {
    fn move_rel(&mut self, dx: i32, dy: i32) -> Result<(), BackendError> {
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        // Strictly relative: MOUSEEVENTF_MOVE only (never MOUSEEVENTF_ABSOLUTE).
        let input = Self::mouse_input(MOUSEINPUT {
            dx,
            dy,
            mouseData: 0,
            dwFlags: MOUSEEVENTF_MOVE,
            time: 0,
            dwExtraInfo: 0,
        });
        Self::send_inputs(&[input])
    }

    fn mouse_button(&mut self, button: MouseButton, down: bool) -> Result<(), BackendError> {
        let flag = match (button, down) {
            (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
            (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
        };
        let input = Self::mouse_input(MOUSEINPUT {
            dx: 0,
            dy: 0,
            mouseData: 0,
            dwFlags: flag,
            time: 0,
            dwExtraInfo: 0,
        });
        Self::send_inputs(&[input])?;
        if down {
            self.held_buttons.insert(button);
        } else {
            self.held_buttons.remove(&button);
        }
        Ok(())
    }

    fn mouse_scroll(&mut self, delta: i32) -> Result<(), BackendError> {
        if delta == 0 {
            return Ok(());
        }
        let wheel_data = delta.saturating_mul(WHEEL_DELTA) as u32;
        let input = Self::mouse_input(MOUSEINPUT {
            dx: 0,
            dy: 0,
            mouseData: wheel_data,
            dwFlags: MOUSEEVENTF_WHEEL,
            time: 0,
            dwExtraInfo: 0,
        });
        Self::send_inputs(&[input])
    }

    fn key(&mut self, key: KeyCode, down: bool) -> Result<(), BackendError> {
        let input = Self::keyboard_input(key, down);
        Self::send_inputs(&[input])?;
        if down {
            self.held_keys.insert(key);
        } else {
            self.held_keys.remove(&key);
        }
        Ok(())
    }

    fn release_all(&mut self) -> Result<(), BackendError> {
        let mut inputs = Vec::with_capacity(self.held_buttons.len() + self.held_keys.len());
        for button in self.held_buttons.iter().copied() {
            let flag = match button {
                MouseButton::Left => MOUSEEVENTF_LEFTUP,
                MouseButton::Right => MOUSEEVENTF_RIGHTUP,
            };
            inputs.push(Self::mouse_input(MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flag,
                time: 0,
                dwExtraInfo: 0,
            }));
        }
        for key in self.held_keys.iter().copied() {
            inputs.push(Self::keyboard_input(key, false));
        }

        let res = Self::send_inputs(&inputs);
        self.held_buttons.clear();
        self.held_keys.clear();
        res
    }
}

impl Drop for Win32SendInputBackend {
    fn drop(&mut self) {
        if !self.held_buttons.is_empty() || !self.held_keys.is_empty() {
            let _ = self.release_all();
        }
    }
}
