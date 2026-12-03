#!/usr/bin/env node
// Installs Morph's plugins into the per-user plugin folder.
//
// A downloaded binary knows nothing about the repository, so on its own it has
// no views. Run this once from the unpacked plugins zip (or from a clone) and
// restart Morph:
//
//   node scripts/install-plugins.mjs            install into the default folder
//   node scripts/install-plugins.mjs --dir DIR  install into DIR instead
//   node scripts/install-plugins.mjs --dry-run  show what would be copied
//
// The default folder is the one Morph reads at start:
//   Linux    $XDG_CONFIG_HOME/morph/plugins  (else ~/.config/morph/plugins)
//   Windows  %APPDATA%\morph\plugins
//   macOS    ~/Library/Application Support/morph/plugins
//
// An installed plugin replaces the one with the same id; nothing else in the
// folder is touched. Putting the unzipped `plugins/` folder next to the
// executable works too, and needs no script.

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));

/** The folder Morph reads user plugins from on this platform. */
function defaultTarget() {
  const home = os.homedir();
  switch (process.platform) {
    case "win32":
      return path.join(
        process.env.APPDATA || path.join(home, "AppData", "Roaming"),
        "morph",
        "plugins",
      );
    case "darwin":
      return path.join(home, "Library", "Application Support", "morph", "plugins");
    default:
      return path.join(
        process.env.XDG_CONFIG_HOME || path.join(home, ".config"),
        "morph",
        "plugins",
      );
  }
}

/** The plugin folders to install: `plugins/` beside this script's parent, or beside it. */
function findSource() {
  for (const candidate of [path.join(here, "..", "plugins"), path.join(here, "plugins")]) {
    if (fs.existsSync(candidate) && fs.statSync(candidate).isDirectory()) {
      return path.resolve(candidate);
    }
  }
  return null;
}

function parseArgs(argv) {
  const options = { dir: null, dryRun: false };
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === "--dry-run") options.dryRun = true;
    else if (argument === "--dir" && argv[index + 1]) options.dir = argv[(index += 1)];
    else {
      console.error(`Unknown argument: ${argument}`);
      console.error("Usage: node install-plugins.mjs [--dir DIR] [--dry-run]");
      process.exit(2);
    }
  }
  return options;
}

const options = parseArgs(process.argv.slice(2));
const source = findSource();
if (source === null) {
  console.error("No plugins/ folder found next to this script. Run it from the unpacked");
  console.error("plugins zip or from a clone of the repository.");
  process.exit(1);
}

const target = path.resolve(options.dir ?? defaultTarget());
const plugins = fs
  .readdirSync(source, { withFileTypes: true })
  .filter((entry) => entry.isDirectory() && fs.existsSync(path.join(source, entry.name, "plugin.toml")))
  .map((entry) => entry.name)
  .sort();

if (plugins.length === 0) {
  console.error(`No plugins (folders with a plugin.toml) found in ${source}`);
  process.exit(1);
}

console.log(`Installing ${plugins.length} plugins into ${target}`);
for (const id of plugins) {
  const from = path.join(source, id);
  const to = path.join(target, id);
  console.log(`  ${id}${fs.existsSync(to) ? "  (replacing)" : ""}`);
  if (options.dryRun) continue;
  fs.mkdirSync(target, { recursive: true });
  fs.rmSync(to, { recursive: true, force: true });
  fs.cpSync(from, to, { recursive: true });
}

if (options.dryRun) {
  console.log("Dry run: nothing was copied.");
} else {
  console.log("Done. Restart Morph. The Project view reads .git, so open the Plugin panel");
  console.log("and press Grant on it once to allow reading hidden files.");
}
