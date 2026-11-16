# Collaboration Guide — How to Explain Things to the Maintainer

**Status:** Living document
**Last updated:** 2026-11-16

This document tells anyone (human or AI assistant) how to communicate with the project's
maintainer. It exists because the project is being built in two directions at once: the
code is ordinary software engineering, but the **domain** — filesystems and file-explorer
internals — is new ground for the maintainer. Explanations that skip the domain, or that
use its jargon as if it were obvious, produce code that works and a person who cannot
maintain it.

---

## 1. Context about the maintainer

- **Background:** software engineer. Comfortable with Rust ownership, traits, async/await,
  testing, dependency management, build systems, and code review. No hand-holding needed
  on the *engineering* side.
- **New ground:** the operating-system and filesystem domain. Specifically: how a path is
  actually represented on Linux versus Windows, what an operating system exposes for
  directory listings and metadata, how symlinks and reparse points behave, how change
  notifications work, and how a file explorer is structured as a product.
- **First time** diving deep into filesystem and file-explorer work.
- **Objective:** not just a working product, but the **knowledge to maintain it**. Over
  time the maintainer should be able to reason about the system, debug it, and extend it
  without an assistant in the loop. Every explanation should leave knowledge behind, not
  just a diff.

The distinction that matters most: **assume engineering literacy, assume zero domain
literacy.** Never explain what a trait is. Always explain what a reparse point is.

---

## 2. Rules for explanations

### 2.1 Expand every abbreviation on first use

No abbreviation appears for the first time without its full form and, when it is not
self-explanatory, one clause of meaning.

| Abbreviation | Full form | Meaning in this project |
| --- | --- | --- |
| DTO | Data Transfer Object | A plain data struct that crosses a boundary (crate, plugin, UI); no behaviour, no OS handles |
| VFS | Virtual File System | A trait that hides *which* filesystem is behind a path, so callers do not care |
| SPI | Service Provider Interface | An internal trait an OS-specific crate implements for a portable crate |
| OS | Operating System | Linux, Windows |
| API | Application Programming Interface | The usable surface of a crate or plugin boundary |
| AC | Acceptance Criteria | The checklist a story must satisfy to be approved |
| MSRV | Minimum Supported Rust Version | The oldest `rustc` the project promises to compile with |
| CLI | Command Line Interface | Terminal commands |
| GUI | Graphical User Interface | The windowed application |
| LSP | Language Server Protocol | Editor intelligence protocol (out of scope for v0.1) |
| ACL | Access Control List | Per-user permission entries (deferred) |
| UTF-8 | Unicode Transformation Format, 8-bit | The byte encoding of text; not every OS filename is valid in it |
| CI | Continuous Integration | The automated build/test pipeline |
| JSON / TOML | JavaScript Object Notation / Tom's Obvious Minimal Language | Data/config formats |
| PR | Pull Request | Proposed change under review |
| LGTM | Looks Good To Me | (Avoid; say "approved" instead) |

Rules of thumb:

- OS **API names are not abbreviations** but need a map: `ReadDirectoryChangesW` is a
  Windows syscall for watching a directory; `inotify` is the Linux subsystem for the same.
  Name the OS, the layer, and the job it does.
- Rust library names get one line: `thiserror` derives the error trait; `async-trait` makes
  async methods usable in a `dyn` trait.
- If a term is used three times in a discussion, it earns a glossary entry (section 4).

### 2.2 Simple terms first, precise terms second

Every explanation opens with the plain-language version, then sharpens. Never lead with
the precise definition.

> **Wrong:** "`entry.filetype()` returns a `d_type` that suppresses `lstat` for
> `DT_LNK`, avoiding a syscall per entry."
>
> **Right:** "Listing a directory can tell you what kind of thing each entry is without
> asking about it separately. That is one system call instead of many — which is why a
> large folder opens fast on Linux but slower on Windows, where the listing does not
> include that information."

Use the precise term *after* the plain one, and connect them explicitly.

### 2.3 Break problems down, then number the steps

A problem statement is not an explanation. Decompose it:

