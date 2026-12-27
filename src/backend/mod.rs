//! Output-backend abstraction, keyboard scan-code/HID tables, and implementations.

pub mod dry_run;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Mouse buttons supported by `relmouse-mcp`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    /// Primary left mouse button.
    Left,
    /// Secondary right mouse button.
    Right,
}

impl MouseButton {
    /// Returns the HID mouse button bitmask value (`1` for left, `2` for right).
    #[must_use]
    pub const fn hid_bit(self) -> u8 {
        match self {
            Self::Left => 0x01,
            Self::Right => 0x02,
        }
    }
}

/// Allowed keyboard keys matching the strict MCP enum whitelist.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub enum KeyCode {
    W,
    A,
    S,
    D,
    E,
    F,
    Q,
    R,
    V,
    C,
    M,
    B,
    T,
    #[serde(rename = "1")]
    Key1,
    #[serde(rename = "2")]
    Key2,
    #[serde(rename = "3")]
    Key3,
    #[serde(rename = "4")]
    Key4,
    Shift,
    Ctrl,
    Alt,
    Space,
    Escape,
    Tab,
    Enter,
    Up,
    Down,
    Left,
    Right,
}

impl KeyCode {
    /// All 28 permitted keys in declaration order.
    pub const ALL: [Self; 28] = [
        Self::W,
        Self::A,
        Self::S,
        Self::D,
        Self::E,
        Self::F,
        Self::Q,
        Self::R,
        Self::V,
        Self::C,
        Self::M,
        Self::B,
        Self::T,
        Self::Key1,
        Self::Key2,
        Self::Key3,
        Self::Key4,
        Self::Shift,
        Self::Ctrl,
        Self::Alt,
        Self::Space,
        Self::Escape,
        Self::Tab,
        Self::Enter,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
    ];

    /// Returns `(ps2_set1_scan_code, is_extended)` for Win32 `KEYEVENTF_SCANCODE`.
    #[must_use]
    pub const fn scan_code(self) -> (u16, bool) {
        match self {
            Self::W => (0x11, false),
            Self::A => (0x1E, false),
            Self::S => (0x1F, false),
            Self::D => (0x20, false),
            Self::E => (0x12, false),
            Self::F => (0x21, false),
            Self::Q => (0x10, false),
            Self::R => (0x13, false),
            Self::V => (0x2F, false),
            Self::C => (0x2E, false),
            Self::M => (0x32, false),
            Self::B => (0x30, false),
            Self::T => (0x14, false),
            Self::Key1 => (0x02, false),
            Self::Key2 => (0x03, false),
            Self::Key3 => (0x04, false),
            Self::Key4 => (0x05, false),
            Self::Shift => (0x2A, false),
            Self::Ctrl => (0x1D, false),
            Self::Alt => (0x38, false),
            Self::Space => (0x39, false),
            Self::Escape => (0x01, false),
            Self::Tab => (0x0F, false),
            Self::Enter => (0x1C, false),
            Self::Up => (0x48, true),
            Self::Down => (0x50, true),
            Self::Left => (0x4B, true),
            Self::Right => (0x4D, true),
        }
    }

    /// Returns the USB HID Keyboard/Keypad page (`0x07`) usage ID.
    #[must_use]
    pub const fn hid_usage_id(self) -> u8 {
        match self {
            Self::A => 0x04,
            Self::B => 0x05,
            Self::C => 0x06,
            Self::D => 0x07,
            Self::E => 0x08,
            Self::F => 0x09,
            Self::M => 0x10,
            Self::Q => 0x14,
            Self::R => 0x15,
            Self::S => 0x16,
            Self::T => 0x17,
            Self::V => 0x19,
            Self::W => 0x1A,
            Self::Key1 => 0x1E,
            Self::Key2 => 0x1F,
            Self::Key3 => 0x20,
            Self::Key4 => 0x21,
            Self::Enter => 0x28,
            Self::Escape => 0x29,
            Self::Tab => 0x2B,
            Self::Space => 0x2C,
            Self::Right => 0x4F,
            Self::Left => 0x50,
            Self::Down => 0x51,
            Self::Up => 0x52,
            Self::Ctrl => 0xE0,
            Self::Shift => 0xE1,
            Self::Alt => 0xE2,
        }
    }
}

