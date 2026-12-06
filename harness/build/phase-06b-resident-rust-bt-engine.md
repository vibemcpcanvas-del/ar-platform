# Phase 06B: Resident Rust `statig` HSM + Reactive Behavior Tree Engine (`ar-run`)

- **Status:** `Complete`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `docs/ADR-001-orchestration-and-recipe-factory.md`

## Objective
1. Expose `lib.rs` in `ar-probe`, `ar-humanizer`, `ar-lint`, `ar-drvctl`, and `adaptive-runner-v4` (`ar-sh` library surface) while preserving `ar-posix.v1` CLI compatibility.
2. Promote `ar-run` into a single resident Rust engine using `statig` HSM (`Idle`, `ActiveSession::{Calibrating, Armed, Running, PausedHitl}`, `AbortedS9`) — unconditionally resetting to `Idle` on restart — and a `ReactiveSequence` Behavior Tree (`contracts/ar-recipe-bt.v1.schema.json`).
3. Implement 4-tier capture fallback (`WgcFramePool` -> `PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT)` -> `PrintWindow(PW_CLIENTONLY)` -> RAII `BitBlt`) + `LogicalToPhysicalPointForPerMonitorDPI` + negative virtual desktop `MOUSE_VIRTUAL_DESKTOP` mapping tests.
4. Retire `recipes/lib/RecipeCore.ps1` and migrate `recipes/closed-loop-sample.ps1`, `SDK/eval-recipe.ps1`, and `SDK/verify-recipe-fsm.ps1` to `bin/ar-run.exe bt --profile ... --tree ...`.

## Target File List
- `PLANS.md`, `harness/build/phase-06b-resident-rust-bt-engine.md`, `harness/build-log.md`
- `contracts/ar-recipe-bt.v1.schema.json`, `contracts/profiles/local-test-loop.bt.json`, `contracts/checksums.sha256`
- `src/ar-probe/` (`Cargo.toml`, `src/lib.rs`, `src/core.rs`, `src/win32.rs`, `src/main.rs`)
- `src/ar-humanizer/` (`src/lib.rs`, `src/core.rs`, `src/main.rs`)
- `src/ar-lint/` (`src/lib.rs`, `src/main.rs`)
- `src/ar-drvctl/` (`src/lib.rs`, `src/main.rs`)
- `src/adaptive-runner-v4/src-tauri/` (`src/lib.rs`, `src/ar_sh_lib.rs` or re-export)
- `src/ar-run/` (`Cargo.toml`, `src/hsm.rs`, `src/bt.rs`, `src/main.rs`)
- `recipes/closed-loop-sample.ps1`, delete `recipes/lib/RecipeCore.ps1`
- `SDK/eval-recipe.ps1`, `SDK/verify-recipe-fsm.ps1`

## Acceptance Criteria
1. `RUSTFLAGS="-D warnings" cargo test --workspace` (73+ existing + `statig` HSM preemption + `ReactiveSequence` cancellation + negative virtual desktop + 4-tier capture fallback) and `cargo build --release --workspace` pass with 0 warnings.
2. `SDK/catalog.ps1 --json` (`8/8 PASS`), `SDK/verify-soak.ps1`, `SDK/verify-recipe-fsm.ps1 --json` (`5/5 PASS`), `SDK/eval-recipe.ps1 -Name local-test-loop --json` (`execution_status: PASS`, `goal_status: PASS`), `py -3 scripts/verify_workspace.py --strict --json`, and `git diff --check` all pass.
