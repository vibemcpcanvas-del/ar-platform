# AR-Platform (`D:\ar-platform`)

Fail-Closed POSIX-style input kernel (`adaptive-runner-v4`, `ar-sh`) and standalone GNU CLI tool asset hub (`ar-posix.v1` utilities) backed by deterministic contracts and SHA-256 integrity manifests.

## 8-Tool `ar-posix.v1` Pipeline & Architecture
```text
ar-drvctl (driver/service readiness)
   └─▶ ar-probe (HWND, focus, PerMonitorV2 DPI, pixel & region SHA-256)
          └─▶ ar-vlm-compiler / user sequence
                 └─▶ ar-humanizer (Ex-Gaussian + AR(1) φ=0.70, >=35ms dwell split)
                        └─▶ ar-lint (strict schema, bounds, dwell, secret format)
                               └─▶ ar-run (closed-loop S9 circuit breaker)
                                      └─▶ ar-sh / adaptive-runner-v4 (KMDF S1->S7->S8->S9)
```

- **`ar-drvctl`**: Non-destructive `\\.\ArHidFilter` device & `ArHidFilter` service diagnostics (`status --strict`, `--contract`).
- **`ar-probe`**: Hexagonal Win32 GDI/HWND observer (`windows`, `inspect`, `--contract`) with `BitBlt` -> `PrintWindow` fallback, RAII `Drop` guards, and `PerMonitorV2` DPI awareness.
- **`ar-vlm-compiler`**: Pure GNU-style VLM action sequence compiler emitting `ActionSequenceV1` JSON.
- **`ar-humanizer`**: Stateless `ar-posix.v1` filter applying Ex-Gaussian + AR(1) ($\phi = 0.70$) timing, `KeyDown`/`WaitMs`/`KeyUp` dwell separation ($\ge 35\text{ ms}$), and safe target span clamping.
- **`ar-lint`**: Fail-Closed static pre-flight linter (`deny_unknown_fields`, `0..=1000` bounds, minimum span, dwell $\ge 35\text{ ms}$, `{{SECRET:...}}` hygiene).
- **`ar-run`**: Closed-loop orchestrator (`ar-drvctl` -> `ar-probe` -> `ar-humanizer` -> `ar-lint` -> `ar-sh` / `--dry-run` -> `ar-probe`) with `S9` circuit breaker on focus loss or unchanged `--expect-change` retries (`<= 3`).
- **`ar-sh`**: Headless kernel CLI (`S1 -> S7` arming, window inspection, `S9 -> S1` recovery).
- **`adaptive-runner-v4`**: Human-supervised Tauri GUI & Fail-Closed KMDF execution kernel with recipe list/run control surface.

## Repository Layout
- `src/`: Unified Cargo workspace (`ar-posix`, `ar-probe`, `ar-lint`, `ar-drvctl`, `ar-humanizer`, `ar-run`, `adaptive-runner-v4`, `ar-vlm-compiler`).
- `bin/`: Locally deployed release binaries (excluded from Git via `.gitignore`).
- `contracts/`: `ar-posix.v1.schema.json`, per-tool `*.v1.schema.json`, `ar-sensor-profile.v1.schema.json`, `ar-recipe-fsm.v1.schema.json`, `contracts/profiles/`, and `checksums.sha256`.
- `manifests/`: Per-tool `.toml` I/O and contract descriptors.
- `state/sequences/local-test-loop/`: Atomic 2–4s `ar-posix.v1` action blocks (`nav_move_right.json`, `nav_move_left.json`, `nav_unstuck_jump.json`, `deploy_periodic_skill.json`).
- `recipes/`: 3-layer declarative runtime (`recipes/lib/RecipeCore.ps1`, `closed-loop-sample.ps1`, `run-vlm-task.ps1`, `open-studio.ps1`).
- `SDK/`: Scaffolding, catalog integrity, origin-sync, soak, ROI calibration (`calibrate-roi.ps1`), and recipe FSM regression (`verify-recipe-fsm.ps1`).
- `harness/`, `.codex/`, `.agents/`, `plugins/`, `scripts/`: Engineering harness, pre-commit verifier, and 5 core governance skills (`Tiered HITL`).

## 3-Layer Declarative Recipe Architecture
- **Layer 1 — Sensor Profile (`contracts/profiles/*.profile.json`)**: `ar-sensor-profile.v1` defines target window geometry, `PerMonitorV2` DPI, `bitblt_with_printwindow_fallback`, ROI coordinates (`0..=1000`), and debounce thresholds. Use `SDK/calibrate-roi.ps1 -TitleContains "<title>" -Name "<roi>" -Rect "x,y,w,h"` to capture baseline hashes and hex colors.
- **Layer 2 — Priority FSM & Atomic Blocks (`contracts/profiles/*.fsm.json`, `state/sequences/`)**: `ar-recipe-fsm.v1` enforces `P0` (0-tick focus/resolution/DPI halt, 2-tick modal -> `S9`) > `P1` (3-tick rune/threat -> HITL pause, zero auto-CAPTCHA) > `P2` (stuck recovery `<= 2` -> `S9`) > `P3` (periodic skill + pre-condition coord guard + quickslot verify) > `P4` (boundary patrol).
- **Layer 3 — Shared Closed-Loop Runtime (`recipes/lib/RecipeCore.ps1`)**: Validates schemas, gates driver readiness via `ar-drvctl status --strict` (unless `-DryRun`), and pipes every block through `ar-humanizer | ar-lint | ar-run`. Verify all 5 fault-injection scenarios with `SDK/verify-recipe-fsm.ps1`.

## Core SDK Scripts
- **Sync & Rebuild from Origin (`SDK/sync-origin.ps1`):**
  ```powershell
  D:\ar-platform\SDK\sync-origin.ps1
  ```
  Checks for running tool processes (file-lock guard), fails closed on dirty working tree, runs `git pull --ff-only`, `cargo test/build --release --workspace` (`-D warnings`), deploys all 8 binaries to `bin/`, updates `contracts/checksums.sha256`, and verifies `SDK/catalog.ps1 --json`.
- **Asset Catalog & Integrity Check (`SDK/catalog.ps1`):**
  ```powershell
  D:\ar-platform\SDK\catalog.ps1
  D:\ar-platform\SDK\catalog.ps1 --json
  ```
- **Long-Run Soak & Fault-Injection Verification (`SDK/verify-soak.ps1`):**
  ```powershell
  D:\ar-platform\SDK\verify-soak.ps1
  ```
  Runs 1,000 `ar-probe` calls (GDI handle & memory leak check), 100 `ar-run --dry-run` closed-loop cycles, and 3 Fail-Closed fault-injection rehearsals against an isolated local test window.
- **Scaffold a New `ar-posix.v1` Tool (`SDK/new-tool.ps1`):**
  ```powershell
  D:\ar-platform\SDK\new-tool.ps1 -Name "ar-example" -Summary "One-line description"
  ```
