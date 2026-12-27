const assert = require("node:assert/strict");
const util = require("node:util");

assert.equal(util.format("a=%s b=%d c=%j", "hi", 42, { x: 1 }), 'a=hi b=42 c={"x":1}');
assert.equal(util.types.isDate(new Date()), true);
assert.equal(util.types.isRegExp(/a/), true);
assert.equal(util.types.isMap(new Map()), true);
assert.equal(util.types.isSet(new Set()), true);
assert.equal(util.types.isPromise(Promise.resolve()), true);
assert.equal(util.types.isUint8Array(new Uint8Array(2)), true);
assert.ok(util.inspect({ a: 1, b: [2, 3] }).includes("a: 1"));

const asyncAdd = util.promisify((a, b, cb) => cb(null, a + b));
asyncAdd(19, 23).then((sum) => {
  assert.equal(sum, 42);
  console.log("util:ok");
});
