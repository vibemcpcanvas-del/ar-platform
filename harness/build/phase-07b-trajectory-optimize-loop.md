# Phase 07B — Trajectory-Driven Autonomous `Optimize-Loop` & Held-Out Rollback

- **Status:** `Complete`
- **Governing Specs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `docs/ADR-001-orchestration-and-recipe-factory.md`, `docs/ADR-002-target-boundaries-and-rule-of-three.md`, `docs/ROADMAP.md`

## Scope
1. **`ar-run` Trajectory Metrics (`src/ar-run/src/bt.rs`):**
   - Add `trajectory_summary` to `BtRunReport` (backward-compatible extension):
     - `node_activations`: per-node execution counts (`BTreeMap<String, u32>`).
     - `preemptions`: total preemption / interrupt count (`u32`).
     - `resource_gap_ticks`: cumulative ticks where `summon_a_expired` or `summon_b_expired` (or `skill_due`) remained `true` unaddressed.
     - `idle_patrol_ticks`: ticks spent patrolling without addressing expired resources.
     - `max_preemption_ticks`: worst-case tick latency from threat/modal/rune/interrupt assertion to preemption handling.
   - Add unit test in `src/ar-run` proving `resource_gap_ticks > 0` when expired summons are neglected and `resource_gap_ticks` decreases after tuning cooldown/priority.
2. **Immutable Evaluator Fitness Scoring (`SDK/eval-recipe.ps1`):**
   - Compute deterministic `fitness_score` (`0.0..=100.0`) and `bottleneck_hint` from `trajectory_summary` without relaxing `goal_status == "PASS"` criteria (`hit_rate == 1.0`, `false_positive == 0.0`, `schema_lint`, `dryRunOk`).
   - Update `SDK/eval-recipe.ps1` SHA-256 in `contracts/checksums.sha256`.
3. **Mirrored `recipe-author` `Optimize-Loop` Protocol:**
   - Update `.agents/skills/recipe-author/SKILL.md` and `plugins/repo-harness-guard/skills/recipe-author/SKILL.md` identically with Hard Stop immutable oracle lock, max 5-round local edits from `trajectory_summary`/`bottleneck_hint`, and immediate held-out rollback.
   - Demonstrate an `Optimize-Loop` dry-run on `targets/maple-hunter` (suboptimal cooldown candidate -> `eval-recipe.ps1` trajectory diagnosis -> tuned cooldown -> `fitness_score` increase + `goal_status: PASS`).

## Verification Gate (Red -> Green -> Parity)
- `RUSTFLAGS="-D warnings" cargo test --workspace` (0 failed, 0 warnings)
- `RUSTFLAGS="-D warnings" cargo build --release --workspace` (0 warnings)
- `src\ar-run\deploy.ps1` & `SDK/catalog.ps1 --json` (8/8 `PASS`)
- `SDK/eval-recipe.ps1 -Name "local-test-loop" --json` (`PASS`)
- `SDK/eval-recipe.ps1 -Name "maple-hunter" --json` (`execution_status: PASS`, `goal_status: PASS`, `fitness_score` present)
- `py -3 scripts/verify_workspace.py --strict --json` (`ok: true`, `error_count: 0`)
- `git diff --check` (exit 0)
