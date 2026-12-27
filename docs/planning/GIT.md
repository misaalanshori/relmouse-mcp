## Appendix B: Git Rules and Atomic Commits (History Preservation)

Git history in `relmouse-mcp` is an executable audit log, not a throwaway save slot. Every commit must preserve enough clarity and granularity that `git log`, `git blame`, `git bisect`, and `git revert` work cleanly months later—even when most of the code is authored by AI agents.

---

### B.1 Core Doctrine: Atomic, Green, and Immutable

Two non-negotiable rules govern the repository:

1. **Every commit on `main` is atomic and green.** Each commit encapsulates exactly one cohesive logical change, compiles cleanly (`cargo check --all-targets`), passes the full test suite (`cargo test --all-targets`), and contains zero stubs, placeholders, or leftover debug code.
2. **Published history is immutable.** Once commits are pushed to `main` (or any shared branch), they are permanent historical record. Mistakes are corrected forward with new commits or `git revert`, never erased by rewriting history.

---

### B.2 Atomic Commit Boundaries

An atomic commit can be reviewed, understood, cherry-picked, or reverted as a single unit without dragging unrelated subsystems along with it.

| Good Atomic Commit | Bad Bundled / Broken Commit | Why It Matters |
| --- | --- | --- |
| `feat(planner): implement asymmetric minimum-jerk arc-length sampler` (includes its contract tests in `tests/planner_invariants.rs`) | `feat: implement planner, validator, and windows SendInput` | A multi-subsystem mega-commit makes `git bisect` useless and prevents reverting one broken layer cleanly |
| `refactor(planner): extract overshoot generator into planner/overshoot.rs` (zero behavior change) | Splitting `planner/sampler.rs` *and* tweaking `fast` profile constants in the same commit | Mixing file moves/refactors with behavior tweaks ruins `git blame` and hides subtle regressions inside large diffs |
| `fix(os): recover original EPP state from epp_backup.json after crash` (includes regression test) | `fix: misc fixes` touching `os/epp.rs`, `skills/hsr-currency-wars/SKILL.md`, and `Cargo.toml` | Unrelated edits muddle rollback boundaries and make post-mortem debugging slow |
| `docs(skills): add Currency Wars 3-turn drag anti-sell rules` | Bundling skill playbook edits into a Rust `timeline/validator.rs` commit | Prompt/skill iterations should remain independently revertible from binary code |

#### Mandatory Separation Rules

* **Tests travel with the behavior they verify:** Never push an intentionally red "test only" commit to `main` followed by an implementation commit. Run the TDD red-then-green cycle locally, then commit the contract test and its passing implementation together as one green atomic commit.
* **Pure refactors get their own commit:** Structural cleanups—such as decomposing a growing module well before the 1,600-line file ceiling, renaming types, or moving files—must not alter observable behavior and must pass the existing test suite untouched.
* **Dependency & tooling bumps get their own commit:** `Cargo.toml` / `Cargo.lock` upgrades (e.g., bumping `rmcp` or `windows`) are isolated from feature code so breakage from an upstream crate update is immediately identifiable.

---

### B.3 History Preservation & Non-Destructive Workflows

AI coding agents frequently reach for destructive Git commands when recovering from errors. Enforce these hard boundaries:

1. **Never rewrite published history:**
* `git push --force`, `git push -f`, `git rebase`, `git commit --amend`, and `git reset --hard` are **strictly forbidden** on `main` or any commit already pushed to a shared remote.


2. **Revert forward instead of deleting commits:**
* If a pushed commit introduces a defect or regression, undo it with `git revert <sha>` (preserving the original commit, the failure context, and the rollback in history).


3. **Preserve atomic commits during merges (no blind milestone squashing):**
* Do **not** collapse a multi-commit milestone into a single giant squash commit when merging into `main`; doing so erases the atomic boundaries that make `git bisect` and selective `git revert` possible.
* Merge clean feature branches via fast-forward (`git merge --ff-only`) or a standard non-fast-forward merge commit (`git merge --no-ff`) so every atomic commit survives intact.
* Local interactive squashing (`git rebase -i`) is permitted **only** on unpushed local scratch commits (e.g., folding a local typo fix into the unpushed atomic commit it belongs to), never to flatten distinct logical changes into one commit.


4. **Protect working-tree state before risky operations:**
* Never run `git checkout -- .`, `git restore .`, `git reset --hard`, or `git clean -fdx` blindly. Always inspect `git status` first, and if experimenting on a local unpushed branch, create a lightweight recovery ref (e.g., `git branch backup/pre-cleanup`) before rewriting local commits—remembering `git reflog` only protects committed states, not uncommitted working-tree edits.


