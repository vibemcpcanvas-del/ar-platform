# PLANS.md

Living execution plan (ExecPlan) for phased, human-gated development of `D:\ar-platform`.

## Phase Roadmap
1. **Phase 00 — Repository Foundation & Harness Integration** (`harness/build/phase-00-repository-foundation.md`)
   - Objective: Integrate `tes/` engineering harness, `.codex/config.toml`, 5 core skills, deterministic verifier, pre-commit hook, and `SDK/` integrity gates.
   - Status: `Complete`
2. **Phase 01 — Standalone GNU Tool `ar-probe`** (`harness/build/phase-01-ar-probe.md`)
   - Objective: Implement `ar-probe` (Fail-Closed window HWND, focus, normalized pixel color, and region SHA-256 observer) under `ar-posix.v1` and hexagonal isolation, deploy to `bin/ar-probe.exe`, and register contract & checksum parity.
   - Status: `Complete`
3. **Phase 02 — Pre-Flight Linter (`ar-lint`), Driver Diagnostics (`ar-drvctl`), `DryRunRecordingKernel`, and Windows Harness Alignment** (`harness/build/phase-02-lint-drvctl-and-harness.md`)
   - Objective: Align Windows `python3` Store alias handling, Tiered HITL policy, public skill hygiene, and `SDK/sync-origin.ps1` process-lock guards; implement `DryRunRecordingKernel` + Fail-Closed driver tests in `ar-posix` / `adaptive-runner-v4`; and deploy `ar-lint` and `ar-drvctl` (`6/6` catalog `PASS`).
   - Status: `Complete`
4. **Phase 03 — `ar-humanizer`, `ar-probe` Capture/DPI Hardening, Closed-Loop `ar-run`, and Minimal Control Surface** (`harness/build/phase-03-humanizer-and-closed-loop.md`)
   - Objective: Implement `ar-humanizer` (Ex-Gaussian + AR(1) $\phi=0.70$ timing, `KeyDown`/`WaitMs`/`KeyUp` dwell split, target span clamping), harden `ar-probe` (`PrintWindow` fallback, `PerMonitorV2` DPI, negative virtual-desktop coords), implement `ar-run` closed-loop orchestrator with `S9` circuit breaker, add recipe list/run commands to `adaptive-runner-v4`, and sync 8/8 binaries in `SDK/sync-origin.ps1`.
   - Status: `Complete`
5. **Phase 04 — Long-Run Soak, GDI Leak Verification, Fault Injection Rehearsal & `v2.0.0` Release Readiness** (`harness/build/phase-04-soak-and-v2-release.md`)
   - Objective: Implement `SDK/verify-soak.ps1` (1,000-call `ar-probe` GDI/memory leak check, 100-cycle `ar-run --dry-run` closed-loop soak, 3-way fault-injection rehearsal), update `README.md` for the 8-tool architecture, pass all verification gates, and pause at the HITL gate before commit/`v2.0.0` tag/push.
   - Status: `Complete`
6. **Phase 05 — 3-Layer Declarative Recipe Engine (`RecipeCore.ps1`), Sensor/FSM Contracts, ROI Calibration & Fault-Injection Regression** (`harness/build/phase-05-declarative-recipe-engine.md`)
   - Objective: Implement `ar-sensor-profile.v1` and `ar-recipe-fsm.v1` contracts, sample profile/atomic blocks (`local-test-loop`), `recipes/lib/RecipeCore.ps1` (`P0`~`P4` asymmetric debouncing & pipe dispatcher), `recipes/closed-loop-sample.ps1`, `SDK/calibrate-roi.ps1`, and `SDK/verify-recipe-fsm.ps1` (5/5 scenarios), update `README.md`, and push to `origin/main`.
   - Status: `Complete`
7. **Phase 06A — ADR-001 Baseline, Offline `probe-frame`, `save_on_error`, Immutable Evaluator (`eval-recipe.ps1`) & `recipe-author` Skill** (`harness/build/phase-06a-probe-first-immutable-evaluator.md`)
   - Objective: Lock `docs/ADR-001-orchestration-and-recipe-factory.md`, add `ar-probe probe-frame` & `ar-run` `save_on_error` ring buffer, create synthetic PNG fixtures & immutable `SDK/eval-recipe.ps1` with `verify_workspace.py` SHA-256 tamper guard, and mirror `recipe-author` skill.
   - Status: `Complete`
