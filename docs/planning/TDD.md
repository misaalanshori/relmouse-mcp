## Appendix A: Testing & TDD Philosophy (Contract-First Verification)

Every automated test in `relmouse-mcp` exists for one job: **proving that a change broke nothing it was not meant to break, without turning into friction against new work or internal refactoring.**

---

### A.1 Core Doctrine: Pin Observable Behavior, Never Implementation

A test locks an **observable contract at a module boundary**—never the internal code shape, helper layout, or mathematical internals behind that boundary. If you completely replace the trajectory engine inside `planner/` (for example, swapping Resampled Wind-Bézier for Spring-Damper Pursuit) or rewrite the event queue inside `timeline/compiler.rs`, every valid contract test must continue passing untouched.

| Subsystem | Pin This (Observable Contract) | Never Pin This (Implementation Shape) |
| --- | --- | --- |
| **`planner/`** | Exact displacement sum ($\sum \Delta x_i = dx, \sum \Delta y_i = dy$); zero `(0, 0)` idle packets; monotonic timestamps with spacing at least `1.0 ms`; velocity-dependent spatial sampling density (sparse fast middle vs. dense start/end tails); duration within profile bounds | Internal Bézier control-point coordinates; exact tick-by-tick golden snapshots tied to RNG call order; private helper functions in `path.rs` or `kinematics.rs`; exact count of polyline segments |
| **`timeline/validator.rs`** | Acceptance/rejection verdicts and structured error codes for all 8 invariants (no mouse buttons after a move, button state-machine rules, DAG cycle rejection, duration ceiling, key whitelist) | Internal AST/intermediate struct layouts, helper function call order, or exact internal validation pass ordering |
| **`timeline/state.rs`** | Held-button transitions, 20-second drag TTL auto-release firing after inactivity, deadline refresh on valid drag nudges, and `auto_released` event reporting on the next `observe` | Internal timer representation, lock structure, or polling cadence used by the watchdog |
| **`timeline/compiler.rs`** | Final emitted event stream on `DryRunRecorderBackend` (e.g., `mouse_button(down)` precedes chained `mouse_move` by at least `25 ms`; multi-notch scroll expands into spaced single-notch events; concurrent keys overlap cleanly) | Whether compilation uses a binary heap, sorted `Vec`, or ring buffer |
| **`os/epp.rs`** | Startup saves original parameters and applies `[0, 0, 0]`; shutdown/drop restores original parameters and cleans up `epp_backup.json`; crash-restart recovers from `epp_backup.json` instead of overwriting it with `[0, 0, 0]` | Internal JSON serialization formatting or private helper methods |
| **`mcp/`** | Tool JSON Schema validity, `isError: true` error contracts, image-to-native delta scaling factor, and `observe` metadata completeness | Internal `rmcp` handler struct fields or private serde helper types |

---

### A.2 Red-Test Taxonomy: Expected Red vs. Stop-the-Line Red

Not all failing tests mean the same thing. Contributors (human or AI) must classify every red test into one of three categories before touching any code:

#### 1. Sanctioned New-Work Red (Expected)

When implementing a new requirement, specification, or milestone, write the contract test first at the public boundary and confirm it fails for the right reason before writing the implementation.

* *Example:* Before implementing Milestone 2's cross-sequence drag TTL, write a test in `tests/drag_ttl_lifecycle.rs` asserting that a held `left` button auto-releases and records `auto_released` once elapsed time exceeds the TTL. That red test is the guard rail for the new behavior.

#### 2. Sanctioned Replacement Red (Expected — Must Be Named by the Brief)

When a new brief or specification **deliberately replaces** an existing behavior, tests that pinned the old contract are expected to turn red and must be updated or retired alongside the implementation.

* *Rule:* Every modified or deleted test must correspond directly to a behavior change explicitly named in the brief/PR (e.g., *"Brief changes default drag TTL from 20 s to 30 s"* or *"Brief permits `mouse_scroll` after `mouse_move` while continuing to forbid `mouse_button`"*).
* *Never* silently rewrite an old test without tracing it to an intentional contract change.

#### 3. Unexpected Cross-Component Red (Stop-the-Line Defect)

If modifying Component A causes an existing test in Component B (or an unrelated contract in Component A) to fail, **stop immediately**. That failure is either an **implementation defect** or an **architectural boundary leak**.

* *Example:* Tuning WindMouse overshoot parameters in `planner/` causes a `timeline/compiler.rs` test to fail because the overshoot pause pushed a short move past a timing assumption, or breaks exact `(dx, dy)` displacement because the second phase dropped a rounding remainder.
* *Mandatory response:*
1. Root-cause the actual defect or unintended coupling before writing any further feature code.
2. Fix the implementation or decouple the leaky boundary.
3. **Hard Prohibition:** Never loosen an assertion, widen an error tolerance, weaken a matcher, or skip/delete a failing test just to make `cargo test` green.



