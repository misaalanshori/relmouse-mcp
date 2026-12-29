# relmouse-mcp

Standalone Rust MCP server and agent skill suite for driving **Honkai: Star Rail** (Simulated Universe, Divergent Universe, and Currency Wars) with strictly relative mouse movements, human-like velocity-dependent spatial sampling, concurrent keyboard/mouse timeline execution, verified cross-sequence drag-and-drop, and automatic Windows Enhance Pointer Precision (EPP) management.

## Architecture

- **Two MCP tools only:** `observe` (client-area WGC capture + cursor/focus/drag metadata) and `act` (validated concurrent timeline execution).
- **Image-space delta contract:** All `(dx, dy)` values passed to `act` are in `observe` image pixels (default `960x540`) and automatically scaled by `(native_client_width / image_width, native_client_height / image_height)`.
- **Modified WindMouse & neural planners (`src/planner/`):** Procedural Fitts's Law + cubic Bézier wrist-arc + WindMouse wander engine (default), plus optional CT-CVAE neural trajectory playback (`--planner neural`) powered by [`relmouse-infer`](https://github.com/misaalanshori/relmouse-trainer) and models trained with [`relmouse-trainer`](https://github.com/misaalanshori/relmouse-trainer). Both emit fixed-rate polling ticks with exact integer remainder accumulation (zero idle `(0, 0)` ticks).
- **Hard validator & compiler (`src/timeline/`):** Enforces all 8 safety invariants before emitting any event (no mouse buttons at/after or chained after a move, button state-machine integrity, non-overlapping moves & same-key holds, 20 s cross-sequence drag TTL watchdog, key whitelist, DAG cycle/bounds checks, micro-humanization spacing, and foreground focus guard).
- **Windows OS layer (`src/os/`):** Automatic in-memory EPP toggle with atomic crash-recovery backup (`%LOCALAPPDATA%\relmouse-mcp\epp_backup.json`), target executable focus & cursor detection, dedicated Win32 killswitch thread (`Ctrl+Alt+Backspace` + `WH_MOUSE_LL` physical-mouse takeover guard), and WGC client-only capture with optional high-contrast 2D cursor ring overlay.
- **High-resolution scheduler (`src/scheduler/`):** Dedicated elevated-priority OS thread using `CreateWaitableTimerExW` (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`) + `QueryPerformanceCounter` spin-yield hybrid timing.
- **Output-backend isolation (`src/backend/`):** `Win32SendInputBackend` (relative `MOUSEEVENTF_MOVE` + hardware scan codes) and `DryRunRecorderBackend` (deterministic in-memory recorder for tests and offline analysis). Hardware USB HID (ESP32-S2) support is deferred.

## Build

Requires Rust (edition 2024, tested on `rustc 1.101.0`) on Windows (`relmouse-infer` is fetched automatically via Git from [`relmouse-trainer`](https://github.com/misaalanshori/relmouse-trainer)):

```powershell
cargo build --release
```

Binary output: `target\release\relmouse-mcp.exe`.

## Running

### Standard `stdio` Transport (same privilege level)

```powershell
.\target\release\relmouse-mcp.exe --target-exe StarRail.exe
```

Logs go strictly to `stderr` so `stdout` stays clean for MCP JSON-RPC.

### Localhost Streamable HTTP Transport (Admin / UIPI separation)

When Honkai: Star Rail runs elevated, launch `relmouse-mcp.exe` once as Administrator in HTTP mode so an un-elevated MCP client can connect over localhost with a per-launch random bearer token:

```powershell
# Scoped to a specific executable window:
.\target\release\relmouse-mcp.exe --transport http --bind 127.0.0.1:8765 --target-exe StarRail.exe

# Or full primary-monitor control:
.\target\release\relmouse-mcp.exe --transport http --bind 127.0.0.1:8765 --fullscreen
```

The generated `endpoint` (`http://127.0.0.1:8765/mcp`) and `bearer_token` are printed to `stderr`. Pass `Authorization: Bearer <token>` on every request (or supply `--token <value>`).

When connecting over Tailscale or LAN (e.g., from another machine using a non-loopback `Host` header), a non-loopback `--bind` IP is automatically allowlisted; add MagicDNS or extra hostnames with repeatable `--allow-host` flags (or `--allow-host '*'` to allow any `Host` header while keeping bearer auth enabled):

```powershell
.\target\release\relmouse-mcp.exe --transport http --bind <TAILSCALE_IP>:8765 --allow-host <MACHINE>.ts.net --target-exe StarRail.exe
```

### Key CLI Flags

| Flag | Default | Description |
| --- | --- | --- |
| `--transport` | `stdio` | `stdio` or `http` |
| `--bind` | `127.0.0.1:8765` | Bind address for `--transport http` |
| `--token` | random 32-byte hex | Optional explicit bearer token for HTTP mode |
| `--allow-host` | none (loopback + non-loopback `--bind` IP) | Repeatable extra allowed HTTP `Host` header value (e.g. Tailscale MagicDNS name; `*` disables Host check) |
| `--target-exe` | required* | Case-insensitive target executable name (*required unless `--fullscreen` is set) |
| `--fullscreen` | `false` | Capture and control the full primary monitor (mutually exclusive with `--target-exe`) |
| `--capture-width` / `--capture-height` | `960` / `540` | Max `observe` output dimensions (aspect-preserving) |
| `--image-format` | `jpeg` | `jpeg` or `png` (`--jpeg-quality`, default `80`) |
| `--polling-hz` | `250` | Trajectory polling rate (50–1000 Hz) |
| `--drag-ttl-ms` | `20000` | Cross-sequence held button watchdog timeout (ms) |
| `--killswitch` | `Ctrl+Alt+Backspace` | Global emergency abort hotkey (e.g. `Ctrl+Alt+S`, `F9`) |
| `--disable-user-override` | `false` | Disable `WH_MOUSE_LL` physical-mouse takeover abort & cooldown |
| `--user-override-cooldown-ms` | `2000` | Rolling cooldown (ms) blocking `act` after real mouse movement |
| `--disable-epp-toggle` | `false` | Disable automatic EPP disabling/restoration |
| `--soft-rule` | `false` | Relax Invariant 1 to allow `mouse_button` after `mouse_move` in one `act` call |
| `--planner` | `windmouse` | Trajectory planner engine: `windmouse` or `neural` (CT-CVAE via [`relmouse-infer`](https://github.com/misaalanshori/relmouse-trainer)) |
| `--model` | none | Path to trained `.rmm` model file (required when `--planner neural`) |
| `--neural-temp` | `0.85` | Latent sampling temperature for `--planner neural` (must be finite and `> 0`) |
| `--backend` | `win32` | `win32` or `dry-run` |

## Calibration & Offline Curve Plotting

### Live Calibration

```powershell
.\target\release\relmouse-mcp.exe --target-exe StarRail.exe --calibrate
```

Runs:
1. Day-0 `SendInput` probe (verifies game accepts input; indicates if Administrator elevation is needed).
2. EPP toggle round-trip & 2D `dx = 400` landing accuracy check across `slow`, `medium`, and `fast`.
3. 3D `dx = 500` camera yaw probe so you can record `dx_per_90_deg_yaw` into [`skills/relmouse-control-protocol/SKILL.md`](skills/relmouse-control-protocol/SKILL.md).

### Offline Trajectory Analysis

```powershell
.\target\release\relmouse-mcp.exe --dry-run-sample traces/sample.csv
python tools/plot_trace.py traces/sample.csv --sample-id 0 --out traces/plot.png
```

Requires `matplotlib` for `tools/plot_trace.py`. Optionally pass `--human <csv>` to overlay real hand-movement samples.

## Testing

### Tier 1 — Default Suite (zero OS side effects)

All default tests run strictly against `DryRunRecorderBackend`, `InstantTimer`, fake `EppSys`, fake `Clock`, fake `FocusProvider`, and fake `FrameCapture`:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

### Tier 2 — Double-Locked Opt-In Live Win32 Tests

`tests/live_controls.rs` tests real `SendInput` (against a disposable `relmouse_test_catcher` window), real `SPI_GETMOUSE`/`SPI_SETMOUSE` round-tripping, and real 250 Hz `Win32HighResTimer` cadence. It requires both `--ignored` and `RELMOUSE_LIVE_TESTS=1`:

```powershell
$env:RELMOUSE_LIVE_TESTS="1"
cargo test --test live_controls -- --ignored --test-threads=1 --nocapture
```

## Agent Skills Suite (`skills/`)

- [`skills/relmouse-control-protocol/SKILL.md`](skills/relmouse-control-protocol/SKILL.md) — Always-loaded relative control, verify-before-click, and 3-turn drag protocol
- [`skills/hsr-navigation-and-combat/SKILL.md`](skills/hsr-navigation-and-combat/SKILL.md) — 3D exploration, Technique usage, destructibles, and hands-off Auto-Battle polling
- [`skills/hsr-divergent-universe/SKILL.md`](skills/hsr-divergent-universe/SKILL.md) — Divergent Universe (Arcadian Chronicles) playbook
- [`skills/hsr-simulated-universe/SKILL.md`](skills/hsr-simulated-universe/SKILL.md) — Classic SU, Swarm Disaster, Gold and Gears, and Unknowable Domain playbook
- [`skills/hsr-currency-wars/SKILL.md`](skills/hsr-currency-wars/SKILL.md) — Currency Wars economy, anti-sell 3-turn drags, and Equipment synthesis playbook
- [`skills/hsr-recovery-and-guardrails/SKILL.md`](skills/hsr-recovery-and-guardrails/SKILL.md) — Hard stops, unexpected modal handling, drag-TTL recovery, and 3-strike loop breaker

## License

See [LICENSE](LICENSE).
