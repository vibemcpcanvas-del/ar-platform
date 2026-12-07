---
name: recipe-author
description: Author and repair 3-layer declarative AR-Platform recipes under ADR-001 probe-first and immutable evaluator rules.
---

# Recipe Author Workflow (ADR-001)

1. **Compact Index First:** Read `AGENTS.md`, `docs/ADR-001-orchestration-and-recipe-factory.md`, `contracts/profiles/<name>.profile.json`, and `contracts/profiles/<name>.bt.json` (or `targets/<name>/`) before touching sequence blocks.
2. **Immutable Evaluator Hard Stop:** NEVER modify `SDK/eval-recipe.ps1`, `contracts/*.schema.json`, `fixtures/*/cases.json`, or `targets/*/fixtures/cases.json` while authoring or repairing a recipe. Only edit `contracts/profiles/<name>.*`, `state/sequences/<name>/*.json`, or `targets/<name>/{profiles,trees,sequences}/*`.
3. **Probe-First & Held-Out Rollback:** Run `SDK/eval-recipe.ps1 -Name "<name>" --json` after every change. If any held-out fixture case regresses (`hit_rate < 1.0` or `false_positive > 0.0`), immediately revert the sequence/profile/tree edit.
4. **Autonomous `Optimize-Loop` (Trajectory-Driven Incremental Tuning, Max 5 Rounds):**
   - **Inspect Trajectory:** Run `SDK/eval-recipe.ps1 -Name "<name>" --json` and inspect `trajectory_summary` (`node_activations`, `preemptions`, `resource_gap_ticks`, `idle_patrol_ticks`, `max_preemption_ticks`), `fitness_score`, and `bottleneck_hint`.
   - **Single-Bottleneck Local Edit:** In each round (up to 5 rounds max), modify only ONE bottleneck parameter (e.g., `Cooldown.cooldown_cycles`, dwell/wait timing, or `ReactiveSequence` guard ordering) while keeping `ar-lint` and `min_dwell_ms >= 35` intact.
   - **Immediate Held-Out Rollback:** Re-run `SDK/eval-recipe.ps1 -Name "<name>" --json` immediately after each edit. If `goal_status` becomes `"FAIL"`, or if `hit_rate` / `false_positive` / `fitness_score` regresses compared to the previous checkpoint, immediately revert the modified file to the prior checkpoint (`git checkout -- <file>`) and try another candidate or stop.
5. **Tiered HITL Gate:** Stop and report only after `SDK/eval-recipe.ps1 -Name "<name>" --json` reports `execution_status: "PASS"` and `goal_status: "PASS"`; wait for explicit human approval (`Caps Lock` physical arming) before live execution.
