# Security Policy

## Supported Versions

Only the `v4.x` release line is supported. Legacy `v3.4.0` is frozen and receives no security updates.

| Version | Supported |
| :--- | :--- |
| `4.x` | Yes |
| `< 4.0` | No |

## Security Architecture Guarantees

- **Kernel Control Device Isolation (`[IOCTL-03]`):** `\\Device\\ArHidFilter` (`\\.\ArHidFilter`) is created with `SDDL_DEVOBJ_SYS_ALL_ADM_ALL` so non-administrator processes receive `ACCESS_DENIED`.
- **Volatile Secret Handling (`[INV-02]`):** Credential placeholders (`{{SECRET:ALIAS}}`) are resolved from Windows Credential Manager / DPAPI only during `S8` (`RealtimeMotorLoop`) into `zeroize::Zeroizing<String>` and zeroized immediately upon sequence completion or emergency abort.
- **No Telemetry or Keylogging (`[FACT-04]`):** Zero keystroke logging, `.arlog` files, or network telemetry exist in this codebase.
- **Deterministic Authority Guard (`[INV-01]`):** No state path from `S0` can reach `S8` without explicit visual approval (`S4`), persistence (`S5`), target `HWND` lock (`S6`), and armed tray state (`S7`).

## Reporting a Vulnerability

Please report suspected vulnerabilities privately via GitHub Security Advisories ("Report a vulnerability" in the repository **Security** tab) rather than opening a public issue.

Include:
1. Affected component (`src-tauri` module or `driver/ar_hid_filter.c` IOCTL handler).
2. Reproduction steps or minimal proof-of-concept.
3. Expected vs. observed security invariant violation.

We aim to acknowledge reports within 48 hours and provide a remediation plan within 7 days.
