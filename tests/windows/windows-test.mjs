#!/usr/bin/env node
// Windows tests from a Linux host, run on the developer's real Windows machine
// through `hc` (herdr-core), inside a session a person can watch live.
//
//   node tests/windows/windows-test.mjs status
//   node tests/windows/windows-test.mjs test [--trash] [test args...]
//   node tests/windows/windows-test.mjs run [--cwd DIR] -- <command...>
//   node tests/windows/windows-test.mjs show [ID] | logs [N] | wait ID | screen [N] | sync
//
// How it works: the job is written to D:\Projects\.morph-test\jobs\<id>.cmd,
// then `run.ps1 -Id <id>` is typed into the named hc session (default: the one
// in the herdr space `morph`). The output appears in that pane and in
// D:\Projects\logs\<id>.log; this script waits for the log's END line, copies
// the log to target/windows-test/, and prints a summary.
//
// Scope: everything this script touches on Windows is under D:\Projects. The
// working directory of a job must be inside it, and a command that names an
// absolute path outside it is refused. That is a guardrail against mistakes,
// not a sandbox: cargo still uses the user's toolchain and registry.
//
// Node rather than bash because tooling run by Kiro must be portable
// (.kiro/steering/tech.md). No dependencies beyond Node itself and `hc`.

import { spawnSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '..', '..');
const LOCAL_LOGS = path.join(REPO, 'target', 'windows-test');

const MACHINE = process.env.MORPH_WINDOWS_MACHINE || 'windows';
const SESSION = process.env.MORPH_WINDOWS_SESSION || 'morph';

// Fixed on purpose: the agent's scope on the Windows machine.
const ROOT = 'D:\\Projects';
const WIN_REPO = `${ROOT}\\morph`;
const STATE = `${ROOT}\\.morph-test`;
const JOBS = `${STATE}\\jobs`;
const RUNNER = `${STATE}\\run.ps1`;
const LOGS = `${ROOT}\\logs`;

// The Recycle Bin tests: they rewrite the user's Recycle Bin settings and can
// open a confirmation dialog on the desktop, so they run only on request.
// The two runners select a test binary differently — `-E binary(=recycle_bin)`
// is nextest's filter language, `--test recycle_bin` is cargo's target selector —
// so the fallback needs its own spelling. nextest schedules the binary one test
// at a time through the `recycle-bin` group in .config/nextest.toml.
const TRASH_GATE = 'MORPH_WINDOWS_TRASH_TESTS';
const TRASH_RUN = {
  nextest: ['-p', 'engine-platform-windows', '-E', 'binary(=recycle_bin)'],
  cargo: ['-p', 'engine-platform-windows', '--test', 'recycle_bin'],
};

const tty = process.stdout.isTTY && !process.env.NO_COLOR;
const c = (code) => (s) => (tty ? `\x1b[${code}m${s}\x1b[0m` : String(s));
const green = c(32), red = c(31), yellow = c(33), dim = c(2), bold = c(1);

class Fail extends Error {
  constructor(message, code = 2) {
    super(message);
    this.code = code;
  }
}

const step = (label, text) => console.log(`  ${label.padEnd(10)} ${text}`);
const sleep = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

// ---------------------------------------------------------------------------
// hc and git
// ---------------------------------------------------------------------------

function hc(args, { input, timeoutMs = 120_000 } = {}) {
  const r = spawnSync('hc', args, { input, encoding: 'utf8', timeout: timeoutMs, maxBuffer: 64 << 20 });
  if (r.error?.code === 'ENOENT') throw new Fail('`hc` is not on PATH; this tool needs herdr-core');
  if (r.error) throw new Fail(`hc ${args[0]} failed: ${r.error.message}`);
  return { code: r.status ?? 1, out: r.stdout ?? '', err: r.stderr ?? '' };
}

function hcJson(args) {
  const r = hc([...args, '--json']);
  if (r.code !== 0) throw new Fail(`hc ${args.join(' ')}: ${(r.err || r.out).trim()}`);
  return JSON.parse(r.out);
}

/** Runs one program on Windows (no shell), with its working directory in scope. */
function onWindows(argv, { cwd = WIN_REPO, timeoutSec = 120 } = {}) {
  ensureInScope(cwd, 'working directory');
  return hc(['exec', '--on', MACHINE, '--cwd', cwd, '--timeout', String(timeoutSec), ...argv], {
    timeoutMs: (timeoutSec + 15) * 1000,
  });
}

