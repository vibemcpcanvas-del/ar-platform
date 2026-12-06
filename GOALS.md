# GOALS.md

## Project Purpose
- `D:\ar-platform` is a Fail-Closed POSIX-style input kernel (`adaptive-runner-v4`, `ar-sh`) and standalone GNU CLI tool asset hub (`ar-vlm-compiler` and `ar-posix` utilities) backed by deterministic contracts and SHA-256 integrity manifests.

## Desired Outcomes & Success Conditions
- Deterministic harness verification (`python scripts/verify_workspace.py --strict`) passes on every commit.
- Workspace Rust crates compile and pass tests under `RUSTFLAGS="-D warnings"` with 0 warnings.
- Deployed binaries in `bin/` match `contracts/checksums.sha256` (`SDK/catalog.ps1 --json` reports `all_ok: true`).
- Every implementation phase is backed by reproducible tests and observed evidence in `harness/build-log.md`.

## Scope & Explicit Non-Goals
- **In Scope**: `ar-posix` contract crate, `adaptive-runner-v4` / `ar-sh` Fail-Closed kernel, GNU-style `ar-posix.v1` CLI tools, `SDK/` automation, and deterministic verification scripts.
- **Non-Goals**: Unapproved external side effects, silent test deletions, bypassing `authority_guard.rs`, or committing `bin/*.exe` / secrets.

## Security, Reliability & Recovery Constraints
- Zero-trust validation for untrusted inputs, `ActionSequenceV1` schemas (`additionalProperties: false`), and external boundaries.
- Preserve physical `Caps Lock` arming, `ESC` immediate abort, `HWND` focus-match enforcement, and secret masking.
- No secrets, tokens, or credentials committed to repository files or logs.
- **Tiered HITL (Human-in-the-Loop):**
  - *Tier 1 (Autonomous):* User-space `src/` edits, unit/integration tests, and `SDK/sync-origin.ps1` local build/deploy verification run autonomously end-to-end.
  - *Tier 2 (Explicit Approval Required):* `driver/` KMDF kernel changes, Windows Registry / filter driver installation, and remote `git push` require explicit human approval.
