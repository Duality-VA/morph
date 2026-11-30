# Notes

Markdown files as cards, grouped by tag - an ordinary Lua plugin for Morph.

## The cards View

`notes.cards`, titled **Notes**, shows one card per entry in a `ui.grid`. A card
shows the note's `title`, its `excerpt`, and its `tags`. When a note has no
title, the grid falls back to the entry name.

Two buttons sit above the grid:

- **by tag** groups the cards by tag. Each tagged note joins exactly one group,
  the group of its first tag in ascending byte order; the exact tag text is the
  group's id and title, so `Rust` and `rust` form two groups. Untagged notes
  appear under the trailing `Other` header.
- **no grouping** shows the same cards in one list with no group headers.

The choice lives in the view's state, so it survives scrape batches and data
changes within one view session.

## Front matter

The scraper reads the beginning of each `.md` file and takes two keys from a
YAML front matter block between `---` lines:

```markdown
---
title: "Release notes"
tags: [rust, ui]
---

The first paragraph of the note is the excerpt.
```

`title` may be quoted; when it is empty or absent the card shows the entry name.
`tags` may be an inline list (`[a, b]`), a block list (`- a` on separate lines),
or a single scalar tag. Empty tags and tags longer than 1 KiB are dropped, and at
most 32 tags are kept, in front matter order.

The excerpt is the first paragraph after the front matter, with Markdown heading
markers removed, cut to 1 KiB.

## Read limit

Each note is read through one bounded `fs.read` call of at most **8 KiB
(8,192 bytes)**, so opening a folder of large files stays cheap. A closing `---`
line past that limit means the file is treated as plain text: no title and no
tags, just the excerpt of the bytes that were read.

This plugin uses only the Public_API of `docs/specs/plugin.md`.
