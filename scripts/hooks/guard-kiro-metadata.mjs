#!/usr/bin/env node
// PreToolUse guard for Kiroween 2026 rule compliance.
//
// The hackathon requires a tracked .kiro directory at the repository root and
// states that gitignoring it can disqualify the submission. This hook blocks
// the small number of operations that would violate that, and stays out of the
// way for everything else.
//
// Exit 0 = allow. Exit 2 = block, with the reason on stderr for the agent.

import { readFileSync } from "node:fs";

let event;
try {
  event = JSON.parse(readFileSync(0, "utf8") || "{}");
} catch {
  // Never break tooling because an event payload was not what we expected.
  process.exit(0);
}

const tool = String(event.tool_name ?? "");
const text = JSON.stringify(event.tool_input ?? {});

const block = (reason) => {
  process.stderr.write(`Blocked by .kiro protection hook: ${reason}\n`);
  process.exit(2);
};

// Cheap early exit: most tool calls never mention the directory at all.
if (!text.includes(".kiro")) process.exit(0);

const isWriteTool = /write|edit|replace|append/i.test(tool);
const isShellTool = /shell|bash|pwsh|powershell|exec/i.test(tool);

// Writing a .gitignore that hides .kiro is a disqualification risk.
if (isWriteTool && /\.gitignore/i.test(text)) {
  block("adding .kiro to .gitignore breaks the tracked-.kiro submission requirement");
}

if (isShellTool) {
  const destructive =
    /\b(rm|del|erase|rmdir|rd|remove-item|move-item|mv|rename-item|git\s+rm)\b[\s\S]*\.kiro/i;
  const hiddenFromGit = /gitignore[\s\S]*\.kiro|\.kiro[\s\S]*gitignore/i;
  if (destructive.test(text)) {
    block(".kiro must stay at the repository root; delete or move it only with explicit human approval");
  }
  if (hiddenFromGit.test(text)) {
    block("adding .kiro to .gitignore breaks the tracked-.kiro submission requirement");
  }
}

process.exit(0);
