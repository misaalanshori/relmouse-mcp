---
name: relmouse-control-protocol
description: Always-loaded motor control protocol for operating the relative-only relmouse-mcp server (observe and act) safely without blind clicks, coordinate hallucinations, or stuck drags.
---

# Relmouse Relative-Only Control Protocol (Always Loaded)

`relmouse-mcp` exposes exactly **two tools**: `observe` and `act`. All mouse movements are strictly **relative** `(dx, dy)` in **`observe` image-pixel coordinates** (default `960x540`). The server automatically scales `(dx, dy)` by `(native_client_width / image_width, native_client_height / image_height)` before generating human-like trajectories.

## 1. Always Inspect `observe` Metadata First
Before emitting any `act`, read every field in the JSON metadata block returned by `observe`:
- `cursor_mode`:
  - `"visible_2d"`: OS cursor is visible inside the game client area (menus, dialogues, card pickers, Currency Wars board). Use `cursor_pos_image` as the current origin.
  - `"locked_3d"`: OS cursor is hidden/locked (3D exploration). `cursor_pos_image` is `null`; `mouse_move` rotates the camera (`dx > 0` turns right, `dx < 0` turns left).
- `target_focused`: Must be `true` before calling `act`. If `false`, halt immediately and ask the user to focus the game window.
- `held_buttons`: Lists any mouse button currently held across turns (e.g., `["left"]` mid-drag).
- `drag_ttl_remaining_ms`: Milliseconds remaining before the 20-second watchdog auto-releases a held button.
- `soft_rule`: Boolean indicating whether the server was launched with `--soft-rule`. When `true`, `mouse_button` may follow `mouse_move` in a single `act` call for normal UI clicks; when `false`, the strict 2-turn verify-before-click rule is enforced.
- `recent_events`: Check for `{ "type": "auto_released", "button": "left", "reason": "ttl_expired" }`. If present, never assume a drag completed—re-inspect the screenshot and restart the drag from Turn 1.

## 2. Image-Space Delta Formula (`visible_2d`)
Compute relative deltas directly in `observe` image pixels—never convert to native resolution mentally:
```text
dx = target_x - cursor_pos_image.x
dy = target_y - cursor_pos_image.y
```

## 3. Speed Profile Selection
| Distance / Task | `speed` | Notes |
| --- | --- | --- |
| `> 300 px` sweep or broad 3D camera pan | `"fast"` | Pronounced wrist arc, ~60% small/large overshoot + correction |
| `80–300 px` UI navigation or board drag | `"medium"` | Natural wrist arc, ~35% small/large overshoot + correction |
| `< 80 px` final alignment / nudge | `"slow"` | Gentle arc, high precision, 0% overshoot |

## 4. Clicking Policy (Adapts to `observe.soft_rule`)
Check `soft_rule` in the JSON metadata returned by `observe`:
- **When `soft_rule: true` (Normal UI buttons & cards):** You may chain `move -> click` in one turn:
  `act([mouse_move(dx, dy, speed, id: "m1"), mouse_button("left", "click", after: "m1", delay_ms: 25)])` -> call `observe`.
  (Always still use the 3-turn drag protocol in Section 5 for risky drop zones like Currency Wars units near Sell buttons.)
- **When `soft_rule: false` (Strict Verify-Before-Click, enforced by validator):** The server **rejects** any `act` that schedules a `mouse_button` (`click`, `down`, or `up`) at, after, or chained `after` a `mouse_move`:
  - **Turn A (Move):**
    `act([mouse_move(dx, dy, speed)])` -> call `observe`.
    Confirm the cursor ring/highlight sits squarely inside the intended button bounds.
  - **Turn B (Click, optionally pre-position next):**
    `act([mouse_button("left", "click", start_ms: 0)])`
    (Optionally chain a `mouse_move` `after` the click to start moving toward the next control.)

## 5. Strict 3-Turn Cross-Sequence Drag Protocol
1. **Turn 1 (Hover Source):**
   `act([mouse_move(to_source_dx, to_source_dy, speed)])` -> call `observe` to confirm hover on the exact unit/item.
2. **Turn 2 (Grab + Move):**
   `act([mouse_button("left", "down", id: "grab", start_ms: 0), mouse_move(to_dest_dx, to_dest_dy, speed: "medium", after: "grab")])` -> call `observe`.
   (The server enforces a 25–55 ms grab-settle gap automatically.)
3. **Turn 3 (Verify Drop Zone -> Release or Nudge):**
   - **Misaligned:** `act([mouse_move(nudge_dx, nudge_dy, speed: "slow")])` (`left` stays held; refreshes the 20 s drag TTL) -> call `observe` again.
   - **Aligned:** `act([mouse_button("left", "up", start_ms: 0)])` -> call `observe`.

## 6. Concurrency & Limits
- Actions per `act` call: `1..=24`; total timeline span: `<= 8000 ms`.
- Combine `key("W")`, `key("Shift")`, and `mouse_move` freely for smooth 3D steering.
- Never overlap two `mouse_move` actions or two identical `key` actions—chain with `after`.
- All `key` actions release automatically within the same `act` call (omitting `duration_ms` produces a 55–95 ms tap).
- Multi-notch `mouse_scroll` (e.g., `delta: -3`) automatically spaces notches 45–95 ms apart.

## 7. Error Handling
- On `isError: true`: read `{ "error", "message", "hint" }` from the tool response.
- If `error == "target_window_not_focused"` or `abort_reason` is `"user_override"` / `"killswitch"`: **stop immediately** and report state to the user.

## 8. Calibrated 3D Sensitivity Constants
Populate these values after running `relmouse-mcp --calibrate`:
```yaml
dx_per_90_deg_yaw: 500   # Replace with measured value from --calibrate Phase 3
dy_per_30_deg_pitch: 240 # Replace with measured value if pitching camera
```
