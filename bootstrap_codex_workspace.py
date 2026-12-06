#!/usr/bin/env python3
"""
Codex CLI (GPT-6 Luna / CoArena) Official-First Workspace & Harness Bootstrapper.
Standard library only (Python 3.11+). Safe for WSL 2 / Linux / macOS.
"""
from __future__ import annotations

import argparse
import json
import os
import stat
import subprocess
import sys
from pathlib import Path

AGENTS_MD = """# AGENTS.md

Lean repository map for Codex CLI (`gpt-6-luna` via `coarena`). Keep this file under 100 lines.

## Source-of-Truth Map
- `GOALS.md`: outcomes, acceptance criteria, non-goals, and security invariants.
- `PLANS.md`: ordered phase roadmap (ExecPlan).
- `PROMPTS.md`: reusable phase entry, verification, and review prompts.
- `harness/build/phase-<NN>-<slug>.md`: single-phase contract and Red/Green/Refactor plan.
- `harness/build-log.md`: append-only observed execution and verification evidence.
- `harness/context/phase-<NN>-<slug>-context.md`: created only after phase approval for material decisions.

## Model & Reasoning Allocation
- Default & architecture/review/execution: `gpt-6-luna` via `coarena` (reasoning: `xhigh`).
- Fallback profiles (`.codex/config.toml`): `gpt-6.2-sol` (`medium`), `gpt-6.2-astra` (`high` / `xhigh`).
- Subagents & session resume: use `scripts/codex_subagent.py` with the CoArena API key pool.

## Mandatory Verification Gate
Before claiming any task or phase complete, run:
~~~bash
python3 scripts/verify_workspace.py --strict
git diff --check
~~~
Plus the repository test suite when application tests exist. Never mark a phase `Complete` without observed command output recorded in `harness/build-log.md`.

## Boundaries & Resource Hygiene
- Never edit or weaken failing tests to force a green build; fix implementation or request approval.
- Keep commits, pushes, credentials, external writes, and infrastructure changes behind explicit human approval.
- Limit concurrent heavy builds/tests on shared local machines, stop spawned background jobs, and remove temporary files before handoff.
"""

GOALS_MD = """# GOALS.md

## Project Purpose
- [Fill in 1-2 sentences describing the repository objective.]

## Desired Outcomes & Success Conditions
- Deterministic verification (`python3 scripts/verify_workspace.py --strict`) passes on every commit.
- Every implementation phase is backed by reproducible tests and observed evidence in `harness/build-log.md`.

## Scope & Explicit Non-Goals
- **In Scope**: Repository-local code, automated tests, and deterministic verification scripts.
- **Non-Goals**: Unapproved external side effects, silent test deletions, or undocumented architecture drift.

## Security, Reliability & Recovery Constraints
- Zero-trust validation for untrusted inputs, parsers, and external boundaries.
- Every phase must run on an isolated Git branch or `git worktree` with small rollback checkpoints.
- No secrets, tokens, or credentials committed to repository files or logs.
"""

PLANS_MD = """# PLANS.md

Living execution plan (ExecPlan) for phased, human-gated development.

## Phase Roadmap
1. **Phase 00 — Repository Foundation** (`harness/build/phase-00-repository-foundation.md`)
   - Objective: Lock down workspace harness, `.codex/config.toml`, deterministic verification script, and pre-commit gate.
   - Status: `Not started`
2. **Phase 01 — Core Implementation** *(Add phase file only after Phase 00 passes)*
   - Objective: Implement first bounded feature via Red -> Green -> Refactor -> Verify.
"""

PROMPTS_MD = """# PROMPTS.md

Reusable entry points for Codex CLI (`gpt-6-luna` / `coarena` / `xhigh`).

## 1. Repository Orientation (Read-Only)
> Read `AGENTS.md`, `GOALS.md`, `PLANS.md`, and `harness/build-log.md`. Summarize current phase status, blockers, and verification commands without modifying any files.

## 2. Execute One Approved Phase (TDD)
> Read `AGENTS.md` and `harness/build/phase-<NN>-<slug>.md`. Perform a read-only preflight and propose the exact file list first. After approval, follow Red (failing test) -> Green (minimal fix) -> Refactor -> run `python3 scripts/verify_workspace.py --strict` and project tests. Stop after this phase.

## 3. Independent Review (`/review` with Luna xhigh)
> Switch to `gpt-6-luna` (`coarena`, `xhigh` reasoning). Review the current `git diff` against `GOALS.md` and the active phase contract. Report correctness, security, and regression risks with file/line evidence.

## 4. Phase Handoff & Build Log Update
> Update only `harness/build-log.md` with observed commands, pass/fail results, and limitations for the completed phase. Run `python3 scripts/verify_workspace.py --strict` and `git diff --check`.
"""

