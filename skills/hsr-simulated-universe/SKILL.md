---
name: hsr-simulated-universe
description: Automation playbook for Classic Simulated Universe Worlds and permanent expansions (Swarm Disaster, Gold and Gears, Unknowable Domain) using relmouse-mcp.
---

# HSR Simulated Universe & Expansions Playbook

Use alongside `relmouse-control-protocol` and `hsr-navigation-and-combat`. Determine which sub-mode is active from the entry screen before executing.

## 1. Classic Simulated Universe (Worlds 3–9)
### Run Start
1. Select the user-specified World and Difficulty.
2. Pick the user-specified **Path** (e.g., Hunt, Remembrance, Nihility, Destruction, Elation, Preservation, Abundance, Propagation, Erudition).
3. At the initial Herta dialogue / starting bonus: prefer **Curio** or **Blessing of chosen Path** unless configured otherwise.

### Domain Navigation
- **Red Portals:** Combat / Elite / Boss. Fight all mandatory enemies to unlock exit portals.
- **Blue Portals:** Occurrence / Transaction. Prefer Blue portals on farming runs to clear faster unless you need Blessings for Path Resonance thresholds.
- **Path Resonance Thresholds:** Aim to hit **3** (unlock Resonance), **6** (1st Resonance Formation), and **10** (2nd Resonance Formation) Blessings of your chosen Path first. Auto-Battle triggers Path Resonance (`R`) automatically once unlocked.

### Multi-Option Occurrence Dialogues
- Read all visible choices carefully.
- If a scrollbar appears on the dialogue option stack, emit `act([mouse_scroll(delta: -3)])` -> `observe` to reveal hidden lower options before choosing.
- Avoid options that inflict negative Curios or drain HP below 30% right before an Elite/Boss unless a Curio requires it.

### Respite Domain Routine
1. **Healing / Revive Device:** Interact (`F`) if any ally is dead or below 70% HP.
2. **Downloader Terminal:** Interact (`F`) if a needed roster swap/backup character hasn't been downloaded yet.
3. **Herta's Store:** Interact (`F`):
   - Typical costs: random Blessing (`80` Cosmic Fragments), random Curio (`120` Cosmic Fragments), Enhance Blessing (scales by rarity).
   - Early/Mid Respite: buy Curios or Blessings to hit Path Resonance thresholds (`6`/`10`).
   - Final Respite before Boss: spend remaining Cosmic Fragments enhancing your highest-impact Path Blessings.

### Weekly Score & Immersion Cap Check
- At run completion, check the **Weekly Point Score** (max cap resets Monday 04:00 server time).
- **Do NOT claim Immersion Rewards** (spends Trailblaze Power / Immersifiers) unless the user explicitly instructed Planar farming for that specific World.
- Stop automatically once the Weekly Point cap or user-specified run count is reached.

---

## 2. Board-Based Expansions (Swarm Disaster & Gold and Gears)
These modes replace linear portals with a **2D Plane Map** (`visible_2d`) navigated tile-by-tile between 3D rooms:
1. **Domain Tile Selection:** Hover and inspect adjacent unlocked tiles on the Plane board before moving. Prioritize `Reward` -> `Transaction` -> `Occurrence` -> `Combat` (avoid `Adventure` unless enabled).
2. **Audience Dice / Custom Dice:**
   - Before moving to the next tile, roll the Dice when prompted (`visible_2d`; click Roll following `relmouse-control-protocol` Section 4).
   - Read the rolled Dice face effect and click the valid highlighted target tile if the die requires choosing a tile, then click Confirm.
   - Watch the **Countdown** counter (top-left): avoid going deep into negative **Planar Disarray** unless running a specific Disarray-scaling strategy.
3. **Gold and Gears Cognition Value:** If the user is farming a specific chapter unlock, keep Cognition Value within the target range shown on the top gauge when choosing Occurrence/Beacon options.

---

## 3. Unknowable Domain (Scepters & Components)
Unknowable Domain replaces Path Resonance and Blessings with **Extrapolation Alignments**, **Scepters** (up to 3 simultaneous, Tiers 1–3), and **Components** (Hexagonal & Circular slots):
1. **Extrapolation Alignment (Run Start):** Pick the alignment matching the active team (`Ultimate`, `DoT`, `Follow-up Attack`, or `Break`).
2. **Enable Auto-Insertion Immediately:**
   - Open the Scepter/Component management screen (top-left button when in a domain or right after receiving the first Scepter).
   - Verify **Auto-Insertion / Smart Insertion** (top-right toggle) is **ON** so newly acquired Components slot automatically without tedious manual dragging.
3. **Scepter & Component Picking:**
   - Prefer **Bounce** or **AoE** Scepters matching your team's Alignment (avoid Single-Target/Focus Scepters outside Break teams).
   - Prioritize **SPD** and **Charge Efficiency** Components plus team buff/debuff/Action Advance Components over raw Amplification penalties that delay Scepter turns.
4. **Domain Priority:** `Wealth` (Cosmic Fragments for Component Overwrite/Synthesis) -> `Reward` -> `Store` -> `Occurrence` -> `Encounter/Combat` (avoid `Adventure` by default).
5. **Workbench:** Prioritize **Component Synthesis** (combining duplicates into Tier 2/3) and **Scepter Tier Upgrades** before spending Cosmic Fragments on rerolls.