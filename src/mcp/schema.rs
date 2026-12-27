//! Request/response structs and JSON Schemas for the `observe` and `act` MCP tools.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backend::MouseButton;
use crate::os::killswitch::AbortReason;
use crate::timeline::Action;
use crate::timeline::state::StateEvent;

/// Input arguments for the `observe` tool.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveRequest {
    /// When the OS hardware cursor is visible (2D menus), draws a subtle high-contrast
    /// ring around the cursor on the returned image.
    #[serde(default = "default_true")]
    pub draw_cursor_hint: bool,
}

impl Default for ObserveRequest {
    fn default() -> Self {
        Self {
            draw_cursor_hint: true,
        }
    }
}

const fn default_true() -> bool {
    true
}

/// Cursor visibility mode reported by `observe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum CursorMode {
    #[serde(rename = "visible_2d")]
    Visible2D,
    #[serde(rename = "locked_3d")]
    Locked3D,
}

/// 2D point in `observe` image-pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Point2DImage {
    pub x: i32,
    pub y: i32,
}

/// Structured metadata text block returned alongside the `observe` image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObserveMetadata {
    pub image_width: u32,
    pub image_height: u32,
    pub native_client_width: u32,
    pub native_client_height: u32,
    pub target_focused: bool,
    pub cursor_mode: CursorMode,
    pub cursor_pos_image: Option<Point2DImage>,
    pub held_buttons: Vec<MouseButton>,
    pub drag_ttl_remaining_ms: Option<u64>,
    pub soft_rule: bool,
    pub recent_events: Vec<StateEvent>,
}

/// Input arguments for the `act` tool.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActRequest {
    /// Concurrent timeline of 1..=24 relative mouse and keyboard actions.
    #[schemars(length(min = 1, max = 24))]
    pub actions: Vec<Action>,
}

/// Net relative mouse displacement reported in `observe` image-pixel space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeltaImage {
    pub dx: i32,
    pub dy: i32,
}

/// Structured response returned by `act`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActResponse {
    pub completed: bool,
    pub aborted: bool,
    pub abort_reason: Option<AbortReason>,
    pub elapsed_ms: u64,
    pub net_mouse_image_px: DeltaImage,
    pub held_buttons: Vec<MouseButton>,
    pub drag_ttl_remaining_ms: Option<u64>,
}

/// Structured error payload returned with `isError: true`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolErrorPayload {
    pub error: String,
    pub message: String,
    pub hint: String,
}
