# `zlib`

`zlib.inflate(bytes, opts)` reads one zlib (RFC 1950) stream.
`zlib.inflate_raw(bytes, opts)` reads one raw deflate (RFC 1951) stream. Both
return the decompressed bytes and the number of input bytes the stream used:

```lua
local out, used = zlib.inflate(blob, { max_out = 65536 })
local rest = string.sub(blob, used + 1)
```

They run in `matches`, `init`, `render`, `update`, `scrape.wants` and
`scrape.run`. During Load they return `nil, { code = "NotAvailable" }`.

Options:

- `max_out`: 1 to 16 MiB, default 1 MiB.
- `max_ratio`: 1 to 1,032, default 200. The ratio is checked after the first
  64 KiB of output.

Input over 64 MiB returns `TooLarge`. Unknown option keys and values outside
their ranges raise a Lua argument error.

<!-- limit: zlib.max_out -->16777216
<!-- limit: zlib.default_out -->1048576
<!-- limit: zlib.max_ratio -->1032
<!-- limit: zlib.default_ratio -->200
<!-- limit: zlib.ratio_grace -->65536
<!-- limit: zlib.max_input -->67108864

On failure the call returns `nil, { code, message }`. `code` is `TooLarge` when
an input, output or ratio cap stopped the call, or `Corrupt` when the stream does
not parse or its checksum does not match. Messages never contain input bytes.

`used` lets a scraper continue after a stream that sits inside a larger file,
such as a compressed member or a chunk in a binary format.
