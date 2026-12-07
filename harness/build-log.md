# Build Log

Source of truth for observed implementation progress and verification evidence. Append-only.

## Phase Summary

| Phase | Status | Branch | Started | Completed | Evidence | Blockers |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| Phase 00 — Repository Foundation & Harness Integration | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `verify_workspace.py --strict --json` ok=true (0 errors); `git diff --check` exit 0; `cargo test --workspace` 49 passed / 0 warnings; `cargo build --release --workspace` 0 warnings; `SDK/catalog.ps1 --json` all_ok=true (3/3 PASS) | None |
| Phase 01 — Standalone GNU Tool `ar-probe` | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 55 passed / 0 warnings (`ar-probe`: 6); `cargo build --release --workspace` 0 warnings; `deploy.ps1` sha256=`fc03606537c7b4737db519041f7ba1044598088b29baeee0bbeef27565b4fcbe`; `SDK/catalog.ps1 --json` all_ok=true (4/4 PASS); `verify_workspace.py --strict --json` ok=true; `git diff --check` exit 0 | None |
| Phase 02 — `ar-lint`, `ar-drvctl`, `DryRunRecordingKernel` & Windows Harness | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 64 passed / 0 warnings (`ar-lint`: 4, `ar-drvctl`: 3, `ar-posix`: 7, `adaptive-runner-v4`: 30); `cargo build --release --workspace` 0 warnings; `deploy.ps1` `ar-lint` sha256=`e1f3f1308f7fa2491512eaa1e8e57ab596955ff30bc35cf28a559a62ba8ebe0a`, `ar-drvctl` sha256=`dca2f01a0ea463a3378cc8753b101a1645e5f019d8711372002e3a8444d8c662`; `SDK/catalog.ps1 --json` all_ok=true (6/6 PASS); `verify_workspace.py --strict --json` ok=true; `git diff --check` exit 0 | None |
| Phase 03 — `ar-humanizer`, `ar-probe` Hardening, `ar-run` & Control Surface | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 71 passed / 0 warnings (`ar-humanizer`: 2, `ar-run`: 4, `ar-probe`: 7); `cargo build --release --workspace` 0 warnings; `deploy.ps1` `ar-humanizer` sha256=`968c700ebd30265d695b6fef51059bfaef3558cd3e3d85750662bfbea659319e`, `ar-run` sha256=`6ba870b3012f705e72ce2f166c787f08ef31f42bf8d8f52f01462811073250bf`, `ar-probe` sha256=`814ce9b960b891c1c2f591c1e15a79966589dac572bc14aa3c08fa53dd1a5e43`, `ar-lint` sha256=`7bf5818fbbcaccaaa83124386875536b78db1acb5334bb915db66b847640cf87`; `SDK/catalog.ps1 --json` all_ok=true (8/8 PASS); `verify_workspace.py --strict --json` ok=true; `git diff --check` exit 0 | None |
| Phase 04 — Long-Run Soak, Fault Injection & `v2.0.0` Release Readiness | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 71 passed / 0 warnings; `cargo build --release --workspace` 0 warnings; `SDK/catalog.ps1 --json` all_ok=true (8/8 PASS); `SDK/verify-soak.ps1` all_ok=true (1,000-call `ar-probe` gdi_delta=-2 / mem_delta_mb=-0.5273 / failures=0; 100-cycle closed-loop failures=0 / min_dwell_ms=35; fault_injection 3/3 PASS); `verify_workspace.py --strict --json` ok=true; `git diff --check` exit 0 | None |
| Phase 05 — 3-Layer Declarative Recipe Engine & FSM Regression | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `SDK/verify-recipe-fsm.ps1 --json` all_ok=true (5/5 scenarios + roi_calibration PASS); 4 atomic blocks `ar-lint.exe` PASS; `cargo test --workspace` 71 passed / 0 warnings; `SDK/catalog.ps1 --json` all_ok=true (8/8 PASS); `verify_workspace.py --strict --json` ok=true; `git diff --check` exit 0 | None |
| Phase 06A — ADR-001 Baseline, `probe-frame`, `save_on_error` & Immutable Evaluator | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 73 passed / 0 warnings (`ar-probe`: 8, `ar-run`: 5); `cargo build --release --workspace` 0 warnings; `ar-probe` sha256=`cb91ed9e7d4ab9df16f14e1442a943f2eb214c20a91c011aa31afab17f2054fa`, `ar-run` sha256=`1950b210bc8baef02fff1a2ca1f50756204fe6573ea65e57d9604cc07f3e58a8`; `SDK/catalog.ps1 --json` all_ok=true (8/8 PASS); `SDK/eval-recipe.ps1 -Name local-test-loop --json` execution_status=PASS / goal_status=PASS (hit_rate=1, false_positive=0); `verify_workspace.py --strict --json` ok=true; `git diff --check` exit 0 | None |
| Phase 06B — Resident Rust `statig` HSM + `ReactiveSequence` BT (`ar-run`) | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 76 passed / 0 warnings (`ar-probe`: 9, `ar-run`: 7); `cargo build --release --workspace` 0 warnings; `SDK/catalog.ps1 --json` all_ok=true (8/8 PASS); `SDK/verify-soak.ps1 -Json` all_ok=true (gdi_delta=-1, mem_delta_mb=-0.3203, 100/100 cycles); `SDK/verify-recipe-fsm.ps1 --json` all_ok=true (5/5 PASS); `SDK/eval-recipe.ps1 -Name local-test-loop --json` execution_status=PASS / goal_status=PASS; `verify_workspace.py --strict --json` ok=true; `git diff --check` exit 0 | None |
| Phase 06C — `ADR-002`, `ROADMAP.md`, 3-Port Traits & ADR Fitness Guards | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 78 passed / 0 warnings (`ar-run`: 9 incl. 3-port mocking); `cargo build --release --workspace` 0 warnings; `ar-run` sha256=`4ba2ff1d2ec66ef5f1cfd2c5d81c7dd13cf3e0f6a5bff8ab835fbe9fb7796277`; `SDK/catalog.ps1 --json` all_ok=true (8/8 PASS); `SDK/verify-recipe-fsm.ps1 --json` all_ok=true (5/5 PASS); `SDK/eval-recipe.ps1 -Name local-test-loop --json` execution_status=PASS / goal_status=PASS; `verify_workspace.py --strict --json` ok=true (ADR-001/schema/VLM-isolation guards); `git diff --check` exit 0 | None |
| Phase 07A — First Production Target (`maple-hunter`) `DomainSensorPack` & Bundle | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 0 failed / 0 warnings (`maple-hunter`: 3, `ar-run`: 9); `cargo build --release --workspace` 0 warnings; `ar-run` sha256=`4f39646e0a5c2cae003a73184e28bdd104005cfeb7790bc7c9c7ba262750dc1e`; `SDK/catalog.ps1 --json` all_ok=true (8/8 PASS); `SDK/eval-recipe.ps1 -Name local-test-loop --json` execution_status=PASS / goal_status=PASS; `SDK/eval-recipe.ps1 -Name maple-hunter --json` execution_status=PASS / goal_status=PASS (hit_rate=1, false_positive=0, 4/4 sequences lint PASS); `verify_workspace.py --strict --json` ok=true (0 errors, 0 warnings); `git diff --check` exit 0 | None |
| Phase 07B — Trajectory-Driven Autonomous `Optimize-Loop` & Held-Out Rollback | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 0 failed / 0 warnings (`ar-run`: 10 incl. `trajectory_summary` gap-reduction test); `cargo build --release --workspace` 0 warnings; `ar-run` sha256=`6ab06b0a4151433c3749996a028196398e57bac6fbfcff67fd718e6842b4238a`; `SDK/catalog.ps1 --json` all_ok=true (8/8 PASS); `SDK/eval-recipe.ps1 -Name local-test-loop --json` PASS (`fitness_score: 81`); `SDK/eval-recipe.ps1 -Name maple-hunter --json` Optimize-Loop Round 0 (`fitness_score: 81`, `resource_gap_ticks: 3`) -> Round 1 (`fitness_score: 99`, `resource_gap_ticks: 0`, `goal_status: PASS`); `verify_workspace.py --strict --json` ok=true (0 errors); `git diff --check` exit 0 | None |
| Phase 08 — `Record-and-Compile` (`ar-record`) Demonstration Trajectory Compiler | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 0 failed / 0 warnings (`ar-record`: 2); `cargo build --release --workspace` 0 warnings; `ar-record` sha256=`a2ecd3788a2ad0e521ac17b56e5db6bd35ca0075532a0815d9a0a29de0b2f8f2`; `SDK/catalog.ps1 --json` all_ok=true (**9/9 PASS**); 8s `demo_recording.json` -> 3 blocks (`min_dwell_ms: 56`, `dwell_clamped_count: 3`, `ar-lint` 3/3 PASS); `SDK/eval-recipe.ps1 -Name maple-hunter --json` PASS (`fitness_score: 99`); `verify_workspace.py --strict --json` ok=true (0 errors); `git diff --check` exit 0 | None |
| Phase 09 — Lara 4-Build Hunting Architecture & `maple-hunter.live` Upgrade | `Complete` | `main` | 2026-12-07 | 2026-12-07 | `cargo test --workspace` 0 failed / 0 warnings (`ar-run`: 11, `ar-record`: 3, `maple-hunter`: 4); `cargo build --release --workspace` 0 warnings; `ar-run` sha256=`9b5eb3d9e6527f25d8a847b720f2265375c91b0cf2df52040d7b1d932c35ca8b`, `ar-record` sha256=`87680165ede8b38d257442cf289758d0b614fbe73a4e4e8c154e0a5191f5142b`; `SDK/catalog.ps1 --json` all_ok=true (9/9 PASS); 7/7 `lara_*.json` `ar-lint` PASS; `ar-run bt --dry-run --max-cycles 35` (`lara_micro_step`@30, `lara_sweep_loot`@32, `min_dwell_ms: 35`); `SDK/eval-recipe.ps1 -Name maple-hunter --json` PASS (11/11 lint, `fitness_score: 99`); `verify_workspace.py --strict --json` ok=true; `git diff --check` exit 0 | None |

