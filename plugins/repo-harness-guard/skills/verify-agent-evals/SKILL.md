---
name: verify-agent-evals
description: Evidence-first verification gate enforcing zero-warning builds, 1:1 code-to-contract alignment, and a bounded 3-round self-healing loop before HITL escalation.
---

# Verify Agent Evals

1. **Evidence First:** Never claim completion without observed exit codes and exact command output from `python scripts/verify_workspace.py --strict`, `git diff --check`, `cargo test --workspace`, and `SDK/catalog.ps1 --json`.
2. **Zero-Warning & 1:1 Contract Parity:** Enforce `RUSTFLAGS="-D warnings"` and verify every public struct, CLI flag, and exit/errno code matches `contracts/*.json` and `manifests/*.toml` 1:1.
3. **Bounded 3-Round Self-Healing:** If a check fails, diagnose the root cause and fix it up to a maximum of 3 rounds.
4. **HITL Escalation:** If a failure persists after 3 rounds or requires an irreversible/privileged action (push, credential rotation, system driver change), stop immediately and escalate to the human operator.
