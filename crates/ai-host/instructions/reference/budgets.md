# Budgets

Every phase is bounded; a breach is a diagnostic, never a crash.

| Budget | Value |
|---|---|
| `matches` | 1 M instructions, 10 ms; a breach scores 0 |
| `init`, `render` | 50 ms wall clock |
| `scrape.run` per entry | 20 ms, within the read budget |
| Lua memory | 64 MiB per plugin |
| View definition | 5,000 nodes, depth 32, 4 KiB per text |
| Action payload | 4 KiB |
| Scraped entries per location | 5,000 |
| Visible entries in `data` | 100,000 |
| `doc.read` | 20 MiB input, 256 KiB output, 2 calls per entry, 64 MiB inflated |
| `hash.*` | 4 MiB per call, 16 MiB per phase call |
| `zlib.*` | `max_out` 1 to 16 MiB, `max_ratio` 1 to 1,032 |

A measured 4 MiB `hash.sha1` call takes about 1.6 ms and `hash.sha256` about
1.8 ms on the Linux release build, and 1.7 ms and 1.9 ms on the Windows release
build (2026-12-02, `cargo run -p plugin-host --release --example hash_time`).

<!-- limit: memory.bytes -->67108864
<!-- limit: definition.max_nodes -->5000
<!-- limit: definition.max_depth -->32
<!-- limit: definition.text_bytes -->4096
<!-- limit: action.payload_bytes -->4096
<!-- limit: data.max_entries -->100000

A view that exceeds a definition budget is rejected and the host shows its
failure state. A scraper entry that exceeds its budget gets no fields.
