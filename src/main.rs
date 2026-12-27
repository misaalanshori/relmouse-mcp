//! CLI entrypoint for `relmouse-mcp`.

use clap::Parser;
use relmouse_mcp::config::{CliArgs, RuntimeConfig};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = CliArgs::parse();
    let cfg = RuntimeConfig::from(&args);
    tracing::info!(
        target_exe = %cfg.target_exe,
        transport = ?cfg.transport,
        backend = ?cfg.backend,
        polling_hz = cfg.polling_hz,
        "relmouse-mcp initialized"
    );
    Ok(())
}
