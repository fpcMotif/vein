const assert = require("node:assert/strict");
const path = require("node:path");

assert.ok(Array.isArray(process.argv) && process.argv.length >= 2);
assert.equal(typeof process.env, "object");
assert.equal(process.env.VEIN_TEST, "1");
assert.ok(typeof process.platform === "string" && process.platform.length > 0);
assert.ok(typeof process.arch === "string" && process.arch.length > 0);
assert.ok(Number.isInteger(process.pid) && process.pid > 0);

const startCwd = process.cwd();
assert.ok(path.isAbsolute(startCwd));
const t1 = process.hrtime.bigint();
const t2 = process.hrtime.bigint();
assert.equal(typeof t1, "bigint");
assert.ok(t2 >= t1);

let ticked = false;
process.nextTick((a, b) => {
  assert.equal(a, 10);
  assert.equal(b, 20);
  ticked = true;
}, 10, 20);
process.on("exit", (code) => {
  assert.equal(code, 0);
  assert.equal(ticked, true);
});
console.log("process:ok");
