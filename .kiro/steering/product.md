---
inclusion: always
---

# Product — Morph

## What it is

Morph is a native file explorer in which **every view is a plugin**, including the default explorer. A Rust core owns the window, filesystem access, and plugin lifecycle. Lua plugins describe how a folder is presented. The engine translates those view definitions into Iced components.

## Problem it solves

File explorers assume one representation fits every kind of content: a tree of names plus a few sort options. That is a storage model, not a work model. A research folder, a photo shoot, a git repository, and a folder of receipts have different structures and different workflows, yet all are flattened into the same list. Users escape to specialized applications — VS Code, Zotero, Lightroom, Excel — and the work scatters while the files stay in one place.

Morph keeps files where they are and makes the **view layer** extensible per folder.

## Who it is for

- **Primary:** developers and technical users with mixed content in one filesystem who resent switching tools to see the same directory differently.
- **Secondary:** plugin authors who want a bespoke way of seeing a folder without forking a file manager.

## What makes a build credible

1. A real window opens a real folder and lists real files.
2. The default explorer is **itself a Lua plugin**, loaded through the same public API a third party would use. No privileged code path, no private capability.
3. A second, visually distinct view ships as a separate plugin, proving the boundary is real rather than decorative.
4. `engine-core` never learns what a "paper" or a "repository" is.

## Scope discipline

The core stays domain-agnostic. If a behaviour only makes sense for one content type, it belongs in a plugin. If the default view needs a capability, that capability goes into the public API — never a shortcut.

## Non-goals

- Replacing the filesystem or introducing a private store
- A plugin marketplace, discovery service, or cross-plugin dependency resolution
- Shipping every specialised view (research, code, photos) in the product
- File mutations beyond what the demo actually needs
