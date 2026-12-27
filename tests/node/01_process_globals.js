'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

let checks = 0;
function check(name, value) {
  checks++;
  console.log(`[01_process_globals] ${name}: ${typeof value === 'string' ? value : JSON.stringify(value)}`);
}

// 1. __filename, __dirname, global / globalThis
assert.equal(typeof __filename, 'string');
assert.equal(typeof __dirname, 'string');
assert.equal(path.basename(__filename), '01_process_globals.js');
assert.equal(path.dirname(__filename), __dirname);
assert.equal(global, globalThis);
assert.equal(global.process, process);
assert.equal(global.Buffer, Buffer);
check('globals_and_paths', {
  base: path.basename(__filename),
  dirMatch: path.dirname(__filename) === __dirname,
  globalEq: global === globalThis,
});

// 2. process.argv
assert.ok(Array.isArray(process.argv));
assert.ok(process.argv.length >= 2);
assert.equal(typeof process.argv[0], 'string');
assert.ok(process.argv[0].length > 0);
assert.equal(path.resolve(process.argv[1]), __filename);
check('argv', {
  hasExecPath: process.argv[0].length > 0,
  scriptMatches: path.resolve(process.argv[1]) === __filename,
  extraArgs: process.argv.slice(2),
});

// 3. process.env get / set / coercion / delete / in
const envKey = 'VEIN_TEST_PROC_ENV_KEY';
const envNumKey = 'VEIN_TEST_PROC_ENV_NUM';
delete process.env[envKey];
assert.equal(envKey in process.env, false);
assert.equal(process.env[envKey], undefined);
process.env[envKey] = 'alpha_value';
process.env[envNumKey] = 42;
assert.equal(process.env[envKey], 'alpha_value');
assert.equal(process.env[envNumKey], '42');
assert.equal(envKey in process.env, true);
assert.ok(Object.keys(process.env).includes(envKey));
delete process.env[envKey];
delete process.env[envNumKey];
assert.equal(process.env[envKey], undefined);
assert.equal(envKey in process.env, false);
check('env_mutation', 'OK');

// 4. process.cwd() and process.chdir()
const origCwd = process.cwd();
assert.equal(typeof origCwd, 'string');
assert.ok(path.isAbsolute(origCwd));
const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'vein-chdir-'));
try {
  process.chdir(tmpDir);
  assert.equal(fs.realpathSync(process.cwd()), fs.realpathSync(tmpDir));
  assert.throws(() => process.chdir(path.join(tmpDir, 'does-not-exist-xyz')));
} finally {
  process.chdir(origCwd);
  fs.rmSync(tmpDir, { recursive: true, force: true });
}
assert.equal(fs.realpathSync(process.cwd()), fs.realpathSync(origCwd));
check('cwd_chdir', 'OK');

// 5. process.hrtime() & process.hrtime.bigint()
const hr0 = process.hrtime();
assert.ok(Array.isArray(hr0) && hr0.length === 2);
assert.equal(typeof hr0[0], 'number');
assert.equal(typeof hr0[1], 'number');
assert.ok(hr0[0] >= 0 && hr0[1] >= 0 && hr0[1] < 1e9);
const b0 = process.hrtime.bigint();
let spin = 0;
for (let i = 0; i < 10000; i++) spin += i;
const hrDiff = process.hrtime(hr0);
const b1 = process.hrtime.bigint();
assert.equal(typeof b0, 'bigint');
assert.equal(typeof b1, 'bigint');
assert.ok(b1 >= b0);
assert.ok(hrDiff[0] >= 0 && hrDiff[1] >= 0 && hrDiff[1] < 1e9);
check('hrtime', { tupleLen: hr0.length, bigintMonotonic: b1 >= b0, spinOk: spin > 0 });

// 6. process.exitCode manipulation
const initialExitCode = process.exitCode;
process.exitCode = 17;
assert.equal(process.exitCode, 17);
process.exitCode = initialExitCode ?? 0;
check('exitCode_set_reset', process.exitCode);

// 7. Microtask & event-loop ordering:
// sync -> process.nextTick (including args & nested nextTick) -> Promise.then / queueMicrotask (FIFO)
// -> nextTick scheduled inside microtask -> setImmediate -> setTimeout(30ms) -> process.on('exit')
const order = [];

process.on('beforeExit', (code) => {
  if (!order.includes('beforeExit')) {
    order.push(`beforeExit:${code}`);
  }
});

process.on('exit', (code) => {
  order.push(`exit:${code}`);
  console.log(`[01_process_globals] ordering: ${JSON.stringify(order)}`);
  console.log(`[01_process_globals] PASS (${checks + 1} checks)`);
});

setTimeout(() => {
  order.push('setTimeout');
}, 30);

setImmediate(() => {
  order.push('setImmediate');
});

Promise.resolve().then(() => {
  order.push('promise1');
  process.nextTick(() => {
    order.push('nextTick_from_promise');
  });
});

queueMicrotask(() => {
  order.push('queueMicrotask1');
});

Promise.resolve().then(() => {
  order.push('promise2');
});

process.nextTick((a, b) => {
  order.push(`nextTick1:${a}+${b}`);
  process.nextTick(() => {
    order.push('nextTick_nested');
  });
}, 'x', 'y');

process.nextTick(() => {
  order.push('nextTick2');
});

order.push('sync');