---

### A.3 Designing Low-Friction Test Seams in `relmouse-mcp`

Tests become friction when they reach into private internals or depend on real wall-clock time and live OS state. Enforce four seam boundaries across the codebase so contract tests stay fast, deterministic, and refactor-proof:

1. **Public Boundary First (`tests/*.rs` over white-box unit tests):**
Place primary contract tests in integration test files (`tests/planner_invariants.rs`, `tests/validator_rules.rs`, `tests/drag_ttl_lifecycle.rs`) exercising only public crate APIs. Reserve inline `#[cfg(test)]` tests strictly for genuinely self-contained pure algorithms with stable mathematical contracts (such as CRC-8 framing for `backend/esp32_serial.rs` or scan-code lookup tables).
2. **Event-Stream Verification via `InputBackend`:**
Test `timeline/compiler.rs` and `scheduler/` by passing `DryRunRecorderBackend` through the `InputBackend` trait and asserting against the recorded sequence of abstract events (`MoveRel`, `MouseButton`, `Key`, `Scroll`, `ReleaseAll`). Never mock individual internal structs or private scheduler functions. Default tests must construct `Scheduler` and `McpServer` exclusively with `DryRunRecorderBackend`; `Win32SendInputBackend` and `Esp32SerialHidBackend` are only constructed in production binaries, `--calibrate`, and the double-locked `tests/live_controls.rs` suite.
3. **Deterministic Time & Entropy Injection:**
* Pass an explicit `rand::Rng` (seeded `ChaCha8Rng` in tests) into `planner/` so statistical invariants are 100% reproducible without flaky CI failures.
* Pass timestamps or a minimal `Clock` trait into `timeline/state.rs` so drag-TTL expiration and nudge-refresh contracts execute in microseconds with zero real `std::thread::sleep` calls.
* Inject a thin `EppSys` trait into `os/epp.rs` (implemented by `SystemParametersInfoW` in production and an in-memory fake in tests) plus a temp directory path so crash-recovery scenarios are verified deterministically without touching the live Windows mouse settings.


4. **Statistical & Invariant Assertions Over Golden Snapshots:**
Because the planner intentionally incorporates controlled randomness (arc direction, wind drift, overshoot rolls, click hold variance), **never** snapshot exact `(t_ms, dx_i, dy_i)` arrays from a fixed RNG seed. Golden snapshots break the instant someone changes a random call order or swaps an internal distribution, creating pure maintenance friction. Pin invariant properties across a broad batch of inputs instead (exact sum, density ratio, bounds, monotonicity, overshoot trigger rate within statistical confidence bounds).

---

### A.4 Milestone TDD Execution Loop

Every milestone and feature brief follows the same five-step discipline:

1. **State the Contract Delta:** Before editing code, name (a) which new observable contracts are being added, and (b) which existing contracts, if any, are being deliberately replaced by the brief.
2. **Write or Update Contract Tests First:** Add the new boundary tests (and update any tests explicitly named in step 1b). Run `cargo test` and verify the new/changed guards fail cleanly for the expected reason.
3. **Implement Behind the Seam:** Write the minimal, clean production code to satisfy the contract. Refactor freely inside the module—splitting files, changing data structures, tuning internal math—keeping every source file cohesive and well under the 1,600-line ceiling.
4. **Run the Full Suite & Triage Every Red:** Run `cargo test --all-targets`.
* If all tests pass, proceed to step 5.
* If any *unplanned* test fails, treat it as a Stop-the-Line Defect: diagnose root cause, fix the bug or boundary leak, and re-run.


5. **Diff Audit Against Assertion Erosion:** Before closing the task, inspect `git diff tests/` and confirm that zero pre-existing assertions were loosened, commented out, or bypassed to force a green build.

---

### A.5 Anti-Patterns Explicitly Banned in This Repository

* **Assertion Erosion:** Changing `assert_eq!(sum_dx, target_dx)` to `assert!((sum_dx - target_dx).abs() <= 2)` to hide a remainder-accumulation bug.
* **Mirror Testing:** Writing unit tests that duplicate internal production formulas line-for-line (e.g., recomputing `10u^3 - 15u^4 + 6u^5` inside the test to check `kinematics.rs`), which locks code shape while failing to catch actual behavioral bugs.
* **Fragile RNG Snapshots:** Hardcoding expected tick-by-tick output lists from a seeded RNG so any harmless refactor of random sampling breaks the suite.
* **Private-Field Peeking:** Exposing `pub(crate)` fields solely so tests can assert internal state rather than observing the contract through `observe`, `act`, or `InputBackend`.
* **Wall-Clock Flakiness:** Using real sleeps in unit/integration tests for 20-second watchdogs or scheduling logic instead of injected clocks and pure timeline assertions.
* **Live OS Side Effects in Default Tests:** Calling `SendInput`, `SystemParametersInfoW`, `RegisterHotKey`, `SetWindowsHookExW`, or opening a real COM port inside any non-ignored test executed by `cargo test`.

