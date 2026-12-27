# Technical Implementation Plan: Relative-Only Natural Input MCP (`relmouse-mcp`) for Honkai: Star Rail

This specification defines a standalone Rust MCP server and accompanying agent skill suite for driving **Honkai: Star Rail** (Simulated Universe, Divergent Universe, and Currency Wars) using strictly relative mouse movements, human-like velocity-dependent spatial sampling, concurrent keyboard/mouse timeline execution, verified cross-sequence drag-and-drop, and automatic Windows Enhance Pointer Precision (EPP) management.

---

## 1. Architectural Decisions & Repository Layout

### Locked Architectural Choices

* **Language & Runtime:** Rust (2021/2024 edition), single binary executable. Zero garbage-collection pauses during sub-millisecond input scheduling, strict compile-time FFI safety for Win32 structs, and single-file deployment for elevated execution.
* **Dual MCP Transport (Solving Elevation / UIPI):**
* **`stdio` (default):** Standard MCP transport when the MCP client and server run at the same privilege level.
* **Localhost Streamable HTTP (`--transport http --bind 127.0.0.1:8765` with a random per-launch bearer token):** Allows launching `relmouse-mcp.exe` once as Administrator (clearing Windows User Interface Privilege Isolation if HSR runs elevated) while keeping the agent host un-elevated.


* **Coordinate Space Contract:** All `(dx, dy)` deltas passed into `act` are expressed in **`observe` image-pixel space** (the exact downscaled resolution the VLM sees, default `1280x720`). Inside `relmouse-mcp`, deltas are multiplied by `(native_client_width / image_width, native_client_height / image_height)` before trajectory generation so the VLM never performs mental resolution-scaling arithmetic.
* **Output-Backend Isolation:** The trajectory planner, timeline validator, and scheduler never call Win32 APIs directly. They target an `InputBackend` trait with three implementations: `DryRunRecorderBackend` (testing & curve plotting), `Win32SendInputBackend` (primary), and `Esp32SerialHidBackend` (feature-gated hardware USB HID fallback).
* **Engineering Standards:** Test-Driven Development (TDD) for every deterministic subsystem (planner, validator, scheduler, state machine), zero stubs or placeholders, Unix `LF` line endings across all files, and strict modular decomposition keeping every source file well under 600–800 lines (hard ceiling 1,600 lines).

### Crate Stack

Pin exact current versions at project initialization via `cargo add` and verify current macro/feature signatures against `docs.rs` before coding, as `rmcp` and `windows` evolve rapidly across minor/major releases:

* **MCP Server:** `rmcp` (official Rust SDK published by the Model Context Protocol organization in the `modelcontextprotocol/rust-sdk` GitHub repository), `tokio`, `serde`, `serde_json`, `schemars`.
* **Windows APIs:** `windows` and/or `windows-sys` (first-party Rust Win32/COM/WinRT projections published by Microsoft in the `microsoft/windows-rs` GitHub repository).
* **Window Capture & Image Encoding:** `windows-capture` (open-source Windows Graphics Capture and DXGI wrapper created by developer `NiiightmareXD` in the `NiiightmareXD/windows-capture` GitHub repository) and `image` (PNG/WebP/JPEG encoding and fast Lanczos/Triangle resize).
* **Deterministic RNG:** `rand` + `rand_chacha` (`ChaCha8Rng` allows seeded unit tests and reproducible dry-run traces).
* **Hardware Fallback (Optional Feature `esp32-hid`):** `serialport` (cross-platform serial library authored by Bryant Mairs and Jesse Braham in the `serialport/serialport-rs` GitHub repository).

### Module Structure

```text
relmouse-mcp/
├── Cargo.toml
├── src/
│   ├── main.rs                  # CLI args, logging, transport bootstrap, panic/ctrl-c hooks
│   ├── config.rs                # Target process, capture size, polling rate, profile presets
│   ├── mcp/
│   │   ├── mod.rs               # MCP server wiring (stdio & localhost Streamable HTTP)
│   │   ├── schema.rs            # observe / act request & response structs + JSON Schema
│   │   └── handlers.rs          # Tool entrypoints bridging MCP to capture & scheduler
│   ├── planner/
│   │   ├── mod.rs               # Public trajectory planning facade
│   │   ├── profiles.rs          # fast / medium / slow parameter tables & Fitts duration
│   │   ├── path.rs              # Cubic Bezier spine + damped WindMouse wander + smoothing
│   │   ├── kinematics.rs        # Arc-length lookup + asymmetric minimum-jerk clock
│   │   └── sampler.rs           # Fixed-rate polling + remainder accumulator + overshoot
│   ├── timeline/
│   │   ├── mod.rs               # Timeline types & compiled tick schedule
│   │   ├── state.rs             # Held mouse buttons + cross-sequence drag TTL watchdog
│   │   ├── validator.rs         # All 8 sequencing/safety invariants
│   │   └── compiler.rs          # Dependency resolution (after), expansion to master event queue
│   ├── scheduler/
│   │   ├── mod.rs               # Dedicated real-time OS thread & abort channel
│   │   └── timer_win32.rs       # CreateWaitableTimerExW + QPC hybrid wait loop
│   ├── backend/
│   │   ├── mod.rs               # InputBackend trait & scan-code table
│   │   ├── dry_run.rs           # Deterministic JSONL/CSV recorder backend for tests/tuning
│   │   ├── win32_sendinput.rs   # Win32 SendInput mouse/keyboard/scroll implementation
│   │   └── esp32_serial.rs      # Feature-gated USB-CDC binary frame sender for ESP32-S2
│   ├── os/
│   │   ├── epp.rs               # SPI_GETMOUSE / SPI_SETMOUSE auto-toggle + crash-recovery file
│   │   ├── focus.rs             # GetForegroundWindow / target exe verification & client rect
│   │   ├── killswitch.rs        # Dedicated Win32 message thread: RegisterHotKey + override hook
│   │   └── capture.rs           # WGC client-only frame grab, downscale, conditional cursor ring
│   └── calibrate.rs             # --calibrate diagnostic mode (SendInput check + 2D/3D scale)
├── tools/
│   └── plot_trace.py            # Offline matplotlib plotter comparing DryRun CSV vs human mouse
├── skills/
│   ├── relmouse-control-protocol/SKILL.md
│   ├── hsr-navigation-and-combat/SKILL.md
│   ├── hsr-divergent-universe/SKILL.md
│   ├── hsr-simulated-universe/SKILL.md
│   ├── hsr-currency-wars/SKILL.md
│   └── hsr-recovery-and-guardrails/SKILL.md
└── tests/
    ├── planner_invariants.rs
    ├── validator_rules.rs
    └── drag_ttl_lifecycle.rs

```

