# Phase 00: Repository Foundation & Harness Integration

- **Status:** `Complete`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`

## Objective
Integrate the `tes/` Codex CLI engineering harness, `.codex/config.toml` (`gpt-6-luna` / `coarena` / `xhigh`), 5 core skills, deterministic `verify_workspace.py` pre-commit gate, and `SDK/` SHA-256 verification gates on top of the `v1.0.0` `ar-posix` / `adaptive-runner-v4` / `ar-vlm-compiler` baseline.

## In-Scope Work
- Restore `src/` to `v1.0.0` clean kernel baseline and remove experimental `boot/` & Desktop shortcut.
- Install `AGENTS.md`, `GEMINI.md`, `GOALS.md`, `PLANS.md`, `PROMPTS.md`, `.codex/`, `.agents/plugins/marketplace.json`, `plugins/repo-harness-guard/`, and 5 skills (`harness-author`, `hihi`, `enforce-data-contract`, `verify-agent-evals`, `govern-release-parity`).
- Port `scripts/verify_workspace.py`, `setup_codex_plugins.sh`, `bootstrap_codex_workspace.py`, and `.git/hooks/pre-commit`.
- Add `.github/workflows/ci.yml` and `README.md`.

## Verification Commands
- `python scripts/verify_workspace.py --strict --json`
- `git diff --check`
- `cd src; $env:RUSTFLAGS="-D warnings"; cargo test --workspace; cargo build --release --workspace`
- `SDK/catalog.ps1 --json`

## Acceptance Criteria
- All 4 verification gates pass with 0 errors and 0 warnings.
- `harness/build-log.md` records observed verification output before tagging `v1.2.0`.