## Activity Log

- **2026-12-07 (Phase 00):** Restored `src/` to `v1.0.0`, removed `boot/` and Desktop shortcut, merged `.gitignore`, installed `AGENTS.md` (<100 lines), `GEMINI.md`, `GOALS.md`, `PLANS.md`, `PROMPTS.md`, `.codex/`, `.agents/plugins/marketplace.json`, `plugins/repo-harness-guard/`, 5 skills (`harness-author`, `hihi`, `enforce-data-contract`, `verify-agent-evals`, `govern-release-parity`), `scripts/verify_workspace.py`, `.git/hooks/pre-commit`, `.github/workflows/ci.yml`, and `README.md`.
- **2026-12-07 (Verification):**
  - `python scripts/verify_workspace.py --strict --json` -> `{"ok": true, "error_count": 0, "warning_count": 0}`
  - `git diff --check` -> exit 0
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> 49 passed, 0 failed, 0 warnings (`adaptive-runner-v4`: 29, `ar_filter_installer`: 5, `ar_sh`: 3, `ar-posix`: 6, `ar-vlm-compiler`: 5, `cli`: 1)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (`adaptive-runner-v4`, `ar-sh`, `ar-vlm-compiler` all `PASS`)

- **2026-12-07 (Phase 01):** Implemented `ar-probe` (`src/ar-probe/src/core.rs`, `win32.rs`, `main.rs`, `deploy.ps1`), `contracts/ar-probe.v1.schema.json`, `manifests/ar-probe.toml`, and `harness/build/phase-01-ar-probe.md`.
- **2026-12-07 (Phase 01 Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> 55 passed, 0 failed, 0 warnings (`adaptive-runner-v4`: 29, `ar_filter_installer`: 5, `ar_sh`: 3, `ar-posix`: 6, `ar-probe`: 6, `ar-vlm-compiler`: 5, `cli`: 1)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `src\ar-probe\deploy.ps1` -> `bin/ar-probe.exe` deployed (`sha256=fc03606537c7b4737db519041f7ba1044598088b29baeee0bbeef27565b4fcbe`) & `contracts/checksums.sha256` updated
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (4/4 `PASS`: `adaptive-runner-v4`, `ar-probe`, `ar-sh`, `ar-vlm-compiler`)
  - `bin/ar-probe.exe --contract` (exit 0), `bin/ar-probe.exe windows` (exit 0), `bin/ar-probe.exe inspect --hwnd 0x0` (exit 22, structured `ar-posix.v1` error JSON on stderr)

- **2026-12-07 (Phase 02):** Aligned Windows `python3` Store alias avoidance (`.git/hooks/pre-commit`, `AGENTS.md`, `GEMINI.md`, `PROMPTS.md`, `bootstrap_codex_workspace.py`), codified Tiered HITL (`GOALS.md`, `PROMPTS.md`), sanitized `hihi/SKILL.md` for public repo hygiene, added process-lock guard + 6-binary sync to `SDK/sync-origin.ps1`, implemented `DryRunRecordingKernel` (`src/ar-posix/src/lib.rs`) + Fail-Closed driver test (`ar_posix_adapter.rs`), and implemented `ar-lint` & `ar-drvctl` with schemas and manifests.
- **2026-12-07 (Phase 02 Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> 64 passed, 0 failed, 0 warnings (`adaptive-runner-v4`: 30, `ar_filter_installer`: 5, `ar_sh`: 3, `ar-drvctl`: 3, `ar-lint`: 4, `ar-posix`: 7, `ar-probe`: 6, `ar-vlm-compiler`: 5, `cli`: 1)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `src\ar-lint\deploy.ps1` -> `bin/ar-lint.exe` (`sha256=e1f3f1308f7fa2491512eaa1e8e57ab596955ff30bc35cf28a559a62ba8ebe0a`)
  - `src\ar-drvctl\deploy.ps1` -> `bin/ar-drvctl.exe` (`sha256=dca2f01a0ea463a3378cc8753b101a1645e5f019d8711372002e3a8444d8c662`)
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (**6/6 PASS**)
  - `bin/ar-drvctl.exe status` (exit 0), `bin/ar-drvctl.exe --contract` (exit 0), `bin/ar-lint.exe --contract` (exit 0), `bin/ar-lint.exe` on `wait_ms(0)` (exit 22, structured `LintErrorOutput` on stderr)

- **2026-12-07 (Phase 03):** Added `PosixOp::KeyDown`/`KeyUp` (`ar-posix`, `ar-posix.v1.schema.json`, `ar-lint`, `ar_posix_adapter.rs`, `ar-vlm-compiler`), implemented `ar-humanizer` (Ex-Gaussian + AR(1) phi=0.70, >=35ms dwell split, safe span clamping, n=1000 statistical test), hardened `ar-probe` (`PrintWindow` fallback on all-black BitBlt, `PerMonitorV2` DPI, negative virtual-desktop & 125%/150% DPI tests), implemented `ar-run` closed-loop orchestrator with `S9` circuit breaker, added `list_recipes`/`run_recipe` to `adaptive-runner-v4`, and updated `SDK/sync-origin.ps1` for 8/8 binaries.
- **2026-12-07 (Phase 03 Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> 71 passed, 0 failed, 0 warnings (`adaptive-runner-v4`: 30, `ar_filter_installer`: 5, `ar_sh`: 3, `ar-drvctl`: 3, `ar-humanizer`: 2, `ar-lint`: 4, `ar-posix`: 7, `ar-probe`: 7, `ar-run`: 4, `ar-vlm-compiler`: 5, `cli`: 1)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (**8/8 PASS**)
  - Pipe smoke test: `ar-humanizer.exe --seed 42 | ar-lint.exe` -> `ok: true` (exit 0); `ar-run.exe --contract` -> exit 0

- **2026-12-07 (Phase 04):** Added `SDK/verify-soak.ps1`, updated `README.md` for the 8-tool `ar-posix.v1` pipeline, and registered `harness/build/phase-04-soak-and-v2-release.md`.
- **2026-12-07 (Phase 04 Verification — Paused at HITL Gate):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> 71 passed, 0 failed, 0 warnings
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (**8/8 PASS**)
  - `SDK/verify-soak.ps1` -> `all_ok: true` (`probe_soak`: 1000 iterations, `failures: 0`, `gdi_before: 55`, `gdi_after: 53`, `gdi_delta: -2`, `mem_delta_mb: -0.5273`; `closed_loop_soak`: 100 cycles, `failures: 0`, `min_dwell_ms: 35`; `fault_injection`: `focus_loss_s9: true`, `expect_change_max_retries_s9: true`, `checksum_tamper_blocked: true`)

- **2026-12-07 (Phase 05):** Added `contracts/ar-sensor-profile.v1.schema.json`, `contracts/ar-recipe-fsm.v1.schema.json`, `contracts/profiles/local-test-loop.{profile,fsm}.json`, `state/sequences/local-test-loop/*.json`, `recipes/lib/RecipeCore.ps1` (`P0`–`P4` asymmetric debouncing & pipe dispatcher), `recipes/closed-loop-sample.ps1`, `SDK/calibrate-roi.ps1`, `SDK/verify-recipe-fsm.ps1`, and updated `.gitignore` & `README.md`.
- **2026-12-07 (Phase 05 Verification):**
  - `SDK/verify-recipe-fsm.ps1 --json` -> `all_ok: true`, `roi_calibration: true`, `scenarios_passed: 5/5`
  - `state/sequences/local-test-loop/*.json` -> 4/4 `ar-lint.exe` PASS
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> 71 passed, 0 failed, 0 warnings
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (8/8 PASS)

- **2026-12-07 (Phase 06A):** Locked `docs/ADR-001-orchestration-and-recipe-factory.md` (referenced in `AGENTS.md` <100 lines & `GEMINI.md`), added `ar-probe probe-frame` (`png` 0.18 + `ar-probe.v1.schema.json`), added `ar-run` `save_on_error` 20-file diagnostic PNG ring buffer, created synthetic PNG fixtures (`fixtures/local-test-loop/`), `SDK/eval-recipe.ps1`, `scripts/verify_workspace.py` immutable evaluator SHA-256 tamper guard, and mirrored `recipe-author` skill.
- **2026-12-07 (Phase 06A Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> 73 passed, 0 failed, 0 warnings (`ar-probe`: 8, `ar-run`: 5)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (8/8 PASS)
  - `SDK/eval-recipe.ps1 -Name "local-test-loop" --json` -> `execution_status: "PASS"`, `goal_status: "PASS"`, `hit_rate: 1`, `false_positive: 0`

- **2026-12-07 (Phase 06B):** Exposed `lib.rs` in `ar-probe`, `ar-humanizer`, `ar-lint`, `ar-drvctl`; implemented 4-tier capture fallback (`WgcFramePool` -> `PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT)` -> `PrintWindow(PW_CLIENTONLY)` -> RAII `BitBlt`) and `LogicalToPhysicalPointForPerMonitorDPI` + `MOUSE_VIRTUAL_DESKTOP` mapping tests; promoted `ar-run` (`v0.2.0`) to resident `statig` HSM + `ReactiveSequence` Behavior Tree (`contracts/ar-recipe-bt.v1.schema.json`, `contracts/profiles/local-test-loop.bt.json`); retired `recipes/lib/RecipeCore.ps1` and migrated `closed-loop-sample.ps1`, `eval-recipe.ps1`, and `verify-recipe-fsm.ps1` to `ar-run.exe bt`.
- **2026-12-07 (Phase 06B Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> 76 passed, 0 failed, 0 warnings (`ar-probe`: 9, `ar-run`: 7)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (8/8 PASS)
  - `SDK/verify-soak.ps1 -Json` -> `all_ok: true` (`gdi_delta: -1`, `mem_delta_mb: -0.3203`, `100/100` cycles, `3/3` fault injections)
  - `SDK/verify-recipe-fsm.ps1 --json` -> `all_ok: true` (`5/5` scenarios + `roi_calibration` PASS)
  - `SDK/eval-recipe.ps1 -Name "local-test-loop" --json` -> `execution_status: "PASS"`, `goal_status: "PASS"`

- **2026-12-07 (Phase 06C):** Created `docs/ADR-002-target-boundaries-and-rule-of-three.md` & `docs/ROADMAP.md` (referenced in `AGENTS.md` <100 lines & `GEMINI.md`, without modifying `ADR-001`), separated `ScreenCapturePort`/`ActuatorPort`/`DomainSensorPack` in `src/ar-run/src/ports.rs`, refactored `src/ar-run/src/bt.rs` to execute strictly through trait boundaries, and added `ADR-001` SHA-256 immutability + `ar-run` zero-HTTP/zero-VLM static guards to `scripts/verify_workspace.py`.
- **2026-12-07 (Phase 06C Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> 78 passed, 0 failed, 0 warnings (`ar-run`: 9)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (8/8 PASS)
  - `SDK/verify-recipe-fsm.ps1 --json` -> `all_ok: true` (5/5 PASS)
  - `SDK/eval-recipe.ps1 -Name "local-test-loop" --json` -> `execution_status: "PASS"`, `goal_status: "PASS"`

- **2026-12-07 (Phase 07A):** Implemented strongly-typed `MapleHunterSensorPack` (`src/targets/maple-hunter`) implementing `ar_run::ports::DomainSensorPack` (with `Blackboard` edge/summon/modal/rune fields and `ar_run::lib`), created isolated `targets/maple-hunter/` bundle (`profiles/maple-hunter.profile.json`, `trees/maple-hunter.bt.json`, 4 atomic `sequences/*.json`, 6 synthetic PNGs + `fixtures/cases.json`), extended `SDK/eval-recipe.ps1` for `targets/<Name>/` bundles, and extended `scripts/verify_workspace.py` for target fixture checksums and `src/targets/*` zero-HTTP/VLM isolation.
- **2026-12-07 (Phase 07A Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> exit 0, 0 failed, 0 warnings (`maple-hunter`: 3, `ar-run`: 9, `ar-probe`: 9, `ar-drvctl`: 3, `ar-sh`: 3, `ar_filter_installer`: 5, `adaptive-runner-v4`: 30, `ar-vlm-compiler`: 6)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `src\ar-run\deploy.ps1` -> `bin/ar-run.exe` (`sha256=4f39646e0a5c2cae003a73184e28bdd104005cfeb7790bc7c9c7ba262750dc1e`)
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (8/8 `PASS`)
  - `SDK/eval-recipe.ps1 -Name "local-test-loop" --json` -> `execution_status: "PASS"`, `goal_status: "PASS"`, `hit_rate: 1`, `false_positive: 0`
  - `SDK/eval-recipe.ps1 -Name "maple-hunter" --json` -> `execution_status: "PASS"`, `goal_status: "PASS"`, `schema_lint: 4/4`, `probe_fixtures: 3/3 pos hits / 3 neg / 0 FP (hit_rate: 1, false_positive: 0)`, `dry_run_loop: 4 cycles COMPLETED (min_dwell_ms: 78)`
  - `py -3 scripts/verify_workspace.py --strict --json` -> `{"ok": true, "error_count": 0, "warning_count": 0}`
  - `git diff --check` -> exit 0

- **2026-12-07 (Phase 09):** Added `LaraBuildMode` (`ShuttleRiver`, `PortalCycle`, `AnchorFarm`, `SweepLoot`) + state-local timers/guards (`loot_elapsed_ms`, `non_move_streak`, `micro_step_required`, `river_mount_cooldown_until_ms`, `wind_river_guard_until_ms`, `portal_jump_detected`) in `src/ar-run/src/{hsm,ports,bt}.rs`; added single-tick `release_directional_keys` (`KeyUp` 75/77/72/80) on `halt()`; upgraded `MapleHunterSensorPack` with `(player_x, player_y)` center tracking, `d_t` portal jump detection, `95s` loot sweep, `30`-tick non-move counter, and `18s`/`20s`/`60s` skill timers; extended `ar-record` with optional `minimap_xy` build metadata extraction (`contracts/ar-record.v1.schema.json`); created 7 `lara_*.json` atomic blocks and `maple-hunter.live.{profile,bt}.json`.
- **2026-12-07 (Phase 09 Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> exit 0, 0 failed, 0 warnings (`ar-run`: 11, `ar-record`: 3, `maple-hunter`: 4)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `src\ar-run\deploy.ps1` -> `bin/ar-run.exe` (`sha256=9b5eb3d9e6527f25d8a847b720f2265375c91b0cf2df52040d7b1d932c35ca8b`); `src\ar-record\deploy.ps1` -> `bin/ar-record.exe` (`sha256=87680165ede8b38d257442cf289758d0b614fbe73a4e4e8c154e0a5191f5142b`)
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (9/9 `PASS`)
  - `bin/ar-lint.exe --file` on `targets/maple-hunter/sequences/lara_*.json` -> `7/7 PASS`
  - `bin/ar-run.exe bt --profile targets/maple-hunter/profiles/maple-hunter.live.profile.json --tree targets/maple-hunter/trees/maple-hunter.live.bt.json --dry-run --max-cycles 35` -> `ok: true`, `state: "COMPLETED"`, `cycles_executed: 35`, `min_dwell_ms: 35`, `lara_erda_fountain_60s`@20, `lara_burst_60s`@21, `lara_micro_step`@30, `lara_sweep_loot`@32
  - `SDK/eval-recipe.ps1 -Name "maple-hunter" --json` -> `execution_status: "PASS"`, `goal_status: "PASS"`, `schema_lint: 11/11`, `fitness_score: 99`
  - `py -3 scripts/verify_workspace.py --strict --json` -> `{"ok": true, "error_count": 0, "warning_count": 0}`
  - `git diff --check` -> exit 0

- **2026-12-07 (Phase 07B):** Extended `src/ar-run/src/bt.rs` `BtRunReport` with `trajectory_summary` (`node_activations`, `preemptions`, `resource_gap_ticks`, `idle_patrol_ticks`, `max_preemption_ticks`) + `SensorEvent` `summon_a_expired`/`summon_b_expired` propagation and unit test `trajectory_summary_measures_resource_gap_and_improves_after_cooldown_tuning`; extended `SDK/eval-recipe.ps1` with `fitness_score` (`0.0..=100.0`) and `bottleneck_hint` while preserving strict `goal_status` gates (`contracts/checksums.sha256` updated); mirrored `Optimize-Loop` + immediate held-out rollback into `.agents/skills/recipe-author/SKILL.md` and `plugins/repo-harness-guard/skills/recipe-author/SKILL.md`.
- **2026-12-07 (Phase 07B Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> exit 0, 0 failed, 0 warnings (`ar-run`: 10, `maple-hunter`: 3)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `src\ar-run\deploy.ps1` -> `bin/ar-run.exe` (`sha256=6ab06b0a4151433c3749996a028196398e57bac6fbfcff67fd718e6842b4238a`)
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (8/8 `PASS`)
  - `SDK/eval-recipe.ps1 -Name "local-test-loop" --json` -> `execution_status: "PASS"`, `goal_status: "PASS"`, `fitness_score: 81`
  - `SDK/eval-recipe.ps1 -Name "maple-hunter" --json` (`Optimize-Loop` dry-run): Round 0 (`cooldown_cycles: 30`) `fitness_score: 81`, `resource_gap_ticks: 3`, `idle_patrol_ticks: 4`, `goal_status: "PASS"` -> Round 1 (`cooldown_cycles: 2`) `fitness_score: 99`, `resource_gap_ticks: 0`, `idle_patrol_ticks: 1`, `bottleneck_hint: "none (optimal within dry-run budget)"`, `execution_status: "PASS"`, `goal_status: "PASS"`
  - `py -3 scripts/verify_workspace.py --strict --json` -> `{"ok": true, "error_count": 0, "warning_count": 0}`
  - `git diff --check` -> exit 0

- **2026-12-07 (Phase 09):** Added `LaraBuildMode` (`ShuttleRiver`, `PortalCycle`, `AnchorFarm`, `SweepLoot`) + state-local timers/guards (`loot_elapsed_ms`, `non_move_streak`, `micro_step_required`, `river_mount_cooldown_until_ms`, `wind_river_guard_until_ms`, `portal_jump_detected`) in `src/ar-run/src/{hsm,ports,bt}.rs`; added single-tick `release_directional_keys` (`KeyUp` 75/77/72/80) on `halt()`; upgraded `MapleHunterSensorPack` with `(player_x, player_y)` center tracking, `d_t` portal jump detection, `95s` loot sweep, `30`-tick non-move counter, and `18s`/`20s`/`60s` skill timers; extended `ar-record` with optional `minimap_xy` build metadata extraction (`contracts/ar-record.v1.schema.json`); created 7 `lara_*.json` atomic blocks and `maple-hunter.live.{profile,bt}.json`.
- **2026-12-07 (Phase 09 Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> exit 0, 0 failed, 0 warnings (`ar-run`: 11, `ar-record`: 3, `maple-hunter`: 4)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `src\ar-run\deploy.ps1` -> `bin/ar-run.exe` (`sha256=9b5eb3d9e6527f25d8a847b720f2265375c91b0cf2df52040d7b1d932c35ca8b`); `src\ar-record\deploy.ps1` -> `bin/ar-record.exe` (`sha256=87680165ede8b38d257442cf289758d0b614fbe73a4e4e8c154e0a5191f5142b`)
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (9/9 `PASS`)
  - `bin/ar-lint.exe --file` on `targets/maple-hunter/sequences/lara_*.json` -> `7/7 PASS`
  - `bin/ar-run.exe bt --profile targets/maple-hunter/profiles/maple-hunter.live.profile.json --tree targets/maple-hunter/trees/maple-hunter.live.bt.json --dry-run --max-cycles 35` -> `ok: true`, `state: "COMPLETED"`, `cycles_executed: 35`, `min_dwell_ms: 35`, `lara_erda_fountain_60s`@20, `lara_burst_60s`@21, `lara_micro_step`@30, `lara_sweep_loot`@32
  - `SDK/eval-recipe.ps1 -Name "maple-hunter" --json` -> `execution_status: "PASS"`, `goal_status: "PASS"`, `schema_lint: 11/11`, `fitness_score: 99`
  - `py -3 scripts/verify_workspace.py --strict --json` -> `{"ok": true, "error_count": 0, "warning_count": 0}`
  - `git diff --check` -> exit 0

- **2026-12-07 (Phase 08):** Implemented `src/ar-record` (`core.rs`, `lib.rs`, `main.rs`, `deploy.ps1`) linking `ar-posix`, `ar-humanizer`, and `ar-lint` (zero HTTP/VLM); registered `contracts/ar-record.v1.schema.json`, `manifests/ar-record.toml`, `SDK/sync-origin.ps1` (9 binaries), and `targets/maple-hunter/fixtures/demo_recording.json` (8s synthetic recording).
- **2026-12-07 (Phase 08 Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> exit 0, 0 failed, 0 warnings (`ar-record`: 2)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `src\ar-record\deploy.ps1` -> `bin/ar-record.exe` (`sha256=a2ecd3788a2ad0e521ac17b56e5db6bd35ca0075532a0815d9a0a29de0b2f8f2`)
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (**9/9 PASS**)
  - `bin/ar-record.exe --contract` -> exit 0; `bin/ar-record.exe compile` on `demo_recording.json` -> `blocks_written: 3`, `dwell_clamped_count: 3`, `min_dwell_ms: 56`, `block_durations_ms: [4119, 3997, 2156]`, `bin/ar-lint.exe` 3/3 PASS
  - `SDK/eval-recipe.ps1 -Name "maple-hunter" --json` -> `execution_status: "PASS"`, `goal_status: "PASS"`, `fitness_score: 99`
  - `py -3 scripts/verify_workspace.py --strict --json` -> `{"ok": true, "error_count": 0, "warning_count": 0}`
  - `git diff --check` -> exit 0

- **2026-12-07 (Phase 09):** Added `LaraBuildMode` (`ShuttleRiver`, `PortalCycle`, `AnchorFarm`, `SweepLoot`) + state-local timers/guards (`loot_elapsed_ms`, `non_move_streak`, `micro_step_required`, `river_mount_cooldown_until_ms`, `wind_river_guard_until_ms`, `portal_jump_detected`) in `src/ar-run/src/{hsm,ports,bt}.rs`; added single-tick `release_directional_keys` (`KeyUp` 75/77/72/80) on `halt()`; upgraded `MapleHunterSensorPack` with `(player_x, player_y)` center tracking, `d_t` portal jump detection, `95s` loot sweep, `30`-tick non-move counter, and `18s`/`20s`/`60s` skill timers; extended `ar-record` with optional `minimap_xy` build metadata extraction (`contracts/ar-record.v1.schema.json`); created 7 `lara_*.json` atomic blocks and `maple-hunter.live.{profile,bt}.json`.
- **2026-12-07 (Phase 09 Verification):**
  - `RUSTFLAGS="-D warnings" cargo test --workspace` -> exit 0, 0 failed, 0 warnings (`ar-run`: 11, `ar-record`: 3, `maple-hunter`: 4)
  - `RUSTFLAGS="-D warnings" cargo build --release --workspace` -> exit 0, 0 warnings
  - `src\ar-run\deploy.ps1` -> `bin/ar-run.exe` (`sha256=9b5eb3d9e6527f25d8a847b720f2265375c91b0cf2df52040d7b1d932c35ca8b`); `src\ar-record\deploy.ps1` -> `bin/ar-record.exe` (`sha256=87680165ede8b38d257442cf289758d0b614fbe73a4e4e8c154e0a5191f5142b`)
  - `SDK/catalog.ps1 --json` -> `all_ok: true` (9/9 `PASS`)
  - `bin/ar-lint.exe --file` on `targets/maple-hunter/sequences/lara_*.json` -> `7/7 PASS`
  - `bin/ar-run.exe bt --profile targets/maple-hunter/profiles/maple-hunter.live.profile.json --tree targets/maple-hunter/trees/maple-hunter.live.bt.json --dry-run --max-cycles 35` -> `ok: true`, `state: "COMPLETED"`, `cycles_executed: 35`, `min_dwell_ms: 35`, `lara_erda_fountain_60s`@20, `lara_burst_60s`@21, `lara_micro_step`@30, `lara_sweep_loot`@32
  - `SDK/eval-recipe.ps1 -Name "maple-hunter" --json` -> `execution_status: "PASS"`, `goal_status: "PASS"`, `schema_lint: 11/11`, `fitness_score: 99`
  - `py -3 scripts/verify_workspace.py --strict --json` -> `{"ok": true, "error_count": 0, "warning_count": 0}`
  - `git diff --check` -> exit 0
