---
name: engine-slice
description: Implement one engine implementation slice (E1-E7) from docs/specs/engine.md. Use when starting, continuing, or verifying a slice such as the fake provider, a platform provider, or change notifications.
---

# Taking one engine slice

The slices live in `docs/specs/engine.md` section 10. Pick one. Do not span two.

## Before writing code

1. Read the slice's row and the spec sections it names. If the task is ambiguous,
   write down the reading you chose before you code against it.
2. Check what already exists. A missing piece may belong to a later slice.
3. Name the tests you intend to write. If you cannot name one, the slice is not
   understood yet.

## Implementing

- One concern per commit. A slice that renames things and adds behaviour is two
  slices wearing one hat.
- No `unwrap`, `expect`, or `panic!` outside `#[cfg(test)]`. Return the typed error.
- Deterministic tests: sort before asserting on ordering; never rely on the OS
  enumeration order.
- Platform-specific code lives only in `engine-platform-*`. If you need
  `cfg(target_os)` in `engine-core`, the design is wrong.

## Gates, in this order

    cargo test -p <crate>
    cargo clippy -p <crate> --all-targets -- -D warnings
    cargo doc -p <crate> --no-deps
    cargo check -p <crate> --all-targets --target x86_64-unknown-linux-gnu

Report the exact output, not a summary. If a gate fails, fix it before claiming
the slice is done.

## Contract tests (E2 onwards)

A contract test suite runs the same assertions against every `Vfs`
implementation: the in-memory fake, then Linux, then Windows. When you add a
provider, point the existing suite at it; do not write a provider-specific
happy-path test instead.

## Finishing

- Update the spec if reality changed a decision. The spec and the code must not
  disagree on names or semantics.
- Tick the task in `.kiro/specs/plugin-runtime/tasks.md` only if its acceptance
  criteria are met, not because the code compiles.