### Threading & Isolation Model

1. **Tokio Async Runtime:** Handles MCP JSON-RPC transport, schema parsing, `observe` WGC frame encoding, and drag-TTL watchdog notification. Never directly sleeps or calls `SendInput`.
2. **Real-Time Scheduler Thread (`std::thread`, elevated Windows thread priority):** Owns the `InputBackend` and executes compiled timelines via `CreateWaitableTimerExW` + `QueryPerformanceCounter`. Receives compiled timelines over a bounded channel and polls an `Arc<AtomicBool>` abort flag on every tick.
3. **Win32 Guard Thread (`std::thread`):** Runs a dedicated `GetMessageW` loop owning the global emergency hotkey (`RegisterHotKey`), optional physical-mouse override hook (`WH_MOUSE_LL`), and console shutdown handler. Triggering it flips `abort_flag` immediately, signals the scheduler to release all held inputs, and restores EPP.

---

## 2. Modified WindMouse & Velocity-Dependent Spatial Sampling Engine

### Mathematical Basis for Non-Uniform Spatial Sampling

Real optical mice report relative counts at a fixed temporal polling rate $f_{\text{poll}}$ (e.g., $125\text{ Hz} \rightarrow 8\text{ ms}$, $250\text{ Hz} \rightarrow 4\text{ ms}$, $500\text{ Hz} \rightarrow 2\text{ ms}$). Because the time interval $\Delta t = 1 / f_{\text{poll}}$ is constant while hand speed $v(t)$ accelerates from zero, peaks early, and decelerates into the target, the spatial distance between consecutive samples is $\Delta s(t) = v(t)\,\Delta t$, giving a **velocity-dependent spatial sampling density**:

$$\rho_{\text{spatial}}(t) = \frac{f_{\text{poll}}}{v(t)}$$

This relationship between uniform temporal sampling and speed-dependent spatial spacing is explicitly noted in the 2007 ACM UIST conference paper *"Gestures without Libraries, Toolkits or Training: A $1 Recognizer for User Interface Prototypes"* (a PDF research paper written by Jacob O. Wobbrock, Andrew D. Wilson, and Yang Li and published by the ACM) and in the *Pen-Based Recognition of Handwritten Digits* documentation webpage (written by Ethem Alpaydin and Fevzi Alimoglu of Boğaziçi University on the UCI Machine Learning Repository).

To produce this behavior faithfully without classic WindMouse's failure modes (flat-top cruise velocity, unpredictable arrival times, and endpoint orbiting), the engine **decouples spatial path generation from temporal playback** into a five-stage pipeline:

### Stage 1: Distance-Aware Duration (Fitts's Law + Profile Scaling)

Given target scaled displacement $(dx, dy)$ and Euclidean distance $D = \sqrt{dx^2 + dy^2}$:

* If $D = 0$, return an empty tick list.
* Compute baseline duration using Fitts's Law, established in Paul M. Fitts's 1954 *Journal of Experimental Psychology* paper *"The information capacity of the human motor system in controlling the amplitude of movement"* (summarized on the *Fitts's Law* educational webpage published by PsyToolkit and formulated on the *Fitts's law* encyclopedia webpage written by Wikipedia contributors):

$$T_{\text{base}} = a + b \cdot \log_2\!\left(1 + \frac{D}{W_{\text{eff}}}\right)$$

with locked defaults $a = 85\text{ ms}$, $b = 105\text{ ms}$, and $W_{\text{eff}} = 28.0\text{ px}$.

* Apply the `speed_profile` multiplier $k_p$ and Gaussian variance $\eta \sim \mathcal{N}(1.0, 0.08)$ clamped to $[0.82, 1.22]$:

$$T = \text{clamp}\!\left(T_{\text{base}} \cdot k_p \cdot \eta,\; T_{\min,p},\; 2500\text{ ms}\right)$$

### Stage 2: Probabilistic Two-Phase Overshoot & Micro-Correction

Human pointing frequently decomposes into a fast ballistic primary submovement followed by a small corrective submovement, as noted in the *Fitts's law* Wikipedia article and demonstrated in *"BeCAPTCHA-Mouse: Synthetic Mouse Trajectories and Improved Bot Detection"* (a March 2021 arXiv preprint written by Alejandro Acien, Aythami Morales, Julian Fierrez, and Ruben Vera-Rodriguez of Universidad Autónoma de Madrid).

* Eligible **only** when $D \ge 240\text{ px}$ and the move is not a tiny nudge.
* Roll against profile overshoot probability $P_{\text{over}}$ (`fast`: `0.30`, `medium`: `0.12`, `slow`: `0.00`).
* When triggered:
1. Primary endpoint becomes:

$$\mathbf{E}_1 = (dx, dy) \cdot (1 + r_{\text{over}}) + \hat{\mathbf{n}} \cdot (r_{\text{lat}} \cdot D)$$



where $r_{\text{over}} \sim \mathcal{U}(0.025, 0.060)$, $r_{\text{lat}} \sim \mathcal{U}(-0.018, 0.018)$, and $\hat{\mathbf{n}} = (-dy/D, dx/D)$.
2. Insert a brief motor-reversal pause $T_{\text{pause}} \sim \mathcal{U}(20, 48)\text{ ms}$ (zero movement ticks).
3. Append a secondary corrective stroke from $\mathbf{E}_1$ to exact $(dx, dy)$ using `slow` curve parameters with duration $T_{\text{corr}} \sim \mathcal{U}(75, 130)\text{ ms}$ and overshoot disabled.



