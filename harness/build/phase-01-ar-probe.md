# Phase 01: Standalone GNU Tool `ar-probe`

- **Status:** `Complete`
- **Source inputs:** `AGENTS.md`, `GOALS.md`, `PLANS.md`, `SDK/PLATFORM_CONTRACT.md`

## Objective
Implement `ar-probe` as the first Phase 01 standalone GNU-style `ar-posix.v1` observer CLI with hexagonal isolation:
- `core.rs`: I/O-free pure coordinate validation (`0..=1000`), pixel mapping (`norm_to_client_px`), BGRA region `SHA-256` digest & luminance calculation, `ProbeBackend` trait, `MockProbeBackend`, and `#[serde(deny_unknown_fields)]` schemas.
- `win32.rs`: `#[cfg(windows)]` Win32 GDI/HWND adapter using RAII `Drop` guards for `HDC` and `HBITMAP` handles.
- `main.rs`: GNU-style CLI (`windows`, `inspect`, `--contract`) emitting structured `ar-posix.v1` JSON to `stdout`, diagnostics to `stderr`, and structured error JSON + non-zero exit on Fail-Closed violations.

## Target File List
- `PLANS.md`
- `harness/build/phase-01-ar-probe.md`
- `harness/build-log.md`
- `src/Cargo.toml`
- `src/ar-probe/Cargo.toml`
- `src/ar-probe/deploy.ps1`
- `src/ar-probe/src/core.rs`
- `src/ar-probe/src/win32.rs`
- `src/ar-probe/src/main.rs`
- `contracts/ar-probe.v1.schema.json`
- `contracts/checksums.sha256`
- `manifests/ar-probe.toml`

## Red / Green / Refactor Plan
1. **Red:** Write unit and contract tests in `src/ar-probe/src/core.rs` and `src/ar-probe/src/main.rs` covering:
   - Normalized coordinate bounds (`1001`, negative/unparseable, `x + w > 1000`, `w == 0`, `h == 0`) Fail-Closed rejection.
   - Invalid `HWND` and minimized (`IsIconic`) window rejection.
   - Foreground focus match (`is_foreground: true/false`), `#RRGGBB` pixel sampling, and deterministic region `SHA-256` + luminance computation via `MockProbeBackend`.
   - 1:1 serialization compatibility against `contracts/ar-probe.v1.schema.json`.
2. **Green:** Implement `core.rs`, `win32.rs`, and `main.rs` until `cargo test --workspace` passes with 0 warnings under `RUSTFLAGS="-D warnings"`.
3. **Refactor & Deploy:** Ensure zero duplicated logic, clean RAII guards in `win32.rs`, build release binary, atomically deploy `bin/ar-probe.exe`, and update `contracts/checksums.sha256` and `manifests/ar-probe.toml`.

## Verification Commands
- `cd src; $env:RUSTFLAGS="-D warnings"; cargo test --workspace`
- `cd src; $env:RUSTFLAGS="-D warnings"; cargo build --release --workspace`
- `SDK/catalog.ps1 --json`
- `python scripts/verify_workspace.py --strict --json`
- `git diff --check`

## Acceptance Criteria
- All 4 verification gates pass with 0 errors and 0 warnings (`all_ok: true`, 4/4 `PASS`).
- `ar-probe --contract` matches `contracts/ar-probe.v1.schema.json`.
- `harness/build-log.md` records observed verification output before marking `Complete`.
