const assert = require("node:assert");
const strict = require("node:assert/strict");

strict.ok(1);
strict.strictEqual(1, 1);
strict.notStrictEqual(1, "1");
strict.deepStrictEqual({ a: [1, 2], b: new Map([["k", 3]]) }, { a: [1, 2], b: new Map([["k", 3]]) });
strict.throws(() => { throw new RangeError("oor"); }, RangeError);
strict.doesNotThrow(() => 1 + 1);
strict.match("hello vein", /vein/);
assert.throws(() => strict.fail("boom"), /boom/);

strict.rejects(async () => { throw new TypeError("async-bad"); }, TypeError).then(() => {
  console.log("assert:ok");
});