PHASE_00_MD = """# Phase 00: Repository Foundation

- **Status:** `Not started`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`

## Objective
Establish a verified, minimal engineering harness and deterministic pre-commit gate before writing application code.

## In-Scope Work
- Verify `.codex/config.toml`, `.codex/rules/default.rules`, and `.agents/plugins/marketplace.json`.
- Verify `scripts/verify_workspace.py --strict` and `.git/hooks/pre-commit`.
- Register official OpenAI plugin marketplace (`openai/plugins`) when online.

## Explicit Non-Goals
- No application business logic or external production deployment.

## Approval Gate
Present exact files to be created or modified and wait for explicit confirmation before writes.

## Red, Green, Refactor, and Verification Plan
1. **Red:** Confirm `verify_workspace.py --strict` catches deliberate policy or evidence violations.
2. **Green:** Confirm clean workspace passes `python3 scripts/verify_workspace.py --strict --json`.
3. **Verification Commands:**
   - `python3 scripts/verify_workspace.py --strict --json`
   - `git diff --check`

## Acceptance Criteria
- All strict harness checks exit `0`.
- `harness/build-log.md` records observed verification output.
"""

BUILD_LOG_MD = """# Build Log

Source of truth for observed implementation progress and verification evidence. Append-only.

## Phase Summary

| Phase | Status | Branch | Started | Completed | Evidence | Blockers |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| Phase 00 — Repository Foundation | `Not started` | `main` | - | - | - | None |

## Activity Log

<!-- Append timestamped entries with observed command evidence only. -->
"""

CONTEXT_README_MD = """# Phase Context Directory

Create `phase-<NN>-<phase-slug>-context.md` here **only** when a phase begins after explicit approval.
Record material architectural decisions, invariants, and blockers—never raw command transcripts or secrets.
"""

CONFIG_TOML = """# Codex CLI Project Configuration (loaded for trusted projects)
# Docs: https://learn.chatgpt.com/docs/models & https://developers.openai.com/plugins/build/plugins

model = "gpt-6-luna"
model_provider = "coarena"
model_reasoning_effort = "xhigh"
sandbox_mode = "workspace-write"
approval_policy = "on-request"

[profiles.luna]
model = "gpt-6-luna"
model_provider = "coarena"
model_reasoning_effort = "xhigh"

[profiles.astra]
model = "gpt-6.2-astra"
model_reasoning_effort = "high"

[profiles.astra_deep]
model = "gpt-6.2-astra"
model_reasoning_effort = "xhigh"

[profiles.sol]
model = "gpt-6.2-sol"
model_reasoning_effort = "medium"

[plugins."repo-harness-guard@local-repo"]
enabled = true
"""

DEFAULT_RULES = """# Codex CLI Deterministic Shell Command Rules (.codex/rules/default.rules)
# Ref: https://learn.chatgpt.com/docs/agent-configuration/agents-md

prefix_rule(
    pattern = ["rm", "-rf"],
    decision = "forbidden",
    justification = "Recursive force delete is blocked; remove specific files explicitly.",
)

prefix_rule(
    pattern = ["git", "push", "--force"],
    decision = "forbidden",
    justification = "Force-pushing history requires manual execution outside the agent.",
)

prefix_rule(
    pattern = ["git", "reset", "--hard"],
    decision = "prompt",
    justification = "Hard reset discards uncommitted work; require explicit human approval.",
)
"""

