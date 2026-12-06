# ADR-001: Orchestration Engine & Immutable Recipe Factory Baseline

- **Status:** Accepted (Permanent Architectural Baseline)
- **Date:** 2026-12-07
- **Scope:** `D:\ar-platform` (`ar-run`, `ar-probe`, `ar-humanizer`, `ar-lint`, `ar-drvctl`, `ar-sh`, `adaptive-runner-v4`, `ar-vlm-compiler`)

## 1. Single Resident Rust Engine Transition (Phase 06B Target)
- Retire the PowerShell `RecipeCore.ps1` tick-loop and consolidate `ar-run` into a single resident Rust process driven by a `statig` Hierarchical State Machine (`Idle`, `Armed`, `Running`, `PausedHitl`, `AbortedS9` — unconditionally resetting to `Idle` on crash/restart) and a `ReactiveSequence` Behavior Tree.
- Keep `ar-posix.v1` contracts (`additionalProperties: false`) as the sole boundary between offline authoring, static linting, humanization, and kernel arming.

## 2. `probe-first` Immutable Evaluator & Trajectory Repair
- Every recipe MUST pass offline positive/negative PNG fixture verification via `ar-probe probe-frame` (`hit_rate == 1.0`, `false_positive == 0.0`) before live arming.
- **Immutable Evaluator Hard Stop:** Agents are strictly forbidden from modifying `SDK/eval-recipe.ps1`, `fixtures/`, or `contracts/*.schema.json` during recipe authoring/repair; `scripts/verify_workspace.py --strict` enforces SHA-256 parity against `contracts/checksums.sha256`.
- Any regression on held-out cases triggers immediate rollback of the recipe/sequence edit.

## 3. VLM & Scripting Isolation
- `ar-vlm-compiler` is strictly excluded from real-time `ar-run` execution loops and is reserved exclusively for offline authoring and post-mortem `save_on_error` trajectory analysis (`state/diagnostics/err_<timestamp>.png`).
- Optional `mlua`/Luau extensibility (Phase 07+ only) is permitted solely with `StdLib::ALL_SAFE` excluded, `set_memory_limit` enforced, and immediate VM disposal on any exception.

## 4. Windows Graphics, DPI & 4-Tier Capture Fallback
- Enforce `PerMonitorV2` DPI awareness, `LogicalToPhysicalPointForPerMonitorDPI`, and negative virtual-desktop origin (`SM_XVIRTUALSCREEN`, `SM_YVIRTUALSCREEN`) normalization.
- 4-tier capture fallback order:
  1. Resident WGC (Windows.Graphics.Capture) frame pool
  2. `PrintWindow(hwnd, dc, PW_CLIENTONLY | PW_RENDERFULLCONTENT)`
  3. `PrintWindow(hwnd, dc, PW_CLIENTONLY)`
  4. RAII `Drop`-guarded `BitBlt`
- `KmdfDriverKernel` (`\\.\ArHidFilter`) MUST fail closed (`Enodev` / `Eacces`) and MUST NEVER fall back to user-mode `SendInput`.

## 5. Tiered HITL Governance
- **Tier 0 (Autonomous):** Offline fixture checks, `ar-lint`, `ar-humanizer`, `DryRunRecordingKernel` dry-runs.
- **Tier 1 (Bounded Autonomous, <= 3 rounds):** Local user-space `src/` or recipe/sequence edits, with evaluator/fixture/schema modification strictly prohibited.
- **Tier 2 (Mandatory Human Approval):** Live `Caps Lock` physical arming, `driver/` KMDF kernel changes, registry/filter installation, and remote `git push` / SemVer tagging.
