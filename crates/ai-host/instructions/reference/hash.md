# `hash`

`hash.sha1(bytes)`, `hash.sha256(bytes)` and `hash.md5(bytes)` return the
lowercase hex digest of a Lua string: 40, 64 or 32 characters.

```lua
local digest = hash.sha256(content)
if digest == expected then ... end
```

They run in `matches`, `init`, `render`, `update`, `scrape.wants` and
`scrape.run`. During Load they return `nil, { code = "NotAvailable" }`.

One call reads at most 4 MiB. All `hash.*` calls in one phase call share a
total of 16 MiB; the call that would pass it returns `TooLarge` and hashes
nothing.

<!-- limit: hash.max_input -->4194304
<!-- limit: hash.call_total -->16777216

A result is 40, 64 or 32 hex characters. Inputs are never copied into an error
message. The digest is a pure function of the bytes.

Common uses:

- Find duplicate files by content instead of name.
- Check a `SHA256SUMS` or `.md5` file.
- Detect that a file changed between two listings.
- Compute a loose git object id: `hash.sha1("blob " .. #content .. "\0" .. content)`.