MARKETPLACE_JSON = {
    "name": "local-repo",
    "plugins": [
        {
            "name": "repo-harness-guard",
            "source": {
                "source": "local",
                "path": "./plugins/repo-harness-guard",
            },
            "policy": {
                "installation": "AVAILABLE",
                "authentication": "ON_INSTALL",
            },
            "category": "Productivity",
            "interface": {
                "displayName": "Repo Harness Guard",
            },
        }
    ],
}

PLUGIN_MANIFEST_JSON = {
    "name": "repo-harness-guard",
    "version": "1.0.0",
    "description": "Repository-local harness authoring and deterministic verification skill.",
    "skills": "./skills/",
}

HARNESS_AUTHOR_SKILL_MD = """---
name: harness-author
description: Create, review, and tighten a right-sized repository engineering harness (AGENTS.md, PLANS.md, GOALS.md, harness/build/, harness/build-log.md) without silently starting application implementation.
---

# Harness Author Skill

Follow the official OpenAI Codex iterative workflow recipe:
1. Run read-only discovery on `AGENTS.md`, `PLANS.md`, `GOALS.md`, `harness/build-log.md`, and existing tests first.
2. Freeze the exact file list and wait for explicit approval before writing.
3. For `harness-only` or `planning-only` requests, never create application source code, dependencies, or infrastructure files.
4. Keep `AGENTS.md` under 100 lines and move phase contracts into `harness/build/phase-<NN>-<slug>.md`.
5. Run `python3 scripts/verify_workspace.py --strict --json` and `git diff --check` before handoff.
"""

GITIGNORE = """__pycache__/
*.py[cod]
.venv/
.pytest_cache/
.mypy_cache/
.ruff_cache/
.env
.env.*
*.log
tmp/
"""

