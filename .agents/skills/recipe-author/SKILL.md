---
name: recipe-author
description: Author and repair 3-layer declarative AR-Platform recipes under ADR-001 probe-first and immutable evaluator rules.
---

# Recipe Author Workflow (ADR-001)

1. **Compact Index First:** Read `AGENTS.md`, `docs/ADR-001-orchestration-and-recipe-factory.md`, `contracts/profiles/<name>.profile.json`, and `contracts/profiles/<name>.fsm.json` before touching sequence blocks.
2. **Immutable Evaluator Hard Stop:** NEVER modify `SDK/eval-recipe.ps1`, `fixtures/**`, or `contracts/*.schema.json` while authoring or repairing a recipe. Only edit `contracts/profiles/<name>.*` or `state/sequences/<name>/*.json`.
3. **Probe-First & Held-Out Rollback:** Run `SDK/eval-recipe.ps1 -Name "<name>" --json` after every change. If any held-out fixture case regresses (`hit_rate < 1.0` or `false_positive > 0.0`), immediately revert the sequence/profile edit.
4. **Tiered HITL Gate:** Stop and report only after `SDK/eval-recipe.ps1 -Name "<name>" --json` reports `execution_status: "PASS"` and `goal_status: "PASS"`; wait for explicit human approval (`Caps Lock` physical arming) before live execution.
