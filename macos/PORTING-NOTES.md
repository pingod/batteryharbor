# macOS reference (read-only)

This directory is the upstream macOS implementation, kept as the reference for the Linux
port. It is **not** built by this repository.

- Paths inside these files are historical: they refer to `Sources/`, `Devices/` and
  `scripts/` as they were before the port moved them to `macos/`, `data/devices/` and the
  root `scripts/`.
- `macos/.github/workflows/` is the original macOS CI and release-candidate workflow.
- `macos/scripts/` holds the macOS-only release tooling (codesign, DMG, notarization).
- The Rust port's behaviour is pinned against this code by
  `crates/batteryharbor-core/tests/registry_decision.rs`, which ports
  `macos/BatteryHarborTests/RegistryDecisionTests.swift` case for case.

Upstream: <https://github.com/caigg188/batteryharbor>, MIT, Copyright © 2026 caigg188.