VERIFY_WORKSPACE_PY = r'''#!/usr/bin/env python3
"""
Deterministic Harness & Workspace Verifier (Standard Library Only).
Emits actionable remediation instructions in error messages so Codex can self-correct.
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

MAX_AGENTS_LINES = 100
REQUIRED_FILES = [
    "AGENTS.md",
    "GOALS.md",
    "PLANS.md",
    "PROMPTS.md",
    ".codex/config.toml",
    ".codex/rules/default.rules",
    ".agents/plugins/marketplace.json",
    "harness/build-log.md",
]


def add_finding(findings: list[dict], level: str, check: str, message: str, fix: str) -> None:
    findings.append({"level": level, "check": check, "message": message, "fix": fix})


def check_required_files(root: Path, findings: list[dict]) -> None:
    for rel in REQUIRED_FILES:
        if not (root / rel).is_file():
            add_finding(
                findings,
                "error",
                "required_file",
                f"Missing required harness file: {rel}",
                f"Re-run `python3 bootstrap_codex_workspace.py --target .` or restore `{rel}`.",
            )


def check_agents_budget(root: Path, findings: list[dict]) -> None:
    agents = root / "AGENTS.md"
    if not agents.is_file():
        return
    lines = agents.read_text(encoding="utf-8").splitlines()
    if len(lines) > MAX_AGENTS_LINES:
        add_finding(
            findings,
            "error",
            "agents_line_budget",
            f"AGENTS.md has {len(lines)} lines (limit: {MAX_AGENTS_LINES}).",
            "Keep AGENTS.md lean as a map; move detailed procedures to `harness/build/` or skills.",
        )


def check_config_toml(root: Path, findings: list[dict]) -> None:
    cfg_path = root / ".codex/config.toml"
    if not cfg_path.is_file():
        return
    try:
        data = tomllib.loads(cfg_path.read_text(encoding="utf-8"))
    except Exception as exc:
        add_finding(
            findings,
            "error",
            "config_toml_parse",
            f"Invalid TOML in .codex/config.toml: {exc}",
            "Fix TOML syntax in `.codex/config.toml` and re-run verification.",
        )
        return
    for key in ("model", "sandbox_mode", "approval_policy"):
        if key not in data:
            add_finding(
                findings,
                "error",
                "config_toml_keys",
                f"Missing `{key}` in .codex/config.toml.",
                f"Set `{key}` in `.codex/config.toml` (e.g. model = \"gpt-6-luna\").",
            )


def check_marketplace_and_plugins(root: Path, findings: list[dict]) -> None:
    mp_path = root / ".agents/plugins/marketplace.json"
    if not mp_path.is_file():
        return
    try:
        mp = json.loads(mp_path.read_text(encoding="utf-8"))
    except Exception as exc:
        add_finding(
            findings,
            "error",
            "marketplace_json",
            f"Invalid JSON in .agents/plugins/marketplace.json: {exc}",
            "Fix JSON syntax in `.agents/plugins/marketplace.json`.",
        )
        return
    for entry in mp.get("plugins", []):
        src = entry.get("source", {})
        rel_path = src.get("path", "")
        if not rel_path.startswith("./"):
            add_finding(
                findings,
                "error",
                "plugin_path_prefix",
                f"Plugin `{entry.get('name')}` source.path `{rel_path}` must start with `./`.",
                "Update `source.path` in `.agents/plugins/marketplace.json` to use a `./`-prefixed relative path.",
            )
            continue
        plugin_dir = (root / rel_path).resolve()
        if not str(plugin_dir).startswith(str(root.resolve())):
            add_finding(
                findings,
                "error",
                "plugin_path_traversal",
                f"Plugin path `{rel_path}` escapes repository root.",
                "Point `source.path` to a directory inside the repository.",
            )
            continue
        manifest = plugin_dir / ".codex-plugin/plugin.json"
        portable = plugin_dir / "plugin.json"
        if not manifest.is_file() and not portable.is_file():
            add_finding(
                findings,
                "error",
                "plugin_manifest",
                f"No plugin manifest found in `{rel_path}`.",
                "Add `.codex-plugin/plugin.json` or root `plugin.json`.",
            )
        skills_dir = plugin_dir / "skills"
        if skills_dir.is_dir():
            for skill_md in skills_dir.glob("*/SKILL.md"):
                text = skill_md.read_text(encoding="utf-8")
                if not re.match(r"^---\s*\n.*?name:\s*[a-z0-9-]+\s*\n.*?description:\s*.+\n---", text, re.S):
                    add_finding(
                        findings,
                        "error",
                        "skill_frontmatter",
                        f"Invalid YAML frontmatter in {skill_md.relative_to(root)}.",
                        "Ensure `SKILL.md` starts with `---` containing lowercase hyphenated `name` and non-empty `description`.",
                    )


def check_build_log_evidence(root: Path, findings: list[dict]) -> None:
    log_path = root / "harness/build-log.md"
    if not log_path.is_file():
        return
    for idx, line in enumerate(log_path.read_text(encoding="utf-8").splitlines(), start=1):
        if line.startswith("|") and "`Complete`" in line:
            cols = [c.strip() for c in line.strip("|").split("|")]
            if len(cols) >= 6 and cols[5] in ("", "-", "TBD", "None"):
                add_finding(
                    findings,
                    "error",
                    "evidence_required",
                    f"harness/build-log.md line {idx} marks a phase `Complete` without recorded evidence.",
                    "Record observed verification command output/links in the Evidence column before setting Status to `Complete`.",
                )


def check_git_diff(root: Path, findings: list[dict]) -> None:
    if not (root / ".git").exists():
        add_finding(
            findings,
            "warning",
            "git_repo",
            "Directory is not a Git repository.",
            "Run `git init` to enable checkpoint commits and pre-commit enforcement.",
        )
        return
    res = subprocess.run(
        ["git", "diff", "--check"],
        cwd=root,
        capture_output=True,
        text=True,
        check=False,
    )
    if res.returncode != 0:
        add_finding(
            findings,
            "error",
            "git_diff_check",
            f"`git diff --check` failed: {res.stdout.strip()}",
            "Remove trailing whitespace or conflict markers before committing.",
        )


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify Codex CLI workspace harness.")
    parser.add_argument("--root", default=".", help="Repository root path")
    parser.add_argument("--strict", action="store_true", help="Exit non-zero on any error")
    parser.add_argument("--json", action="store_true", help="Output machine-readable JSON")
    args = parser.parse_args()

    root = Path(args.root).resolve()
    findings: list[dict] = []

    check_required_files(root, findings)
    check_agents_budget(root, findings)
    check_config_toml(root, findings)
    check_marketplace_and_plugins(root, findings)
    check_build_log_evidence(root, findings)
    check_git_diff(root, findings)

    errors = [f for f in findings if f["level"] == "error"]
    ok = len(errors) == 0
    report = {
        "ok": ok,
        "root": str(root),
        "error_count": len(errors),
        "warning_count": len(findings) - len(errors),
        "findings": findings,
    }

    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    else:
        status = "PASS" if ok else "FAIL"
        print(f"[verify_workspace] {status} (errors={len(errors)}, warnings={report['warning_count']})")
        for item in findings:
            print(f"  - [{item['level'].upper()}] {item['check']}: {item['message']}")
            print(f"    Fix: {item['fix']}")

    return 0 if (ok or not args.strict) else 1


if __name__ == "__main__":
    sys.exit(main())
'''

