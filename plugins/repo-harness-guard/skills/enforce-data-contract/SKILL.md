---
name: enforce-data-contract
description: Enforce Fail-Closed JSON/data contracts (schema_version, schema_sha256, additionalProperties false), block synthetic data contamination, quarantine invalid inputs, and forbid plaintext secrets.
---

# Enforce Data Contract

1. **Schema Binding (Fail-Closed):** Every contract payload MUST bind `schema_version` (e.g., `"ar-posix.v1"`) and verify `schema_sha256` / `checksums.sha256` before execution.
2. **Strict Object Boundaries:** Enforce `additionalProperties: false` in JSON Schemas and reject unknown or unvalidated fields at the boundary.
3. **Origin & Contamination Guard:** Require explicit `origin` enum classification on ingested datasets; route unverified or malformed records to `data/quarantine/` first rather than silently accepting or dropping them.
4. **Zero Plaintext Secrets:** Never persist raw credentials, tokens, or API keys in source, JSON drafts, or logs; reference `${VAR_NAME}` or OS keyring aliases (`{{SECRET:ALIAS}}`) only.
