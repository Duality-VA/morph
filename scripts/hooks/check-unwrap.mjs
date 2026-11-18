#!/usr/bin/env node
// PreToolUse guard: keeps unwrap/expect/panic out of non-test Rust.
//
// The engine's contract says every public fallible path returns a typed error.
// That rule is easy to state and easy to break in a large edit, so it is checked
// at write time rather than at review time.

import { readFileSync } from "node:fs";

let event;
try {
  event = JSON.parse(readFileSync(0, "utf8") || "{}");
} catch {
  process.exit(0); // never break tooling on an unexpected payload
}

const input = event.tool_input ?? {};
const path = String(input.path ?? input.file_path ?? input.filePath ?? "");
if (!path.endsWith(".rs")) process.exit(0);

const body = [input.content, input.new_str, input.new_string, input.text, input.newText]
  .filter((value) => typeof value === "string")
  .join("\n");
if (!body) process.exit(0);

// A test module may panic on purpose: that is how a test asserts.
if (body.includes("#[cfg(test)]")) process.exit(0);

const hit = body.match(/\.unwrap\(\)|\.expect\(|panic!\(/);
if (!hit) process.exit(0);

process.stderr.write(
  `Blocked by hook: ${hit[0]} in ${path}.\n` +
    "Public paths return typed errors; unwrap, expect and panic belong in #[cfg(test)].\n" +
    "If this edit is inside a test module, include the #[cfg(test)] attribute in the same write.\n",
);
process.exit(2);
