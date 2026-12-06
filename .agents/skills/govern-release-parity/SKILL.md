---
name: govern-release-parity
description: Govern SemVer tagging on verified milestones, automatic SHA-256 checksum parity on bin/ rebuilds, and hexagonal separation between pure core logic and I/O adapters.
---

# Govern Release Parity

1. **Verified Milestones Only:** Issue SemVer tags (`vX.Y.Z`) only after all workspace tests, release builds (`RUSTFLAGS="-D warnings"`), and `verify_workspace.py --strict` pass on a clean working tree.
2. **Checksum Parity:** Every rebuild or deployment to `bin/` MUST atomically recompute `contracts/checksums.sha256` and pass `SDK/catalog.ps1 --json` (`all_ok: true`).
3. **Hexagonal Isolation:** Keep pure contract/domain logic (`ar-posix`, `state_machine.rs`) strictly isolated from OS/CLI/driver I/O adapters (`ar_sh.rs`, `hid_ioctl.rs`, `SDK/*.ps1`).
