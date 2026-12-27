//! Live `--calibrate` diagnostic mode (Day-0 probe, EPP round-trip, 3D yaw scale).

use std::io::{self, BufRead, Write};
use std::time::Duration;

use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;

use crate::backend::win32_sendinput::Win32SendInputBackend;
use crate::backend::{InputBackend, KeyCode};
use crate::config::RuntimeConfig;
use crate::os::epp::{EppGuard, EppSys, Win32EppSys, default_backup_path};
use crate::os::focus::{CursorState, FocusProvider, Win32FocusProvider};
use crate::planner::{SpeedProfile, plan_mouse_move};

/// Runs interactive live calibration diagnostics against the configured target window.
///
/// # Errors
/// Returns an error if Win32 input/EPP calls fail or the user aborts stdin.
pub fn run_calibration(cfg: &RuntimeConfig) -> anyhow::Result<()> {
    let focus = Win32FocusProvider::new(&cfg.target_exe);
    let mut stderr = io::stderr();

    writeln!(stderr, "=== relmouse-mcp --calibrate ===")?;
    writeln!(stderr, "Target executable: {}", cfg.target_exe)?;
    writeln!(
        stderr,
        "1. Focus '{}' in a 2D menu (cursor visible), then press Enter...",
        cfg.target_exe
    )?;
    stderr.flush()?;
    wait_for_enter()?;

    let snap = focus
        .snapshot()
        .ok_or_else(|| anyhow::anyhow!("target window '{}' not found", cfg.target_exe))?;
    if !snap.is_focused {
        anyhow::bail!(
            "target window '{}' is not focused; click inside it and re-run --calibrate",
            cfg.target_exe
        );
    }

    // Phase 1: Day-0 SendInput probe
    writeln!(stderr, "\n--- Phase 1: Day-0 Input Probe ---")?;
    let before_cursor = snap.cursor;
    let mut backend = Win32SendInputBackend::new();
    backend.move_rel(24, 0)?;
    std::thread::sleep(Duration::from_millis(60));
    backend.move_rel(-24, 0)?;
    std::thread::sleep(Duration::from_millis(60));
    backend.key(KeyCode::W, true)?;
    std::thread::sleep(Duration::from_millis(60));
    backend.key(KeyCode::W, false)?;
    let after_probe = focus.snapshot().map(|s| s.cursor);
    writeln!(
        stderr,
        "SendInput accepted by OS (cursor before={before_cursor:?}, after={after_probe:?})."
    )?;
    writeln!(
        stderr,
        "If the game did NOT react in-window, re-launch elevated as Administrator (UIPI)."
    )?;

    // Phase 2: EPP toggle round-trip and 2D accuracy across profiles
    writeln!(
        stderr,
        "\n--- Phase 2: EPP Round-Trip & 2D Accuracy Check ---"
    )?;
    let original_epp = Win32EppSys.get_mouse()?;
    writeln!(stderr, "Initial SPI_GETMOUSE: {original_epp:?}")?;

    {
        let mut guard = EppGuard::acquire(Win32EppSys, default_backup_path())?;
        let disabled_epp = Win32EppSys.get_mouse()?;
        writeln!(stderr, "Active  SPI_GETMOUSE: {disabled_epp:?}")?;
        if disabled_epp != [0, 0, 0] {
            anyhow::bail!("expected EPP [0, 0, 0] while active, got {disabled_epp:?}");
        }

        let mut rng = ChaCha8Rng::seed_from_u64(0xCA11_B4A7);
        for profile in [SpeedProfile::Slow, SpeedProfile::Medium, SpeedProfile::Fast] {
            let Some(s0) = focus.snapshot() else {
                anyhow::bail!("target window disappeared during calibration");
            };
            let CursorState::Visible2D { x: x0, y: y0 } = s0.cursor else {
                writeln!(
                    stderr,
                    "Skipping {profile:?} 2D delta check (cursor is locked_3d)."
                )?;
                continue;
            };
            let dx = 400;
            let ticks = plan_mouse_move(dx, 0, profile, cfg.polling_hz, &mut rng);
            for t in ticks {
                backend.move_rel(t.dx, t.dy)?;
                std::thread::sleep(Duration::from_millis(4));
            }
            std::thread::sleep(Duration::from_millis(80));
            if let Some(s1) = focus.snapshot()
                && let CursorState::Visible2D { x: x1, y: y1 } = s1.cursor
            {
                let err_x = (x1 - x0) - dx;
                let err_y = y1 - y0;
                let ok = err_x.abs() <= 2 && err_y.abs() <= 2;
                writeln!(
                    stderr,
                    "Profile {profile:?}: requested ({dx}, 0), observed ({}, {}), err=({err_x}, {err_y}) [{}]",
                    x1 - x0,
                    y1 - y0,
                    if ok { "PASS" } else { "CHECK" }
                )?;
            }
            // Return cursor roughly back to start for the next profile.
            backend.move_rel(-dx, 0)?;
            std::thread::sleep(Duration::from_millis(80));
        }

        guard.restore()?;
    }

    let restored_epp = Win32EppSys.get_mouse()?;
    writeln!(stderr, "Restored SPI_GETMOUSE: {restored_epp:?}")?;
    if restored_epp != original_epp {
        anyhow::bail!(
            "EPP mismatch after restore: before={original_epp:?}, after={restored_epp:?}"
        );
    }
    writeln!(stderr, "EPP round-trip PASS.")?;

    // Phase 3: 3D sensitivity calibration
    writeln!(stderr, "\n--- Phase 3: 3D Sensitivity Calibration ---")?;
    writeln!(
        stderr,
        "Switch '{}' into 3D overworld exploration (locked_3d), then press Enter to pan dx=+500...",
        cfg.target_exe
    )?;
    stderr.flush()?;
    wait_for_enter()?;

    let mut rng = ChaCha8Rng::seed_from_u64(0x3D00_5000);
    let ticks = plan_mouse_move(500, 0, SpeedProfile::Medium, cfg.polling_hz, &mut rng);
    for t in ticks {
        backend.move_rel(t.dx, t.dy)?;
        std::thread::sleep(Duration::from_millis(4));
    }

    writeln!(
        stderr,
        "Done! Estimate the camera yaw angle turned by dx=+500 (e.g. if ~90 deg, dx_per_90_deg_yaw = 500)"
    )?;
    writeln!(
        stderr,
        "and record it in skills/relmouse-control-protocol/SKILL.md."
    )?;
    Ok(())
}

fn wait_for_enter() -> io::Result<()> {
    let mut line = String::new();
    let stdin = io::stdin();
    let mut handle = stdin.lock();
    let _ = handle.read_line(&mut line)?;
    Ok(())
}