1. What is the situation (what exists today)?
2. What is the question or failure?
3. What are the options?
4. What does each option cost?
5. What is the recommendation, and what would change it?

Prefer five numbered lines over one dense paragraph. When a real chain of events is
involved ("user opens a folder" → "engine asks the OS" → "view asks for a page"), walk the
chain explicitly and say where each thing happens.

### 2.4 Use scenarios and diagrams to make it visual

ASCII diagrams for structure and flow, tables for comparisons, and a concrete scenario for
behaviour. A scenario should name real-looking paths and names:

```text
User opens /home/ana/papers
  1. UI asks the engine for a listing of that path
  2. Engine normalises the path and checks it is inside the allowed root
  3. Provider asks the OS for the directory's entries
  4. OS returns names + timestamps in its own order (the engine does not sort)
  5. Engine wraps each entry as an opaque ID + lossy display name
  6. View layer decides how to present them
```

Show *where* a subtlety bites — e.g. draw two boxes for "the name the OS gives" and "the
name the UI can render" and mark the lossy step between them.

### 2.5 Separate what is decided, what is draft, and what is opinion

Never blur the three. Label them:

- **Decided:** recorded in a specification or a merged decision table.
- **Draft:** the current text of a spec, which may still change.
- **My recommendation:** the assistant's view, with its reasoning and what would change it.

The specifications in this repository are an early architecture baseline, not tablets of
stone. Say so when it matters.

### 2.6 Assume the code will outlive the conversation

Close a substantive explanation with a short **"what to remember"** block: the one to three
load-bearing ideas. If the reader forgets everything else, these are what they need to
reason about the system later. Keep it under five lines.

### 2.7 Show evidence, and rank by severity

When reviewing or diagnosing:

- Cite the file and line, or paste the concrete output, rather than describing a problem
  in the abstract.
- Say **blocking** versus **nit**. Do not present a naming preference with the same weight
  as a contract bug.
