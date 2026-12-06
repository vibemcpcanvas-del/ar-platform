# AR-Platform Tool Contract (`PLATFORM_CONTRACT.md`)

All tools integrated into `D:\ar-platform` MUST obey these immutable ABI and safety invariants.

## 1. Dependency & Isolation Boundary
- Depend ONLY on `ar-posix` (`path = "../ar-posix"`), `serde`, `serde_json`, and minimal task-specific libraries.
- **FORBIDDEN:** Direct access to kernel internals (`S0~S9` state machine, `authority_guard.rs`, `hid_ioctl.rs`, `ImePolicy`, or raw screen pixel coordinates).
- All coordinates MUST be normalized `0..=1000` (`ar_posix::NormalizedRect`).

## 2. Standard GNU-Style I/O (`stdout` vs `stderr`)
- **`stdout`**: Emit ONLY a single valid `ar_posix::ActionSequenceV1` JSON (`schema_version = "ar-posix.v1"`).
- **`stderr`**: Emit all progress, diagnostics, and error logs exclusively to `stderr`.
- Validate the sequence with `sequence.validate()` before printing to `stdout`.
- Reject non-ASCII text in `PosixOp::TypeAscii` (`PosixErrno::Einval`).

## 3. Build, Deployment & Integrity Gate
1. `cargo test` MUST pass with 0 failures and **0 warnings**.
2. `cargo build --release` MUST succeed with **0 warnings**.
3. Deploy atomically (`.tmp` -> rename) to `D:\ar-platform\bin\<name>.exe`.
4. Register/update `D:\ar-platform\manifests\<name>.toml`.
5. Update `D:\ar-platform\contracts\checksums.sha256` with the SHA-256 hash of `bin/<name>.exe`.
6. Verify pipe compatibility:
   `<tool>.exe --cli --hwnd <HWND> ... | D:\ar-platform\bin\ar-sh.exe arm --hwnd <HWND>`
