//! Timeline data structures, validation invariants, compilation, and drag TTL state.

pub mod compiler;
pub mod state;
pub mod validator;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::backend::{KeyCode, MouseButton};
use crate::planner::SpeedProfile;

pub use compiler::{CompileContext, compile_timeline};

/// Mode for a `mouse_button` action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ButtonMode {
    /// Press and release within the same `act` call.
    Click,
    /// Press and hold across sequences (subject to drag TTL watchdog).
    Down,
    /// Release a previously held button.
    Up,
}

/// Single action item inside an `act` timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Relative mouse displacement in `observe` image-pixel space.
    MouseMove {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        dx: i32,
        dy: i32,
        speed: SpeedProfile,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delay_ms: Option<u64>,
    },
    /// Mouse button press, release, or click.
    MouseButton {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        button: MouseButton,
        mode: ButtonMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delay_ms: Option<u64>,
    },
    /// Vertical scroll wheel notches (positive = up, negative = down).
    MouseScroll {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        delta: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delay_ms: Option<u64>,
    },
    /// Scoped keyboard press + release within the same `act` call.
    Key {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        key: KeyCode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delay_ms: Option<u64>,
    },
}

impl Action {
    /// Returns the optional action identifier.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::MouseMove { id, .. }
            | Self::MouseButton { id, .. }
            | Self::MouseScroll { id, .. }
            | Self::Key { id, .. } => id.as_deref(),
        }
    }

    /// Returns the optional explicit start offset in milliseconds.
    #[must_use]
    pub const fn start_ms(&self) -> Option<u64> {
        match self {
            Self::MouseMove { start_ms, .. }
            | Self::MouseButton { start_ms, .. }
            | Self::MouseScroll { start_ms, .. }
            | Self::Key { start_ms, .. } => *start_ms,
        }
    }

    /// Returns the optional dependency action ID.
    #[must_use]
    pub fn after(&self) -> Option<&str> {
        match self {
            Self::MouseMove { after, .. }
            | Self::MouseButton { after, .. }
            | Self::MouseScroll { after, .. }
            | Self::Key { after, .. } => after.as_deref(),
        }
    }

    /// Returns the optional post-dependency delay in milliseconds.
    #[must_use]
    pub const fn delay_ms(&self) -> Option<u64> {
        match self {
            Self::MouseMove { delay_ms, .. }
            | Self::MouseButton { delay_ms, .. }
            | Self::MouseScroll { delay_ms, .. }
            | Self::Key { delay_ms, .. } => *delay_ms,
        }
    }
}

/// Machine-readable error codes returned by the timeline validator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationErrorCode {
    /// Action count, ID format, or numeric field is out of bounds.
    InvalidBounds,
    /// Two actions share the same `id`.
    DuplicateId,
    /// An `after` reference does not match any action `id`.
    UnknownDependency,
    /// Both `start_ms` and `after` were supplied on the same action.
    ConflictingTiming,
    /// Dependency graph contains a cycle.
    CyclicDependency,
    /// A `mouse_button` starts at/after (or chains after) a `mouse_move`.
    ButtonAfterMove,
    /// Contradictory mouse button transition (`up` when released, `down`/`click` when held).
    InvalidButtonState,
    /// Two `mouse_move` intervals overlap.
    OverlappingMove,
    /// Two `key` intervals for the same key overlap.
    OverlappingKey,
    /// Compiled timeline span exceeds 8,000 ms.
    DurationExceeded,
}

/// Structured validation failure with a remediation hint for LLM self-correction.
#[derive(Debug, Clone, Error, Serialize, Deserialize)]
#[error("{code:?}: {message} (hint: {hint})")]
pub struct ValidationError {
    pub code: ValidationErrorCode,
    pub message: String,
    pub hint: String,
}

impl ValidationError {
    pub(crate) fn new(
        code: ValidationErrorCode,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            hint: hint.into(),
        }
    }
}

/// Low-level event dispatched by the real-time scheduler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    MoveRel { dx: i32, dy: i32 },
    MouseButton { button: MouseButton, down: bool },
    Scroll { delta: i32 },
    Key { key: KeyCode, down: bool },
}

/// Single event scheduled at a microsecond offset from sequence start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduledEvent {
    pub time_us: u64,
    pub kind: EventKind,
}

/// Fully validated and compiled event schedule ready for execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledTimeline {
    pub events: Vec<ScheduledEvent>,
    pub total_duration_ms: u64,
    pub final_held_buttons: Vec<MouseButton>,
    pub net_mouse_image_px: (i32, i32),
}
