# Phase 04: Long-Run Soak, GDI Leak Verification, Fault Injection Rehearsal & `v2.0.0` Release Readiness

- **Status:** `Complete`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `verify-agent-evals`, `govern-release-parity`

## Objective
Validate production-grade endurance, zero GDI handle leaks, Fail-Closed fault-injection recovery, and 8-tool release parity before `v2.0.0` Stable tagging (pausing at the HITL gate prior to commit, tag, and remote push).

## Target File List
- `PLANS.md`
- `harness/build/phase-04-soak-and-v2-release.md`
- `harness/build-log.md`
- `SDK/verify-soak.ps1`
- `README.md`

## Acceptance Criteria
1. `SDK/verify-soak.ps1` passes against a local authorized test window (`notepad.exe` / Win32 test form) and `DryRunRecordingKernel`:
   - `ar-probe` 1,000 consecutive calls: GDI handle net delta = `0`, Private Working Set net delta `<= 5 MB`, failure rate `0%`.
   - `ar-run` closed-loop 100 consecutive `--dry-run` cycles (`ar-probe` -> `ar-humanizer` -> `ar-lint` -> `ar-run`): `100/100` pass, minimum dwell `>= 35 ms`.
   - 3 fault-injection rehearsals: (a) focus loss -> immediate `S9` (`exit 22`), (b) `--expect-change` unchanged after `--max-retries 3` -> `S9` (`exit 22`), (c) 1-byte `checksums.sha256` tamper in temp copy -> `catalog.ps1 --json` reports `all_ok: false`.
2. `RUSTFLAGS="-D warnings" cargo test --workspace` (71+ passed, 0 warnings) and `cargo build --release --workspace` (0 warnings).
3. `SDK/catalog.ps1 --json` reports `all_ok: true` (`8/8 PASS`).
4. `py -3 scripts/verify_workspace.py --strict --json` (`ok: true`, `error_count: 0`) and `git diff --check` pass.
5. Pause at HITL gate before local commit, `v2.0.0` tag, and `origin/main` push.
