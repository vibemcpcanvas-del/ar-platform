# AR-Platform Execution Roadmap (`ROADMAP.md`)

- **Baseline:** `docs/ADR-001-orchestration-and-recipe-factory.md`, `docs/ADR-002-target-boundaries-and-rule-of-three.md`

## Phase Progression
1. **Phase 06C — Port Trait Boundaries & ADR Fitness Guards (`Current`)**
   - Lock `ScreenCapturePort`, `ActuatorPort`, and `DomainSensorPack` boundaries inside `ar-run`.
   - Enforce `ADR-001` SHA-256 immutability and `ar-run` zero-HTTP/zero-VLM static guards in `scripts/verify_workspace.py --strict`.
2. **Phase 07A — First Production Target (`maple-hunter`) Strongly-Typed Runner & Bundle**
   - Implement stateful target logic in `src/targets/maple-hunter-runner/`.
   - Isolate patch-volatile coordinates, BT definitions, templates, and `probe-frame` fixtures under `targets/maple-hunter/`.
3. **Phase 07B — Trajectory-Based Local Optimization (`Optimize-Loop`) & Held-Out Rollback**
   - Analyze `state/diagnostics/err_*.png` trajectories offline (`ar-vlm-compiler` / `recipe-author`).
   - Run bounded local parameter tuning with automatic rollback on any held-out `eval-recipe.ps1` regression.
4. **Phase 08 — Record-and-Compile (`ar-record`) & Rule-of-Three Extraction**
   - Add `ar-record` capture-to-sequence compiler after multi-target validation.
   - Extract shared target utilities only after 2–3 concrete targets confirm common patterns.

## Standard Target Directory Layout
```text
src/targets/<game>-runner/   # Strongly-typed Rust target state & DomainSensorPack impl
targets/<game>/
  ├─ profiles/               # ar-sensor-profile.v1 JSON
  ├─ trees/                  # ar-recipe-bt.v1 JSON
  ├─ assets/                 # Reference templates / calibration metadata
  └─ fixtures/               # Offline PNG positive/negative cases.json
```
