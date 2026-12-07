# AGENTS.md

Lean repository map for `D:\ar-platform` (`gpt-6-luna` via `coarena`). Keep this file under 100 lines.

## Source-of-Truth Map
- `GOALS.md`: outcomes, acceptance criteria, non-goals, and security invariants.
- `PLANS.md`: ordered phase roadmap (ExecPlan).
- `PROMPTS.md`: reusable phase entry, verification, and review prompts.
- `docs/ADR-001-orchestration-and-recipe-factory.md`: permanent orchestration & recipe-factory baseline.
- `docs/ADR-002-target-boundaries-and-rule-of-three.md`: 3-port boundary & Rule of Three target isolation.
- `docs/ROADMAP.md`: Phase 06C -> 07A -> 07B -> 08 execution roadmap.
- `SDK/PLATFORM_CONTRACT.md`: immutable `ar-posix.v1` tool ABI & isolation contract.
- `harness/build/phase-<NN>-<slug>.md`: single-phase contract and Red/Green/Refactor plan.
- `harness/build-log.md`: append-only observed execution and verification evidence.
- `harness/context/phase-<NN>-<slug>-context.md`: created only after phase approval for material decisions.

## Model & Reasoning Allocation
- Default & architecture/review/execution: `gpt-6-luna` via `coarena` (reasoning: `xhigh`).
- Fallback profiles (`.codex/config.toml`): `gpt-6.2-sol` (`medium`), `gpt-6.2-astra` (`high` / `xhigh`).

## Mandatory Verification Gate
Before claiming any task or phase complete, run (use `py -3` or non-WindowsApps `python` on Windows to avoid Store `python3` alias hangs):
~~~bash
py -3 scripts/verify_workspace.py --strict
git diff --check
~~~
And in `src/` + `SDK/`:
~~~powershell
cd src; $env:RUSTFLAGS="-D warnings"; cargo test --workspace
..\SDK\catalog.ps1 --json
~~~
Never mark a phase `Complete` without observed command output recorded in `harness/build-log.md`.

## Boundaries & Resource Hygiene
- **Zero User Burden:** Never ask the user to run CLI commands or manage docs manually; propose the exact file list for approval, then autonomously implement, verify, log evidence in `harness/build-log.md`, and report in plain Korean.
- **Immutable Safety Boundaries:** Never weaken `ar-posix.v1` ABI (`additionalProperties: false`), `authority_guard.rs` (`HWND` focus match, physical `Caps Lock` arming / `ESC` abort, secret masking), or `contracts/checksums.sha256` integrity.
- Never edit or weaken failing tests to force a green build. Keep commits, pushes, credentials, and external writes behind explicit human approval.
- Stop spawned background jobs and remove temporary files before handoff.
