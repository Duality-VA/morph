#!/usr/bin/env node
// Builds the release files for THIS operating system into dist/:
//
//   dist/morph-<os>-x86_64[.exe]   the release binary
//   dist/morph-plugins.zip         plugins/ and scripts/install-plugins.mjs
//
// Run it on each platform you release for (`make package` on Linux, the same
// command on the Windows machine). Nothing in dist/ is committed: the files are
// meant for a GitHub release. `--no-build` skips cargo and packages whatever
// target/release already holds.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import zlib from "node:zlib";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const dist = path.join(root, "dist");
const windows = process.platform === "win32";
const binaryName = windows ? "morph.exe" : "morph";
const releaseName = windows ? "morph-windows-x86_64.exe" : "morph-linux-x86_64";

if (process.platform !== "win32" && process.platform !== "linux") {
  console.error(`Packaging is set up for Linux and Windows, not ${process.platform}.`);
  process.exit(2);
}

if (!process.argv.includes("--no-build")) {
  const build = spawnSync("cargo", ["build", "--release", "-p", "morph"], {
    cwd: root,
    stdio: "inherit",
    shell: windows,
  });
  if (build.status !== 0) process.exit(build.status ?? 1);
}

const built = path.join(root, "target", "release", binaryName);
if (!fs.existsSync(built)) {
  console.error(`Missing ${built}. Build first (without --no-build).`);
  process.exit(1);
}
fs.mkdirSync(dist, { recursive: true });
fs.copyFileSync(built, path.join(dist, releaseName));

// --- a small zip writer: stored names, deflated data, no dependencies ---------

const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(buffer) {
  let crc = 0xffffffff;
  for (const byte of buffer) crc = CRC_TABLE[(crc ^ byte) & 0xff] ^ (crc >>> 8);
  return (crc ^ 0xffffffff) >>> 0;
}

/** Every file below `directory`, as [zipName, absolutePath], sorted by name. */
function filesUnder(directory, prefix) {
  const found = [];
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const absolute = path.join(directory, entry.name);
    const name = `${prefix}/${entry.name}`;
    if (entry.isDirectory()) found.push(...filesUnder(absolute, name));
    else if (entry.isFile()) found.push([name, absolute]);
  }
  return found.sort((a, b) => (a[0] < b[0] ? -1 : 1));
}

function writeZip(target, entries) {
  const parts = [];
  const central = [];
  let offset = 0;
  // A fixed timestamp keeps the zip identical for identical input.
  const dosTime = 0;
  const dosDate = (46 << 9) | (1 << 5) | 1; // 2026-01-01
  for (const [name, absolute] of entries) {
    const data = fs.readFileSync(absolute);
    const packed = zlib.deflateRawSync(data, { level: 9 });
    const useDeflate = packed.length < data.length;
    const body = useDeflate ? packed : data;
    const nameBytes = Buffer.from(name, "utf8");
    const crc = crc32(data);
    const method = useDeflate ? 8 : 0;

    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0x0800, 6); // UTF-8 names
    local.writeUInt16LE(method, 8);
    local.writeUInt16LE(dosTime, 10);
    local.writeUInt16LE(dosDate, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(body.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBytes.length, 26);
    parts.push(local, nameBytes, body);

    const entry = Buffer.alloc(46);
    entry.writeUInt32LE(0x02014b50, 0);
    entry.writeUInt16LE(20, 4);
    entry.writeUInt16LE(20, 6);
    entry.writeUInt16LE(0x0800, 8);
    entry.writeUInt16LE(method, 10);
    entry.writeUInt16LE(dosTime, 12);
    entry.writeUInt16LE(dosDate, 14);
    entry.writeUInt32LE(crc, 16);
    entry.writeUInt32LE(body.length, 20);
    entry.writeUInt32LE(data.length, 24);
    entry.writeUInt16LE(nameBytes.length, 28);
    entry.writeUInt32LE(offset, 42);
    central.push(entry, nameBytes);
    offset += local.length + nameBytes.length + body.length;
  }
  const centralSize = central.reduce((sum, part) => sum + part.length, 0);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(centralSize, 12);
  end.writeUInt32LE(offset, 16);
  fs.writeFileSync(target, Buffer.concat([...parts, ...central, end]));
}

const entries = [
  ...filesUnder(path.join(root, "plugins"), "plugins"),
  ["scripts/install-plugins.mjs", path.join(root, "scripts", "install-plugins.mjs")],
];
const zipPath = path.join(dist, "morph-plugins.zip");
writeZip(zipPath, entries);

const mb = (file) => `${(fs.statSync(file).size / 1048576).toFixed(1)} MB`;
console.log(`\ndist/${releaseName}   ${mb(path.join(dist, releaseName))}`);
console.log(`dist/morph-plugins.zip   ${mb(zipPath)}  (${entries.length} files)`);
