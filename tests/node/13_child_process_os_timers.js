'use strict';
const assert = require('node:assert/strict');
const cp = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { performance } = require('node:perf_hooks');
const timersPromises = require('node:timers/promises');
const util = require('node:util');

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(
      `[13_child_process_os_timers] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`
    );
  }

  // 1. child_process.execSync (stdout, input stdin, env, non-zero exit code)
  const execOut = cp
    .execSync('tr a-z A-Z', {
      input: 'vein child process',
      encoding: 'utf8',
    })
    .trim();
  assert.equal(execOut, 'VEIN CHILD PROCESS');

  const envOut = cp
    .execSync('printf "%s" "$VEIN_CP_CUSTOM"', {
      env: { ...process.env, VEIN_CP_CUSTOM: 'env_ok_42' },
      encoding: 'utf8',
    });
  assert.equal(envOut, 'env_ok_42');

  let failedStatus = null;
  try {
    cp.execSync('exit 5', { stdio: 'pipe' });
  } catch (err) {
    failedStatus = err.status;
  }
  assert.equal(failedStatus, 5);
  check('execSync', { execOut, envOut, failedStatus });

  // 2. child_process.spawnSync
  const spSync = cp.spawnSync(
    '/bin/sh',
    ['-c', 'cat; printf "err_msg" >&2; exit 3'],
    { input: 'stdin_payload', encoding: 'utf8' }
  );
  assert.equal(spSync.status, 3);
  assert.equal(spSync.stdout, 'stdin_payload');
  assert.equal(spSync.stderr, 'err_msg');
  check('spawnSync', {
    status: spSync.status,
    stdout: spSync.stdout,
    stderr: spSync.stderr,
  });

  // 3. child_process.spawn (async streaming stdin / stdout / stderr / close)
  const asyncSpawnResult = await new Promise((resolve, reject) => {
    const child = cp.spawn('/bin/sh', ['-c', 'tr 0-9 X; printf "warn_line" >&2']);
    const outParts = [];
    const errParts = [];
    child.stdout.on('data', (c) => outParts.push(Buffer.from(c)));
    child.stderr.on('data', (c) => errParts.push(Buffer.from(c)));
    child.on('error', reject);
    child.on('close', (code) => {
      resolve({
        code,
        out: Buffer.concat(outParts).toString('utf8'),
        err: Buffer.concat(errParts).toString('utf8'),
      });
    });
    child.stdin.write('abc123def');
    child.stdin.end();
  });
  assert.deepStrictEqual(asyncSpawnResult, {
    code: 0,
    out: 'abcXXXdef',
    err: 'warn_line',
  });
  check('spawn_async', asyncSpawnResult);

  // 4. child_process.execFile (no shell splitting of spaces/metacharacters)
  const execFileAsync = util.promisify(cp.execFile);
  const { stdout: efStdout } = await execFileAsync('/bin/echo', [
    'arg with spaces',
    '$NOT_EXPANDED',
  ]);
  assert.equal(efStdout.trim(), 'arg with spaces $NOT_EXPANDED');
  check('execFile', efStdout.trim());

  // 5. node:os normalized checks (deterministic across machines)
  assert.equal(os.platform(), process.platform);
  assert.ok(['linux', 'darwin', 'win32', 'freebsd', 'openbsd'].includes(os.platform()));
  assert.equal(os.arch(), process.arch);
  assert.ok(os.arch().length > 0);
  const cpus = os.cpus();
  assert.ok(Array.isArray(cpus) && cpus.length >= 1);
  assert.equal(typeof cpus[0].model, 'string');
  assert.equal(typeof cpus[0].times, 'object');
  assert.ok(fs.existsSync(os.tmpdir()) && fs.statSync(os.tmpdir()).isDirectory());
  assert.ok(path.isAbsolute(os.homedir()));
  assert.equal(os.EOL, process.platform === 'win32' ? '\r\n' : '\n');
  assert.ok(['LE', 'BE'].includes(os.endianness()));
  assert.ok(os.totalmem() > 0 && os.freemem() > 0);
  check('os_info', {
    platformMatch: os.platform() === process.platform,
    archMatch: os.arch() === process.arch,
    hasCpus: cpus.length >= 1,
    tmpdirExists: fs.existsSync(os.tmpdir()),
    homedirAbs: path.isAbsolute(os.homedir()),
    endianValid: ['LE', 'BE'].includes(os.endianness()),
  });

  // 6. node:timers/promises & node:perf_hooks
  const t0 = performance.now();
  assert.equal(typeof t0, 'number');
  const delayedVal = await timersPromises.setTimeout(20, 'timer-ok');
  const t1 = performance.now();
  assert.equal(delayedVal, 'timer-ok');
  assert.ok(t1 >= t0);
  assert.ok(t1 - t0 >= 10);

  // AbortSignal cancellation of timers/promises.setTimeout
  const ac = new AbortController();
  setTimeout(() => ac.abort(), 5);
  await assert.rejects(
    timersPromises.setTimeout(5000, 'never', { signal: ac.signal }),
    (err) => err.name === 'AbortError' || err.code === 'ABORT_ERR'
  );

  check('timers_promises_and_perf', {
    delayedVal,
    monotonic: t1 >= t0,
    elapsedAtLeast10ms: t1 - t0 >= 10,
  });

  console.log(`[13_child_process_os_timers] PASS (${checks} checks)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