### Stage 3: Hybrid Spatial Path (Cubic Bézier Spine + Damped WindMouse Wander)

For each stroke from $(0, 0)$ to $(\Delta X, \Delta Y)$ with length $d = \sqrt{\Delta X^2 + \Delta Y^2}$:

1. **Short-distance guard ($d \le 12\text{ px}$):** Reduce arc offset cap to $\le 0.8\text{ px}$ and wind amplitude to `0.0` so tiny alignment nudges never loop sideways.
2. **Cubic Bézier Wrist-Arc Spine:**
* $P_0 = (0, 0)$, $P_3 = (\Delta X, \Delta Y)$.
* Choose $t_1 \sim \mathcal{U}(0.22, 0.38)$ and $t_2 \sim \mathcal{U}(0.62, 0.78)$.
* Draw arc sign $s_1 \in \{-1, +1\}$ uniformly; set $s_2 = s_1$ with 75% probability (natural C-arc) and $s_2 = -s_1$ with 25% probability (mild S-curve).
* Draw normalized arc amplitudes $a_1, a_2 \sim \mathcal{U}(A_{\min}, A_{\max})$ from the profile table, capped at $95\text{ px}$ absolute lateral deviation so massive 1,500 px pans don't bow wildly off-screen:

$$P_1 = t_1 P_3 + s_1 \min(a_1 d, 95)\hat{\mathbf{n}}, \qquad P_2 = t_2 P_3 + s_2 \min(a_2 d, 95)\hat{\mathbf{n}}$$




3. **Damped WindMouse Wander Overlay:**
* Evaluate the Bézier at $M = \text{clamp}(\lceil d / 4 \rceil, 32, 240)$ uniform parameter values $p_k = k / M$.
* Adapt the correlated wind recurrence from Benjamin J. Land's (`BenLand100`) classic WindMouse algorithm (in the `BenLand100/SMART` open-source Java repository on GitHub), tracking 2D wind $\mathbf{w}_k$ and damped wander offset $\mathbf{o}_k$ starting from $(0, 0)$:

$$\mathbf{w}_k = \frac{\mathbf{w}_{k-1}}{\sqrt{3}} + \frac{\mathbf{r}_k \cdot W_{\text{amp}}}{\sqrt{5}}, \qquad \mathbf{r}_k \in [-1, 1]^2$$


$$\mathbf{o}_k = 0.85\,\mathbf{o}_{k-1} + \mathbf{w}_k$$


* Clamp $\|\mathbf{o}_k\| \le \min(0.06\,d, 18\text{ px})$ and apply a smooth endpoint-zeroing window $\sin(\pi p_k)$:

$$\mathbf{Q}_k = \mathbf{B}(p_k) + \sin(\pi p_k)\,\mathbf{o}_k$$




4. **Corner Smoothing Pass:** Apply one pass of a `[0.25, 0.50, 0.25]` moving average to interior points $k = 1 \dots M-1$, keeping $\mathbf{Q}_0 = (0,0)$ and $\mathbf{Q}_M = (\Delta X, \Delta Y)$ pinned.

### Stage 4: Arc-Length Parameterization & Asymmetric Minimum-Jerk Clock

1. Build cumulative Euclidean arc-length array $L_0 = 0, L_k = L_{k-1} + \|\mathbf{Q}_k - \mathbf{Q}_{k-1}\|$, with total path length $L_{\text{total}} = L_M$.
2. Define $\text{lookup}(s)$ for $s \in [0, 1]$ via binary search on $L$ for target distance $s \cdot L_{\text{total}}$ plus linear interpolation between $\mathbf{Q}_{k-1}$ and $\mathbf{Q}_k$.
3. Drive $s(\tau)$ using a time-warped **minimum-jerk trajectory**, grounded in the July 1985 *Journal of Neuroscience* academic paper *"The Coordination of Arm Movements: An Experimentally Confirmed Mathematical Model"* written by Tamar Flash and Neville Hogan:

$$u(\tau) = \tau^\alpha, \qquad s(\tau) = 10u^3 - 15u^4 + 6u^5, \qquad \tau = \frac{t}{T} \in [0, 1]$$

* Constraining $\alpha \in [0.70, 0.92]$ (strictly greater than $2/3$) guarantees mathematically that initial velocity $\dot{s}(0) = 0$, initial acceleration $\ddot{s}(0) = 0$, final velocity $\dot{s}(1) = 0$, and final acceleration $\ddot{s}(1) = 0$.
* Values of $\alpha$ near `0.72–0.78` shift peak velocity forward to $\tau \approx 0.34\text{–}0.38$, creating the classic fast ballistic acceleration and longer human deceleration tail.

### Stage 5: Fixed-Rate Temporal Sampling & Exact Remainder Accumulation

* Nominal polling period: $\Delta t_0 = 4.0\text{ ms}$ ($250\text{ Hz}$ default, configurable to `8.0 ms` / `125 Hz` or `2.0 ms` / `500 Hz`).
* Generate monotonically increasing tick timestamps $t_i = \min(i \cdot \Delta t_0 + \epsilon_i, T)$ where USB-style jitter $\epsilon_i \sim \mathcal{U}(-0.25, +0.25)\text{ ms}$ (enforcing $t_i \ge t_{i-1} + 1.0\text{ ms}$).
* Maintain cumulative integer counters $(X_{\text{sent}}, Y_{\text{sent}}) = (0, 0)$:
1. Compute continuous position $(x_i, y_i) = \text{lookup}(s(t_i / T))$.
2. Compute integer step:

$$\Delta x_i = \text{round}(x_i) - X_{\text{sent}}, \qquad \Delta y_i = \text{round}(y_i) - Y_{\text{sent}}$$


3. If $(\Delta x_i, \Delta y_i) \neq (0, 0)$, push tick `(t_i, dx_i, dy_i)` and increment $(X_{\text{sent}}, Y_{\text{sent}})$. Suppress zero-delta ticks because physical mice do not emit idle `(0, 0)` packets.


