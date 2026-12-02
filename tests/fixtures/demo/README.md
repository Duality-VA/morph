# Demo fixtures

Everything in this folder is invented. No name, company, game, invoice or
repository belongs to a real person or organisation.

- `bills/` — spreadsheets, CSV and a PDF with labelled and tabular invoices.
- `office/` — a Word document, a PDF, a zip and an unknown file.
- `games/` — seven games, each with a geometric `poster.png` and `info.json`.
- `notes/`, `mixed/` — small text and mixed files for the readers.
- `projects-src/` — nine small git repositories for the Projects_Example. Git
  cannot track a `.git` path, so each git directory and git file is stored as
  `dot-git`, and `mtimes.json` records the modified time of every working file
  and index. `expected.json` beside each repository holds the values the
  example must show.
- `materialise.mjs` — copies `projects-src/` to `projects/`, renames each
  `dot-git` back to `.git`, restores the recorded times and, on Windows, marks
  each git directory hidden. It runs no git. `make demo-fixtures` runs it.

`projects/` is generated and ignored by git. The generator is
`cargo run -p morph --example demo_fixtures`; the tests never need it because
`projects-src/` is committed and `crates/app/tests/support/` performs the same
copy into a temporary folder.