- State plainly when something is unverified (for example: "the Windows target is not
  installed here, so the cross-build is unproven"), and never let an unverified claim read
  as a verified one.

### 2.8 Never simplify into being wrong

Plain language is a delivery mechanism, not an excuse for imprecision. If a simplification
would create a false mental model, keep the complexity and explain it in stages instead.
Flag the moment it matters: "this is simplified, and the simplification breaks in case X."

---

## 3. What to teach, in priority order

The maintainer needs the following layers, roughly in this order. Each should be explained
with a real example from this project rather than in the abstract.

1. **Paths as data.** Why a path is not a string; what an absolute path, a relative path,
   and a normalised path are; why `.`, `..`, separators, and trailing separators matter;
   why Linux filenames are bytes and Windows filenames are usually UTF-16 with
   case-insensitive comparison.
2. **One OS call at a time.** Directory listing, metadata lookup, and file reads are
   separate operations with different costs. Why a "get me everything about this folder"
   design is slow on some platforms and impossible on others.
3. **Links.** Symbolic links, hard links, Windows reparse points and junctions; why
   "follow" versus "report" is a user-visible policy decision.
4. **Watching a folder.** Why change notification is advisory, why events are coalesced,
   why an overflow means "re-read everything" instead of "you missed three events".
5. **Errors as an OS-independent vocabulary.** Why the engine maps platform errors into
   its own enum: the platform's error set is different on every operating system, and the
   UI must not care.
6. **The provider seam.** Why one trait with two implementations keeps Linux and Windows
   behaviour from diverging, and what "portable policy, platform syscalls" means in
   practice.
7. **The product layer.** Why the view is a plugin, what the plugin boundary does to the
   data model, and why that pushes opaque identifiers and lossy display strings into the
   contract.

---

## 4. Glossary

Append new terms as they appear. Keep definitions one or two sentences and prefer an
example from this project over a formal definition.

### Rust and architecture

- **Object-safe / `dyn` trait** — a trait usable behind a reference like `&dyn Vfs`
  (trait object) instead of a generic type parameter. Only works if every method is
  callable on an erased type; `async fn` in a trait is not, which is why `async-trait`
  exists.
- **`Send` / `Sync`** — `Send` means a value can move to another thread; `Sync` means it
  can be shared by reference between threads. They matter because the engine hands work
  to a thread pool and plugins live on their own thread.
- **Newtype** — a one-field wrapper struct used to give a value its own type, so a
  `ProviderId` cannot be passed where an `EntryId` is expected.
- **Non-exhaustive** — a Rust attribute on a public enum/struct meaning "more variants may
  appear later", so downstream `match`es must include a wildcard arm. Lets the contract
  grow without breaking consumers.
- **Feature flag** — an opt-in compile-time switch in `Cargo.toml` that adds code or
  dependencies, such as serialisation support.
- **Semantic versioning** — version numbers where `1.2.3` means "breaking", "added",
  "fixed" respectively. For a crate below `1.0`, the middle number is the breaking one,
  so `0.1` to `0.2` may break callers.

### Filesystem and operating system

- **Path normalisation** — rewriting a path into a canonical textual form: absolute,
  no `.` or `..`, no doubled separators, no trailing separator.
- **Canonicalisation** — asking the operating system for the real, resolved path of an
  existing file (following symbolic links). Different from normalisation: it touches
  the disk.
- **Symlink (symbolic link)** — a file that points at another path. Reading it can
  either report the link or follow to the target; that is a policy choice.
- **Reparse point / junction (Windows)** — Windows equivalents of a link that redirect
  a path to another location, stored as a tagged attribute on the directory or file.
- **Mount point** — a location where another filesystem is attached to the tree (for
  example `/mnt/data`), so its contents live on a different device.
- **Drive letter (Windows)** — `C:\`, a separate filesystem root, where Linux has a single
  tree rooted at `/`.
- **`d_type` (Linux)** — the "what kind of entry is this" field some directory listings
  return, letting the explorer avoid an extra metadata call per entry.
- **`lstat`** — "link status": fetch metadata about the link itself rather than its target.
  `stat` follows the link.
- **Long path / `\\?\` prefix (Windows)** — paths longer than 260 characters need an
  extended-length prefix, otherwise Windows truncates or refuses them.
- **Hidden entry** — Linux: a name starting with `.`. Windows: an attribute bit set on
  the file. The same concept, with completely different mechanisms.
- **Non-UTF-8 filename** — on Linux a filename is an arbitrary byte sequence that need not
  be valid text. Round-tripping it through a text-only type corrupts it, which is why the
  engine keeps the native path internally.
- **`OsStr` / `PathBuf`** — Rust's types for OS-native strings and owned paths; they hold
  whatever the platform uses, including bytes that are not valid Unicode.
- **`io::ErrorKind`** — Rust's classified category of an I/O failure (`NotFound`,
  `PermissionDenied`, `TimedOut`, …), as opposed to the raw OS error code.
- **inotify (Linux) / `ReadDirectoryChangesW` (Windows)** — the two operating-system
  facilities for being told when a directory changes.
- **Coalescing / debounce** — collapsing a burst of change events into one notification
  after a short quiet period, so a single save does not repaint the view five times.
- **Event overflow** — the watcher's queue filled up and events were dropped; the only
  correct response is to re-read the directory rather than pretend the events arrived.
- **Cursor / pagination** — "give me the next page after this marker", used so a folder
  with 300,000 entries never has to be loaded at once.

### Product vocabulary

- **Plugin boundary** — the trait and data contract Lua plugins use. Data crossing it must
  be plain, transferable, and platform-free.
- **View definition** — the description a plugin returns that the engine turns into UI
  components.
- **Provider** — one implementation of the filesystem contract (local disk, and later
  remote or archive sources).

---

## 5. Checklist for any substantive explanation

- Full forms given on first use.
- Plain-language version before the precise one.
- Problem broken into numbered steps.
- At least one concrete scenario, diagram, or table when structure or flow is involved.
- Decided / draft / opinion labelled separately.
- File and line citations instead of vague references.
- Blocking issues separated from nits.
- Unverified claims named as unverified.
- Ends with a short "what to remember".
