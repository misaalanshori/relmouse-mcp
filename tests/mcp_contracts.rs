//! Public-boundary contract tests for the `observe` and `act` MCP server.

use std::sync::Arc;

use rmcp::model::ContentBlock;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use relmouse_mcp::backend::MouseButton;
use relmouse_mcp::backend::dry_run::{DryRunRecorderBackend, RecordedEvent};
use relmouse_mcp::config::ImageFormatChoice;
use relmouse_mcp::mcp::handlers::{McpAppContext, RelmouseMcpServer};
use relmouse_mcp::mcp::schema::{
    ActRequest, ActResponse, CursorMode, ObserveMetadata, ObserveRequest,
};
use relmouse_mcp::mcp::{build_http_router, build_http_router_with_hosts, list_server_tools};
use relmouse_mcp::os::capture::FakeFrameCapture;
use relmouse_mcp::os::focus::{ClientRect, CursorState, FakeFocusProvider, TargetWindowSnapshot};
use relmouse_mcp::os::killswitch::AbortSignal;
use relmouse_mcp::planner::SpeedProfile;
use relmouse_mcp::scheduler::SchedulerWorker;
use relmouse_mcp::scheduler::timer_win32::InstantTimer;
use relmouse_mcp::timeline::state::{DragState, FakeClock};
use relmouse_mcp::timeline::{Action, ButtonMode};

struct Harness {
    server: RelmouseMcpServer,
    log: relmouse_mcp::backend::dry_run::RecordedLog,
    focus: Arc<FakeFocusProvider>,
    clock: FakeClock,
    _worker: SchedulerWorker,
}

fn build_harness(initial: TargetWindowSnapshot) -> Harness {
    build_harness_with_soft_rule(initial, false)
}

fn build_harness_with_soft_rule(initial: TargetWindowSnapshot, soft_rule: bool) -> Harness {
    let backend = DryRunRecorderBackend::new();
    let log = backend.log();
    let focus = Arc::new(FakeFocusProvider::new(Some(initial)));
    let capture = Arc::new(FakeFrameCapture::solid(1920, 1080, [40, 80, 120, 255]));
    let clock = FakeClock::new(0);
    let drag_state = DragState::new(20_000, clock.clone());
    let abort = AbortSignal::new();

    let worker = SchedulerWorker::spawn(
        backend,
        InstantTimer::new(),
        focus.clone(),
        drag_state,
        abort,
        false,
    )
    .expect("spawn scheduler");

    let ctx = Arc::new(McpAppContext {
        scheduler: worker.handle(),
        focus: focus.clone(),
        capture,
        capture_width: 1280,
        capture_height: 720,
        image_format: ImageFormatChoice::Jpeg,
        jpeg_quality: 88,
        polling_hz: 250,
        soft_rule,
        planner: relmouse_mcp::planner::ActivePlanner::WindMouse,
    });

    Harness {
        server: RelmouseMcpServer::new(ctx),
        log,
        focus,
        clock,
        _worker: worker,
    }
}

fn snapshot_2d(focused: bool) -> TargetWindowSnapshot {
    TargetWindowSnapshot {
        hwnd: 0x100,
        client_rect: ClientRect {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        },
        is_focused: focused,
        cursor: CursorState::Visible2D { x: 960, y: 540 },
    }
}

fn snapshot_3d(focused: bool) -> TargetWindowSnapshot {
    TargetWindowSnapshot {
        hwnd: 0x100,
        client_rect: ClientRect {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        },
        is_focused: focused,
        cursor: CursorState::Locked3D,
    }
}

fn extract_text(block: &ContentBlock) -> &str {
    match block {
        ContentBlock::Text(t) => &t.text,
        other => panic!("expected text content block, got {other:?}"),
    }
}

#[test]
fn default_runtime_config_uses_balanced_960x540_jpeg_defaults() {
    let cfg = relmouse_mcp::config::RuntimeConfig::default();
    assert!(!cfg.soft_rule);
    assert_eq!(cfg.capture_width, 960);
    assert_eq!(cfg.capture_height, 540);
    assert_eq!(cfg.image_format, ImageFormatChoice::Jpeg);
    assert_eq!(cfg.jpeg_quality, 80);
    assert_eq!(
        relmouse_mcp::os::capture::fit_dimensions(
            1920,
            1080,
            cfg.capture_width,
            cfg.capture_height
        ),
        (960, 540)
    );
}

