# Phase 07A: First Production Target (`maple-hunter`) Strongly-Typed `DomainSensorPack` & Data Bundle

- **Status:** `Complete`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `docs/ADR-001-orchestration-and-recipe-factory.md`, `docs/ADR-002-target-boundaries-and-rule-of-three.md`, `docs/ROADMAP.md`

## Objective
Implement the first production target `maple-hunter` under `ADR-002` boundaries:
- Strongly-typed `MapleHunterSensorPack` (`src/targets/maple-hunter`) depending solely on `ar-run` and `ar-posix` (zero HTTP/VLM linkage).
- Isolated data bundle (`targets/maple-hunter/`) containing `profiles/`, `trees/`, `sequences/` (`ar-lint.exe` verified), and synthetic PNG `fixtures/`.
- Bundle-aware `SDK/eval-recipe.ps1` and `scripts/verify_workspace.py` (`targets/*/fixtures/cases.json` parity & `src/targets/*` VLM-exclusion).

## Target File List
- `PLANS.md`, `harness/build/phase-07a-maple-hunter-target-bundle.md`, `harness/build-log.md`
- `src/Cargo.toml`, `src/ar-run/src/lib.rs`, `src/ar-run/src/ports.rs`, `src/ar-run/src/main.rs`
- `src/targets/maple-hunter/Cargo.toml`, `src/targets/maple-hunter/src/lib.rs`
- `targets/maple-hunter/profiles/maple-hunter.profile.json`
- `targets/maple-hunter/trees/maple-hunter.bt.json`
- `targets/maple-hunter/sequences/{patrol_right.json,patrol_left.json,deploy_summon_a.json,deploy_summon_b.json}`
- `targets/maple-hunter/fixtures/{cases.json,*.png}`
- `SDK/eval-recipe.ps1`, `scripts/verify_workspace.py`, `contracts/checksums.sha256`

## Acceptance Criteria
1. `RUSTFLAGS="-D warnings" cargo test --workspace` (78+ existing + `maple-hunter` `DomainSensorPack` unit tests) and `cargo build --release --workspace` pass with 0 warnings.
2. `SDK/catalog.ps1 --json` (`8/8 PASS`), `SDK/eval-recipe.ps1 -Name local-test-loop --json` (`PASS`), `SDK/eval-recipe.ps1 -Name maple-hunter --json` (`execution_status: PASS`, `goal_status: PASS`, `hit_rate: 1`, `false_positive: 0`) pass.
3. `py -3 scripts/verify_workspace.py --strict --json` (`ok: true`, `error_count: 0`) and `git diff --check` pass.
