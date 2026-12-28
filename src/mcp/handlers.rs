//! MCP tool handlers bridging `observe` and `act` to capture and scheduler threads.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};

use crate::config::ImageFormatChoice;
use crate::os::capture::{FrameCapture, process_frame};
use crate::os::focus::{CursorState, FocusProvider};
use crate::planner::ActivePlanner;
use crate::scheduler::{SchedulerError, SchedulerHandle};
use crate::timeline::{CompileContext, compile_timeline};

use super::schema::{
    ActRequest, ActResponse, CursorMode, DeltaImage, ObserveMetadata, ObserveRequest, Point2DImage,
    ToolErrorPayload,
};

/// Shared runtime dependencies injected into every [`RelmouseMcpServer`] session.
#[derive(Clone)]
pub struct McpAppContext {
    pub scheduler: SchedulerHandle,
    pub focus: Arc<dyn FocusProvider>,
    pub capture: Arc<dyn FrameCapture>,
    pub capture_width: u32,
    pub capture_height: u32,
    pub image_format: ImageFormatChoice,
    pub jpeg_quality: u8,
    pub polling_hz: u32,
    pub soft_rule: bool,
    pub planner: ActivePlanner,
}

/// MCP server exposing strictly `observe` and `act`.
#[derive(Clone)]
pub struct RelmouseMcpServer {
    ctx: Arc<McpAppContext>,
    tool_router: ToolRouter<Self>,
}

impl RelmouseMcpServer {
    /// Creates a new MCP server backed by `ctx`.
    #[must_use]
    pub fn new(ctx: Arc<McpAppContext>) -> Self {
        Self {
            ctx,
            tool_router: Self::tool_router(),
        }
    }

    /// Returns the shared application context.
    #[must_use]
    pub fn ctx(&self) -> &Arc<McpAppContext> {
        &self.ctx
    }

    /// Returns the tool definitions exposed by this server (used by contract tests).
    #[must_use]
    pub fn list_tools(&self) -> Vec<rmcp::model::Tool> {
        self.tool_router.list_all()
    }

    /// Returns the static tool definitions exposed by `RelmouseMcpServer`.
    #[must_use]
    pub fn tool_definitions() -> Vec<rmcp::model::Tool> {
        Self::tool_router().list_all()
    }

    /// Executes the `observe` tool logic directly.
    pub async fn handle_observe(&self, req: ObserveRequest) -> CallToolResult {
        let Some(snapshot) = self.ctx.focus.snapshot() else {
            return err_result(
                "target_window_not_found",
                "no visible target window or display found",
                "launch the target application and verify --target-exe matches its executable name, or restart with --fullscreen",
            );
        };

        let capture = self.ctx.capture.clone();
        let max_w = self.ctx.capture_width;
        let max_h = self.ctx.capture_height;
        let format = self.ctx.image_format;
        let jpeg_quality = self.ctx.jpeg_quality;
        let draw_hint = req.draw_cursor_hint;

        let encoded = match tokio::task::spawn_blocking(move || {
            let raw = capture.capture_client(&snapshot)?;
            process_frame(
                &raw,
                max_w,
                max_h,
                snapshot.cursor,
                draw_hint,
                format,
                jpeg_quality,
            )
        })
        .await
        {
            Ok(Ok(enc)) => enc,
            Ok(Err(err)) => {
                return err_result(
                    "capture_failed",
                    err.to_string(),
                    "ensure the target window is not minimized or closed",
                );
            }
            Err(err) => {
                return err_result("capture_task_failed", err.to_string(), "retry observe");
            }
        };

        let state = match self.ctx.scheduler.query_state() {
            Ok(s) => s,
            Err(err) => {
                return err_result("scheduler_error", err.to_string(), "restart relmouse-mcp");
            }
        };

        let (cursor_mode, cursor_pos_image) = match (snapshot.cursor, encoded.cursor_pos_image) {
            (CursorState::Visible2D { .. }, Some((x, y))) => {
                (CursorMode::Visible2D, Some(Point2DImage { x, y }))
            }
            _ => (CursorMode::Locked3D, None),
        };

        let metadata = ObserveMetadata {
            image_width: encoded.image_width,
            image_height: encoded.image_height,
            native_client_width: snapshot.client_rect.width,
            native_client_height: snapshot.client_rect.height,
            target_focused: snapshot.is_focused,
            cursor_mode,
            cursor_pos_image,
            held_buttons: state.held_buttons,
            drag_ttl_remaining_ms: state.drag_ttl_remaining_ms,
            soft_rule: self.ctx.soft_rule,
            recent_events: state.recent_events,
        };

        let b64 = BASE64_STANDARD.encode(&encoded.bytes);
        let meta_json = match serde_json::to_string(&metadata) {
            Ok(j) => j,
            Err(e) => return err_result("serialize_error", e.to_string(), "retry observe"),
        };

        CallToolResult::success(vec![
            ContentBlock::image(b64, encoded.mime_type),
            ContentBlock::text(meta_json),
        ])
    }

