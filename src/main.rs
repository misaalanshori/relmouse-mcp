//! CLI entrypoint for `relmouse-mcp`.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use clap::Parser;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;
use relmouse_mcp::config::{CliArgs, RuntimeConfig};
use relmouse_mcp::planner::{SpeedProfile, plan_mouse_move};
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

    if let Some(path) = args.dry_run_sample.as_deref() {
        write_dry_run_samples(path, cfg.polling_hz)?;
        tracing::info!(path = %path.display(), "wrote 20 synthetic trajectory samples");
        return Ok(());
    }

    tracing::info!(
        target_exe = %cfg.target_exe,
        transport = ?cfg.transport,
        backend = ?cfg.backend,
        polling_hz = cfg.polling_hz,
        "relmouse-mcp initialized"
    );
    Ok(())
}

fn write_dry_run_samples(path: &Path, polling_hz: u32) -> anyhow::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    writeln!(writer, "sample_id,profile,t_ms,dx,dy,cum_x,cum_y")?;

    let mut rng = ChaCha8Rng::seed_from_u64(0x2026_1227);
    let specs: [(SpeedProfile, &str, i32, i32); 20] = [
        (SpeedProfile::Fast, "fast", 640, -120),
        (SpeedProfile::Fast, "fast", -520, 210),
        (SpeedProfile::Fast, "fast", 900, 0),
        (SpeedProfile::Fast, "fast", -780, -340),
        (SpeedProfile::Fast, "fast", 420, 420),
        (SpeedProfile::Fast, "fast", 1100, 180),
        (SpeedProfile::Fast, "fast", -360, 280),
        (SpeedProfile::Medium, "medium", 320, -90),
        (SpeedProfile::Medium, "medium", -280, 150),
        (SpeedProfile::Medium, "medium", 450, 220),
        (SpeedProfile::Medium, "medium", 190, -260),
        (SpeedProfile::Medium, "medium", -410, -80),
        (SpeedProfile::Medium, "medium", 260, 0),
        (SpeedProfile::Medium, "medium", 380, -310),
        (SpeedProfile::Slow, "slow", 120, -45),
        (SpeedProfile::Slow, "slow", -95, 70),
        (SpeedProfile::Slow, "slow", 64, 28),
        (SpeedProfile::Slow, "slow", -180, -60),
        (SpeedProfile::Slow, "slow", 340, 140),
        (SpeedProfile::Slow, "slow", 12, -8),
    ];

    for (sample_id, (profile, label, dx, dy)) in specs.into_iter().enumerate() {
        let ticks = plan_mouse_move(dx, dy, profile, polling_hz, &mut rng);
        let mut cum_x: i64 = 0;
        let mut cum_y: i64 = 0;
        for tick in ticks {
            cum_x += i64::from(tick.dx);
            cum_y += i64::from(tick.dy);
            writeln!(
                writer,
                "{sample_id},{label},{:.3},{},{},{cum_x},{cum_y}",
                tick.time_ms, tick.dx, tick.dy
            )?;
        }
    }
    writer.flush()?;
    Ok(())
}
