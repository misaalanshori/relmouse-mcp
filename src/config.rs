//! CLI and runtime configuration for `relmouse-mcp`.

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use serde::{Deserialize, Serialize};

/// Target window / display mode for capture and focus verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetMode {
    /// Capture and focus-guard a specific window matching the executable filename.
    Executable(String),
    /// Capture the full primary monitor with no single-process focus restriction.
    Fullscreen,
}

impl fmt::Display for TargetMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Executable(exe) => write!(f, "exe:{exe}"),
            Self::Fullscreen => f.write_str("fullscreen"),
        }
    }
}

/// MCP transport selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransportMode {
    /// Standard JSON-RPC over stdin/stdout.
    #[default]
    Stdio,
    /// Localhost Streamable HTTP protected by a bearer token.
    Http,
}

/// Output input-injection backend selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackendMode {
    /// Primary Win32 `SendInput` relative mouse and scan-code backend.
    #[default]
    Win32,
    /// Deterministic in-memory recorder backend emitting no real OS input.
    DryRun,
}

/// Encoded image format returned by `observe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormatChoice {
    /// JPEG (default, smaller payloads and lower VLM upload latency).
    #[default]
    Jpeg,
    /// Lossless PNG.
    Png,
}

/// Command-line arguments for `relmouse-mcp`.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "relmouse-mcp",
    version,
    about = "Relative-only natural input MCP server for Honkai: Star Rail"
)]
pub struct CliArgs {
    /// MCP transport mode.
    #[arg(long, value_enum, default_value_t = TransportMode::Stdio)]
    pub transport: TransportMode,

    /// Bind address when `--transport http` is active.
    #[arg(long, default_value = "127.0.0.1:8765")]
    pub bind: SocketAddr,

    /// Optional explicit bearer token for HTTP mode (random 32-byte hex if omitted).
    #[arg(long)]
    pub token: Option<String>,

    /// Target game executable filename (case-insensitive match). Required unless `--fullscreen` is set.
    #[arg(long, conflicts_with = "fullscreen")]
    pub target_exe: Option<String>,

    /// Control and capture the full primary monitor instead of restricting to one executable.
    #[arg(long, default_value_t = false, conflicts_with = "target_exe")]
    pub fullscreen: bool,

    /// Maximum `observe` output image width in pixels.
    #[arg(long, default_value_t = 960)]
    pub capture_width: u32,

    /// Maximum `observe` output image height in pixels.
    #[arg(long, default_value_t = 540)]
    pub capture_height: u32,

    /// Encoded image format for `observe`.
    #[arg(long, value_enum, default_value_t = ImageFormatChoice::Jpeg)]
    pub image_format: ImageFormatChoice,

    /// JPEG quality (1-100) when `--image-format jpeg`.
    #[arg(long, default_value_t = 80, value_parser = clap::value_parser!(u8).range(1..=100))]
    pub jpeg_quality: u8,

    /// Nominal trajectory polling rate in Hz (e.g. 125, 250, 500).
    #[arg(long, default_value_t = 250, value_parser = clap::value_parser!(u32).range(50..=1000))]
    pub polling_hz: u32,

    /// Cross-sequence held mouse button watchdog TTL in milliseconds.
    #[arg(long, default_value_t = 20_000)]
    pub drag_ttl_ms: u64,

    /// Global emergency killswitch hotkey combination.
    #[arg(long, default_value = "Ctrl+Alt+Backspace")]
    pub killswitch: String,

    /// Disable the physical-mouse human-takeover override hook.
    #[arg(long, default_value_t = false)]
    pub disable_user_override: bool,

    /// Cooldown duration (ms) blocking `act` after physical mouse movement is detected.
    #[arg(long, default_value_t = 2_000)]
    pub user_override_cooldown_ms: u64,

    /// Disable automatic Windows Enhance Pointer Precision (EPP) toggling.
    #[arg(long, default_value_t = false)]
    pub disable_epp_toggle: bool,

    /// Relax Invariant 1 so mouse_button actions may follow mouse_move in the same act call.
    #[arg(long, default_value_t = false)]
    pub soft_rule: bool,

    /// Input injection backend.
    #[arg(long, value_enum, default_value_t = BackendMode::Win32)]
    pub backend: BackendMode,

    /// Run live calibration diagnostics against the target window and exit.
    #[arg(long, default_value_t = false)]
    pub calibrate: bool,

    /// Generate 20 synthetic fast/medium/slow trajectory samples to a CSV file and exit.
    #[arg(long)]
    pub dry_run_sample: Option<PathBuf>,
}