8. **Phase 06B — Resident Rust `statig` HSM + `ReactiveSequence` Behavior Tree (`ar-run`)** (`harness/build/phase-06b-resident-rust-bt-engine.md`)
   - Objective: Expose `lib.rs` in core crates, implement `statig` HSM (`Idle`, `ActiveSession`, `AbortedS9`) + `ReactiveSequence` Behavior Tree (`contracts/ar-recipe-bt.v1.schema.json`) + 4-tier capture fallback & `LogicalToPhysicalPointForPerMonitorDPI`, retire `recipes/lib/RecipeCore.ps1`, and verify 8/8 catalog + soak + `eval-recipe.ps1` + `verify-recipe-fsm.ps1`.
   - Status: `Complete`
9. **Phase 06C — `ADR-002` & `ROADMAP.md`, `ar-run` 3-Port Trait Boundaries & CI Fitness Guards** (`harness/build/phase-06c-port-traits-and-adr-guards.md`)
   - Objective: Lock `ADR-002` and `ROADMAP.md`, separate `ScreenCapturePort`/`ActuatorPort`/`DomainSensorPack` in `ar-run/src/ports.rs`, refactor `bt.rs` to use trait boundaries, enforce `ADR-001` SHA-256 & zero-HTTP/VLM fitness guards in `verify_workspace.py`, and verify all gates.
   - Status: `Complete`
10. **Phase 07A — First Production Target (`maple-hunter`) Strongly-Typed `DomainSensorPack` & Data Bundle** (`harness/build/phase-07a-maple-hunter-target-bundle.md`)
    - Objective: Implement `src/targets/maple-hunter` (`MapleHunterSensorPack` implementing `DomainSensorPack`), create `targets/maple-hunter/` bundle (`profiles/`, `trees/`, `sequences/`, `fixtures/`), extend `SDK/eval-recipe.ps1` and `scripts/verify_workspace.py` for target bundles & VLM-exclusion, and verify all gates.
    - Status: `Complete`
11. **Phase 07B — Trajectory-Driven Autonomous `Optimize-Loop` & Held-Out Rollback** (`harness/build/phase-07b-trajectory-optimize-loop.md`)
    - Objective: Extend `ar-run` `bt` output with `trajectory_summary`, add `fitness_score` + `bottleneck_hint` to `SDK/eval-recipe.ps1` (preserving strict `goal_status` gates), mirror `Optimize-Loop` protocol into `recipe-author` skills, demonstrate `targets/maple-hunter` optimization dry-run, and verify all gates.
    - Status: `Complete`
12. **Phase 08 — `Record-and-Compile` (`ar-record`) Demonstration Trajectory Compiler** (`harness/build/phase-08-record-and-compile.md`)
    - Objective: Implement `src/ar-record` (`ar-posix` + `ar-humanizer` + `ar-lint`, zero HTTP/VLM), compile synthetic demo recordings into `>= 35ms` dwell-normalized 2–4s `ActionSequenceV1` blocks + `ar-recipe-bt.v1` `ReactiveSequence` subtree, register schema/manifest/deploy/9-tool `catalog.ps1` & `sync-origin.ps1`, and verify E2E with 8s `maple-hunter` demo recording.
    - Status: `Complete`
13. **Phase 09 — Lara 4-Build Hunting Architecture & `maple-hunter.live` Upgrade** (`harness/build/phase-09-lara-builds-and-sensor-upgrade.md`)
    - Objective: Add Lara 4-build HSM modes & state-local timers/guards (`loot_elapsed_ms`, `non_move_streak`, `river_mount_cooldown_until_ms`, `wind_river_guard_until_ms`, `portal_jump_detected`), `halt()` directional key release in `ar-run`, `(player_x, player_y)` + periodic timers in `MapleHunterSensorPack`, optional `minimap_xy` build metadata extraction in `ar-record`, 7 `lara_*.json` atomic blocks, and `maple-hunter.live` profile/tree.
    - Status: `Complete`
