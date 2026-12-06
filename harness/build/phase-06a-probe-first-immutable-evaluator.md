# Phase 06A: ADR-001 Baseline, `probe-frame`, `save_on_error`, Immutable Evaluator & `recipe-author` Skill

- **Status:** `Complete`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `docs/ADR-001-orchestration-and-recipe-factory.md`

## Objective
1. Lock `docs/ADR-001-orchestration-and-recipe-factory.md` as the permanent orchestration & recipe-factory baseline and reference it in `AGENTS.md` (<100 lines) and `GEMINI.md`.
2. Add offline PNG frame probing (`ar-probe probe-frame`) and `ar-run` `save_on_error` 20-frame ring buffer (`state/diagnostics/err_<timestamp>.png`).
3. Build immutable evaluator `SDK/eval-recipe.ps1`, synthetic PNG fixtures (`fixtures/local-test-loop/`), `verify_workspace.py` SHA-256 tamper guard, and mirrored `recipe-author` skill.

## Target File List
- `docs/ADR-001-orchestration-and-recipe-factory.md`
- `AGENTS.md`, `GEMINI.md`, `PLANS.md`, `.gitignore`
- `harness/build/phase-06a-probe-first-immutable-evaluator.md`, `harness/build-log.md`
- `src/ar-probe/` (`Cargo.toml`, `src/core.rs`, `src/main.rs`)
- `src/ar-run/` (`Cargo.toml`, `src/main.rs`)
- `contracts/ar-probe.v1.schema.json`, `contracts/checksums.sha256`
- `fixtures/local-test-loop/` (`cases.json`, `pos_active.png`, `neg_inactive.png`, `neg_wrong_color.png`)
- `SDK/eval-recipe.ps1`, `scripts/verify_workspace.py`
- `.agents/skills/recipe-author/SKILL.md`, `plugins/repo-harness-guard/skills/recipe-author/SKILL.md`

## Acceptance Criteria
1. `RUSTFLAGS="-D warnings" cargo test --workspace` (71+ existing + `probe-frame` + `save_on_error` tests) and `cargo build --release --workspace` pass with 0 warnings.
2. `ar-probe.exe`, `ar-run.exe` deployed and `SDK/catalog.ps1 --json` reports `all_ok: true` (`8/8 PASS`).
3. `SDK/eval-recipe.ps1 -Name "local-test-loop" --json` passes (`hit_rate == 1.0`, `false_positive == 0.0`, `execution_status == "PASS"`, `goal_status == "PASS"`).
4. `py -3 scripts/verify_workspace.py --strict --json` (`ok: true`, `error_count: 0`) and `git diff --check` pass.