---

### A.6 Zero-Side-Effect Default Suite & Opt-In Live Control Tests

The default automated test suite (`cargo test` / `cargo test --all-targets`) must **never** move the physical mouse cursor, press/release real keys, mutate live Windows EPP settings, register global hotkeys, or write to a physical serial port—whether run locally by a human, by an AI coding agent during TDD loops, or in CI.

#### 1. Tier 1 — Default Suite (100% Mocked / Zero OS Side Effects)

* Every test executed by `cargo test --all-targets` must run strictly against in-memory fakes behind trait boundaries:
* `DryRunRecorderBackend` implementing `InputBackend` (zero calls to `SendInput` or `serialport`).
* In-memory fake `EppSys` + temporary directory path for `os/epp.rs` (zero calls to `SystemParametersInfoW`).
* Injected fake `FocusProvider` / `Clock` for `os/focus.rs` and `timeline/state.rs`.


* **CI & Pre-Commit Guarantee:** Running `cargo test --all-targets` (including the pre-commit check in Appendix B.6) still **compiles** the live test target so it never bit-rots, while guaranteeing zero live input events are ever executed.

#### 2. Tier 2 — Dedicated Opt-In Live Control Suite (`tests/live_controls.rs`)

Real Win32 input injection, timer cadence, EPP toggling, and killswitch behavior are verified in a dedicated integration test file (`tests/live_controls.rs`) protected by a **double lock** so neither an IDE test runner nor an agent running `cargo test -- --ignored` can hijack your desktop by accident:

1. **Compile-time isolation:** Every test in `tests/live_controls.rs` carries `#[ignore = "emits real OS input; requires RELMOUSE_LIVE_TESTS=1"]`.
2. **Runtime environment lock:** Every test begins by asserting `std::env::var("RELMOUSE_LIVE_TESTS").as_deref() == Ok("1")` (panicking immediately with instructions if missing).
3. **Strict single-threaded execution:** Live tests share the single Windows desktop cursor and foreground focus, so they must always run with `--test-threads=1`.

**Explicit Manual Invocation:**

```powershell
$env:RELMOUSE_LIVE_TESTS="1"
cargo test --test live_controls -- --ignored --test-threads=1 --nocapture

```

#### 3. Safe Live Verification Strategy (No Accidental IDE Typing or Clicking)

Even when explicitly invoked, `tests/live_controls.rs` must not blindly fire clicks or keystrokes into whatever terminal or editor happens to have focus:

* **Disposable Win32 Catcher Window (Default):** For `SendInput` mouse-move, click, scroll, and scan-code tests, the harness spawns its own lightweight, focused Win32 scratch window (`relmouse_test_catcher`) on a local thread and asserts that its `WndProc` actually receives the expected `WM_MOUSEMOVE`, `WM_LBUTTONDOWN`/`WM_LBUTTONUP`, `WM_MOUSEWHEEL`, and `WM_KEYDOWN`/`WM_KEYUP` (checking the hardware scan code in `lParam`)—then closes the window and guarantees `release_all()` on `Drop`.
* **EPP Round-Trip Test (`live_epp_roundtrip`):** Verifies real `SPI_GETMOUSE` → `SPI_SETMOUSE([0, 0, 0])` → restore against Windows without sending any clicks or keystrokes, asserting the final `SPI_GETMOUSE` values match the original settings byte-for-byte.
* **Timing Cadence Test (`live_high_res_timer_cadence`):** Exercises `CreateWaitableTimerExW` + QPC spin-wait over a 250 Hz dry-run sequence and asserts real wall-clock jitter stays within tolerance without emitting real `SendInput` calls.
* **ESP32-S2 Hardware Smoke Test (Optional Feature `esp32-hid`):** Gated behind both `RELMOUSE_LIVE_TESTS=1` and `RELMOUSE_LIVE_COM=COMx`, routed into the same disposable Win32 catcher window.
* **Live Game Probe Remains Separate:** Testing against actual `StarRail.exe` (UIPI elevation check, 2D menu vs. 3D camera sensitivity) stays exclusively in `relmouse-mcp --calibrate`, never inside `cargo test`.
