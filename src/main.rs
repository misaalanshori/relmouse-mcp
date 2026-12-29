//! CLI entrypoint for `relmouse-mcp`.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::Arc;

use clap::Parser;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;
use relmouse_mcp::backend::dry_run::DryRunRecorderBackend;
use relmouse_mcp::backend::win32_sendinput::Win32SendInputBackend;
use relmouse_mcp::calibrate::run_calibration;
use relmouse_mcp::config::{BackendMode, CliArgs, PlannerMode, RuntimeConfig, TransportMode};
use relmouse_mcp::mcp::generate_bearer_token;
use relmouse_mcp::mcp::handlers::McpAppContext;
use relmouse_mcp::mcp::{serve_http, serve_stdio};
use relmouse_mcp::os::capture::{FakeFrameCapture, FrameCapture, WgcFrameCapture};
use relmouse_mcp::os::epp::{EppGuard, Win32EppSys, default_backup_path};
use relmouse_mcp::os::focus::{FocusProvider, Win32FocusProvider};
use relmouse_mcp::os::killswitch::{AbortReason, AbortSignal, Win32GuardThread, parse_hotkey};
use relmouse_mcp::planner::{ActivePlanner, SpeedProfile};
use relmouse_mcp::scheduler::SchedulerWorker;
use relmouse_mcp::scheduler::timer_win32::{InstantTimer, Win32HighResTimer};
use relmouse_mcp::timeline::state::{DragState, MonotonicClock};
use tokio::sync::watch;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Log strictly to stderr so stdout remains clean for MCP stdio JSON-RPC.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = CliArgs::parse();

    if let Some(path) = args.dry_run_sample.as_deref() {
        let planner = load_active_planner(args.planner, args.model.as_deref(), args.neural_temp)?;
        write_dry_run_samples(path, args.polling_hz, &planner)?;
        tracing::info!(path = %path.display(), planner = ?args.planner, "wrote 20 synthetic trajectory samples");
        return Ok(());
    }

    let cfg = RuntimeConfig::try_from(&args).map_err(anyhow::Error::msg)?;
    let planner =
        load_active_planner(cfg.planner_mode, cfg.model_path.as_deref(), cfg.neural_temp)?;

    if args.calibrate {
        return run_calibration(&cfg);
    }

    run_server(cfg, planner).await
}

fn load_active_planner(
    mode: PlannerMode,
    model_path: Option<&Path>,
    neural_temp: f32,
) -> anyhow::Result<ActivePlanner> {
    if !neural_temp.is_finite() || neural_temp <= 0.0 {
        anyhow::bail!("--neural-temp must be finite and strictly positive");
    }
    match mode {
        PlannerMode::WindMouse => Ok(ActivePlanner::WindMouse),
        PlannerMode::Neural => {
            let path = model_path
                .ok_or_else(|| anyhow::anyhow!("--planner neural requires --model <PATH>"))?;
            let neural = relmouse_infer::NeuralPlanner::from_file(path).map_err(|e| {
                anyhow::anyhow!("failed to load neural model {}: {e}", path.display())
            })?;
            tracing::info!(
                path = %path.display(),
                strokes = neural.metadata().dataset_strokes,
                active_latent_dims = neural.metadata().active_latent_dims,
                temperature = neural_temp,
                "loaded neural CT-CVAE trajectory model"
            );
            Ok(ActivePlanner::Neural {
                planner: Arc::new(neural),
                temperature: neural_temp,
            })
        }
    }
}

