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

## `fmt.number(value, decimals)`

A number with at most `decimals` (0 to 6) fraction digits, such as `1,234.5`.
Returns `nil` when |value| is 10^15 or more.

## `fmt.money(value, currency)`

An amount with exactly two fraction digits and an optional ISO code, such as
`-1,234.50 EUR`. Returns `nil` when |value| is 10^15 or more.

## `fmt.percent(value)`

A fraction as a percentage, such as `12.5%`. Returns `nil` for very large
values.

During `Load`, `fmt.*` returns `nil` and a `NotAvailable` table; use it only in
`render`, `matches` or `init`.
