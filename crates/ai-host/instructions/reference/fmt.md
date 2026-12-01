# `fmt`

Formatting helpers for values a view shows.

## `fmt.size(bytes)`

A human-readable size, such as `1.2 MB`.

## `fmt.date(ms)`

A calendar date at the host's time zone, such as `2026-11-30`.

## `fmt.relative(ms, now)`

A relative time against `now`, such as `2 hours ago`.

## `fmt.count(n, noun)`

An integer with thousands separators and the noun, such as `1,234 files`.

During `Load`, `fmt.*` returns `nil` and a `NotAvailable` table; use it only in
`render`, `matches` or `init`.
