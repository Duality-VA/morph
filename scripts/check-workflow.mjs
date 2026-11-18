#!/usr/bin/env node
// Structural checks for a Kiro workflow recipe.
//
// Kiro validates a recipe when it creates a run, and the documented
// `validate_workflow` tool is not present in every build (it is missing in
// 1.1.1010). This script implements the load-time rules that can be checked
// without the Kiro runtime, so a typo is caught before a run is started.
//
// It is not a substitute for launching: it cannot know about runtime watch
// handlers or backend schema changes.
//
// Usage: node scripts/check-workflow.mjs .kiro/workflows/<name>.workflow.json

import { readFileSync, existsSync, readdirSync } from "node:fs";
import { join } from "node:path";

const MAX_STEPS = 50;
const MAX_DEPTH = 8;
const BUILTIN_AGENTS = new Set([
  "wf-planner",
  "wf-coder",
  "wf-design",
  "wf-design-reviewer",
  "wf-review-aggregator",
  "wf-pr-submitter",
  "wf-pr-responder",
  "wf-auto-researcher",
  "semantic_reviewer",
]);

const file = process.argv[2];
if (!file) {
  console.error("usage: node scripts/check-workflow.mjs <recipe.workflow.json>");
  process.exit(2);
}

const errors = [];
const warnings = [];
const fail = (path, message) => errors.push(`${path}: ${message}`);
const warn = (path, message) => warnings.push(`${path}: ${message}`);

let recipe;
try {
  recipe = JSON.parse(readFileSync(file, "utf8"));
} catch (error) {
  console.error(`ERROR: cannot parse ${file}: ${error.message}`);
  process.exit(1);
}

// Project agents live beside the recipe in .kiro/agents/.
const agentDir = ".kiro/agents";
const projectAgents = existsSync(agentDir)
  ? new Set(
      readdirSync(agentDir)
        .filter((name) => name.endsWith(".json") || name.endsWith(".md"))
        .map((name) => name.replace(/\.(json|md)$/, "")),
    )
  : new Set();

if (typeof recipe.name !== "string" || recipe.name.trim() === "") {
  fail("recipe", "`name` is required");
}

const inputs = recipe.inputs ?? {};
const ids = new Set();
const seen = new Set(); // nodes declared before the current point
let stepCount = 0;

const refPattern = /\{\{\s*([a-zA-Z0-9_-]+)\.(output|artifact)\s*\}\}/g;
const barePattern = /\{\{\s*([a-zA-Z0-9_-]+)\s*\}\}/g;

function checkPrompt(node, prompt, path) {
  for (const match of prompt.matchAll(refPattern)) {
    const [, name] = match;
    if (!ids.has(name)) {
      fail(path, `references {{${name}.${match[2]}}} but no node with that id exists`);
    } else if (!seen.has(name)) {
      fail(path, `references {{${name}.${match[2]}}} before that node has run`);
    }
  }
  for (const match of prompt.matchAll(barePattern)) {
    const name = match[1];
    if (!Object.hasOwn(inputs, name)) {
      warn(path, `bare template {{${name}}} is not declared in inputs, so it stays literal`);
    }
  }
}

function checkAgent(node, path) {
  if (typeof node.agent !== "string") {
    fail(path, "`agent` is required");
    return;
  }
  if (!BUILTIN_AGENTS.has(node.agent) && !projectAgents.has(node.agent)) {
    fail(path, `agent "${node.agent}" is neither a bundled workflow agent nor in ${agentDir}/`);
  }
}

function walk(nodes, depth, parentType) {
  if (depth > MAX_DEPTH) {
    fail("recipe", `nesting depth ${depth} exceeds the limit of ${MAX_DEPTH}`);
    return;
  }
  if (!Array.isArray(nodes)) {
    fail("recipe", "`steps` must be an array");
    return;
  }

  for (const node of nodes) {
    const path = `node ${node?.id ?? "<missing id>"}`;
    if (typeof node.id !== "string" || node.id === "") {
      fail("recipe", "every node needs a non-empty `id`");
      continue;
    }
    if (ids.has(node.id)) fail(path, "duplicate node id");
    ids.add(node.id);

    switch (node.type) {
      case "step": {
        stepCount += 1;
        checkAgent(node, path);
        if (typeof node.prompt !== "string" || node.prompt.trim() === "") {
          fail(path, "`prompt` is required");
        } else {
          checkPrompt(node, node.prompt, path);
        }
        break;
      }
      case "repeat": {
        if (!Number.isInteger(node.maxIterations) || node.maxIterations < 1) {
          fail(path, "`maxIterations` must be a positive integer");
        }
        if (!["abort", "continue", "pause"].includes(node.onMaxIterations)) {
          fail(path, '`onMaxIterations` must be "abort", "continue" or "pause"');
        }
        if (node.stopCondition && node.stopWhen) {
          fail(path, "use `stopCondition` or `stopWhen`, not both");
        }
        if (typeof node.stopWhen === "string") {
          const terminal = /^(?:\{\{\s*)?[A-Za-z0-9_-]+\.terminal(?:\s*\}\})?$/.test(
            node.stopWhen,
          );
          const contains =
            /^\{\{\s*[A-Za-z0-9_-]+\.output\s*\}\}\s+contains\s+.+$/.test(node.stopWhen) ||
            /^[A-Za-z0-9_-]+\.output\s+contains\s+.+$/.test(node.stopWhen);
          if (!terminal && !contains) {
            fail(path, `unrecognised stopWhen expression: ${node.stopWhen}`);
          }
        }
        walk(node.steps, depth + 1, "repeat");
        break;
      }
      case "sequence": {
        walk(node.steps, depth + 1, "sequence");
        break;
      }
      case "parallel": {
        if (!["all", "allSettled", "any"].includes(node.joinPolicy)) {
          fail(path, '`joinPolicy` must be "all", "allSettled" or "any"');
        }
        walk(node.branches, depth + 1, "parallel");
        break;
      }
      case "watch": {
        if (!["github-pr", "command"].includes(node.handler)) {
          fail(path, '`handler` must be "github-pr" or "command"');
        }
        if (node.handler === "command" && typeof node.config?.command !== "string") {
          fail(path, 'a command watch needs `config.command`');
        }
        if (parentType === "parallel") {
          warn(path, "a watch inside a parallel branch cannot be steered predictably");
        }
        break;
      }
      default:
        fail(path, `unknown node type "${node.type}"`);
    }

    seen.add(node.id);
  }
}

walk(recipe.steps, 1, "root");

if (stepCount > MAX_STEPS) {
  fail("recipe", `${stepCount} step nodes exceeds the limit of ${MAX_STEPS}`);
}

for (const line of errors) console.error(`ERROR  ${line}`);
for (const line of warnings) console.warn(`WARN   ${line}`);

if (errors.length === 0) {
  console.log(
    `OK     ${recipe.name}: ${stepCount} step node(s), ${ids.size} node id(s), ${warnings.length} warning(s)`,
  );
}
process.exit(errors.length === 0 ? 0 : 1);
