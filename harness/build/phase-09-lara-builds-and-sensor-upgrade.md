# Phase 09 — Lara 4-Build Hunting Architecture & `maple-hunter.live` Upgrade

- **Status:** `Complete`
- **Governing Specs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `docs/ADR-001-orchestration-and-recipe-factory.md`, `docs/ADR-002-target-boundaries-and-rule-of-three.md`
- **Immutable Baselines Preserved:** `docs/ADR-001-orchestration-and-recipe-factory.md`, `targets/maple-hunter/profiles/maple-hunter.profile.json`, `targets/maple-hunter/trees/maple-hunter.bt.json`, `targets/maple-hunter/fixtures/cases.json`, `SDK/eval-recipe.ps1`

## Scope
1. **`ar-run` (`hsm.rs`, `ports.rs`, `bt.rs`) Extensions:**
   - Add Lara 4-build modes (`ShuttleRiver`, `PortalCycle`, `AnchorFarm`, `SweepLoot`) under `Running` superstate in `src/ar-run/src/hsm.rs` + state-local timers/guards on `Blackboard` (`loot_elapsed_ms`, `non_move_streak`, `micro_step_required`, `river_mount_cooldown_until_ms`, `wind_river_guard_until_ms`, `portal_jump_detected`, `erupt_due`, `swell_due`, `fountain_due`, `burst_due`, `player_x`, `player_y`).
   - Guarantee single-tick `KeyUp` release for active directional keys (`Left=75`, `Right=77`, `Up=72`, `Down=80`) on `halt()` / guard failure / preemption in `src/ar-run/src/bt.rs` + unit test.
2. **`MapleHunterSensorPack` & `ar-record` Upgrades:**
   - `src/targets/maple-hunter/src/lib.rs`: compute continuous `(player_x, player_y)` center on minimap ROI, `d_t` displacement portal-jump detection, `95_000 ms` loot sweep timer, `30`-tick non-move counter, and `18s` / `20s` / `60s` periodic skill signals on `Blackboard`.
   - `src/ar-record/src/core.rs`: extract optional `minimap_xy` build metadata (`AnchorFarm` anchor, `ShuttleRiver` endpoints, `PortalCycle` entry/exit pairs, `SweepLoot` waypoints) while keeping `demo_recording.json` 100% backward-compatible.
3. **Lara Atomic Blocks & `maple-hunter.live` Bundle:**
   - 7 `ar-lint`-verified blocks (`dwell >= 45 ms`): `lara_erda_fountain_60s.json`, `lara_burst_60s.json`, `lara_river_shuttle.json`, `lara_portal_teleport.json`, `lara_anchor_farm.json`, `lara_sweep_loot.json`, `lara_micro_step.json`.
   - `targets/maple-hunter/profiles/maple-hunter.live.profile.json` (`1366x768`, calibrated RGB hexes) and `targets/maple-hunter/trees/maple-hunter.live.bt.json`.

## Verification Gate (Red -> Green -> Parity)
- `RUSTFLAGS="-D warnings" cargo test --workspace` & `cargo build --release --workspace`
- `src\ar-run\deploy.ps1`, `src\ar-record\deploy.ps1`, `SDK/catalog.ps1 --json` (**9/9 PASS**)
- `bin/ar-lint.exe --file` on all 7 `lara_*.json` blocks (7/7 PASS)
- `bin/ar-run.exe bt --profile targets/maple-hunter/profiles/maple-hunter.live.profile.json --tree targets/maple-hunter/trees/maple-hunter.live.bt.json --dry-run --max-cycles 35`
- `SDK/eval-recipe.ps1 -Name "maple-hunter" --json` (`PASS`)
- `py -3 scripts/verify_workspace.py --strict --json` (`ok: true`, `error_count: 0`) & `git diff --check`