async fn run_server(cfg: RuntimeConfig, planner: ActivePlanner) -> anyhow::Result<()> {
    let abort = AbortSignal::new();

    // Ensure panic unwinds trigger emergency abort before stack drops run.
    let panic_abort = abort.clone();
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        panic_abort.trigger(AbortReason::Shutdown);
        prev_hook(info);
    }));

    // Acquire automatic Windows EPP toggle guard with crash-recovery backup.
    let _epp_guard = if cfg.epp_toggle_enabled {
        let backup = default_backup_path();
        let guard = EppGuard::acquire(Win32EppSys, backup)?;
        tracing::info!(
            original = ?guard.original_params(),
            backup = %guard.backup_path().display(),
            "disabled Windows EPP for this session"
        );
        Some(guard)
    } else {
        None
    };

    // Spawn dedicated Win32 emergency killswitch & optional physical-mouse override guard.
    let _guard_thread = if cfg.backend == BackendMode::Win32 {
        let hotkey = parse_hotkey(&cfg.killswitch)?;
        let guard = Win32GuardThread::spawn(
            hotkey,
            cfg.user_override_enabled,
            cfg.user_override_cooldown_ms,
            abort.clone(),
        )?;
        tracing::info!(
            killswitch = %cfg.killswitch,
            user_override = cfg.user_override_enabled,
            user_override_cooldown_ms = cfg.user_override_cooldown_ms,
            "emergency killswitch guard active"
        );
        Some(guard)
    } else {
        None
    };

    let focus: Arc<dyn FocusProvider> = Arc::new(Win32FocusProvider::from_target(&cfg.target));
    let capture: Arc<dyn FrameCapture> = match cfg.backend {
        BackendMode::Win32 => Arc::new(WgcFrameCapture::new()),
        BackendMode::DryRun => Arc::new(FakeFrameCapture::solid(
            cfg.capture_width,
            cfg.capture_height,
            [24, 24, 32, 255],
        )),
    };

    let drag_state = DragState::new(cfg.drag_ttl_ms, MonotonicClock::new());
    let mut worker = match cfg.backend {
        BackendMode::Win32 => {
            let timer = Win32HighResTimer::new()?;
            SchedulerWorker::spawn(
                Win32SendInputBackend::new(),
                timer,
                focus.clone(),
                drag_state,
                abort.clone(),
                true,
            )?
        }
        BackendMode::DryRun => SchedulerWorker::spawn(
            DryRunRecorderBackend::new(),
            InstantTimer::new(),
            focus.clone(),
            drag_state,
            abort.clone(),
            false,
        )?,
    };

    let ctx = Arc::new(McpAppContext {
        scheduler: worker.handle(),
        focus,
        capture,
        capture_width: cfg.capture_width,
        capture_height: cfg.capture_height,
        image_format: cfg.image_format,
        jpeg_quality: cfg.jpeg_quality,
        polling_hz: cfg.polling_hz,
        soft_rule: cfg.soft_rule,
        planner,
    });

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let signal_abort = abort.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            tracing::info!("received Ctrl-C, shutting down cleanly");
            signal_abort.trigger(AbortReason::Shutdown);
            let _ = shutdown_tx.send(true);
        }
    });

    let result = match cfg.transport {
        TransportMode::Stdio => {
            tracing::info!(
                target = %cfg.target,
                backend = ?cfg.backend,
                soft_rule = cfg.soft_rule,
                "serving relmouse-mcp over stdio"
            );
            serve_stdio(ctx).await
        }
        TransportMode::Http => {
            let token = cfg.token.unwrap_or_else(generate_bearer_token);
            tracing::info!(
                endpoint = %format!("http://{}/mcp", cfg.bind),
                bearer_token = %token,
                allow_hosts = ?cfg.allow_hosts,
                target = %cfg.target,
                backend = ?cfg.backend,
                soft_rule = cfg.soft_rule,
                "serving relmouse-mcp over localhost Streamable HTTP"
            );
            serve_http(ctx, cfg.bind, token, &cfg.allow_hosts, shutdown_rx).await
        }
    };

    abort.trigger(AbortReason::Shutdown);
    let _ = worker.handle().force_release_all();
    worker.shutdown();
    result
}

fn write_dry_run_samples(
    path: &Path,
    polling_hz: u32,
    planner: &ActivePlanner,
) -> anyhow::Result<()> {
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
        let ticks = planner.plan_move(dx, dy, profile, false, polling_hz, &mut rng);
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
