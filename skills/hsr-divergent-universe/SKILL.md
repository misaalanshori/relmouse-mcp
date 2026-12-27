---
name: hsr-divergent-universe
description: End-to-end automation playbook for Honkai: Star Rail Divergent Universe (Arcadian Chronicles): Supplicant's Masks, Waypoint Pass deck selection, Forge Weighted Curio loadouts, Equations, Workbench of Creation, and completion/extraction loops.
---

# HSR Divergent Universe Playbook (Arcadian Chronicles)

Use alongside `relmouse-control-protocol` and `hsr-navigation-and-combat`.

## 1. Run Setup & Mode Selection
- **Cyclical Extrapolation (Weekly):** Prioritize first each week (resets Monday 04:00 server time) for bonus Synchronicity Points.
- **Ordinary Extrapolation:** Select user-configured Difficulty / Threshold Protocol level (do not raise Threshold Protocol unless explicitly requested by the user).
- **Team Lineup:** Divergent Universe uses Arithmetic Mapping (auto-scales under-leveled characters/Light Cones/Traces/Relics) and allows **free lineup swaps anytime via `T`**, plus trial characters from 2+ versions prior. Verify the user's requested squad is slotted before launching.
- **Supplicant's Mask Selection (Run Start):**
  - Read the offered Masks and pick the user's preferred Mask.
  - Default priority if unspecified (most consistent for Auto-Battle): **Camera Mask** (Reward domain scaling) -> **Snowy Owl / Trader / Mechatron** -> **Gladiator Mask** (combat-heavy).
  - Note the chosen Mask's **Wishpower condition** (shown on its card) because fulfilling it levels the Mask up and grants **Miracles**.

## 2. Domain Selection (Deck, Waypoint Passes & Beacons)
In Arcadian Chronicles, Domains are drawn from a **Deck** (Draw Pile -> Discard Pile -> Shuffle) as **Waypoint Passes** rather than pure blind portals.
1. Approach the domain exit / Waypoint console and interact (`F`) or inspect the drawn Waypoint Pass cards on screen (`visible_2d`).
2. Read each drawn Waypoint Pass's **Domain Type**, **Level** (higher level = stronger rewards, e.g., Level 5 Occurrence grants 3 Occurrences; Level 5 Forge equips 3 Weighted Curios), **Beacon** (e.g., Wealth beacon grants bonus Cosmic Fragments), and your current **Cosmic Fragments** shown on the selection screen.
3. **Default Domain Priority Order** (adjust upward if a Domain directly feeds your Mask's Wishpower condition or carries a high-value Level/Beacon):
   1. **Escapade** (huge guaranteed rewards; note that Escapade passes are consumed/deleted after entry—enter unless a user-specified Deck-size strategy says to hold it).
   2. **Forge** (equips/upgrades Weighted Curios from your custom loadout—high priority until loadout slots are filled).
   3. **Reward** (safe, high Blessing/Curio yield, especially strong with Camera Mask).
   4. **Store** (prioritize when Cosmic Fragments `>= 300`, or when a Miracle grants free Store items).
   5. **Wealth** (reliable Cosmic Fragments / Curio boosts with low failure risk).
   6. **Occurrence** (fast non-combat progression; avoid obvious negative-Curio gamble options when safer choices exist).
   7. **Combat / Encounter** (safe for strong Auto-Battle squads; slower than Reward/Wealth).
   8. **Adventure** (**AVOID by default**—time-sensitive reflex minigames perform poorly over LLM round-trips unless the user explicitly enables Adventure domains).
   9. **Boss / Respite** (mandatory progression).
4. Select the chosen Waypoint Pass using `relmouse-control-protocol` Section 4 (single-turn `move -> click` when `soft_rule: true`, or 2-turn verify-before-click when `soft_rule: false`), then click Confirm.

## 3. Card Picking Priorities (Miracles, Equations, Blessings, Curios)
Always read card text from `observe` before moving. Never blind-click.

### Miracles (on Mask Level-Up)
1. Miracles that **level up high-priority Waypoint Passes**, add **Forge/Reward/Store/Escapade** passes, or attach profitable **Beacons**.
2. Miracles that directly boost team survivability or primary damage archetype.

### Equations
1. Pick Equations whose required Paths match the active team's damage archetype (e.g., Remembrance/Destruction/Erudition/Elation/Propagation/Nihility/Hunt/Preservation).
2. Prefer Equations that already show partial or complete Path Blessing progress (indicated by the progress pips/checkmark on the card).
3. Do not over-stack unexpanded 3-star Equations late in Plane 3 if you cannot realistically gather the remaining Blessings before the final boss.

### Blessings
1. **Priority 1 — Equation Completion:** Any Blessing belonging to a Path needed to expand an unexpanded Equation (marked with an Equation badge on the card).
2. **Priority 2 — Survivability (Critical on higher Threshold Protocols):** Defensive Destruction/Preservation/Abundance/Remembrance Blessings (damage reduction, Max HP, Fighting Spirit, Shields, Action Delay on break, revive/cheat-death). Clearing slightly slower beats wiping on the Plane 3 Boss.
3. **Priority 3 — Archetype Synergy & Rarity:** Core 2-star/3-star Blessings matching the active team over off-path 3-stars.

### Forge Domains (Weighted Curio Loadout)
- Use the **Type / Path filter buttons** on the Weighted Curio equipping screen if the list is long.
- Equip Weighted Curios whose Path/Element tags match your active squad (compatible characters display an active match indicator).
- Scroll with `mouse_scroll(delta: -3)` if needed; always verify selection highlight before confirming.

## 4. Workbench of Creation (Respite / Boss Prep)
Approach the Workbench (`F`). Two primary functions:
1. **Enhance Blessings (Costs Heat — limited points, NOT Cosmic Fragments):** Spend all available Heat before the Plane 3 Boss on core damage or survivability 3-star/2-star Blessings.
2. **Overwrite Equations / Blessings (Costs Cosmic Fragments):**
   - Only Overwrite an Equation if it is completely dead for your team and cannot be expanded.
   - Only Overwrite off-path Blessings if you need 1–2 specific Path Blessings to expand a major Equation and can afford the Cosmic Fragment cost.
3. Exit cleanly with `Escape` once done.

## 5. Run Completion, Save Files & Loop Termination
1. After defeating the Plane 3 Boss, click through the completion summary screens (`visible_2d`; follow `relmouse-control-protocol` Section 4).
2. **Save File Prompt:** If the user configured a target Save File slot for Planar Ornament Extraction, overwrite that designated slot; otherwise save to an empty slot or skip overwrite if all slots are full and no slot was specified.
3. **Planar Ornament Extraction (only if user requested Relic farming):** Load the chosen Save File -> verify Trailblaze Power / Immersifiers -> enter Boss -> Auto-Battle poll -> claim -> repeat until requested run count is reached.
4. **Stop Condition:** Check weekly Synchronicity / Cyclical completion or the user's configured run cap. Halt and report final Synchronicity level and run count when complete.