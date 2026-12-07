# Phase 06C: `ADR-002` & `ROADMAP.md`, `ar-run` 3-Port Trait Boundaries & CI Fitness Guards

- **Status:** `Complete`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `docs/ADR-001-orchestration-and-recipe-factory.md`, `docs/ADR-002-target-boundaries-and-rule-of-three.md`

## Objective
1. Lock `docs/ADR-002-target-boundaries-and-rule-of-three.md` and `docs/ROADMAP.md` without modifying `ADR-001`.
2. Separate `ar-run` external boundaries into `ScreenCapturePort`, `ActuatorPort`, and `DomainSensorPack` (`src/ar-run/src/ports.rs`) and refactor `src/ar-run/src/bt.rs` to execute strictly through those traits.
3. Add ADR fitness guards to `scripts/verify_workspace.py --strict`: `ADR-001` SHA-256 immutability, zero-HTTP/zero-VLM static check on `src/ar-run/`, and schema/evaluator/fixture checksum parity.

## Target File List
- `docs/ADR-002-target-boundaries-and-rule-of-three.md`, `docs/ROADMAP.md`
- `AGENTS.md` (<100 lines), `GEMINI.md`, `PLANS.md`
- `harness/build/phase-06c-port-traits-and-adr-guards.md`, `harness/build-log.md`
- `src/ar-run/src/ports.rs`, `src/ar-run/src/bt.rs`, `src/ar-run/src/main.rs`
- `scripts/verify_workspace.py`, `contracts/checksums.sha256`

## Acceptance Criteria
1. `RUSTFLAGS="-D warnings" cargo test --workspace` (76+ existing + 3-port trait mocking tests) and `cargo build --release --workspace` pass with 0 warnings.
2. `SDK/catalog.ps1 --json` (`8/8 PASS`), `SDK/verify-recipe-fsm.ps1 --json` (`5/5 PASS`), and `SDK/eval-recipe.ps1 -Name local-test-loop --json` (`execution_status: PASS`, `goal_status: PASS`) pass.
3. `py -3 scripts/verify_workspace.py --strict --json` (`ok: true`, `error_count: 0`) and `git diff --check` pass.
