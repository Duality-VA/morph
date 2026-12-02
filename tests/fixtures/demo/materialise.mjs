// Materialise tests/fixtures/demo/projects-src into projects/.
//
// Git refuses to track a .git path, so the committed fixture stores every git
// directory and git file as `dot-git`. This copy step renames them back,
// restores the recorded modified times and, on Windows, marks each git
// directory hidden. It runs no git and needs no network.
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const source = path.join(here, "projects-src");
const target = path.join(here, "projects");
const mtimesPath = path.join(source, "mtimes.json");

function removeTree(dir) {
  if (!fs.existsSync(dir)) return;
  for (const entry of fs.readdirSync(dir)) {
    const full = path.join(dir, entry);
    if (fs.lstatSync(full).isDirectory()) removeTree(full);
    else fs.rmSync(full);
  }
  fs.rmdirSync(dir);
}

function copy(dir, destination, renames) {
  fs.mkdirSync(destination, { recursive: true });
  for (const entry of fs.readdirSync(dir)) {
    const from = path.join(dir, entry);
    const to = path.join(destination, entry === "dot-git" ? ".git" : entry);
    const stats = fs.lstatSync(from);
    if (stats.isDirectory()) {
      copy(from, to, renames);
    } else {
      fs.copyFileSync(from, to);
      if (entry === "dot-git") renames.push(destination);
    }
  }
}

removeTree(target);
const renames = [];
copy(source, target, renames);

const mtimes = JSON.parse(fs.readFileSync(mtimesPath, "utf8"));
for (const [relative, millis] of Object.entries(mtimes)) {
  const file = path.join(target, relative);
  const seconds = millis / 1000;
  fs.utimesSync(file, seconds, seconds);
}

if (process.platform === "win32") {
  for (const folder of renames) {
    const gitDir = path.join(folder, ".git");
    if (fs.existsSync(gitDir) && fs.statSync(gitDir).isDirectory()) {
      execFileSync("attrib", ["+h", gitDir]);
    }
  }
}

console.log(`materialised ${target}`);
