# References

Supporting documentation, external references, and project links live here.

## Documents

- [Project structure](project-structure.md) — base workspace and folder layout
- [Collaboration guide](collaboration-guide.md) — how to explain the project: domain
  background, explanation rules, and a growing filesystem glossary
- [Testing](testing.md) — how the suite runs on a developer machine: nextest as the
  default runner with `cargo test` as the fallback, the doctest step, the flag
  mapping, test groups for suites that must not overlap, and where plain
  `cargo test` still applies
- [Windows test environment](windows-test-environment.md) — running the test suite on
  a real Windows kernel from Linux: the dev machine through `hc` (default), the
  Recycle Bin test group, and the provisioned QEMU VM fallback with its invariants
- [Property-test evidence](property-test-evidence.md) — the property test from
  MOR-17 to MOR-25 that caught a defect the unit tests missed, and the regression
  seeds that remain unconfirmed
- [MOR-26 completion report](mor-26-completion-report.md) — the POC acceptance steps
  (observed and not observed), gates, and performance values for the shipped plugins

This folder is intentionally minimal at the start. Add reference documents and links as the project develops, and surface them in [AGENTS.md](../../AGENTS.md).
