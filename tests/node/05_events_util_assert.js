'use strict';
const assert = require('node:assert');
const strictAssert = require('node:assert/strict');
const events = require('node:events');
const { EventEmitter } = events;
const util = require('node:util');

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(`[05_events_util_assert] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
  }

  // 1. node:events: EventEmitter, on, once, prependListener, off, removeAllListeners, listenerCount, error event
  const ee = new EventEmitter();
  const seen = [];
  const fn1 = (x) => seen.push(`on1:${x}`);
  const fn2 = (x) => seen.push(`on2:${x}`);
  ee.on('data', fn1);
  ee.on('data', fn2);
  ee.once('data', (x) => seen.push(`once:${x}`));
  ee.prependOnceListener('data', (x) => seen.push(`prependOnce:${x}`));

  strictAssert.equal(ee.listenerCount('data'), 4);
  strictAssert.equal(ee.emit('data', 'A'), true);
  strictAssert.equal(ee.listenerCount('data'), 2);
  strictAssert.equal(ee.emit('data', 'B'), true);
  ee.off('data', fn1);
  strictAssert.equal(ee.listenerCount('data'), 1);
  ee.emit('data', 'C');
  ee.removeAllListeners('data');
  strictAssert.equal(ee.listenerCount('data'), 0);
  strictAssert.equal(ee.emit('data', 'D'), false);

  strictAssert.deepStrictEqual(seen, [
    'prependOnce:A',
    'on1:A',
    'on2:A',
    'once:A',
    'on1:B',
    'on2:B',
    'on2:C',
  ]);

  // Unhandled 'error' event throws; handled 'error' event invokes listener
  strictAssert.throws(() => ee.emit('error', new Error('unhandled_ee_err')), /unhandled_ee_err/);
  let caughtErrMsg = null;
  ee.once('error', (e) => {
    caughtErrMsg = e.message;
  });
  strictAssert.equal(ee.emit('error', new Error('handled_ee_err')), true);
  strictAssert.equal(caughtErrMsg, 'handled_ee_err');

  // events.once(ee, event) Promise helper
  setImmediate(() => ee.emit('ready', 42, 'ok'));
  const readyArgs = await events.once(ee, 'ready');
  strictAssert.deepStrictEqual(readyArgs, [42, 'ok']);

  check('event_emitter', { seenCount: seen.length, caughtErrMsg, readyArgs });

  // 2. node:util: promisify, format, inspect, parseArgs, types, TextEncoder / TextDecoder
  function legacyAsync(a, b, cb) {
    setImmediate(() => {
      if (a < 0) cb(new Error('negative_arg'));
      else cb(null, a + b);
    });
  }
  const promised = util.promisify(legacyAsync);
  strictAssert.equal(await promised(19, 23), 42);
  await strictAssert.rejects(() => promised(-1, 5), /negative_arg/);

  // util.promisify.custom
  function withCustom(x, cb) {
    cb(null, x);
  }
  withCustom[util.promisify.custom] = async (x) => `custom:${x * 10}`;
  strictAssert.equal(await util.promisify(withCustom)(7), 'custom:70');

  const formatted = util.format('%s:%d:%i:%j:%%', 'vein', 42, 3.9, { ok: true }, 'extra');
  strictAssert.equal(formatted, 'vein:42:3:{"ok":true}:% extra');

  const cyc = { a: 1 };
  cyc.self = cyc;
  const inspectedCyc = util.inspect(cyc, { colors: false });
  strictAssert.ok(inspectedCyc.includes('Circular'));

  const customInspectedObj = {
    [util.inspect.custom]() {
      return '<CustomVeinNode>';
    },
  };
  strictAssert.equal(util.inspect(customInspectedObj), '<CustomVeinNode>');

  // util.parseArgs
  const parsed = util.parseArgs({
    args: ['--verbose', '-n', '3', '--tag', 'a', '--tag', 'b', 'pos1', 'pos2'],
    options: {
      verbose: { type: 'boolean', short: 'v' },
      count: { type: 'string', short: 'n' },
      tag: { type: 'string', multiple: true },
      mode: { type: 'string', default: 'fast' },
    },
    allowPositionals: true,
  });
  strictAssert.deepStrictEqual(
    { values: { ...parsed.values }, positionals: parsed.positionals },
    {
      values: { verbose: true, count: '3', tag: ['a', 'b'], mode: 'fast' },
      positionals: ['pos1', 'pos2'],
    }
  );
  strictAssert.throws(() =>
    util.parseArgs({ args: ['--unknown'], options: {}, strict: true })
  );

  // util.types
  strictAssert.equal(util.types.isDate(new Date(0)), true);
  strictAssert.equal(util.types.isDate({}), false);
  strictAssert.equal(util.types.isRegExp(/abc/), true);
  strictAssert.equal(util.types.isPromise(Promise.resolve(1)), true);
  strictAssert.equal(util.types.isMap(new Map()), true);
  strictAssert.equal(util.types.isSet(new Set()), true);
  strictAssert.equal(util.types.isTypedArray(new Uint16Array(2)), true);
  strictAssert.equal(util.types.isUint8Array(Buffer.alloc(2)), true);
  strictAssert.equal(util.types.isArrayBuffer(new ArrayBuffer(4)), true);
  strictAssert.equal(util.types.isNativeError(new TypeError('x')), true);

  // util.TextEncoder / TextDecoder
  const enc = new util.TextEncoder();
  const dec = new util.TextDecoder('utf-8', { fatal: true });
  const encoded = enc.encode('Vein⚡');
  strictAssert.equal(dec.decode(encoded), 'Vein⚡');
  strictAssert.throws(() => dec.decode(new Uint8Array([0xff, 0xfe])), TypeError);

  check('util_apis', {
    formatted,
    customInspect: util.inspect(customInspectedObj),
    parsedPositionals: parsed.positionals,
    decoded: dec.decode(encoded),
  });

  // 3. node:assert & node:assert/strict
  assert.equal('5', 5); // non-strict coercive
  strictAssert.throws(() => strictAssert.equal('5', 5), assert.AssertionError);
  strictAssert.deepStrictEqual(
    { a: [1, 2], m: new Map([['k', 'v']]), s: new Set([3, 4]), n: Number.NaN },
    { a: [1, 2], m: new Map([['k', 'v']]), s: new Set([3, 4]), n: Number.NaN }
  );
  strictAssert.throws(
    () => strictAssert.deepStrictEqual({ a: 1 }, Object.assign(Object.create(null), { a: 1 })),
    assert.AssertionError
  );
  strictAssert.match('vein-runtime-22', /^vein-runtime-\d+$/);
  strictAssert.doesNotMatch('vein-runtime', /python/);
  await strictAssert.rejects(
    async () => {
      throw new RangeError('out_of_bounds');
    },
    { name: 'RangeError', message: 'out_of_bounds' }
  );

  check('assert_apis', 'OK');
  console.log(`[05_events_util_assert] PASS (${checks} checks)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
