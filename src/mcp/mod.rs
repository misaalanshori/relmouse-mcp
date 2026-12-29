//! MCP server wiring supporting both `stdio` and localhost Streamable HTTP transports.

pub mod handlers;
pub mod schema;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use rmcp::ServiceExt;
use rmcp::model::Tool;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::sync::watch;

use handlers::{McpAppContext, RelmouseMcpServer};

/// Returns the exact tool definitions exposed by `relmouse-mcp` (`observe` and `act`).
#[must_use]
pub fn list_server_tools() -> Vec<Tool> {
    RelmouseMcpServer::tool_definitions()
}

/// Generates a cryptographically random 32-byte lowercase hex bearer token.
#[must_use]
pub fn generate_bearer_token() -> String {
    use rand::RngExt;
    let mut rng = rand::rng();
    let mut bytes = [0u8; 32];
    for b in &mut bytes {
        *b = rng.random();
    }
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Runs the MCP server over `stdin`/`stdout`.
///
/// # Errors
/// Returns an error if the stdio transport or MCP handshake fails.
pub async fn serve_stdio(ctx: Arc<McpAppContext>) -> anyhow::Result<()> {
    let server = RelmouseMcpServer::new(ctx);
    let running = server.serve(rmcp::transport::stdio()).await?;
    let _ = running.waiting().await?;
    Ok(())
}

/// Builds the `rmcp` Streamable HTTP server configuration with Host header allowlisting.
///
/// Preserves loopback defaults (`localhost`, `127.0.0.1`, `::1`), automatically adds a
/// non-loopback, non-unspecified `--bind` IP, and appends explicit `--allow-host` entries.
/// Passing `"*"` disables Host header validation entirely (bearer auth remains active).
#[must_use]
pub fn build_http_config(
    bind: Option<SocketAddr>,
    allow_hosts: &[String],
) -> StreamableHttpServerConfig {
    if allow_hosts.iter().any(|h| h.trim() == "*") {
        return StreamableHttpServerConfig::default().disable_allowed_hosts();
    }

    let mut cfg = StreamableHttpServerConfig::default();
    if let Some(addr) = bind {
        let ip = addr.ip();
        if !ip.is_loopback() && !ip.is_unspecified() {
            let ip_str = ip.to_string();
            if !cfg.allowed_hosts.iter().any(|h| h == &ip_str) {
                cfg.allowed_hosts.push(ip_str);
            }
        }
    }
    for raw in allow_hosts {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !cfg.allowed_hosts.iter().any(|h| h == trimmed) {
            cfg.allowed_hosts.push(trimmed.to_string());
        }
    }
    cfg
}

/// Builds the Axum router serving Streamable HTTP at `/mcp` protected by bearer auth
/// with default loopback-only `Host` header validation.
pub fn build_http_router(ctx: Arc<McpAppContext>, bearer_token: String) -> Router {
    build_http_router_with_hosts(ctx, bearer_token, None, &[])
}

/// Builds the Axum router serving Streamable HTTP at `/mcp` with explicit `Host` allowlisting.
pub fn build_http_router_with_hosts(
    ctx: Arc<McpAppContext>,
    bearer_token: String,
    bind: Option<SocketAddr>,
    allow_hosts: &[String],
) -> Router {
    let mcp_service = StreamableHttpService::new(
        move || Ok(RelmouseMcpServer::new(ctx.clone())),
        Arc::new(LocalSessionManager::default()),
        build_http_config(bind, allow_hosts),
    );

    let expected = Arc::new(bearer_token);
    Router::new()
        .nest_service("/mcp", mcp_service)
        .layer(middleware::from_fn_with_state(expected, bearer_auth))
}

/// Runs the Streamable HTTP MCP server until `shutdown_rx` becomes `true`.
///
/// # Errors
/// Returns an error if binding or serving HTTP fails.
pub async fn serve_http(
    ctx: Arc<McpAppContext>,
    bind: SocketAddr,
    bearer_token: String,
    allow_hosts: &[String],
    mut shutdown_rx: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let app = build_http_router_with_hosts(ctx, bearer_token, Some(bind), allow_hosts);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.wait_for(|v| *v).await;
        })
        .await?;
    Ok(())
}

async fn bearer_auth(
    State(expected): State<Arc<String>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let Some(header_val) = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return Err(StatusCode::UNAUTHORIZED);
    };

    let Some(token) = header_val.strip_prefix("Bearer ") else {
        return Err(StatusCode::UNAUTHORIZED);
    };

    if !constant_time_eq(token.as_bytes(), expected.as_bytes()) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    Ok(next.run(req).await)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