PRE_COMMIT_HOOK = """#!/usr/bin/env bash
set -euo pipefail
REPO_ROOT="$(git rev-parse --show-toplevel)"
if command -v py >/dev/null 2>&1; then
  PY_CMD="py -3"
elif command -v python >/dev/null 2>&1 && [[ "$(command -v python)" != *"WindowsApps"* ]]; then
  PY_CMD="python"
elif command -v python3 >/dev/null 2>&1 && [[ "$(command -v python3)" != *"WindowsApps"* ]]; then
  PY_CMD="python3"
else
  echo "ERROR: No non-WindowsApps Python 3 interpreter found." >&2
  exit 1
fi
$PY_CMD "$REPO_ROOT/scripts/verify_workspace.py" --root "$REPO_ROOT" --strict
"""


def write_file(path: Path, content: str, force: bool = False, executable: bool = False) -> str:
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists() and not force:
        return "skipped"
    path.write_text(content, encoding="utf-8", newline="\n")
    if executable:
        mode = path.stat().st_mode
        path.chmod(mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return "written"


def ensure_git_repo(root: Path) -> None:
    if not (root / ".git").exists():
        subprocess.run(["git", "init", "-b", "main"], cwd=root, check=True, capture_output=True)


def main() -> int:
    parser = argparse.ArgumentParser(description="Bootstrap a Codex CLI (GPT-6 Luna / CoArena) harness repository.")
    parser.add_argument("--target", default=".", help="Target repository directory")
    parser.add_argument("--force", action="store_true", help="Overwrite existing harness files")
    parser.add_argument("--skip-git", action="store_true", help="Do not initialize git or install pre-commit hook")
    args = parser.parse_args()

    root = Path(args.target).resolve()
    root.mkdir(parents=True, exist_ok=True)

    files: list[tuple[str, str, bool]] = [
        (".gitignore", GITIGNORE, False),
        ("AGENTS.md", AGENTS_MD, False),
        ("GOALS.md", GOALS_MD, False),
        ("PLANS.md", PLANS_MD, False),
        ("PROMPTS.md", PROMPTS_MD, False),
        (".codex/config.toml", CONFIG_TOML, False),
        (".codex/rules/default.rules", DEFAULT_RULES, False),
        (".agents/plugins/marketplace.json", json.dumps(MARKETPLACE_JSON, indent=2) + "\n", False),
        ("plugins/repo-harness-guard/.codex-plugin/plugin.json", json.dumps(PLUGIN_MANIFEST_JSON, indent=2) + "\n", False),
        ("plugins/repo-harness-guard/skills/harness-author/SKILL.md", HARNESS_AUTHOR_SKILL_MD, False),
        ("harness/build/phase-00-repository-foundation.md", PHASE_00_MD, False),
        ("harness/build-log.md", BUILD_LOG_MD, False),
        ("harness/code_review/.gitkeep", "", False),
        ("harness/context/README.md", CONTEXT_README_MD, False),
        ("scripts/verify_workspace.py", VERIFY_WORKSPACE_PY, True),
    ]

    summary = {"written": [], "skipped": []}
    for rel, content, is_exec in files:
        state = write_file(root / rel, content, force=args.force, executable=is_exec)
        summary[state].append(rel)

    if not args.skip_git:
        ensure_git_repo(root)
        hook_path = root / ".git/hooks/pre-commit"
        write_file(hook_path, PRE_COMMIT_HOOK, force=True, executable=True)
        summary["written"].append(".git/hooks/pre-commit")

    print(json.dumps(summary, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