/// Errors emitted by an [`InputBackend`].
#[derive(Debug, Error)]
pub enum BackendError {
    /// Win32 `SendInput` rejected or partially injected an event.
    #[error("sendinput failed (sent {sent}/{expected} events): {message}")]
    SendInputFailed {
        sent: usize,
        expected: usize,
        message: String,
    },
    /// Serial HID transport failed.
    #[error("serial hid error: {0}")]
    Serial(String),
    /// Backend reported an unexpected OS error.
    #[error("backend io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Abstract relative-only input injection backend.
///
/// The trajectory planner, timeline validator, and scheduler interact solely
/// through this trait so tests can run with [`dry_run::DryRunRecorderBackend`]
/// without touching live OS input queues.
pub trait InputBackend: Send {
    /// Emits a strictly relative mouse displacement in native client pixels/counts.
    ///
    /// # Errors
    /// Returns [`BackendError`] if the underlying transport rejects the event.
    fn move_rel(&mut self, dx: i32, dy: i32) -> Result<(), BackendError>;

    /// Presses (`down = true`) or releases (`down = false`) a mouse button.
    ///
    /// # Errors
    /// Returns [`BackendError`] if the underlying transport rejects the event.
    fn mouse_button(&mut self, button: MouseButton, down: bool) -> Result<(), BackendError>;

    /// Emits a vertical scroll delta in wheel notches (positive = up, negative = down).
    ///
    /// # Errors
    /// Returns [`BackendError`] if the underlying transport rejects the event.
    fn mouse_scroll(&mut self, delta: i32) -> Result<(), BackendError>;

    /// Presses (`down = true`) or releases (`down = false`) a keyboard key.
    ///
    /// # Errors
    /// Returns [`BackendError`] if the underlying transport rejects the event.
    fn key(&mut self, key: KeyCode, down: bool) -> Result<(), BackendError>;

    /// Releases every currently held mouse button and keyboard key.
    ///
    /// # Errors
    /// Returns [`BackendError`] if the underlying transport fails to release inputs.
    fn release_all(&mut self) -> Result<(), BackendError>;
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::KeyCode;

    #[test]
    fn all_keycodes_have_unique_nonzero_scan_codes_and_hid_usages() {
        let mut scan_codes = HashSet::new();
        let mut hid_usages = HashSet::new();

        for key in KeyCode::ALL {
            let (scan, _ext) = key.scan_code();
            let usage = key.hid_usage_id();
            assert_ne!(scan, 0, "scan code must be non-zero for {key:?}");
            assert_ne!(usage, 0, "HID usage must be non-zero for {key:?}");
            assert!(
                scan_codes.insert(key.scan_code()),
                "duplicate scan code for {key:?}"
            );
            assert!(
                hid_usages.insert(usage),
                "duplicate HID usage id for {key:?}"
            );
        }
    }

    #[test]
    fn arrow_keys_are_marked_extended() {
        for arrow in [KeyCode::Up, KeyCode::Down, KeyCode::Left, KeyCode::Right] {
            let (_scan, extended) = arrow.scan_code();
            assert!(extended, "arrow key {arrow:?} must set extended flag");
        }
        for non_ext in [
            KeyCode::W,
            KeyCode::A,
            KeyCode::S,
            KeyCode::D,
            KeyCode::Shift,
            KeyCode::Ctrl,
            KeyCode::Alt,
            KeyCode::Space,
        ] {
            let (_scan, extended) = non_ext.scan_code();
            assert!(
                !extended,
                "non-extended key {non_ext:?} must not set extended flag"
            );
        }
    }

    #[test]
    fn digit_keycodes_serde_as_single_digits() {
        assert_eq!(serde_json::to_string(&KeyCode::Key1).unwrap(), "\"1\"");
        assert_eq!(serde_json::to_string(&KeyCode::Key4).unwrap(), "\"4\"");
        assert_eq!(
            serde_json::from_str::<KeyCode>("\"2\"").unwrap(),
            KeyCode::Key2
        );
    }
}