* **Exactness Guarantee:** After $t = T$, if $X_{\text{sent}} \neq \Delta X$ or $Y_{\text{sent}} \neq \Delta Y$, emit the residual `(\Delta X - X_sent, \Delta Y - Y_sent)` on a final tick at $T + \Delta t_0$. Across an entire move (including 2-phase overshoot), $\sum \Delta x_i \equiv dx$ and $\sum \Delta y_i \equiv dy$ exactly.

### Locked `speed_profile` Parameter Table

| Parameter | `fast` | `medium` | `slow` |
| --- | --- | --- | --- |
| **Fitts multiplier $k_p$** | `0.68` | `1.00` | `1.48` |
| **Hard minimum duration $T_{\min,p}$** | `55 ms` | `75 ms` | `110 ms` |
| **Skew exponent $\alpha$** | `U(0.70, 0.76)` | `U(0.76, 0.84)` | `U(0.84, 0.92)` |
| **Bézier lateral arc $[A_{\min}, A_{\max}]$** | `[0.03, 0.10]` | `[0.025, 0.08]` | `[0.01, 0.04]` |
| **WindMouse amplitude $W_{\text{amp}}$** | `0.9 px` | `1.2 px` | `0.45 px` |
| **2-phase overshoot probability ($D \ge 240$)** | `0.30` | `0.12` | `0.00` |
| **Primary use in HSR** | 3D camera pans, cross-screen menu sweeps | Normal UI navigation, board dragging | Final hover precision, tiny nudges |

---

## 3. MCP Tool Surface, Schemas & Sequencing Validation Rules

Following the official *Tools* specification webpage (version `2025-11-25`) published by the Model Context Protocol project on `modelcontextprotocol.io`, the server exposes exactly **two tools**: `observe` and `act`. Validation errors return `isError: true` with a concise, machine-readable error code and human-readable remediation hint so the LLM self-corrects on the next turn.

### Tool 1: `observe`

Captures the current target game client area and returns image + live state metadata.

**Input Schema:**

```json
{
  "type": "object",
  "properties": {
    "draw_cursor_hint": {
      "type": "boolean",
      "default": true,
      "description": "When the OS hardware cursor is visible (2D menus), draws a subtle high-contrast ring around the cursor on the returned image."
    }
  },
  "additionalProperties": false
}

```

**Output Payload (Image Content Block + Structured JSON Text Block):**

```json
{
  "image_width": 1280,
  "image_height": 720,
  "native_client_width": 1920,
  "native_client_height": 1080,
  "target_focused": true,
  "cursor_mode": "visible_2d",
  "cursor_pos_image": { "x": 642, "y": 410 },
  "held_buttons": ["left"],
  "drag_ttl_remaining_ms": 14200,
  "recent_events": [
    { "type": "auto_released", "button": "left", "reason": "ttl_expired" }
  ]
}

```

*Note on `cursor_mode` and `cursor_pos_image`:* Queried via Win32 `GetCursorInfo`. If `CURSOR_SHOWING` is set and the cursor lies inside the client rect, `cursor_mode` is `"visible_2d"` and `cursor_pos_image` gives the exact cursor location in image pixels. When HSR locks/hides the OS cursor in 3D exploration, `cursor_mode` reports `"locked_3d"`, `cursor_pos_image` is `null`, and the cursor ring overlay is suppressed automatically.

### Tool 2: `act`

Validates, compiles, and executes a concurrent timeline of relative mouse and keyboard actions on a single real-time clock.

**Input Schema:**

```json
{
  "type": "object",
  "required": ["actions"],
  "properties": {
    "actions": {
      "type": "array",
      "minItems": 1,
      "maxItems": 24,
      "items": {
        "oneOf": [
          {
            "type": "object",
            "required": ["type", "dx", "dy", "speed"],
            "properties": {
              "id": { "type": "string", "pattern": "^[a-zA-Z0-9_-]{1,32}$" },
              "type": { "const": "mouse_move" },
              "dx": { "type": "integer", "minimum": -4000, "maximum": 4000 },
              "dy": { "type": "integer", "minimum": -4000, "maximum": 4000 },
              "speed": { "enum": ["slow", "medium", "fast"] },
              "start_ms": { "type": "integer", "minimum": 0, "maximum": 8000 },
              "after": { "type": "string" },
              "delay_ms": { "type": "integer", "minimum": 0, "maximum": 3000 }
            },
            "additionalProperties": false
          },
          {
            "type": "object",
            "required": ["type", "button", "mode"],
            "properties": {
              "id": { "type": "string", "pattern": "^[a-zA-Z0-9_-]{1,32}$" },
              "type": { "const": "mouse_button" },
              "button": { "enum": ["left", "right"] },
              "mode": { "enum": ["click", "down", "up"] },
              "start_ms": { "type": "integer", "minimum": 0, "maximum": 8000 },
              "after": { "type": "string" },
              "delay_ms": { "type": "integer", "minimum": 0, "maximum": 3000 }
            },
            "additionalProperties": false
          },
          {
            "type": "object",
            "required": ["type", "delta"],
            "properties": {
              "id": { "type": "string", "pattern": "^[a-zA-Z0-9_-]{1,32}$" },
              "type": { "const": "mouse_scroll" },
              "delta": { "type": "integer", "minimum": -15, "maximum": 15 },
              "start_ms": { "type": "integer", "minimum": 0, "maximum": 8000 },
              "after": { "type": "string" },
              "delay_ms": { "type": "integer", "minimum": 0, "maximum": 3000 }
            },
            "additionalProperties": false
          },
          {
            "type": "object",
            "required": ["type", "key"],
            "properties": {
              "id": { "type": "string", "pattern": "^[a-zA-Z0-9_-]{1,32}$" },
              "type": { "const": "key" },
              "key": {
                "enum": [
                  "W", "A", "S", "D", "E", "F", "Q", "R", "V", "C", "M", "B", "T",
                  "1", "2", "3", "4", "Shift", "Ctrl", "Alt", "Space", "Escape",
                  "Tab", "Enter", "Up", "Down", "Left", "Right"
                ]
              },
              "duration_ms": { "type": "integer", "minimum": 30, "maximum": 5000 },
              "start_ms": { "type": "integer", "minimum": 0, "maximum": 8000 },
              "after": { "type": "string" },
              "delay_ms": { "type": "integer", "minimum": 0, "maximum": 3000 }
            },
            "additionalProperties": false
          }
        ]
      }
    }
  },
  "additionalProperties": false
}

```