#[test]
fn exposes_strictly_observe_and_act_tools_with_closed_schemas() {
    let tools = list_server_tools();
    let mut names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    names.sort_unstable();
    assert_eq!(names, vec!["act", "observe"]);

    for tool in &tools {
        let schema = tool.schema_as_json_value();
        assert_eq!(
            schema.get("additionalProperties"),
            Some(&serde_json::Value::Bool(false)),
            "tool '{}' schema must disallow additional properties",
            tool.name
        );
    }
}

#[tokio::test]
async fn observe_returns_image_and_metadata_for_visible_2d_and_locked_3d() {
    let harness = build_harness(snapshot_2d(true));

    let res = harness
        .server
        .handle_observe(ObserveRequest {
            draw_cursor_hint: true,
        })
        .await;
    assert_ne!(res.is_error, Some(true));
    assert_eq!(res.content.len(), 2);
    assert!(matches!(res.content[0], ContentBlock::Image(_)));

    let meta_json = extract_text(&res.content[1]);
    assert!(
        meta_json.contains(r#""cursor_mode":"visible_2d""#),
        "expected exact wire value visible_2d, got: {meta_json}"
    );
    assert!(
        meta_json.contains(r#""soft_rule":false"#),
        "expected soft_rule:false in observe metadata, got: {meta_json}"
    );
    let meta: ObserveMetadata = serde_json::from_str(meta_json).expect("parse ObserveMetadata");
    assert!(!meta.soft_rule);
    assert_eq!(meta.image_width, 1280);
    assert_eq!(meta.image_height, 720);
    assert_eq!(meta.native_client_width, 1920);
    assert_eq!(meta.native_client_height, 1080);
    assert!(meta.target_focused);
    assert_eq!(meta.cursor_mode, CursorMode::Visible2D);
    // 960,540 in 1920x1080 scales to 640,360 in 1280x720
    let pos = meta
        .cursor_pos_image
        .expect("visible_2d must include cursor_pos_image");
    assert_eq!((pos.x, pos.y), (640, 360));
    assert!(meta.held_buttons.is_empty());
    assert!(meta.recent_events.is_empty());

    // Switch to locked_3d mode
    harness.focus.set(Some(snapshot_3d(true)));
    let res3d = harness
        .server
        .handle_observe(ObserveRequest {
            draw_cursor_hint: true,
        })
        .await;
    let meta3d_json = extract_text(&res3d.content[1]);
    assert!(
        meta3d_json.contains(r#""cursor_mode":"locked_3d""#),
        "expected exact wire value locked_3d, got: {meta3d_json}"
    );
    let meta3d: ObserveMetadata =
        serde_json::from_str(meta3d_json).expect("parse ObserveMetadata 3d");
    assert_eq!(meta3d.cursor_mode, CursorMode::Locked3D);
    assert!(meta3d.cursor_pos_image.is_none());
}

#[tokio::test]
async fn act_scales_image_space_deltas_to_native_client_resolution() {
    let harness = build_harness(snapshot_2d(true));

    let res = harness
        .server
        .handle_act(ActRequest {
            actions: vec![Action::MouseMove {
                id: None,
                dx: 200,
                dy: -100,
                speed: SpeedProfile::Medium,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            }],
        })
        .await;
    assert_ne!(res.is_error, Some(true));
    let body: ActResponse =
        serde_json::from_str(extract_text(&res.content[0])).expect("parse ActResponse");
    assert!(body.completed);
    assert!(!body.aborted);
    assert_eq!(
        (body.net_mouse_image_px.dx, body.net_mouse_image_px.dy),
        (200, -100)
    );

    let (sum_x, sum_y) =
        harness
            .log
            .snapshot()
            .iter()
            .fold((0, 0), |(ax, ay), ev| match ev.event {
                RecordedEvent::MoveRel { dx, dy } => (ax + dx, ay + dy),
                _ => (ax, ay),
            });
    // 1920/1280 = 1.5, 1080/720 = 1.5
    assert_eq!((sum_x, sum_y), (300, -150));

    // Also confirm auto_released surfaces on observe after TTL expiry
    let _ = harness
        .server
        .handle_act(ActRequest {
            actions: vec![Action::MouseButton {
                id: None,
                button: MouseButton::Left,
                mode: ButtonMode::Down,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            }],
        })
        .await;
    harness.clock.advance_ms(20_000);
    let obs = harness
        .server
        .handle_observe(ObserveRequest {
            draw_cursor_hint: false,
        })
        .await;
    let meta: ObserveMetadata =
        serde_json::from_str(extract_text(&obs.content[1])).expect("parse ObserveMetadata");
    assert!(meta.held_buttons.is_empty());
    assert_eq!(meta.recent_events.len(), 1);
}

#[tokio::test]
async fn act_returns_structured_errors_for_focus_loss_and_validator_violation() {
    let harness = build_harness(snapshot_2d(false));

    let unfocused = harness
        .server
        .handle_act(ActRequest {
            actions: vec![Action::MouseMove {
                id: None,
                dx: 50,
                dy: 0,
                speed: SpeedProfile::Slow,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            }],
        })
        .await;
    assert_eq!(unfocused.is_error, Some(true));
    let txt = extract_text(&unfocused.content[0]);
    assert!(
        txt.contains("target_window_not_focused"),
        "expected target_window_not_focused error, got: {txt}"
    );

    harness.focus.set(Some(snapshot_2d(true)));
    let invalid = harness
        .server
        .handle_act(ActRequest {
            actions: vec![
                Action::MouseMove {
                    id: None,
                    dx: 100,
                    dy: 0,
                    speed: SpeedProfile::Fast,
                    start_ms: Some(0),
                    after: None,
                    delay_ms: None,
                },
                Action::MouseButton {
                    id: None,
                    button: MouseButton::Left,
                    mode: ButtonMode::Click,
                    start_ms: Some(50),
                    after: None,
                    delay_ms: None,
                },
            ],
        })
        .await;
    assert_eq!(invalid.is_error, Some(true));
    let vtxt = extract_text(&invalid.content[0]);
    assert!(
        vtxt.contains("button_after_move"),
        "expected button_after_move error, got: {vtxt}"
    );
}

#[tokio::test]
async fn act_allows_move_then_click_when_soft_rule_enabled() {
    let harness = build_harness_with_soft_rule(snapshot_2d(true), true);

    let obs = harness
        .server
        .handle_observe(ObserveRequest {
            draw_cursor_hint: true,
        })
        .await;
    let obs_json = extract_text(&obs.content[1]);
    assert!(
        obs_json.contains(r#""soft_rule":true"#),
        "expected soft_rule:true in observe metadata, got: {obs_json}"
    );
    let obs_meta: ObserveMetadata = serde_json::from_str(obs_json).expect("parse ObserveMetadata");
    assert!(obs_meta.soft_rule);

    let res = harness
        .server
        .handle_act(ActRequest {
            actions: vec![
                Action::MouseMove {
                    id: Some("m1".into()),
                    dx: 120,
                    dy: 40,
                    speed: SpeedProfile::Medium,
                    start_ms: Some(0),
                    after: None,
                    delay_ms: None,
                },
                Action::MouseButton {
                    id: None,
                    button: MouseButton::Left,
                    mode: ButtonMode::Click,
                    start_ms: None,
                    after: Some("m1".into()),
                    delay_ms: Some(25),
                },
            ],
        })
        .await;
    assert_ne!(res.is_error, Some(true));
    let body: ActResponse =
        serde_json::from_str(extract_text(&res.content[0])).expect("parse ActResponse");
    assert!(body.completed);

    let events = harness.log.snapshot();
    let last_move_idx = events
        .iter()
        .rposition(|e| matches!(e.event, RecordedEvent::MoveRel { .. }))
        .expect("move events");
    let first_btn_idx = events
        .iter()
        .position(|e| matches!(e.event, RecordedEvent::MouseButton { .. }))
        .expect("button events");
    assert!(
        first_btn_idx > last_move_idx,
        "click must dispatch after all move ticks"
    );
}

#[tokio::test]
async fn act_returns_user_override_active_during_physical_mouse_cooldown() {
    let harness = build_harness(snapshot_2d(true));
    harness
        .server
        .ctx()
        .scheduler
        .abort_signal()
        .mark_user_activity(2_000);

    let res = harness
        .server
        .handle_act(ActRequest {
            actions: vec![Action::MouseMove {
                id: None,
                dx: 40,
                dy: 0,
                speed: SpeedProfile::Slow,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            }],
        })
        .await;
    assert_eq!(res.is_error, Some(true));
    let txt = extract_text(&res.content[0]);
    assert!(
        txt.contains("user_override_active"),
        "expected user_override_active error, got: {txt}"
    );
    assert!(harness.log.snapshot().is_empty());
}

#[tokio::test]
async fn http_bearer_auth_middleware_rejects_unauthorized_and_accepts_valid_token() {
    let harness = build_harness(snapshot_2d(true));
    let token = "secret-test-token-0123456789abcdef".to_string();
    let app = build_http_router(harness.server.ctx().clone(), token.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server_task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    async fn send_raw(addr: std::net::SocketAddr, auth_header: Option<&str>) -> u16 {
        let mut stream = TcpStream::connect(addr).await.expect("connect");
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
        let auth = auth_header
            .map(|h| format!("Authorization: {h}\r\n"))
            .unwrap_or_default();
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\n{auth}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).await.expect("write");
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).await.expect("read");
        let first_line = String::from_utf8_lossy(&resp);
        first_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .expect("HTTP status code")
    }

    assert_eq!(send_raw(addr, None).await, 401);
    assert_eq!(send_raw(addr, Some("Bearer wrong-token")).await, 401);

    let ok_status = send_raw(addr, Some(&format!("Bearer {token}"))).await;
    assert_ne!(
        ok_status, 401,
        "valid bearer token must pass auth middleware"
    );
    assert!(
        (200..300).contains(&ok_status),
        "expected 2xx MCP initialize response, got {ok_status}"
    );

    server_task.abort();
}

#[tokio::test]
async fn http_host_header_allowlist_permits_explicit_bind_and_tailscale_hosts() {
    async fn send_with_host(addr: std::net::SocketAddr, host: &str, token: &str) -> u16 {
        let mut stream = TcpStream::connect(addr).await.expect("connect");
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).await.expect("write");
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).await.expect("read");
        String::from_utf8_lossy(&resp)
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .expect("HTTP status code")
    }

    let harness = build_harness(snapshot_2d(true));
    let token = "secret-host-test-token-0123456789".to_string();

    // Default router rejects non-loopback Host headers with 403.
    let default_app = build_http_router(harness.server.ctx().clone(), token.clone());
    let l1 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let a1 = l1.local_addr().expect("addr");
    let t1 = tokio::spawn(async move {
        let _ = axum::serve(l1, default_app).await;
    });
    assert_eq!(send_with_host(a1, "100.64.0.10:8765", &token).await, 403);
    t1.abort();

    // Non-loopback bind IP + explicit --allow-host are permitted alongside loopback,
    // while unlisted hosts remain rejected with 403.
    let bind: std::net::SocketAddr = "100.64.0.10:8765".parse().expect("bind addr");
    let custom_app = build_http_router_with_hosts(
        harness.server.ctx().clone(),
        token.clone(),
        Some(bind),
        &["windows.example.ts.net".to_string()],
    );
    let l2 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let a2 = l2.local_addr().expect("addr");
    let t2 = tokio::spawn(async move {
        let _ = axum::serve(l2, custom_app).await;
    });
    assert!((200..300).contains(&send_with_host(a2, "100.64.0.10:8765", &token).await));
    assert!((200..300).contains(&send_with_host(a2, "windows.example.ts.net:8765", &token).await));
    assert!((200..300).contains(&send_with_host(a2, "127.0.0.1:8765", &token).await));
    assert_eq!(send_with_host(a2, "evil.example:8765", &token).await, 403);
    t2.abort();

    // Wildcard "*" disables Host validation while bearer auth remains enforced.
    let any_app = build_http_router_with_hosts(
        harness.server.ctx().clone(),
        token.clone(),
        None,
        &["*".to_string()],
    );
    let l3 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let a3 = l3.local_addr().expect("addr");
    let t3 = tokio::spawn(async move {
        let _ = axum::serve(l3, any_app).await;
    });
    assert!((200..300).contains(&send_with_host(a3, "any.example:8765", &token).await));
    assert_eq!(
        send_with_host(a3, "any.example:8765", "wrong-token").await,
        401
    );
    t3.abort();
}
