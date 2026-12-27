const assert = require("node:assert/strict");
const { setTimeout: delay, setImmediate: nextImm } = require("node:timers/promises");

(async () => {
  const a = await delay(5, "done");
  assert.equal(a, "done");
  const b = await nextImm("imm");
  assert.equal(b, "imm");
  console.log("timers_promises:ok");
})();