**Output Payload:**

```json
{
  "completed": true,
  "aborted": false,
  "abort_reason": null,
  "elapsed_ms": 612,
  "net_mouse_image_px": { "dx": 280, "dy": -45 },
  "held_buttons": ["left"],
  "drag_ttl_remaining_ms": 20000
}

```

### The 8 Hard Validator Invariants (`timeline/validator.rs`)

Every `act` call is validated **before a single input event is emitted**. Any violation rejects the entire call with `isError: true`:

1. **Verify-Before-Button Rule (Zero Mouse Buttons After Any Move):**
* Once any `mouse_move` starts at timestamp $t_{\text{move\_start}}$ in the compiled timeline, **no** `mouse_button` (`click`, `down`, or `up`) may start at or after $t_{\text{move\_start}}$, nor chain transitively `after` a `mouse_move`.
* *Permitted patterns:*
* Verified click (or double-click) at `t = 0`, optionally followed by a pre-positioning `mouse_move`.
* Cross-sequence drag Turn 1: `[mouse_move]` → `observe` confirms hover on unit/item.
* Cross-sequence drag Turn 2: `[mouse_button(left, down, start_ms: 0), mouse_move(..., after: down_id)]` → `observe` confirms dragged unit/item hovers over target slot.
* Cross-sequence drag Turn 3: `[mouse_move]` (fine nudge while `left` remains held) or `[mouse_button(left, up, start_ms: 0)]` to drop cleanly.




2. **Button State-Machine Integrity:**
* Reject `down` if that button is already in `held_buttons`.
* Reject `up` if that button is **not** in `held_buttons`.
* Reject `click` if that button is currently in `held_buttons`.
* Track hypothetical button state across actions within the same sequence so contradictory pairs (e.g., two `down`s in one call) fail validation cleanly.


3. **No Overlapping `mouse_move` Actions:**
* Two `mouse_move` intervals `[start_a, end_a]` and `[start_b, end_b]` cannot overlap. Sequential moves must chain via `after` (or have strictly non-overlapping resolved intervals). Keyboard and scroll actions may overlap freely with `mouse_move`.


4. **Cross-Sequence `down` Watchdog TTL (20 seconds):**
* Whenever `act` finishes with one or more buttons in `held_buttons`, start/refresh a 20-second monotonic deadline.
* Each subsequent `act` that executes while the button remains held (such as a drag nudge) resets the 20-second deadline.
* If 20 seconds elapse without an `act` call, the scheduler automatically emits `MOUSEUP`, clears `held_buttons`, and pushes an `auto_released` notice onto the event queue returned by the next `observe`.


5. **Scoped Keyboard Handling & Same-Key Non-Overlap:**
* All `key` actions emit both `KEYDOWN` and `KEYUP` inside the same `act` call (omitting `duration_ms` produces a randomized `55–95 ms` tap). Persistent cross-sequence key holds are intentionally unsupported.
* Two `key` actions for the **same** key cannot overlap in time. Distinct keys (`W` + `Shift` + `Space`) overlap freely.
* Strict enum whitelist blocks dangerous OS hotkeys (`Win`, `F4`, `PrintScreen`, etc.).


6. **DAG & Timing Bounds:**
* Reject duplicate action `id`s, unknown `after` references, cyclic `after` graphs, and mixing both `start_ms` and `after` on the same action (if neither is given, default to `start_ms = 0`).
* Reject compiled timelines whose total span exceeds `8000 ms`.


7. **Micro-Humanization Spacing:**
* `mouse_button(click)` expands to `down` → randomized hold `U(50, 105) ms` → `up`.
* When a `mouse_move` is chained `after` a `mouse_button(down)` with `delay_ms < 25`, automatically enforce a minimum `25–55 ms` grab-settle gap so the game registers the drag start before motion begins.
* Multi-notch `mouse_scroll` (e.g., `delta = -3`) expands into individual wheel notches spaced `U(45, 95) ms` apart rather than one instant giant wheel jump.


8. **Target Foreground Focus Guard:**
* Immediately before dispatching tick 0 (and verified before `mouse_button` events), verify that `GetForegroundWindow()` belongs to the configured `--target-exe` (default `StarRail.exe`). If not focused, reject immediately with `isError: true` (`"target_window_not_focused"`).



---

## 4. Windows OS Layer, EPP Auto-Toggle & Safety Systems

### Automatic EPP Toggle with Crash Recovery (`os/epp.rs`)

Relative `SendInput` deltas in 2D menus pass through Windows' mouse acceleration thresholds ("Enhance pointer precision"), as documented in the `MOUSEINPUT` Win32 API reference webpage published by Microsoft on Microsoft Learn. Auto-toggling EPP keeps 2D delta mapping predictable while preserving your personal desktop mouse feel:

1. **On Startup:**
* Check `%LOCALAPPDATA%\relmouse-mcp\epp_backup.json`. If a backup file exists from a prior hard crash/kill, read `original_params` from that file instead of calling `SPI_GETMOUSE` (preventing a crash loop from overwriting your true preference with `[0, 0, 0]`).
* Otherwise, call `SystemParametersInfoW(SPI_GETMOUSE, 0, &mut original_params, 0)` (per Microsoft's `SystemParametersInfoW` Win32 API reference webpage on Microsoft Learn), where `original_params: [i32; 3]` holds `[mouseThreshold1, mouseThreshold2, mouseAcceleration]`, and write it atomically to `epp_backup.json`.
* Apply `[0, 0, 0]` via `SystemParametersInfoW(SPI_SETMOUSE, 0, &mut [0, 0, 0], 0)`. Passing `fWinIni = 0` keeps the change strictly in-memory for the current Windows session (never mutating the Registry), so even a sudden power loss restores your Registry setting on reboot.


2. **On Exit / Killswitch / Ctrl-C / `Drop`:**
* Call `SystemParametersInfoW(SPI_SETMOUSE, 0, &mut original_params, 0)` and delete `epp_backup.json`.



### High-Resolution Timeline Scheduler (`scheduler/timer_win32.rs`)

Standard `Sleep()` quantizes to Windows' default `15.6 ms` system timer resolution (as documented in Microsoft's *Results for the Idle Energy Efficiency Assessment* webpage on Microsoft Learn), which would ruin 250 Hz temporal sampling.

