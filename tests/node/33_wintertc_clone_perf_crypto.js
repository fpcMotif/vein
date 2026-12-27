const assert = require("node:assert/strict");

const orig = {
  n: 42,
  d: new Date(1700000000000),
  r: /abc/gi,
  m: new Map([["a", 1]]),
  s: new Set([1, 2]),
  u: new Uint8Array([1, 2, 3]),
};
orig.self = orig;
const cloned = structuredClone(orig);
assert.notEqual(cloned, orig);
assert.equal(cloned.self, cloned, "circular ref preserved");
assert.equal(cloned.d.getTime(), 1700000000000);
assert.equal(cloned.r.source, "abc");
assert.equal(cloned.m.get("a"), 1);
assert.equal(cloned.s.has(2), true);
assert.deepStrictEqual(Array.from(cloned.u), [1, 2, 3]);

const p1 = performance.now();
const p2 = performance.now();
assert.ok(typeof p1 === "number" && p2 >= p1);
assert.ok(typeof performance.timeOrigin === "number" && performance.timeOrigin > 0);

const rnd = new Uint8Array(16);
crypto.getRandomValues(rnd);
assert.ok(rnd.some((b) => b !== 0));
assert.match(crypto.randomUUID(), /^[0-9a-f-]{36}$/);

let ran = false;
queueMicrotask(() => {
  ran = true;
  assert.equal(ran, true);
  console.log("wintertc_clone_perf_crypto:ok");
});
