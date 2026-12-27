'use strict';
const assert = require('node:assert/strict');
const cp = require('node:child_process');
const path = require('node:path');

let checks = 0;
function check(name, val) {
  checks++;
  console.log(`[14_node_test_cli] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
}

// Determine how to invoke the current JS runtime for CLI / subprocess tests:
// - If run_node.py injected NODE_SUITE_RUNTIME_JSON (e.g. '["node","--no-warnings"]' or '["/path/to/vein","run"]'), use it.
// - Otherwise auto-detect from process.execPath (`vein` -> `[execPath, "run"]`, `node` -> `[execPath, "--no-warnings"]`).
function getRuntimeCmd() {
  if (process.env.NODE_SUITE_RUNTIME_JSON) {
    return JSON.parse(process.env.NODE_SUITE_RUNTIME_JSON);
  }
  const base = path.basename(process.execPath).toLowerCase();
  if (base.includes('vein')) {
    return [process.execPath, 'run'];
  }
  return [process.execPath, '--no-warnings'];
}

const runtimeCmd = getRuntimeCmd();
function runCli(extraArgs) {
  const [bin, ...prefix] = runtimeCmd;
  return cp.spawnSync(bin, [...prefix, ...extraArgs], {
    cwd: __dirname,
    encoding: 'utf8',
    timeout: 15000,
  });
}

// 1. node:test passing suite (describe, it, test, before, after, beforeEach, afterEach)
const passFixture = path.join(__dirname, 'fixtures', 'node_test_pass.js');
const passRes = runCli([passFixture]);
assert.equal(
  passRes.status,
  0,
  `Expected passing node:test exit 0, got ${passRes.status}: ${passRes.stderr}`
);
const eventLine = passRes.stdout
  .split(/\r?\n/)
  .find((line) => line.startsWith('NODE_TEST_EVENTS:'));
assert.ok(eventLine, `Missing NODE_TEST_EVENTS marker in stdout:\n${passRes.stdout}`);
const recordedEvents = JSON.parse(eventLine.slice('NODE_TEST_EVENTS:'.length));
assert.deepStrictEqual(recordedEvents, [
  'before',
  'beforeEach',
  'it:add',
  'afterEach',
  'beforeEach',
  'it:async',
  'afterEach',
  'after',
  'test:standalone',
]);
check('node_test_pass', { status: passRes.status, events: recordedEvents });

// 2. node:test failing suite must exit with non-zero exit code (1)
const failFixture = path.join(__dirname, 'fixtures', 'node_test_fail.js');
const failRes = runCli([failFixture]);
assert.notEqual(failRes.status, 0);
assert.equal(failRes.status, 1);
check('node_test_fail_exit', { status: failRes.status });

// 3. CLI `-e` flag (executes code, prints explicit stdout, does not auto-print expression result)
const evalRes = runCli([
  '-e',
  'const path = require("node:path"); console.log("eval:" + path.posix.join("a", "b")); 999;',
]);
assert.equal(evalRes.status, 0, `CLI -e failed: ${evalRes.stderr}`);
assert.equal(evalRes.stdout.trim(), 'eval:a/b');
check('cli_eval_e', evalRes.stdout.trim());

// 4. CLI `-p` flag (evaluates expression and prints result)
const printRes = runCli(['-p', '6 * 7']);
assert.equal(printRes.status, 0, `CLI -p failed: ${printRes.stderr}`);
assert.equal(printRes.stdout.trim(), '42');

const printStrRes = runCli(['-p', '"vein-" + Buffer.from("ok").toString("hex")']);
assert.equal(printStrRes.status, 0);
assert.equal(printStrRes.stdout.trim(), 'vein-6f6b');
check('cli_print_p', [printRes.stdout.trim(), printStrRes.stdout.trim()]);

// 5. Explicit exit codes (process.exit(7) & process.exitCode = 4)
const exit7 = runCli(['-e', 'process.exit(7)']);
assert.equal(exit7.status, 7);

const exitCode4 = runCli(['-e', 'process.exitCode = 4; console.log("exiting_4");']);
assert.equal(exitCode4.status, 4);
assert.equal(exitCode4.stdout.trim(), 'exiting_4');
check('cli_exit_codes', [exit7.status, exitCode4.status]);

// 6. Uncaught synchronous error & unhandled promise rejection -> exit code 1
const uncaughtSync = runCli(['-e', 'throw new Error("boom_sync_uncaught")']);
assert.equal(uncaughtSync.status, 1);
assert.ok(
  (uncaughtSync.stderr + uncaughtSync.stdout).includes('boom_sync_uncaught'),
  'Expected error message in output'
);

const unhandledAsync = runCli([
  '-e',
  'Promise.reject(new Error("boom_unhandled_rejection"));',
]);
assert.equal(unhandledAsync.status, 1);
assert.ok((unhandledAsync.stderr + unhandledAsync.stdout).includes('boom_unhandled_rejection'));

check('cli_uncaught_exit_1', {
  syncStatus: uncaughtSync.status,
  asyncStatus: unhandledAsync.status,
});

console.log(`[14_node_test_cli] PASS (${checks} checks)`);