* Create a single reusable waitable timer via `CreateWaitableTimerExW` with `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION` (per Microsoft's `CreateWaitableTimerExW` Win32 API reference webpage on Microsoft Learn).
* Establish sequence epoch `t0 = QueryPerformanceCounter()`.
* For each scheduled event at offset `target_us`:
1. Compute remaining microseconds `rem_us = (t0 + target_us) - now_us`.
2. If `rem_us > 1500`: sleep via `SetWaitableTimer` for `-(rem_us - 1200) * 10` (100-ns negative relative units) + `WaitForSingleObject`.
3. Spin-yield (`std::hint::spin_loop()`) reading `QueryPerformanceCounter()` for the final `< 1.5 ms`.
4. Check `abort_flag.load(Ordering::Acquire)`. If set, break immediately and run `release_all()`.
5. Pop and dispatch all events whose timestamp is $\le \text{now}$.



### Win32 `SendInput` Backend (`backend/win32_sendinput.rs`)

* **Mouse Move:** `INPUT_MOUSE` with `MOUSEEVENTF_MOVE` only (never `MOUSEEVENTF_ABSOLUTE`).
* **Mouse Buttons:** `MOUSEEVENTF_LEFTDOWN` / `MOUSEEVENTF_LEFTUP` / `MOUSEEVENTF_RIGHTDOWN` / `MOUSEEVENTF_RIGHTUP`.
* **Mouse Wheel:** `MOUSEEVENTF_WHEEL` with `mouseData = (sign * 120) as u32` (`WHEEL_DELTA = 120` per notch).
* **Keyboard:** Always use hardware scan codes via `KEYBDINPUT { wVk: 0, wScan, dwFlags: KEYEVENTF_SCANCODE | ext | up, ... }`, as specified in Microsoft's `KEYBDINPUT` Win32 API reference webpage on Microsoft Learn. Extended keys (`Up`, `Down`, `Left`, `Right`, `RightCtrl`, `RightAlt`) **must** include `KEYEVENTF_EXTENDEDKEY` (`0x0001`).

### Capture Pipeline (`os/capture.rs`)

* Use `windows-capture` targeting the `StarRail.exe` `HWND` (client area only—excluding title bar/borders and never capturing other desktop windows).
* Enable hardware cursor capture in WGC (`is_cursor_capture_enabled = true`).
* Resize client frame to `1280x720` (preserving aspect ratio if ultrawide, reporting exact `image_width` / `image_height` and `native_client_width` / `native_client_height`).
* If `draw_cursor_hint == true` and `GetCursorInfo` confirms `CURSOR_SHOWING` inside the client rect, composite a crisp 2-pixel high-contrast magenta/cyan crosshair ring centered on the scaled cursor pixel so the VLM never loses sight of HSR's pale cursor against bright UI backgrounds.
* Encode as JPEG (quality `88`) or PNG (configurable; JPEG cuts VLM upload latency substantially while keeping UI text crisp).

### Emergency Killswitch & Human-Takeover Guard (`os/killswitch.rs`)

* **Global Hotkey:** Register **`Ctrl+Alt+Backspace`** via `RegisterHotKey` on the dedicated Win32 guard thread (configurable via `--killswitch`, e.g., `Ctrl+Alt+S` or `F9` so compact 65%/68% keyboards lacking a `Pause` key work seamlessly).
* **Physical Mouse Override (Active with `Win32SendInputBackend` only):** Optional lightweight `WH_MOUSE_LL` hook checks incoming `MSLLHOOKSTRUCT.flags` (documented in Microsoft's `MSLLHOOKSTRUCT` Win32 API reference webpage on Microsoft Learn). While a sequence is actively running, if an un-injected hardware mouse movement (`(flags & LLMHF_INJECTED) == 0`) accumulates more than `40 px` within `200 ms`, flip `abort_flag`, release all held keys/buttons, and return `aborted: true, abort_reason: "user_override"`. Automatically disabled when using `Esp32SerialHidBackend`.

### Conditional Hardware Fallback (`backend/esp32_serial.rs`)

If Day-0 testing shows HSR blocking elevated `SendInput`, flip `--features esp32-hid --backend esp32 --com COMx` with zero changes to the planner, validator, scheduler, or MCP schema:

* **Wire Protocol (921600 baud USB-CDC, 8-byte fixed binary frames):**
* `[0xAA, cmd, p0, p1, p2, p3, seq, crc8]`
* `cmd = 0x01`: Mouse move (`i16 dx`, `i16 dy` little-endian; split into `i8` HID reports `[-127, 127]` on the ESP32-S2).
* `cmd = 0x02`: Mouse button bitmask (`p0 = mask`).
* `cmd = 0x03`: Mouse wheel (`i8 delta`).
* `cmd = 0x04`: Keyboard HID usage ID (`p0 = usage_id`, `p1 = down 0/1`, updating a 6-key rollover HID report).
* `cmd = 0xFF`: Emergency `release_all` (also triggered automatically by an onboard 20 s hardware watchdog on the ESP32-S2 if the USB-CDC link drops).


* **Firmware:** ESP32-S2 running TinyUSB composite USB HID (boot mouse + boot keyboard) + USB-CDC serial receiver.

---

## 5. Agent Skills Suite (`skills/`)

Keep the agent's context lean and reliable by splitting operational knowledge into **six modular `SKILL.md` playbooks**: one always-loaded motor skill, one shared exploration/combat skill, three mode-specific endgame skills (loaded only for the active mode), and one error-recovery skill.

### 1. `skills/relmouse-control-protocol/SKILL.md` (Always Loaded)

* **Purpose:** Teaches the VLM how to operate the relative-only MCP reliably without blind clicks or coordinate hallucinations.
* **Core Rules Encoded:**
* Always inspect `cursor_mode` and `cursor_pos_image` from `observe` first.
* In `visible_2d` mode, compute `(dx, dy) = (target_x - cursor_x, target_y - cursor_y)` directly in `observe` image coordinates (`1280x720`).
* Speed selection rule: `fast` for `> 300 px` sweeps or broad 3D camera pans; `medium` for `80–300 px` navigation and dragging; `slow` for `< 80 px` final alignment nudges.
* Strict verify-before-click loop: **Turn A** sends `mouse_move` → call `observe` → confirm hover highlight/tooltip or cursor ring sits squarely inside button bounds → **Turn B** sends `mouse_button(click)` at `t = 0` (optionally followed by pre-positioning `mouse_move` toward the next element).
* Strict 3-turn drag protocol: **Turn A** `mouse_move` to source + `observe` → **Turn B** `mouse_button(down, t=0)` + `mouse_move` to destination + `observe` → **Turn C** nudge if misaligned (button stays held) or `mouse_button(up, t=0)` to drop.
* Check `held_buttons` and `recent_events` on every `observe`—if `auto_released` occurred, re-grab the item cleanly before retrying.
* Calibrated 3D constants block (filled in after `--calibrate`): e.g., `dx_per_90_deg_yaw`, `dy_per_30_deg_pitch`.



### 2. `skills/hsr-navigation-and-combat/SKILL.md` (Shared 3D & Battle Skill)

* **Purpose:** Drives 3D domain exploration, portal entry, destructibles, Technique usage, and hands-off Auto-Battle polling.
* **Core Workflows:**
* **3D Steering:** Combine `key("W", duration_ms: 900–1800)` + optional `key("Shift")` + smooth `mouse_move(dx, dy: 0, speed: "medium")` in one concurrent `act` call to curve cleanly toward objective markers, Herta/Screwllum interactables, or domain portals.
* **Interaction & Pre-Combat:** Approach until `[F]` prompt appears, tap `F`. Before engaging an enemy pack, check Technique points, tap `E` (or character switch `1`/`2`/`3`/`4` + `E`), then left-click to initiate combat.
* **Auto-Battle Polling Loop:** Once battle UI loads, verify Auto-Battle icon state (top-right). If inactive, tap `V` (or move & click the icon). Once active, **do not send inputs**—poll `observe` at a slow cadence (every 5–8 seconds) until victory/blessing selection/overworld returns.
* **Unstuck Routine:** If two consecutive `W` movements show identical overworld scenery, execute a 1-second strafe (`A` or `D`) paired with a `±450 dx` camera yaw turn, then re-orient toward the objective marker.



### 3. `skills/hsr-divergent-universe/SKILL.md` (Divergent Universe Playbook)

* **Purpose:** End-to-end DU run decision-making and UI traversal.
* **Core Workflows:**
* **Domain Door Selection:** Scan door icons/labels (`Escapade`, `Occurrence`, `Reward`, `Store`, `Wealth`, `Combat`, `Adventure`, `Boss`), prioritize according to a configurable preference list (avoiding reflex-heavy Adventure minigames unless specifically enabled), steer to chosen portal, press `F`.
* **Blessing / Equation / Weighted Curio Picking:** Read card text directly from `observe`, cross-reference against active Equation path requirements (matching required Blessing counts first), move to chosen card → `observe` verify highlight → click card + pre-position toward "Confirm" button.
* **Workbench of Creation:** Navigating Overwrite Equation / Enhance Blessing sub-tabs, verifying Cosmic Fragment cost before confirming.
* **Run Completion:** Claiming rewards / Synchronicity points, handling Planar Ornament extraction prompts, and restarting or halting cleanly on completion.



### 4. `skills/hsr-simulated-universe/SKILL.md` (Classic SU / Expansion Playbook)

* **Purpose:** Classic Simulated Universe & Swarm/Gold-and-Gears/Unknowable Domain navigation.
* **Core Workflows:**
* Path & Resonance selection at run start.
* Multi-option Occurrence dialogues: using `mouse_scroll(delta: -3)` when dialogue choices overflow, waiting for hover highlight before clicking.
* Respite Domain routine: Download character / Revive / Herta's Store enhancement loop.
* Weekly Score & Immersion Reward cap check so the agent stops automatically once the target run count or weekly point cap is reached.



### 5. `skills/hsr-currency-wars/SKILL.md` (Currency Wars Board & Economy Playbook)

* **Purpose:** High-precision 2D board positioning, shop economy, and item fusion using cross-sequence drags.
* **Core Workflows:**
* **Board Layout Awareness:** Distinguish Bench slots, On-Field combat slots, and Off-Field support slots; never drop a unit onto the sell/dismiss region accidentally (strictly enforce Turn-2 `observe` confirmation before Turn-3 `mouse_button(up)`).
* **Unit Acquisition & Upgrades:** Buying matching copies from the shop, refreshing shop only above configured gold interest breakpoints, and checking bond/synergy counters on the left panel.
* **Equipment / Emblem Assignment:** 3-turn cross-sequence drag from item tray onto target character; confirm highlight ring on the exact character before emitting `up`.
* **Combat Phase:** Click "Start Battle" (verified), wait passively via low-frequency `observe` polling until the next preparation phase begins.



### 6. `skills/hsr-recovery-and-guardrails/SKILL.md` (Fault Handling & Safety)

* **Purpose:** Prevents infinite loops or unintended actions when the unexpected happens.
* **Core Rules:**
* If `act` returns `target_window_not_focused` or `user_override`, **stop immediately**, report status to the user, and wait for explicit resume instructions.
* If `observe` shows an unexpected modal (server disconnect, daily login reset, accidental `Esc` menu, tutorial popup), dismiss safely (`Escape` or verified close button) only if clearly benign; otherwise pause and ask the user.
* **Loop Breaker:** If 3 consecutive `act` attempts fail to change the UI state (e.g., clicking a greyed-out button or dragging an unmovable item), abort the sub-task, re-evaluate the full screen from scratch, or escalate to the user instead of retrying forever.



---

## 6. Verification, Testing & Calibration Plan (TDD)

### Automated Rust Test Suite (`cargo test`)

Every non-OS subsystem runs deterministically in CI/local tests with seeded `ChaCha8Rng` and `DryRunRecorderBackend`:

1. **`tests/planner_invariants.rs`:**
* **Exact Displacement:** Across 1,000 randomized `(dx, dy)` vectors ($D \in [1, 2000]$) across all three profiles (`fast`, `medium`, `slow`), assert $\sum \Delta x_i == dx$ and $\sum \Delta y_i == dy$.
* **No Idle Reports:** Assert zero emitted ticks have `(0, 0)`.
* **Velocity-Dependent Spatial Sampling Density:** For moves with $D \ge 300\text{ px}$ (without overshoot), assert that mean per-tick Euclidean step size in the fast middle ($\tau \in [0.25, 0.50]$) is strictly greater than $2.0\times$ the mean step size in both launch ($\tau \in [0.0, 0.12]$) and deceleration ($\tau \in [0.85, 1.0]$) tails.
* **Monotonic Polling Clock:** Assert $t_i > t_{i-1}$ and $t_i - t_{i-1} \ge 1.0\text{ ms}$ for every tick.
* **Short-Move Cleanliness:** For $D \le 12\text{ px}$, assert total path length $\le 1.35\,D$ (no wild loops) and zero overshoot.


2. **`tests/validator_rules.rs`:**
* Exhaustive negative unit tests for all 8 invariants: `click` after `mouse_move`, `down` after `mouse_move`, `up` after `mouse_move`, `up` without held button, double `down`, `click` while held, overlapping `mouse_move`s, overlapping identical keys, cyclic `after` graph, duration exceeding `8000 ms`, unknown `after` ID.
* Positive tests: `down` at `t = 0` followed by `mouse_move`, double-click at `t = 0` + `after`, concurrent `W` + `Shift` + `mouse_move`, drag nudge (`mouse_move` while `left` is held), and standalone `up` at `t = 0`.


3. **`tests/drag_ttl_lifecycle.rs`:**
* Simulate `down` → wait past configured short test TTL (e.g., `150 ms`) → verify `DryRunRecorderBackend` automatically received `mouse_button(left, up)` and `recent_events` recorded `auto_released`.
* Simulate `down` → nudge before TTL → verify deadline refreshes and does not prematurely release.



### Offline Curve Visualization (`tools/plot_trace.py`)

* Run `relmouse-mcp --dry-run-sample` to dump 20 synthetic `fast` / `medium` / `slow` moves into CSV (`t_ms, dx, dy, cum_x, cum_y`).
* Plot three subplots: (1) 2D spatial trajectory `(cum_x, cum_y)` with dots at every tick (visually confirming dense dot clustering at start/end and sparse spacing in the fast middle), (2) instantaneous speed vs. time (confirming smooth asymmetric bell curve), and (3) per-tick $\Delta t$ histogram. Overlay a 10-second capture of your own real hand movement to sanity-check proportions.

### Live Calibration Mode (`relmouse-mcp --calibrate`)

1. **Day-0 Input Probe:** Sends small relative mouse ticks and a brief `W` scan-code press to focused `StarRail.exe` (test normal first, then elevated). Immediately tells you whether `Win32SendInputBackend` works or whether to activate Milestone 6 (`Esp32SerialHidBackend`).
2. **EPP Toggle Round-Trip Check:** Verifies `SPI_GETMOUSE` saves `[thresh1, thresh2, accel]`, sets `[0, 0, 0]`, verifies 2D `dx = 400` lands within `±2 px` of 400 image-scaled pixels across `slow`/`medium`/`fast`, and confirms original EPP values restore cleanly on exit.
3. **3D Sensitivity Calibration:** Sends `dx = 500` in 3D overworld exploration so you can visually note the turn angle and record `dx_per_90_deg_yaw` into `skills/relmouse-control-protocol/SKILL.md`.

---

## 7. Phased Execution Roadmap

1. **Milestone 0 — Day-0 Live Probe:** Run `test_sendinput.py` against HSR (normal vs. Admin, 2D menu vs. 3D exploration) to lock in `Win32SendInputBackend` vs. `Esp32SerialHidBackend` before writing the transport layer.
2. **Milestone 1 — Planner & Dry-Run Verification (TDD):** Implement `planner/` + `backend/dry_run.rs` + `tests/planner_invariants.rs` + `tools/plot_trace.py`. Verify exact displacement and natural asymmetric velocity-density curves visually.
3. **Milestone 2 — Timeline Validator, Compiler & Drag State (TDD):** Implement `timeline/` + `tests/validator_rules.rs` + `tests/drag_ttl_lifecycle.rs`. Lock down all 8 invariants and 20-second drag watchdog.
4. **Milestone 3 — Windows OS Layer:** Implement `os/epp.rs` (with crash-recovery JSON), `os/focus.rs`, `os/killswitch.rs` (`Ctrl+Alt+Backspace` + physical-mouse override), `scheduler/timer_win32.rs`, and `backend/win32_sendinput.rs`.
5. **Milestone 4 — Capture & MCP Server:** Implement `os/capture.rs` (WGC client crop, `1280x720` downscale, conditional 2D cursor ring) and `mcp/` (`observe` + `act` over both `stdio` and localhost Streamable HTTP).
6. **Milestone 5 — Skills & Controlled Live Tests:** Author all 6 `SKILL.md` files, run `--calibrate`, and test incrementally: 2D menu click → 3-turn Currency Wars drag → 3D SU/DU domain walk → full Auto-Battle polling run.
7. **Milestone 6 (Conditional) — ESP32-S2 Hardware HID Backend:** Only if Milestone 0 shows HSR filtering elevated `SendInput`; flash TinyUSB HID+CDC firmware onto the ESP32-S2 and enable `backend/esp32_serial.rs` behind `--features esp32-hid`.