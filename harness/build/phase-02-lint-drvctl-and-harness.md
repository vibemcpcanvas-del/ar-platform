# Phase 02: Pre-Flight Linter (`ar-lint`), Driver Diagnostics (`ar-drvctl`), `DryRunRecordingKernel`, and Windows Harness Alignment

- **Status:** `Complete`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `SDK/PLATFORM_CONTRACT.md`

## Objective
1. Align Windows execution environment (`python3` Store alias avoidance, `SDK/sync-origin.ps1` process-lock guard + 6-binary sync, Tiered HITL policy in `GOALS.md`/`PROMPTS.md`, and public-repo skill hygiene in `hihi/SKILL.md`).
2. Implement `DryRunRecordingKernel` in `src/ar-posix` for driverless CI/remote testing, and lock down Fail-Closed behavior (`Enodev`/`Eacces`, zero `SendInput` fallback) in `adaptive-runner-v4`.
3. Implement and deploy standalone GNU tools `ar-lint` and `ar-drvctl` under `ar-posix.v1` contracts (`contracts/ar-lint.v1.schema.json`, `contracts/ar-drvctl.v1.schema.json`).

## Target File List
- `PLANS.md`, `GOALS.md`, `PROMPTS.md`, `AGENTS.md`, `GEMINI.md`
- `.git/hooks/pre-commit`, `bootstrap_codex_workspace.py`, `SDK/sync-origin.ps1`
- `.agents/skills/hihi/SKILL.md`, `plugins/repo-harness-guard/skills/hihi/SKILL.md`
- `harness/build/phase-02-lint-drvctl-and-harness.md`, `harness/build-log.md`
- `src/Cargo.toml`
- `src/ar-posix/src/lib.rs`
- `src/adaptive-runner-v4/src-tauri/src/ar_posix_adapter.rs`
- `src/ar-lint/` (`Cargo.toml`, `deploy.ps1`, `src/main.rs`)
- `src/ar-drvctl/` (`Cargo.toml`, `deploy.ps1`, `src/main.rs`)
- `contracts/ar-lint.v1.schema.json`, `contracts/ar-drvctl.v1.schema.json`, `contracts/checksums.sha256`
- `manifests/ar-lint.toml`, `manifests/ar-drvctl.toml`

## Red / Green / Refactor Plan
1. **Red:** Add unit/contract tests for `DryRunRecordingKernel` (no OS input, deterministic recording), `ArPosixAdapter` Fail-Closed `Enodev`/`Eacces`, `ar-lint` (`deny_unknown_fields`, `0..=1000`, target width, `dwell < 35ms`, consecutive `0ms` waits, `{{SECRET:...}}` format), and `ar-drvctl` (`status`, `--strict`, `--contract`).
2. **Green:** Implement all modules and tools until `RUSTFLAGS="-D warnings" cargo test --workspace` and `cargo build --release --workspace` pass with 0 warnings.
3. **Deploy & Verify:** Deploy `bin/ar-lint.exe` and `bin/ar-drvctl.exe`, verify `SDK/catalog.ps1 --json` reports `all_ok: true` (6/6 `PASS`), run `verify_workspace.py --strict --json` and `git diff --check`, and record evidence in `harness/build-log.md`.