function winGit(...args) {
  const r = onWindows(['git', ...args]);
  return { ...r, text: r.out.trim() };
}

function localGit(...args) {
  const r = spawnSync('git', ['-C', REPO, ...args], { encoding: 'utf8' });
  return { code: r.status ?? 1, text: (r.stdout ?? '').trim() };
}

function readRemote(file) {
  ensureInScope(file, 'file');
  const r = hc(['file', 'read', '--on', MACHINE, file]);
  return r.code === 0 ? r.out : null;
}

function writeRemote(file, text) {
  ensureInScope(file, 'file');
  const r = hc(['file', 'write', '--on', MACHINE, file], { input: text });
  if (r.code !== 0) throw new Fail(`could not write ${file}: ${(r.err || r.out).trim()}`);
}

// ---------------------------------------------------------------------------
// scope
// ---------------------------------------------------------------------------

const win = path.win32;

function isInScope(p) {
  const n = win.normalize(p).replace(/\\+$/, '').toLowerCase();
  const root = ROOT.toLowerCase();
  return n === root || n.startsWith(`${root}\\`);
}

function ensureInScope(p, what) {
  if (!win.isAbsolute(p) || !isInScope(p)) throw new Fail(`${what} ${p} is outside ${ROOT}, the only place this tool works in`);
}

/** Resolves --cwd: relative to D:\Projects, or absolute inside it. */
function resolveCwd(value) {
  const p = win.resolve(ROOT, value);
  ensureInScope(p, '--cwd');
  return p;
}

