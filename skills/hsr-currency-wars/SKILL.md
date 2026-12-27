---
name: hsr-currency-wars
description: High-precision 2D board management, economy, star-merging, cross-sequence drag positioning, and Equipment synthesis playbook for Honkai: Star Rail Currency Wars.
---

# HSR Currency Wars Playbook

Currency Wars is primarily a **2D auto-battler management mode** (`visible_2d`) across **3 Planes** paired with turn-limited combat. Strictly follow the **3-turn cross-sequence drag protocol** from `relmouse-control-protocol` to prevent accidental unit sales or misplaced equipment.

## 1. Run Structure & Modes
- **Standard Gambit:** Climbs Rank on clear based on remaining Squad HP (`70–100 HP = +3 ranks`, `40–69 HP = +2`, `1–39 HP = +1`; losing does not drop rank).
- **Overclock Gambit:** Faster mode for weekly Currency Wars Points (resets Monday 04:00 server time); does not increase Rank.
- **Plane Node Cadence:**
  - **Plane 1:** Reward -> Reward -> Strategy/Combat -> Combat -> Supply -> Combat -> Encounter -> Reward -> Boss.
  - **Planes 2 & 3:** Combat -> Strategy/Combat -> Supply -> Combat -> Encounter -> Reward -> Boss.
- **Squad HP:** Starts at `100`. Characters cannot die in combat (reaching 0 HP heals a portion), but failing to clear enemies within the **Action Value limit** (or missing the minimum threshold line on the top combat progress bar) deducts Squad HP. Run ends at `0` Squad HP.

## 2. Board Layout & Strict Anti-Sell Drag Safety
Every unit card shows a position icon:
- **Top square filled:** **On-Field** (max 4 deployed; directly controlled/Auto-Battled in combat).
- **Bottom square filled:** **Off-Field** (max 6 deployed; auto-triggers support/follow-up effects from off-field).
- **Both squares filled:** Flexible **On-Field or Off-Field**.

**CRITICAL DANGER ZONE (SELL BUTTONS):**
- Clicking and holding (`mouse_button("left", "down")`) any character icon reveals **two "Sell" drop zones at the bottom-left and bottom-right corners** of the screen.
- **NEVER emit `mouse_button("left", "up")` in the same turn as a `mouse_move`.**
- **Mandatory 3-Turn Unit Drag Protocol:**
  1. **Turn 1 (Hover):** `mouse_move` onto the unit on the Bench/Board -> `observe` to confirm cursor ring is on the exact intended unit.
  2. **Turn 2 (Grab + Move):** `act([mouse_button("left", "down", start_ms: 0), mouse_move(dx, dy, speed: "medium", after: down_id)])` -> `observe`.
  3. **Turn 3 (Verify Drop Zone):** Inspect `observe` **carefully**. Confirm the hovered slot highlight is on the exact target On-Field/Off-Field/Bench tile—**and NOT over the bottom-left/bottom-right Sell zones**.
     - If aligned: `act([mouse_button("left", "up", start_ms: 0)])`.
     - If misaligned: `act([mouse_move(nudge_dx, nudge_dy, speed: "slow")])` (`left` stays held; resets 20 s drag TTL) -> `observe` again before releasing.
- **Intentional Selling:** Only drop onto a bottom-left/bottom-right Sell zone when deliberately selling an unwanted bench copy, and still verify the Sell zone highlight on Turn 2 `observe` before emitting `up`.

## 3. Economy, Interest & Shop Management
- **Interest Rule:** You earn **+1 Gold Coin per 10 unspent Gold Coins** after each battle, capped at **+5 Gold (50 Gold breakpoint)**.
- **Default Economy Discipline:**
  - Buy core comp units and copies needed to merge **3x 1-star -> 2-star** or **3x 2-star -> 3-star** (merges automatically on recruitment).
  - Do **not** spam manual Store Refreshes while below **50 Gold** unless Squad HP is `< 40` (emergency stabilize) or you are 1 copy away from a crucial 2-star/3-star spike before a Plane Boss.
  - Spend excess Gold above 50 on **Squad EXP / Level Up** to raise deployment capacity and unlock higher-cost (4-cost / 5-cost) shop odds.
  - Use the **Lock Store** toggle only when a must-buy unit sits in the shop and you lack Gold this node.
- **Synergy / Bond Check:** Check the Bond counter list on the left panel before rolling or swapping units; prioritize hitting active Bond breakpoints (e.g., Gold-tier Bonds) and deploying units into their valid On-Field/Off-Field zones.

## 4. Investment Environments, Strategies & Supply Nodes
- **Investment Environment (Opening):** Refresh replaces **all 3 choices at once**. Prefer economy/interest, extra deployment slot, or Bond-aligned buffs.
- **Investment Strategies:** Each of the 3 options can be refreshed **individually**. Note that **Gold** strategies increase run difficulty by `+3` and **Prismatic** by `+6`—pick high-value synergies only if your squad can comfortably meet Action Value clear limits.
- **Supply / Reward Nodes:** Inspect offered Equipment/Coins/Units before selecting; click following `relmouse-control-protocol` Section 4 (single-turn `move -> click` allowed when `soft_rule: true`).

## 5. Equipment Synthesis & Assignment (3-Turn Drag)
- Each character holds up to **3 Equipment items** (shown as small icons underneath the character).
- **Equipping:** Use the exact same **3-turn cross-sequence drag** from the Equipment tray onto the target character:
  1. `mouse_move` to Equipment -> `observe` hover.
  2. `mouse_button("left", "down")` + `mouse_move` to target character -> `observe` to confirm the character highlight (and check if a **Synthesis preview** appears when combining two basic items).
  3. `mouse_button("left", "up")` at `t = 0`.
  4. If a **Synthesis Confirmation popup** appears on the next `observe`, verify-click Confirm.
- **Consumables:** Located at the **top-right next to the golden wrench icon**. Click (verified) to activate when needed rather than dragging.

## 6. Combat Phase Loop
1. Confirm deployment cap is full (`deployed == max_slots`), no stray units sit un-deployed when slots are open, and key Equipment is equipped.
2. Click **Start Battle** (bottom-right) following `relmouse-control-protocol` Section 4.
3. Once combat starts, follow `hsr-navigation-and-combat` Section 6 (ensure 2x Speed `B` and Auto-Battle `V` are ON, then poll `observe` every 5–8 seconds until the next management/reward screen returns).
4. After Plane 3 Boss victory, click through reward summaries, check Weekly Currency Wars Point / Ascension target, and either start the next configured run or halt and report final Rank + Squad HP.