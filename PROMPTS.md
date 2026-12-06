# PROMPTS.md

Reusable entry points for Codex CLI (`gpt-6-luna` / `coarena` / `xhigh`).

## 1. Repository Orientation (Read-Only)
> Read `AGENTS.md`, `GOALS.md`, `PLANS.md`, and `harness/build-log.md`. Summarize current phase status, blockers, and verification commands without modifying any files.

## 2. Execute One Approved Phase (TDD & Tiered HITL)
> Read `AGENTS.md` and `harness/build/phase-<NN>-<slug>.md`. Perform a read-only preflight and propose the exact file list first. Follow **Tiered HITL**: user-space `src/` edits, `cargo test --workspace`, and `SDK/sync-origin.ps1` run autonomously after phase approval; `driver/` KMDF changes, Windows Registry edits, and remote `git push` require explicit human approval. Use Red -> Green -> Refactor and run `py -3 scripts/verify_workspace.py --strict` (or non-WindowsApps `python`), `cargo test --workspace` (`RUSTFLAGS="-D warnings"`), and `SDK/catalog.ps1 --json`. Stop after this phase.

## 3. Independent Review (`/review` with Luna xhigh)
> Switch to `gpt-6-luna` (`coarena`, `xhigh` reasoning). Review the current `git diff` against `GOALS.md` and the active phase contract. Report correctness, security, and regression risks with file/line evidence.

## 4. Phase Handoff & Build Log Update
> Update only `harness/build-log.md` with observed commands, pass/fail results, and limitations for the completed phase. Run `py -3 scripts/verify_workspace.py --strict` (or non-WindowsApps `python`) and `git diff --check`.
