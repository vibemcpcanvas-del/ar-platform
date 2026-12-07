# ADR-002: Target Boundaries, Minimal Port Traits & Rule of Three

- **Status:** Accepted (Complements `docs/ADR-001-orchestration-and-recipe-factory.md` without modifying `ADR-001`)
- **Date:** 2026-12-07
- **Scope:** `D:\ar-platform` (`ar-run` core boundary & future target runners)

## 1. Rule of Three — Deferring Premature Multi-Game Cartridge Abstraction
- Do NOT introduce a universal JSON domain cartridge (`ar-domain-cartridge.v1`) or dynamic KPI formula interpreter until **Target #1** is completed end-to-end and **2–3 concrete targets** empirically demonstrate shared duplication.
- Premature generalization creates brittle configuration DSLs; concrete strongly-typed target crates come first, and shared utilities are extracted only upon reaching the Rule of Three.

## 2. Hard-Pinned Core & Minimal 3-Port Boundary (`ar-run`)
The `ar-run` core permanently pins:
- **OS Capture & DPI:** `PerMonitorV2`, `LogicalToPhysicalPointForPerMonitorDPI`, negative virtual-desktop origin normalization (`SM_XVIRTUALSCREEN`, `SM_YVIRTUALSCREEN`), and 4-tier capture fallback (`WgcFramePool` -> `PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT)` -> `PrintWindow(PW_CLIENTONLY)` -> RAII `BitBlt`).
- **Safety HSM:** `statig` Hierarchical State Machine (`Idle`, `ActiveSession`, `AbortedS9`), unconditionally resetting to `Idle` on process restart.
- **Fail-Closed HID:** `KmdfDriverKernel` (`\\.\ArHidFilter`) never falls back to user-mode `SendInput` (`Enodev`/`Eacces` on disconnect); `DryRunRecordingKernel` is used exclusively for sandbox/CI.
- **No Real-Time VLM:** `ar-run` MUST NOT link HTTP clients (`reqwest`, `ureq`, `hyper`) or `ar-vlm-compiler`.

All external domain interaction passes strictly through **3 minimal Rust port traits** (`src/ar-run/src/ports.rs`):
1. `ScreenCapturePort` — captures client frame / `ProbeWindowInfo` (default: `ar-probe` 4-tier capture; test: `MockCapturePort`).
2. `ActuatorPort` — dispatches validated `ActionSequenceV1` (default: `KmdfDriverKernel` Fail-Closed & `DryRunRecordingKernel`).
3. `DomainSensorPack` — interprets captured frame data into `Blackboard` state for the `ReactiveSequence` BT (default: profile ROI evaluator; extensible per target).

## 3. Target Code vs. Data Bundle Separation
- Stateful target-specific logic lives in strongly-typed Rust crates under `src/targets/<game>-runner/`.
- Patch-volatile UI coordinates, behavior trees, templates, and evaluation fixtures live in isolated data bundles under `targets/<game>/` (`profiles/`, `trees/`, `assets/`, `fixtures/`).
