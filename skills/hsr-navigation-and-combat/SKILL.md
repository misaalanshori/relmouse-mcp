---
name: hsr-navigation-and-combat
description: Shared 3D exploration, camera steering, destructibles, pre-combat Technique usage, and hands-off Auto-Battle polling for Honkai: Star Rail using relmouse-mcp.
---

# HSR Navigation & Combat Skill

Use this skill whenever the game is in a 3D domain (Simulated Universe, Divergent Universe) or active turn-based combat. Always pair with `relmouse-control-protocol`.

## 1. Default PC Keybinds (Do Not Remap)
- `W`, `A`, `S`, `D`: 3D character movement.
- `Shift` (hold with `W/A/S/D`): Sprint.
- `F`: Interact (doors, Waypoint consoles, Workbench of Creation, Herta/Screwllum, curio/blessing pedestals, chests).
- `E`: Use active character's Technique (consumes 1 Technique Point; check bottom-right counter).
- `1`, `2`, `3`, `4`: Switch active overworld character.
- `Left Click` (`mouse_button(left, click)`): Basic attack (breaks destructibles, engages enemies).
- `T`: Open Team Lineup screen (free swap in Divergent Universe; view-only in Classic SU outside Downloader).
- `V`: Toggle Auto-Battle ON/OFF during combat.
- `B`: Toggle 2x Combat Speed ON/OFF during combat.
- `Escape`: Pause / back out of overlays.

## 2. Mode Detection via `observe`
Inspect `cursor_mode` and the screenshot before acting:
- **`locked_3d`:** You are in 3D exploration. `mouse_move(dx, dy, speed)` rotates the camera (`dx > 0` turns right, `dx < 0` turns left; keep `dy = 0` unless looking up/down at a portal label).
- **`visible_2d`:** A menu, dialogue, card picker, map, or combat-end screen is open. Switch to 2D relative cursor control (`dx = target_x - cursor_x`, `dy = target_y - cursor_y`).

## 3. 3D Steering & Portal Approach
1. Identify the visual target (domain portal, yellow/blue objective diamond, NPC, Workbench, or purple/green destructible).
2. Read the horizontal offset of the target from screen center (`x = image_width / 2`).
3. **Concurrent steer-and-walk:** Combine `key("W", duration_ms: 900..1800)` + `key("Shift", duration_ms: same)` with a single `mouse_move(dx, dy: 0, speed: "medium")` in the same `act` call to curve smoothly toward the target.
   - Use calibrated `dx_per_90_deg_yaw` from `relmouse-control-protocol` to scale yaw turns.
   - For sharp turns (`> 60°`), rotate the camera first with `mouse_move(dx, dy: 0, speed: "fast")` and no `W`, then `observe` before sprinting.
4. Stop sprinting when the target fills the forward view; switch to short `W` taps (`350–600 ms`) until the `[F]` prompt appears on the right side of the screen.
5. Once `[F]` is visible in `observe`, send `act([key("F")])`, wait ~600 ms, then `observe`.

## 4. Destructibles & Resource Objects
- **Purple canisters:** Restore 2 Technique Points. Break if Technique Points `< 4`.
- **Green canisters:** Restore party HP. Break if any character bar is `< 80%` HP.
- **Gold/blue barrels & crates:** Yield Cosmic Fragments (and charge Curios like Obliteration Wick Trimmer). Break if directly along your path; do not detour far unless farming fragments.
- To break: face the object at close range (`locked_3d`) and emit `act([mouse_button("left", "click")])`.

## 5. Pre-Combat & Enemy Engagement
1. Stop just outside enemy aggro range (before the red alert icon fills).
2. Check Technique Points (bottom-right, max 5).
3. If the configured pre-combat opener list specifies Technique characters (e.g., sustain shield/field or DPS ambush Technique) and Technique Points `>= 1`:
   - Send `act([key("2"), key("E", after: switch_id, delay_ms: 250)])` (adjust slot `1`–`4` per active team).
   - Call `observe` to confirm the buff/field is active or combat has started.
4. If still in overworld, switch to the DPS/initiator slot and emit `act([mouse_button("left", "click")])` (or `key("E")` for attack Techniques that trigger battle directly).

## 6. Hands-Off Auto-Battle Polling Loop
As soon as `observe` shows the turn-based combat HUD (action order bar on the left, character portraits at bottom-left, Auto/Speed icons at top-right):
1. **Check 2x Speed icon (top-right):** If `1x` (unlit), send `act([key("B")])`.
2. **Check Auto-Battle icon (top-right):** If inactive (not glowing/spinning), send `act([key("V")])`.
3. **Verify once** via `observe` that Auto-Battle is active.
4. **Do not send combat inputs while Auto-Battle is active.** Poll `observe` passively every **5–8 seconds** until combat ends.
5. Watch for combat-end transitions:
   - Blessing/Curio/Equation reward picker (`visible_2d`) -> hand off to the active mode skill.
   - Overworld return (`locked_3d`) -> resume domain navigation.
   - Defeat / "Restart Challenge" screen -> check mode rules or invoke `hsr-recovery-and-guardrails`.

## 7. Unstuck Routine
If two consecutive `W` movements produce nearly identical scenery (stuck on railing, pillar, or corner):
1. Send a single recovery `act`: hold `S` (`400 ms`), then `A` or `D` (`800 ms`) concurrently with a camera turn `mouse_move(dx: ±450, dy: 0, speed: "medium")`.
2. Call `observe` and re-acquire the target marker or minimap direction.
3. If still stuck after 2 unstuck attempts, escalate via `hsr-recovery-and-guardrails`.