/// Validated runtime configuration shared across server subsystems.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub transport: TransportMode,
    pub bind: SocketAddr,
    pub token: Option<String>,
    pub target: TargetMode,
    pub capture_width: u32,
    pub capture_height: u32,
    pub image_format: ImageFormatChoice,
    pub jpeg_quality: u8,
    pub polling_hz: u32,
    pub drag_ttl_ms: u64,
    pub killswitch: String,
    pub user_override_enabled: bool,
    pub user_override_cooldown_ms: u64,
    pub epp_toggle_enabled: bool,
    pub soft_rule: bool,
    pub backend: BackendMode,
}

impl TryFrom<&CliArgs> for RuntimeConfig {
    type Error = String;

    fn try_from(args: &CliArgs) -> Result<Self, Self::Error> {
        let target = match (args.target_exe.as_deref(), args.fullscreen) {
            (Some(raw), false) => {
                let exe = raw.trim();
                if exe.is_empty() {
                    return Err("--target-exe must not be empty".to_string());
                }
                TargetMode::Executable(exe.to_string())
            }
            (None, true) => TargetMode::Fullscreen,
            (None, false) => {
                return Err(
                    "missing target mode: pass either --target-exe <EXE> (e.g. --target-exe StarRail.exe) or --fullscreen"
                        .to_string(),
                );
            }
            (Some(_), true) => {
                return Err("pass either --target-exe or --fullscreen, not both".to_string());
            }
        };

        Ok(Self {
            transport: args.transport,
            bind: args.bind,
            token: args.token.clone(),
            target,
            capture_width: args.capture_width,
            capture_height: args.capture_height,
            image_format: args.image_format,
            jpeg_quality: args.jpeg_quality,
            polling_hz: args.polling_hz,
            drag_ttl_ms: args.drag_ttl_ms,
            killswitch: args.killswitch.clone(),
            user_override_enabled: !args.disable_user_override
                && args.backend == BackendMode::Win32,
            user_override_cooldown_ms: args.user_override_cooldown_ms,
            epp_toggle_enabled: !args.disable_epp_toggle && args.backend == BackendMode::Win32,
            soft_rule: args.soft_rule,
            backend: args.backend,
        })
    }
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            transport: TransportMode::Stdio,
            bind: SocketAddr::from(([127, 0, 0, 1], 8765)),
            token: None,
            target: TargetMode::Fullscreen,
            capture_width: 960,
            capture_height: 540,
            image_format: ImageFormatChoice::Jpeg,
            jpeg_quality: 80,
            polling_hz: 250,
            drag_ttl_ms: 20_000,
            killswitch: "Ctrl+Alt+Backspace".to_string(),
            user_override_enabled: true,
            user_override_cooldown_ms: 2_000,
            epp_toggle_enabled: true,
            soft_rule: false,
            backend: BackendMode::Win32,
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{CliArgs, RuntimeConfig, TargetMode};

    #[test]
    fn requires_either_target_exe_or_fullscreen() {
        let args = CliArgs::try_parse_from(["relmouse-mcp"]).expect("parse cli");
        let err = RuntimeConfig::try_from(&args).expect_err("must fail without target mode");
        assert!(err.contains("--target-exe") && err.contains("--fullscreen"));
    }

    #[test]
    fn rejects_both_target_exe_and_fullscreen() {
        assert!(
            CliArgs::try_parse_from([
                "relmouse-mcp",
                "--target-exe",
                "StarRail.exe",
                "--fullscreen"
            ])
            .is_err()
        );
    }

    #[test]
    fn accepts_target_exe_or_fullscreen() {
        let exe_args =
            CliArgs::try_parse_from(["relmouse-mcp", "--target-exe", "StarRail.exe"]).unwrap();
        let exe_cfg = RuntimeConfig::try_from(&exe_args).unwrap();
        assert_eq!(
            exe_cfg.target,
            TargetMode::Executable("StarRail.exe".into())
        );

        let fs_args = CliArgs::try_parse_from(["relmouse-mcp", "--fullscreen"]).unwrap();
        let fs_cfg = RuntimeConfig::try_from(&fs_args).unwrap();
        assert_eq!(fs_cfg.target, TargetMode::Fullscreen);

        let sample_args =
            CliArgs::try_parse_from(["relmouse-mcp", "--dry-run-sample", "out.csv"]).unwrap();
        assert!(sample_args.dry_run_sample.is_some());
    }
}
