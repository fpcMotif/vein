'use strict';
const assert = require('node:assert/strict');

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(
      `[15_timers_console_ordering] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`
    );
  }

  // 1. setTimeout with arguments & clearTimeout
  let cancelledFired = false;
  const cancelId = setTimeout(() => {
    cancelledFired = true;
  }, 5);
  clearTimeout(cancelId);

  const timeoutArgs = await new Promise((resolve) => {
    setTimeout((a, b, c) => resolve([a, b, c]), 15, 'vein', 22, true);
  });
  assert.equal(cancelledFired, false);
  assert.deepStrictEqual(timeoutArgs, ['vein', 22, true]);
  check('timeout_args_and_clear', timeoutArgs);

  // 2. setInterval & clearInterval
  const ticks = [];
  await new Promise((resolve) => {
    const iv = setInterval(
      (prefix) => {
        ticks.push(`${prefix}${ticks.length + 1}`);
        if (ticks.length === 3) {
          clearInterval(iv);
          setTimeout(resolve, 25);
        }
      },
      8,
      't'
    );
  });
  assert.deepStrictEqual(ticks, ['t1', 't2', 't3']);
  check('interval_three_ticks', ticks);

  // 3. setImmediate with arguments & clearImmediate
  let cancelledImm = false;
  const immCancel = setImmediate(() => {
    cancelledImm = true;
  });
  clearImmediate(immCancel);

  const immArgs = await new Promise((resolve) => {
    setImmediate((x, y) => resolve(`${x}:${y}`), 'imm', 99);
  });
  assert.equal(cancelledImm, false);
  assert.equal(immArgs, 'imm:99');
  check('immediate_args_and_clear', immArgs);

  // 4. Timer .unref() & .ref() API contract (an unref'd long timer must not block process exit!)
  const unrefTimer = setTimeout(() => {
    throw new Error('unref timer should never fire before exit');
  }, 60_000);
  if (unrefTimer && typeof unrefTimer.unref === 'function') {
    const chained = unrefTimer.ref().unref();
    assert.equal(typeof chained, 'object');
  } else {
    clearTimeout(unrefTimer);
  }
  check('timer_unref', 'OK');

  // 5. Console formatting outputs directly to stdout deterministically
  console.log('[15_timers_console_ordering] console_fmt: %s-%d-%j', 'alpha', 7, { k: 'v' });
  console.assert(true, 'should not print anything when assertion is truthy');
  checks++;

  console.log(`[15_timers_console_ordering] PASS (${checks} checks)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
