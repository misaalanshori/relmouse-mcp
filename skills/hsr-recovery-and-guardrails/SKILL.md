---
name: hsr-recovery-and-guardrails
description: Mandatory fault handling, safety guardrails, unexpected modal triage, drag-TTL recovery, and loop-breaker rules for Honkai: Star Rail automation under relmouse-mcp.
---

# HSR Recovery & Guardrails Skill

This skill overrides all gameplay skills whenever an error, unexpected UI state, or stall occurs.

## 1. Hard-Stop Conditions (Halt Immediately & Ask User)
Stop executing actions immediately, do not retry, and report exact state to the user if ANY of the following occur:
1. `act` returns `abort_reason: "user_override"`, `abort_reason: "killswitch"`, or `isError: true` with `"user_override_active"` (the human took back control).
2. `act` returns `isError: true` with `"target_window_not_focused"` (never attempt to Alt-Tab or click outside the game window).
3. `observe` shows **real-money / account-sensitive screens**: Warp/Gacha banner, Store/Oneiric Shard purchase, Relic Salvage/Delete confirmation, Character Eidolon/Trace spend, or account logout/login screen.
4. `observe` shows a **server disconnect / login expired / game update required / anti-cheat warning** popup.
5. Your run wipes out completely (Defeat screen with no configured auto-restart policy) or Squad HP hits `0` in Currency Wars when the user did not authorize automatic re-queuing.

## 2. Drag-TTL & Held-Button Recovery
Check `held_buttons` and `recent_events` on **every** `observe` call:
- **If `recent_events` contains `auto_released`:** A cross-sequence drag timed out after 20 seconds and released the button automatically. Do **not** assume the drag succeeded. Re-inspect the board/tray from the fresh screenshot and restart the drag cleanly from Turn 1 if the item/unit is still in its original slot.
- **If `held_buttons` is non-empty unexpectedly** (you are not mid-drag): Immediately send `act([mouse_button("left", "up", start_ms: 0)])` (or `"right"` matching `held_buttons`), then call `observe` before doing anything else.

## 3. MCP Validation Error Recovery (`isError: true`)
If `act` rejects your sequence before execution:
- **Verify-before-button violation** (`mouse_button` scheduled after `mouse_move`): Split into two turns—send only `mouse_move` now, call `observe`, then click on the next turn.
- **Overlapping `mouse_move` or overlapping identical `key`:** Chain sequential moves with `after`, or merge into a single move.
- **Duration exceeds `8000 ms`:** Split the walk/sequence into shorter chunks (`<= 2500 ms` preferred so you re-observe frequently).

## 4. Unexpected Benign Modals
Only dismiss a modal automatically if it is unambiguously safe and non-destructive:
- **Accidental Pause / Esc menu** (while trying to back out of a sub-panel): Tap `Escape` once -> `observe`.
- **Tutorial / New Feature info popup** (single "Confirm" or "Close" button, no resource spend): Verify-click Close/Confirm -> `observe`.
- **"Abandon / Exit Exploration?" confirmation dialog:** **NEVER click Confirm** unless the user explicitly asked to abandon the run. Always verify-click **Cancel** (or tap `Escape`) -> `observe`.
- **Daily Reset / Express Supply Pass login popups:** Do not click blindly during transition animations; wait 2 seconds, `observe`, and if a claim overlay blocks the screen, halt and ask the user or dismiss only once clearly settled.

## 5. Loop Breaker (3-Strike Rule)
Track consecutive turns where the UI state does not meaningfully change:
- **Strike 1:** Re-read `cursor_pos_image` and check whether the button is greyed out (insufficient Cosmic Fragments/Gold/Heat/Points), blocked by a hidden popup, or slightly outside the hit-box. Adjust with a `slow` nudge if misaligned.
- **Strike 2:** Check if scrolling (`mouse_scroll`) is required or if a prerequisite selection (e.g., selecting a card before Confirm enables) was missed.
- **Strike 3 (Abort Sub-Task):** If 3 consecutive `act` calls produce zero meaningful UI change, **stop retrying that target**. Back up one UI level (`Escape` once, if safe) and re-evaluate the entire screen from scratch. If still blocked after re-evaluation, halt and report the exact screenshot state and stuck element to the user.

## 6. Post-Combat & Transition Patience
HSR has 1–3 second loading fades, boss phase transitions, and card-flip animations where inputs are ignored:
- If `observe` shows a black/white loading screen, loading bar, or mid-animation blur, **do not spam clicks or keys**. Wait ~2 seconds and call `observe` again.
- Never assume Auto-Battle finished until either the reward screen (`visible_2d`), victory banner, or overworld HUD (`locked_3d`) is fully rendered.