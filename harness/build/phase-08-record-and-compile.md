# Phase 08 — `Record-and-Compile` (`ar-record`) Demonstration Trajectory Compiler

- **Status:** `Complete`
- **Governing Specs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `docs/ADR-001-orchestration-and-recipe-factory.md`, `docs/ADR-002-target-boundaries-and-rule-of-three.md`, `docs/ROADMAP.md`

## Scope
1. **Standalone GNU Tool `ar-record` (`src/ar-record`):**
   - Register `"ar-record"` in `src/Cargo.toml`, linking only `ar-posix`, `ar-humanizer`, `ar-lint`, `serde`, `serde_json`, `sha2` (zero HTTP/VLM dependencies).
   - Implement `ar-record compile --input <recording.json> --out-dir <DIR> [--tree-id <ID>] [--sequence-dir <REL>] [--seed <U64>] [--min-block-ms <U32>] [--max-block-ms <U32>]`:
     - Normalize any key dwell `< 35 ms` up to `>= 35 ms` (and preserve `ar-posix.v1` timing invariants).
     - Split recording into 2,000–4,000 ms atomic `ActionSequenceV1` blocks, each prefixed with a leading `KeyUp(UP)` (make_code `72`) safety guard + `WaitMs >= 35`.
     - Humanize (`ar-humanizer`) and statically validate every compiled block through `ar_lint::lint_sequence_json` **before** writing to `--out-dir`.
     - Emit an `ar-recipe-bt.v1` `ReactiveSequence` subtree JSON referencing the compiled blocks.
   - Support `--contract` and create `contracts/ar-record.v1.schema.json`, `manifests/ar-record.toml`, `src/ar-record/deploy.ps1`.
   - Extend `SDK/sync-origin.ps1` (9 binaries including `ar-record.exe`) and verify `SDK/catalog.ps1 --json` **9/9 PASS**.
2. **8-Second Synthetic Demo Recording E2E (`maple-hunter`):**
   - Create `targets/maple-hunter/fixtures/demo_recording.json` (8,000 ms recording including short `18 ms` key taps and continuous movement).
   - Compile with `bin/ar-record.exe compile`, verify 2–3 atomic blocks (2,000–4,000 ms each), all dwell `>= 35 ms`, `bin/ar-lint.exe` PASS on every block, and `SDK/eval-recipe.ps1 -Name "maple-hunter" --json` PASS.

## Verification Gate (Red -> Green -> Parity)
- `RUSTFLAGS="-D warnings" cargo test --workspace` (0 failed, 0 warnings)
- `RUSTFLAGS="-D warnings" cargo build --release --workspace` (0 warnings)
- `src\ar-record\deploy.ps1` & `SDK/catalog.ps1 --json` (**9/9 PASS**)
- `bin/ar-record.exe compile` on `targets/maple-hunter/fixtures/demo_recording.json` + `bin/ar-lint.exe` + `SDK/eval-recipe.ps1 -Name "maple-hunter" --json` (`PASS`)
- `py -3 scripts/verify_workspace.py --strict --json` (`ok: true`, `error_count: 0`)
- `git diff --check` (exit 0)
