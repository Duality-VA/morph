# Project

A project workspace for any folder that looks like a software project.

## View

- **Project**: a folder tree with Material file and folder icons on the left (70%),
  and a card on the right (30%).

The card shows the project name and README tagline, the git branch with the last
commit and its age, one line saying whether the working tree is clean, the
**Tracked** and **Untracked** changes in separate scrollable lists (Untracked is
left out when empty), a short **About** from the README, and an **Open project**
button that opens the folder in your code editor. The About text prefers the first
paragraph under an **Overview** or **Introduction** heading, falling back to the
first prose paragraph, so a decorative README header does not leak into the card.

`matches` scores 70 for a folder with a project marker such as `Cargo.toml`,
`package.json`, `Makefile` or `flake.nix`, so it is chosen automatically.

## How it works

Everything comes from the public plugin API: `git.status` reads git's own files (no
git program runs), `fs.read` reads the README, a scraper picks each file's icon, and
the layout is plain `ui.*` primitives around one `ui.tree`. The plugin declares the
`hidden_entries` permission because it reads `.git`. When it is installed in the user
plugin folder, grant it once in the Plugin panel.

The icons in `assets/` come from the
[Material Icon Theme](https://github.com/material-extensions/vscode-material-icon-theme)
(MIT, `assets/LICENSE-material-icons`).
