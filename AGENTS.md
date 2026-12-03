# AGENTS.md

## References

- [Collaboration guide](docs/references/collaboration-guide.md): read before substantive
  explanations or reviews (domain background, glossary).
- [Testing](docs/references/testing.md): read before running or changing tests.
- [Windows test environment](docs/references/windows-test-environment.md): read before
  running Windows tests or touching `tests/windows/` or `tests/vm/`. Do not rebuild the VM.
- [Property-test evidence](docs/references/property-test-evidence.md): the property test
  that caught a defect the unit tests missed.
- [Plugin development skill](.kiro/skills/morph-plugin-development/SKILL.md): read before
  writing or changing a Lua view plugin. It needs no in-app assistant.

## Tests

`make test` runs nextest, then `cargo test --doc`, and falls back to plain
`cargo test --workspace` without nextest. `make test ARGS="-p engine-fs-local"` is the
fast loop for one crate. Do not replace the full check with `cargo test --workspace`
by hand; it is about 3.5 times slower. CI and the QEMU VM harness still run plain
`cargo test`.

## Windows tests

Only relevant on a Linux host (`uname -s`). On Windows, run `cargo test --workspace`.

```bash
node tests/windows/windows-test.mjs status                  # machine, session, commits
node tests/windows/windows-test.mjs test -p engine-fs-local # fast loop
node tests/windows/windows-test.mjs test                    # full workspace
```

- Jobs run in `D:\Projects\morph` on the `windows` hc machine; keep every path inside
  `D:\Projects`. Never use `hc exec`, `hc send` or `hc file` outside it.
- Code arrives through git: commit and push first. One job at a time.
- The Recycle Bin group runs only with `--trash`, and only when a change touches
  Windows trash code. Tell the developer first.
- Fallback when the machine is unreachable: `./tests/vm/windows/vm.sh test`.

## Plugins

- The bundled plugins are `plugins/default-explorer`, `plugins/project` and
  `plugins/bills`. `examples/bills/` holds the sample data for Bills.
- When a layout needs something the API lacks, add a reusable, domain-neutral capability
  (a `view-model` type, the `plugin-host` converter, the `view-host` renderer, and
  `docs/specs/plugin.md` / `view.md`), then update the skill in the same change. Never
  hardcode a view in Rust.
- `make package` builds the release binary and `morph-plugins.zip` for this OS into
  `dist/` (not committed). A downloaded binary has no plugins until they are installed
  (`scripts/install-plugins.mjs`).
