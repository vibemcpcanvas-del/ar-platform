# Phase 03: `ar-humanizer`, `ar-probe` Capture/DPI Hardening, Closed-Loop `ar-run`, and Minimal Control Surface

- **Status:** `Complete`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `SDK/PLATFORM_CONTRACT.md`

## Objective
1. Implement `ar-humanizer` (`src/ar-humanizer`) with Ex-Gaussian + AR(1) ($\phi=0.70$) timing modulation, `>= 35ms` dwell floor, `KeyDown` + `WaitMs` + `KeyUp` split, safe target span clamping, and `n = 1,000` statistical verification.
2. Harden `ar-probe` (`src/ar-probe`) with `PrintWindow(PW_RENDERFULLCONTENT)` fallback when `BitBlt` produces all-black frames, `PerMonitorV2` DPI awareness, and negative virtual-desktop origin + 125%/150% DPI mapping tests.
3. Implement `ar-run` (`src/ar-run`) closed-loop orchestrator (`ar-drvctl` -> `ar-probe` -> `ar-humanizer` -> `ar-lint` -> `ar-sh` / `--dry-run` -> `ar-probe`) with Fail-Closed `S9` circuit breaker (`is_foreground == false` or `--expect-change` retry limit `<= 3`).
4. Add `list_recipes` / `run_recipe` minimal control surface to `adaptive-runner-v4` and update `SDK/sync-origin.ps1` for 8/8 binary sync.

## Target File List
- `PLANS.md`, `harness/build/phase-03-humanizer-and-closed-loop.md`, `harness/build-log.md`
- `contracts/ar-posix.v1.schema.json`, `contracts/ar-humanizer.v1.schema.json`, `contracts/ar-run.v1.schema.json`, `contracts/checksums.sha256`
- `manifests/ar-humanizer.toml`, `manifests/ar-run.toml`
- `src/Cargo.toml`
- `src/ar-posix/src/lib.rs`, `src/ar-lint/src/main.rs`, `src/adaptive-runner-v4/src-tauri/src/ar_posix_adapter.rs`, `src/adaptive-runner-v4/src-tauri/src/lib.rs`
- `src/ar-probe/` (`build.rs`, `ar-probe.manifest`, `src/core.rs`, `src/win32.rs`)
- `src/ar-humanizer/` (`Cargo.toml`, `deploy.ps1`, `src/core.rs`, `src/main.rs`)
- `src/ar-run/` (`Cargo.toml`, `deploy.ps1`, `src/main.rs`)
- `SDK/sync-origin.ps1`

## Acceptance Criteria
- `RUSTFLAGS="-D warnings" cargo test --workspace` and `cargo build --release --workspace` pass with 0 warnings.
- `SDK/catalog.ps1 --json` reports `all_ok: true` (**8/8 `PASS`**).
- `py -3 scripts/verify_workspace.py --strict --json` (`ok: true`, `error_count: 0`) and `git diff --check` pass.
- All tests run strictly against local mock/dry-run backends and never target external commercial processes.