    /// Executes the `act` tool logic directly.
    pub async fn handle_act(&self, req: ActRequest) -> CallToolResult {
        let cooldown_ms = self
            .ctx
            .scheduler
            .abort_signal()
            .user_override_cooldown_remaining_ms();
        if cooldown_ms > 0 {
            return err_result(
                "user_override_active",
                format!("physical mouse override active ({cooldown_ms} ms cooldown remaining)"),
                "human took over mouse control; stop immediately and wait for explicit user resume",
            );
        }

        let Some(snapshot) = self.ctx.focus.snapshot() else {
            return err_result(
                "target_window_not_focused",
                "target window or display not found",
                "focus the target application before calling act, or restart with --fullscreen",
            );
        };
        if !snapshot.is_focused {
            return err_result(
                "target_window_not_focused",
                "target window is not in the foreground",
                "stop and ask the user to refocus the target window before retrying",
            );
        }

        let state = match self.ctx.scheduler.query_state() {
            Ok(s) => s,
            Err(err) => {
                return err_result("scheduler_error", err.to_string(), "restart relmouse-mcp");
            }
        };

        let (image_width, image_height) = crate::os::capture::fit_dimensions(
            snapshot.client_rect.width,
            snapshot.client_rect.height,
            self.ctx.capture_width,
            self.ctx.capture_height,
        );

        let compile_ctx = CompileContext {
            image_width,
            image_height,
            native_client_width: snapshot.client_rect.width,
            native_client_height: snapshot.client_rect.height,
            polling_hz: self.ctx.polling_hz,
            initial_held_buttons: state.held_buttons,
            soft_rule: self.ctx.soft_rule,
            planner: self.ctx.planner.clone(),
        };

        let timeline = {
            let mut rng = rand::rng();
            match compile_timeline(&req.actions, &compile_ctx, &mut rng) {
                Ok(t) => t,
                Err(err) => {
                    let code = serde_json::to_value(err.code)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_else(|| format!("{:?}", err.code));
                    return err_result(code, err.message, err.hint);
                }
            }
        };

        let scheduler = self.ctx.scheduler.clone();
        let report = match tokio::task::spawn_blocking(move || scheduler.execute(timeline, true))
            .await
        {
            Ok(Ok(r)) => r,
            Ok(Err(SchedulerError::TargetNotFocused)) => {
                return err_result(
                    "target_window_not_focused",
                    "target window lost foreground focus",
                    "stop and ask the user to refocus the target window",
                );
            }
            Ok(Err(SchedulerError::UserOverrideActive { remaining_ms })) => {
                return err_result(
                    "user_override_active",
                    format!(
                        "physical mouse override active ({remaining_ms} ms cooldown remaining)"
                    ),
                    "human took over mouse control; stop immediately and wait for explicit user resume",
                );
            }
            Ok(Err(err)) => {
                return err_result("execution_error", err.to_string(), "check server logs");
            }
            Err(err) => {
                return err_result("scheduler_task_failed", err.to_string(), "retry act");
            }
        };

        let resp = ActResponse {
            completed: report.completed,
            aborted: report.aborted,
            abort_reason: report.abort_reason,
            elapsed_ms: report.elapsed_ms,
            net_mouse_image_px: DeltaImage {
                dx: report.net_mouse_image_px.0,
                dy: report.net_mouse_image_px.1,
            },
            held_buttons: report.held_buttons,
            drag_ttl_remaining_ms: report.drag_ttl_remaining_ms,
        };

        match serde_json::to_string(&resp) {
            Ok(json) => CallToolResult::success(vec![ContentBlock::text(json)]),
            Err(e) => err_result("serialize_error", e.to_string(), "retry act"),
        }
    }
}

#[tool_router(router = tool_router)]
impl RelmouseMcpServer {
    /// Captures the current target game client area and returns image + live state metadata.
    #[tool(
        name = "observe",
        description = "Capture the target game client area and return the image plus cursor mode, cursor position in image pixels, focus state, held buttons, drag TTL remaining, and recent watchdog events."
    )]
    async fn observe(&self, Parameters(req): Parameters<ObserveRequest>) -> CallToolResult {
        self.handle_observe(req).await
    }

    /// Validates, compiles, and executes a concurrent timeline of relative mouse and keyboard actions.
    #[tool(
        name = "act",
        description = "Validate, compile, and execute a concurrent timeline of relative mouse moves (in observe image pixels), mouse button actions, scroll notches, and scoped key presses on a single real-time clock."
    )]
    async fn act(&self, Parameters(req): Parameters<ActRequest>) -> CallToolResult {
        self.handle_act(req).await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for RelmouseMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new("relmouse-mcp", env!("CARGO_PKG_VERSION")),
        )
    }
}

fn err_result(
    code: impl Into<String>,
    message: impl Into<String>,
    hint: impl Into<String>,
) -> CallToolResult {
    let payload = ToolErrorPayload {
        error: code.into(),
        message: message.into(),
        hint: hint.into(),
    };
    let text = serde_json::to_string(&payload).unwrap_or_else(|_| payload.message.clone());
    CallToolResult::error(vec![ContentBlock::text(text)])
}
