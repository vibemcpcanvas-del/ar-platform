# Phase 05: 3-Layer Declarative Recipe Engine (`RecipeCore.ps1`), Sensor/FSM Contracts, ROI Calibration & Fault-Injection Regression

- **Status:** `Complete`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `enforce-data-contract`, `verify-agent-evals`, `govern-release-parity`

## Objective
Build the 3-layer declarative recipe architecture separating environment sensor profiles (`ar-sensor-profile.v1`), priority FSM policy (`ar-recipe-fsm.v1`), and reusable Fail-Closed runtime (`recipes/lib/RecipeCore.ps1`), together with atomic sequence blocks, ROI calibration helper, and 5-scenario fault-injection regression tests.

## Target File List
- `.gitignore`, `PLANS.md`, `README.md`
- `harness/build/phase-05-declarative-recipe-engine.md`, `harness/build-log.md`
- `contracts/ar-sensor-profile.v1.schema.json`
- `contracts/ar-recipe-fsm.v1.schema.json`
- `contracts/profiles/local-test-loop.profile.json`
- `contracts/profiles/local-test-loop.fsm.json`
- `state/sequences/local-test-loop/nav_move_right.json`
- `state/sequences/local-test-loop/nav_move_left.json`
- `state/sequences/local-test-loop/nav_unstuck_jump.json`
- `state/sequences/local-test-loop/deploy_periodic_skill.json`
- `recipes/lib/RecipeCore.ps1`
- `recipes/closed-loop-sample.ps1`
- `SDK/calibrate-roi.ps1`
- `SDK/verify-recipe-fsm.ps1`

## Acceptance Criteria
1. All sample atomic sequence blocks pass `bin/ar-lint.exe` (`exit 0`).
2. `SDK/verify-recipe-fsm.ps1` passes **5/5** regression scenarios (`all_ok: true`):
   - `P4` boundary patrol + `ar-humanizer | ar-lint | ar-run` pipe with dwell `>= 35 ms`.
   - `P0` 0-tick focus loss -> immediate `S9` halt (`retries = 0`).
   - `P1 > P3` preemption (3-tick rune/threat preempts periodic skill deploy -> HITL pause, zero auto-CAPTCHA).
   - `P2` 3-cycle stuck -> max 2 unstuck attempts -> `S9` circuit breaker lock.
   - 1-tick transient noise ignored -> steady `P4` patrol preserved.
3. `RUSTFLAGS="-D warnings" cargo test --workspace` (71+ passed, 0 warnings), `SDK/catalog.ps1 --json` (`8/8 PASS`), `py -3 scripts/verify_workspace.py --strict --json`, and `git diff --check` pass.
4. Record Phase 05 evidence in `harness/build-log.md` and push to `origin/main`.