5. **Personal unshared PR branches only:**
* If an unshared personal feature branch requires pushing after a local cleanup, use `git push --force-with-lease`—never bare `--force`, and never against `main`.



---

### B.4 Staging Discipline & Commit Message Contract

#### Explicit Staging Only

Never run blind `git add -A` or `git add .` when modifying a subset of files or when untracked traces, screenshots, or local test scripts may exist in the workspace.

* Stage explicit paths (`git add src/os/epp.rs tests/epp_recovery.rs`) or split mixed hunks in the same file with `git add -p`.
* Always inspect `git diff --cached --stat` (and `git diff --cached` for non-trivial changes) before committing to verify zero unintended files, temporary logs, or loosened test assertions snuck into the index.

#### Commit Message Format

Follow Conventional Commits with repository-locked scopes:

```text
<type>(<scope>): <imperative summary, max 72 chars, no trailing period>

<optional body wrapped at 72 chars explaining WHY the change was made,
any architectural trade-offs, and any sanctioned contract replacement
named by the brief per Appendix A.2>

```

* **Allowed `<type>`:** `feat`, `fix`, `refactor`, `test`, `docs`, `perf`, `build`, `chore`, `revert`.
* **Allowed `<scope>`:** `planner`, `timeline`, `scheduler`, `backend`, `os`, `mcp`, `calibrate`, `skills`, `tools`, `repo`.

**Example (including sanctioned contract replacement traceability from Appendix A.2):**

```text
feat(timeline): extend cross-sequence drag TTL to 25 seconds

Slow VLM vision turns during Currency Wars board verification
occasionally hit the initial 20 s watchdog before Turn 3 could issue
mouse_button(up).

Contract delta (sanctioned by brief):
- Replaced drag watchdog default timeout from 20_000 ms to 25_000 ms
- Updated tests/drag_ttl_lifecycle.rs to assert the 25_000 ms boundary

```

---

### B.5 Repository Hygiene, Line Endings & Ignored Artifacts

History stays clean only when line-ending churn and generated artifacts are blocked at the repository root on Commit 1:

* **`.gitattributes` (Mandatory Unix `LF` Enforcement):**
Even though `relmouse-mcp` targets Windows, every text file in the repository uses Unix `LF` line endings so Windows/WSL editors never pollute diffs with whole-file `CRLF` rewrites:
```gitattributes
* text=auto eol=lf
*.rs text eol=lf
*.toml text eol=lf
*.md text eol=lf
*.json text eol=lf
*.py text eol=lf

```


* **`.gitignore` (No Binary/Trace/Secret Bloat in Git History):**
Explicitly ignore:
* Rust build artifacts (`target/`)
* Offline dry-run and calibration dumps (`traces/`, `*.csv`, `*.jsonl`, `calibration_frames/`, `*.png`, `*.jpg`)
* Runtime state & local secrets (`epp_backup.json`, `*.token`, `.env`, `.env.*`)
* Editor and OS scratch files (`.vscode/`, `.idea/`, `Thumbs.db`, `*.swp`)



---

### B.6 Agent Pre-Commit Loop & Banned Git Anti-Patterns

#### Mandatory 5-Step Pre-Commit Sequence

Before creating any commit, execute in order:

1. `git status` — confirm only expected files are modified or untracked.
2. `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --all-targets` — confirm formatting, lints, and all contract tests are green.
3. `git add <explicit paths>` — stage strictly the files belonging to this single atomic change.
4. `git diff --cached --stat` (plus `git diff --cached -- tests/` to audit against assertion erosion per Appendix A.4) — verify scope integrity.
5. `git commit -m "..."` (or `-F -` via heredoc for multi-line bodies) — commit with clear type, scope, and rationale.

#### Anti-Patterns Explicitly Banned

* **Blind `git add -A` / `git add .`:** Sweeps temporary test scripts (`test_sendinput.py`), trace CSVs, or unrelated edits into permanent history.
* **Mega-Commits & "Checkpoint" Spam:** Committing an entire milestone at once, or pushing sequences of `wip`, `fix`, `fix2`, `actually fix` onto `main`.
* **Mixed Refactor + Behavior Commits:** Moving functions or splitting files in the same commit that changes trajectory math or validator logic.
* **History Erasure on `main`:** Any `git push --force`, `git reset`, or rebase rewriting published commits.
* **Hook Bypassing:** Passing `--no-verify` to skip pre-commit formatting, lint, or test checks.
* **Committing Broken Intermediate States:** Pushing a commit that fails `cargo check` or `cargo test` with the promise of "fixing it in the next commit."