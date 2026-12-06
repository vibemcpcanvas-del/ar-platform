# AR-Platform (`D:\ar-platform`)

Fail-Closed POSIX-style input kernel (`adaptive-runner-v4`, `ar-sh`) and standalone GNU CLI tool asset hub (`ar-vlm-compiler` and `ar-posix.v1` utilities).

## Repository Layout
- `src/`: Unified Cargo workspace (`ar-posix`, `adaptive-runner-v4`, `ar-vlm-compiler`).
- `bin/`: Locally deployed release binaries (excluded from Git via `.gitignore`).
- `contracts/`: `ar-posix.v1.schema.json`, `catalog.v1.json`, and `checksums.sha256`.
- `manifests/`: Per-tool `.toml` I/O and contract descriptors.
- `recipes/`: Standard PowerShell execution recipes (`run-vlm-task.ps1`, `open-studio.ps1`).
- `SDK/`: Scaffolding, catalog verification, and origin-sync automation.
- `harness/`, `.codex/`, `.agents/`, `plugins/`, `scripts/`: Engineering harness, pre-commit verifier, and 5 core governance skills.

## Embedded Harness Policy & 5 Core Skills
- Governed by [AGENTS.md](AGENTS.md) (<100 lines), [GEMINI.md](GEMINI.md), [GOALS.md](GOALS.md), [PLANS.md](PLANS.md), and [PROMPTS.md](PROMPTS.md).
- Default Codex CLI model: `gpt-6-luna` via `coarena` (`xhigh` reasoning), with fallback profiles in `.codex/config.toml`.
- Five skills installed under both `.agents/skills/` and `plugins/repo-harness-guard/skills/`:
  1. `harness-author` — read-only discovery, approval gate, and `AGENTS.md` line budget.
  2. `hihi` — full-fidelity technical execution without hedging or stubs.
  3. `enforce-data-contract` — `schema_version` / `schema_sha256` binding, `additionalProperties: false`, zero plaintext secrets.
  4. `verify-agent-evals` — evidence-first verification, `RUSTFLAGS="-D warnings"`, bounded 3-round self-healing.
  5. `govern-release-parity` — verified SemVer tags, `checksums.sha256` parity, hexagonal core/I/O isolation.

## Core SDK Scripts
- **Sync & Rebuild from Origin (`SDK/sync-origin.ps1`):**
  ```powershell
  D:\ar-platform\SDK\sync-origin.ps1
  ```
  Fails closed on dirty working tree, runs `git pull --ff-only`, `cargo test/build --release --workspace` (`-D warnings`), deploys binaries to `bin/`, updates `contracts/checksums.sha256`, and verifies `SDK/catalog.ps1 --json`.
- **Asset Catalog & Integrity Check (`SDK/catalog.ps1`):**
  ```powershell
  D:\ar-platform\SDK\catalog.ps1
  D:\ar-platform\SDK\catalog.ps1 --json
  ```
- **Scaffold a New `ar-posix.v1` Tool (`SDK/new-tool.ps1`):**
  ```powershell
  D:\ar-platform\SDK\new-tool.ps1 -Name "ar-example" -Summary "One-line description"
  ```