/** Refuses a command that names a place outside D:\Projects. */
function checkCommandScope(command, cwd) {
  if (/[\r\n]/.test(command)) throw new Fail('a command must be one line; chain steps with &&');
  if (/(^|[\s"'=(])\\\\[^\s\\]/.test(command)) throw new Fail('UNC paths are outside the scope of this tool');
  for (const m of command.matchAll(/(?:^|[\s"'=(,;])([A-Za-z]:[\\/][^\s"'|&<>;,)]*|[A-Za-z]:(?=$|[\s"']))/g)) {
    if (!isInScope(win.resolve(m[1]))) throw new Fail(`the command names ${m[1]}, which is outside ${ROOT}`);
  }
  for (const token of command.split(/[\s"'|&<>;,()=]+/)) {
    if (/(^|[\\/])\.\.([\\/]|$)/.test(token) && !win.isAbsolute(token) && !isInScope(win.resolve(cwd, token))) {
      throw new Fail(`the command reaches ${win.resolve(cwd, token)}, which is outside ${ROOT}`);
    }
  }
  if (/%(USERPROFILE|HOMEPATH|HOMEDRIVE|APPDATA|LOCALAPPDATA|TEMP|TMP|SYSTEMROOT|WINDIR|PROGRAMDATA|PUBLIC)%/i.test(command)) {
    throw new Fail('the command refers to a folder outside D:\\Projects through an environment variable');
  }
}

// ---------------------------------------------------------------------------
// the session
// ---------------------------------------------------------------------------

/** The live hc terminal on the Windows machine whose name, or herdr space, is SESSION. */
function findSession(explicit) {
  const { terminals = [] } = hcJson(['ls']);
  const mine = terminals.filter((t) => t.state === 'live' && t.address.startsWith(`${MACHINE}/`));
  if (explicit) {
    const t = mine.find((x) => x.address === explicit || x.address === `${MACHINE}/${explicit}` || x.name === explicit);
    if (!t) throw new Fail(`no live terminal ${explicit} on ${MACHINE}`);
    return t.address;
  }
  const space = (t) => (t.where || '').split(' / ')[0];
  let hits = mine.filter((t) => t.name === SESSION);
  if (hits.length === 0) hits = mine.filter((t) => space(t) === SESSION);
  if (hits.length === 1) return hits[0].address;
  if (hits.length === 0) {
    const seen = mine.map((t) => `${t.address} (${t.where || 'no space'})`).join(', ') || 'none';
    throw new Fail(`no live terminal named "${SESSION}" on ${MACHINE}. Open a shell in the herdr space "${SESSION}" on that machine, or pass --session. Live there: ${seen}`);
  }
  throw new Fail(`several terminals match "${SESSION}" on ${MACHINE}: ${hits.map((t) => `${t.address} (${t.where})`).join(', ')}. Pick one with --session`);
}

/**
 * Null when the session sits at its PowerShell prompt, else what it is running.
 *
 * hc reports the shell itself as the foreground process even while a command
 * runs, so this asks Windows for the shell's child processes instead: a job,
 * or anything a person started by hand, shows up there.
 */
function sessionBusy(address) {
  const t = hcJson(['get', address]);
  if (t.state !== 'live') return `terminal is ${t.state}`;
  const pid = Number(t.foreground?.pid ?? t.pid);
  if (!Number.isInteger(pid)) return null;
  const r = onWindows(
    ['powershell', '-NoProfile', '-Command',
      `Get-CimInstance Win32_Process -Filter 'ParentProcessId=${pid}' | ForEach-Object Name`],
    { cwd: ROOT, timeoutSec: 30 },
  );
  const children = r.out.split(/\r?\n/).map((s) => s.trim()).filter((s) => s && !/^(conhost|openconsole)\.exe$/i.test(s));
  return children.length ? `it is running ${children.join(', ')}` : null;
}

// ---------------------------------------------------------------------------
// sync: put the Windows clone on the local commit
// ---------------------------------------------------------------------------

function sync() {
  const sha = localGit('rev-parse', 'HEAD').text;
  const short = sha.slice(0, 9);
  const branch = localGit('symbolic-ref', '--short', '-q', 'HEAD').text;
  if (!sha) throw new Fail('could not read the local HEAD');
  if (localGit('status', '--porcelain', '--untracked-files=no').text) {
    console.log(`  ${yellow('note')}       uncommitted local changes are not tested: Windows gets ${short}`);
  }

  const dirty = winGit('status', '--porcelain', '--untracked-files=no');
  if (dirty.code !== 0) throw new Fail(`git status failed in ${WIN_REPO}: ${dirty.err.trim() || dirty.text}`);
  if (dirty.text) throw new Fail(`${WIN_REPO} has uncommitted changes, so it was left alone:\n${dirty.text}`);

  const fetch = onWindows(['git', 'fetch', '--quiet', '--prune', 'origin'], { timeoutSec: 300 });
  if (fetch.code !== 0) throw new Fail(`git fetch failed on Windows: ${(fetch.err || fetch.out).trim()}`);
  if (winGit('cat-file', '-e', `${sha}^{commit}`).code !== 0) {
    throw new Fail(`${short} is not on origin yet, so Windows cannot fetch it. Push first: git push -u origin ${branch || 'HEAD'}`);
  }

  const run = (...args) => {
    const r = winGit(...args);
    if (r.code !== 0) throw new Fail(`git ${args.join(' ')} failed on Windows: ${(r.err || r.out).trim()}`);
  };
  if (!branch) {
    run('checkout', '-q', '--detach', sha);
  } else if (winGit('rev-parse', '--verify', '-q', `refs/heads/${branch}`).code === 0) {
    run('checkout', '-q', branch);
    if (winGit('merge-base', '--is-ancestor', 'HEAD', sha).code !== 0) {
      throw new Fail(`${branch} on Windows has commits that ${short} does not; it was left as it is`);
    }
    run('merge', '--ff-only', '-q', sha);
  } else {
    run('checkout', '-q', '-b', branch, sha);
    winGit('branch', '-q', `--set-upstream-to=origin/${branch}`);
  }

  const now = winGit('rev-parse', 'HEAD').text;
  if (now !== sha) throw new Fail(`Windows is at ${now.slice(0, 9)}, expected ${short}`);
  step('sync', `${branch || 'detached'} @ ${short} -> ${WIN_REPO}`);
  return sha;
}

// ---------------------------------------------------------------------------
// jobs
// ---------------------------------------------------------------------------

function newId(kind) {
  const d = new Date();
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}-${kind}`;
}

const logPath = (id) => `${LOGS}\\${id}.log`;
const endOf = (log, id) => log?.match(new RegExp(`^=== END ${id} exit (\\S+)`, 'm'))?.[1] ?? null;

/** Writes the job, types it into the session, and returns its id. */
function startJob({ kind, command, fallback, cwd = WIN_REPO, trash = false, session }) {
  checkCommandScope(command, cwd);
  if (fallback) checkCommandScope(fallback, cwd);
  const address = findSession(session);
  const busy = sessionBusy(address);
  if (busy) throw new Fail(`session ${address} is busy (${busy}); wait for it or stop it, then retry`);

  const id = newId(kind);
  const job = [
    '@echo off',
    `rem Written by tests/windows/windows-test.mjs for job ${id}.`,
    `cd /d "${cwd}" || exit /b 1`,
    // rustup's shims in .cargo\bin are links that some logons cannot traverse
    // (os error 448); the toolchain's own bin directory always works.
    // .cargo\bin comes first because cargo-nextest.exe is installed there, and
    // the session starts from a logon whose PATH may not have it.
    'set "PATH=%USERPROFILE%\\.cargo\\bin;%USERPROFILE%\\.rustup\\toolchains\\stable-x86_64-pc-windows-msvc\\bin;%PATH%"',
    'set "CARGO_TERM_COLOR=never"',
    trash ? `set "${TRASH_GATE}=1"` : `set "${TRASH_GATE}="`,
    // `nextest --version && nextest run || cargo test` would run the fallback
    // when the *run* failed, which is exactly when it must not: detect the
    // command first, then run one of the two.
    ...(fallback
      ? [
          'cargo nextest --version >nul 2>&1',
          'if errorlevel 1 goto plain_test',
          command,
          'exit /b %ERRORLEVEL%',
          ':plain_test',
          'echo cargo-nextest is not on this machine; running plain cargo test',
          fallback,
        ]
      : [command]),
    'exit /b %ERRORLEVEL%',
    '',
  ].join('\r\n');
  const shown = [
    command,
    fallback && `[fallback: ${fallback}]`,
    trash && "[trash group: answer any Recycle Bin dialog on this machine]",
  ].filter(Boolean).join('   ');

  writeRemote(RUNNER, readFileSync(path.join(HERE, 'run.ps1'), 'utf8').replace(/\r?\n/g, '\r\n'));
  writeRemote(`${JOBS}\\${id}.cmd`, job);
  writeRemote(`${JOBS}\\${id}.txt`, shown);

  const sent = hc(['send', address, `& '${RUNNER}' -Id ${id}`]);
  if (sent.code !== 0) throw new Fail(`could not type into ${address}: ${(sent.err || sent.out).trim()}`);
  step('session', `${address}  ${dim('(attach in herdr to watch it live)')}`);
  step('job', id);
  step('command', shown);
  return { id, address };
}

/** Waits for the job's END line; returns its log text. */
function waitJob(id, { minutes = 60, session } = {}) {
  const address = findSession(session);
  const deadline = Date.now() + minutes * 60_000;
  const started = Date.now();
  let log = readRemote(logPath(id));
  while (endOf(log, id) === null) {
    if (Date.now() > deadline) {
      throw new Fail(`still running after ${minutes} min; it keeps going in ${address}. Resume with: wait ${id}`, 3);
    }
    const t0 = Date.now();
    hc(['wait', address, '--output', `=== END ${id}`, '--timeout', '60'], { timeoutMs: 75_000 });
    if (Date.now() - t0 < 2000) sleep(3000);
    log = readRemote(logPath(id));
    if (endOf(log, id) === null && hcJson(['get', address]).state !== 'live') {
      throw new Fail(`session ${address} ended before job ${id} finished`);
    }
    if (process.stderr.isTTY) {
      const mins = Math.round((Date.now() - started) / 60_000);
      process.stderr.write(dim(`  running    ${mins} min, ${(log || '').split('\n').length} lines\n`));
    }
  }
  mkdirSync(LOCAL_LOGS, { recursive: true });
  writeFileSync(path.join(LOCAL_LOGS, `${id}.log`), log);
  return log;
}

// ---------------------------------------------------------------------------
// reading results
// ---------------------------------------------------------------------------

/** Per-target cargo test results and failing test names, from a log. */
function parseCargo(log) {
  const targets = [];
  const pending = [];
  let cur = null;
  let inFailures = false;
  const attach = () => {
    for (const r of pending.splice(0)) Object.assign(cur, r);
  };
  for (const raw of log.split(/\r?\n/)) {
    const line = raw.replace(/\x1b\[[0-9;]*m/g, '');
    let m;
    if ((m = line.match(/^\s+Running (unittests )?(\S+)(?: \((\S+)\))?/))) {
      const exe = (m[3] || '').split(/[\\/]/).pop().replace(/-[0-9a-f]+\.exe$/, '').replace(/\.exe$/, '');
      const stem = m[2].split(/[\\/]/).pop().replace(/\.rs$/, '');
      cur = { name: m[1] ? `${exe} (${stem})` : stem, failures: [] };
      targets.push(cur);
      attach();
      inFailures = false;
    } else if ((m = line.match(/^\s+Doc-tests (\S+)/))) {
      cur = { name: `doc:${m[1]}`, failures: [] };
      targets.push(cur);
      attach();
      inFailures = false;
    } else if ((m = line.match(/^test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored.*finished in (\S+)/))) {
      const r = { status: m[1], passed: +m[2], failed: +m[3], ignored: +m[4], time: m[5] };
      if (cur && cur.status === undefined) Object.assign(cur, r);
      else pending.push(r);
      inFailures = false;
    } else if (line === 'failures:') {
      inFailures = true;
    } else if (inFailures && /^ {4}\S/.test(line) && cur) {
      cur.failures.push(line.trim());
    } else if (inFailures && line.trim() === '') {
      inFailures = false;
    }
  }
  return targets.filter((t) => t.status !== undefined);
}

/** Whether a log came from nextest — it names its run — or from plain cargo test. */
const runnerOf = (log) => (/^ Nextest run ID /m.test(log) ? 'nextest' : 'cargo');

/** The Recycle Bin binary, whichever runner wrote the log. */
const isRecycleBin = (name) => /(^|::)recycle_bin$/.test(name);

const NEXTEST_STATUS = /^\s+(TRY \d+ )?(PASS|FAIL|LEAK|TERM|SKIP|SLOW)\s+\[\s*>?\s*([\d.]+)s\]\s+\(\s*\d+\/\d+\)\s+(\S+)\s+(.*)$/;

/** One nextest status line as data, or null when the line is something else. */
function nextestStatus(line) {
  const m = line.match(NEXTEST_STATUS);
  if (!m) return null;
  const [, attempt, status, secs, binary, name] = m;
  return { attempt: Boolean(attempt), status, secs: Number(secs), binary, name };
}

/**
 * Per-binary nextest results and failing test names, from a log.
 *
 * nextest reports one line per test, not one line per test binary, so the rows
 * are rebuilt from the binary id it prints: `crate` for a lib target and
 * `crate::target` for an integration test. The time shown is the slowest test in
 * that binary, because a binary's tests run concurrently and a total would say
 * less here than it does for cargo test. `skipped` is nextest's word for the
 * tests cargo calls `ignored`.
 *
 * Failures are re-listed after the summary line with the same shape as a status
 * line, so parsing stops at the summary to avoid counting them twice.
 */
function parseNextest(log) {
  const bins = new Map();
  let runTime = null;
  let done = false;
  for (const raw of log.split(/\r?\n/)) {
    const line = raw.replace(/\x1b\[[0-9;]*m/g, '');
    const summary = line.match(/^\s*Summary \[\s*([\d.]+)s\]\s+\d+ tests run:/);
    if (summary) {
      runTime = `${summary[1]}s`;
      done = true;
      continue;
    }
    if (done) continue;
    const st = nextestStatus(line);
    // A retried attempt reports again when it settles, and SLOW is a progress
    // notice about a test still running: neither is a result.
    if (!st || st.attempt || st.status === 'SLOW') continue;
    if (!bins.has(st.binary)) {
      bins.set(st.binary, { name: st.binary, passed: 0, failed: 0, ignored: 0, failures: [], slowest: 0 });
    }
    const bin = bins.get(st.binary);
    bin.slowest = Math.max(bin.slowest, st.secs);
    if (st.status === 'PASS') bin.passed += 1;
    else if (st.status === 'SKIP') bin.ignored += 1;
    else {
      bin.failed += 1;
      bin.failures.push(st.name);
    }
  }
  const targets = [...bins.values()].map((b) => ({
    name: b.name,
    passed: b.passed,
    failed: b.failed,
    ignored: b.ignored,
    failures: b.failures,
    time: `${b.slowest.toFixed(2)}s`,
    status: b.failed ? 'FAILED' : 'ok',
  }));
  return { targets, runTime };
}

/** nextest's own exit codes, spelled out for the log reader. */
const EXIT_NOTE = { 4: 'no test matched', 100: 'tests failed', 101: 'build failed' };

/** Prints the outcome of a finished job; returns its exit code. */
function report(id, log) {
  const code = endOf(log, id);
  const ok = code === '0';
  const runner = runnerOf(log);
  console.log();
  if (/-(test|trash)$/.test(id)) {
    const { targets, runTime } = runner === 'nextest'
      ? parseNextest(log)
      : { targets: parseCargo(log), runTime: null };
    step('runner', runner === 'nextest' ? 'cargo nextest run' : 'cargo test');
    let p = 0, f = 0, i = 0;
    for (const t of targets) {
      p += t.passed; f += t.failed; i += t.ignored;
      if (isRecycleBin(t.name) && id.endsWith('-test') && t.failed === 0) {
        console.log(`    ${t.name.padEnd(34)} ${yellow('skip')}  trash group, not requested (test --trash runs it)`);
        p -= t.passed;
        continue;
      }
      if (t.status === 'FAILED') console.log(`    ${t.name.padEnd(34)} ${red('FAIL')}  ${t.failed} of ${t.passed + t.failed} failed`);
      else if (t.passed + t.failed > 0 || targets.length < 12) console.log(`    ${t.name.padEnd(34)} ${green('ok')}    ${t.passed} tests   ${dim(t.time)}`);
      for (const name of t.failures) console.log(`      ${dim(name)}`);
    }
    if (targets.length === 0) {
      console.log(`  ${yellow('no test ran')}${ok ? '' : ': the build failed'}`);
      for (const e of log.split(/\r?\n/).filter((l) => /^error(\[|:)/.test(l)).slice(0, 8)) console.log(`    ${e}`);
    }
    const summary = f ? red(`${p} passed, ${f} failed`) : green(`${p} passed`);
    step('summary', `${summary}${i ? `, ${i} ignored` : ''}${runTime ? dim(`  in ${runTime}`) : ''}`);
  } else {
    const body = log.split(/\r?\n/).filter((l) => !l.startsWith('=== '));
    for (const l of body.slice(-40)) console.log(`    ${l}`);
  }
  step('exit', `${ok ? green(code) : red(code ?? 'unknown')}${runner === 'nextest' && EXIT_NOTE[code] ? dim(`  ${EXIT_NOTE[code]}`) : ''}`);
  step('log', `${logPath(id)}  (copy: ${path.relative(process.cwd(), path.join(LOCAL_LOGS, `${id}.log`))})`);
  return ok ? 0 : 1;
}

function latestLogId() {
  const r = onWindows(['cmd', '/d', '/c', 'dir', '/b', '/o-d', `${LOGS}\\*-*-*.log`], { cwd: ROOT });
  return r.code === 0 ? r.out.split(/\r?\n/).map((l) => l.trim()).filter((l) => /^\d{8}-\d{6}-[a-z0-9-]+\.log$/.test(l)).map((l) => l.slice(0, -4)) : [];
}

// ---------------------------------------------------------------------------
// commands
// ---------------------------------------------------------------------------

/** Splits our options from the rest; everything after `--` is passed through. */
function options(args, spec) {
  const opts = {};
  const rest = [];
  for (let k = 0; k < args.length; k++) {
    const a = args[k];
    if (a === '--') { rest.push(...args.slice(k + 1)); break; }
    const name = a.replace(/^--/, '');
    if (a.startsWith('--') && spec[name] === 'flag') opts[name] = true;
    else if (a.startsWith('--') && spec[name] === 'value') {
      if (k + 1 >= args.length) throw new Fail(`${a} needs a value`);
      opts[name] = args[++k];
    } else rest.push(a);
  }
  return { opts, rest };
}

const quoteCmd = (a) => (/^[\w@%+=:,./\\-]+$/.test(a) ? a : `"${a.replace(/"/g, '\\"')}"`);

/** Adds flags before a `--` separator, so libtest-style arguments stay last. */
function insertFlags(args, ...flags) {
  const missing = flags.filter((f) => !args.includes(f));
  if (missing.length === 0) return args;
  const cut = args.indexOf('--');
  return cut < 0 ? [...args, ...missing] : [...args.slice(0, cut), ...missing, ...args.slice(cut)];
}

function cmdTest(args) {
  const { opts, rest } = options(args, { trash: 'flag', 'no-sync': 'flag', 'no-wait': 'flag', session: 'value', minutes: 'value' });
  // Arguments a person types are theirs to spell: they are handed to whichever
  // runner ends up running, so they must work in both. Only the two built-in
  // selections are spelled per runner.
  const picked = rest.length
    ? { nextest: rest, cargo: rest }
    : opts.trash
      ? TRASH_RUN
      : { nextest: ['--workspace'], cargo: ['--workspace'] };
  // nextest treats a run that matches no test as an error (exit 4), which would
  // read as a failure for a mistyped filter; --no-tests=pass leaves that to the
  // summary. cargo test knows neither the flag nor the problem.
  const nextest = insertFlags(picked.nextest, '--no-fail-fast', '--no-tests=pass');
  const cargo = insertFlags(picked.cargo, '--no-fail-fast');
  if (opts.trash) {
    console.log(`  ${yellow('trash')}      the Recycle Bin tests rewrite this user's Recycle Bin settings (restored afterwards)`);
    console.log(`             and can open a confirmation dialog on the Windows desktop that someone must answer.`);
  }
  if (!opts['no-sync']) sync();
  const { id } = startJob({
    kind: opts.trash ? 'trash' : 'test',
    command: ['cargo', 'nextest', 'run', ...nextest].map(quoteCmd).join(' '),
    fallback: ['cargo', 'test', ...cargo].map(quoteCmd).join(' '),
    trash: !!opts.trash,
    session: opts.session,
  });
  if (opts['no-wait']) return console.log(`\n  started; collect it with: wait ${id}`), 0;
  return report(id, waitJob(id, { minutes: Number(opts.minutes) || 60, session: opts.session }));
}

function cmdRun(args) {
  const { opts, rest } = options(args, { cwd: 'value', sync: 'flag', 'no-wait': 'flag', session: 'value', minutes: 'value' });
  if (rest.length === 0) throw new Fail('run needs a command: run [--cwd DIR] -- <command...>');
  const cwd = opts.cwd ? resolveCwd(opts.cwd) : WIN_REPO;
  if (opts.sync) sync();
  const command = rest.length === 1 ? rest[0] : rest.map(quoteCmd).join(' ');
  const { id } = startJob({ kind: 'run', command, cwd, session: opts.session });
  if (opts['no-wait']) return console.log(`\n  started; collect it with: wait ${id}`), 0;
  return report(id, waitJob(id, { minutes: Number(opts.minutes) || 60, session: opts.session }));
}

function cmdWait(args) {
  const { opts, rest } = options(args, { session: 'value', minutes: 'value' });
  const id = rest[0] || latestLogId()[0];
  if (!id) throw new Fail('no job to wait for');
  return report(id, waitJob(id, { minutes: Number(opts.minutes) || 60, session: opts.session }));
}

function cmdShow(args) {
  const { opts, rest } = options(args, { raw: 'flag' });
  const id = (rest[0] || latestLogId()[0] || '').replace(/\.log$/, '');
  if (!id) throw new Fail(`no logs in ${LOGS} yet`);
  const log = readRemote(logPath(id));
  if (log === null) throw new Fail(`no log ${logPath(id)}`);
  if (opts.raw) return process.stdout.write(log), 0;
  if (endOf(log, id) === null) {
    step('job', `${id} ${yellow('still running')} (${log.split('\n').length} lines so far)`);
    return 3;
  }
  mkdirSync(LOCAL_LOGS, { recursive: true });
  writeFileSync(path.join(LOCAL_LOGS, `${id}.log`), log);
  report(id, log);
  return 0;
}

function cmdLogs(args) {
  const n = Number(args[0]) || 10;
  for (const id of latestLogId().slice(0, n)) {
    const code = endOf(readRemote(logPath(id)), id);
    const tag = code === null ? yellow('RUN ') : code === '0' ? green('ok  ') : red('FAIL');
    console.log(`  ${tag}  ${id}`);
  }
  return 0;
}

function cmdScreen(args) {
  const { opts, rest } = options(args, { session: 'value' });
  const r = hc(['read', findSession(opts.session), '--lines', String(Number(rest[0]) || 60)]);
  process.stdout.write(r.out);
  return r.code;
}

function cmdStatus() {
  console.log(`${bold('Windows tests')} ${dim(`(hc machine "${MACHINE}", session "${SESSION}", scope ${ROOT})`)}\n`);
  const machine = (hcJson(['machine', 'ls']).machines || []).find((m) => m.name === MACHINE);
  if (!machine) throw new Fail(`hc has no machine "${MACHINE}"; add it with: hc machine add`);
  step('machine', machine.state === 'connected' ? `${green('connected')}  ${machine.target}` : red(machine.state));
  if (machine.state !== 'connected') return 1;

  try {
    const address = findSession();
    const busy = sessionBusy(address);
    step('session', `${address}  ${busy ? yellow(`busy: ${busy}`) : green('at its prompt')}`);
  } catch (e) {
    step('session', red(e.message));
  }

  const local = localGit('rev-parse', '--short=9', 'HEAD').text;
  const localBranch = localGit('symbolic-ref', '--short', '-q', 'HEAD').text || 'detached';
  const remote = winGit('rev-parse', '--short=9', 'HEAD').text;
  const remoteBranch = winGit('symbolic-ref', '--short', '-q', 'HEAD').text || 'detached';
  const dirty = winGit('status', '--porcelain', '--untracked-files=no').text;
  step('local', `${localBranch} @ ${local}`);
  step('windows', `${remoteBranch} @ ${remote}${dirty ? yellow('  (uncommitted changes)') : ''}${remote === local ? green('  same commit') : dim('  differs; `test` syncs it')}`);

  const last = latestLogId()[0];
  if (last) {
    const code = endOf(readRemote(logPath(last)), last);
    step('last job', `${last}  ${code === null ? yellow('running') : code === '0' ? green('exit 0') : red(`exit ${code}`)}`);
  } else step('last job', dim('none yet'));
  console.log();
  return 0;
}

const USAGE = `Windows tests on the developer's Windows machine, through hc.

  status                         machine, session, both commits, last job
  sync                           put ${WIN_REPO} on the local HEAD (pushed commits only)
  test [opts] [test args]        sync, then cargo nextest run in the session, or plain
                                 cargo test where nextest is missing (default: --workspace)
      --trash                    the Recycle Bin group only; may need a person at the machine
      --no-sync                  test whatever ${WIN_REPO} has checked out
  run [--cwd DIR] [--sync] -- <command...>
                                 any one-line command, cwd inside ${ROOT} (default: morph)
  wait [ID]                      wait for a job started with --no-wait (default: latest)
  show [ID] [--raw]              summary or full text of a job's log (default: latest)
  logs [N]                       recent jobs, newest first
  screen [N]                     the session's screen and N lines of history

Common options: --session ADDR (instead of finding "${SESSION}"), --no-wait, --minutes N (default 60).
Environment: MORPH_WINDOWS_MACHINE (windows), MORPH_WINDOWS_SESSION (morph).
Exit codes: 0 passed, 1 failed, 2 tool or usage error, 3 still running.
A nextest job's own exit code is in the log: 100 tests failed, 101 the build failed.

Examples:
  node tests/windows/windows-test.mjs test -p engine-fs-local
  node tests/windows/windows-test.mjs test
  node tests/windows/windows-test.mjs test --trash
  node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings
`;

const commands = {
  status: cmdStatus,
  sync: () => (sync(), 0),
  test: cmdTest,
  run: cmdRun,
  wait: cmdWait,
  show: cmdShow,
  logs: cmdLogs,
  screen: cmdScreen,
};

function main() {
  const [cmd = 'status', ...args] = process.argv.slice(2);
  if (['help', '-h', '--help'].includes(cmd)) return process.stdout.write(USAGE), 0;
  const fn = commands[cmd];
  if (!fn) {
    process.stderr.write(`unknown command: ${cmd}\n\n${USAGE}`);
    return 2;
  }
  return fn(args);
}

try {
  process.exitCode = main();
} catch (e) {
  if (!(e instanceof Fail)) throw e;
  console.error(`${red('error')} ${e.message}`);
  process.exitCode = e.code;
}
