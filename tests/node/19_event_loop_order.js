const assert = require("node:assert/strict");
const fs = require("node:fs");

// Part 1: sync -> nextTick (incl nested) -> Promise/queueMicrotask -> nextTick inside Promise
const order = [];
order.push("sync1");
Promise.resolve().then(() => {
  order.push("promise1");
  process.nextTick(() => order.push("tick-in-promise"));
});
queueMicrotask(() => order.push("microtask1"));
process.nextTick(() => {
  order.push("tick1");
  process.nextTick(() => order.push("tick2-nested"));
});
order.push("sync2");

// Part 2: Inside an I/O callback, setImmediate MUST fire before setTimeout(0)
fs.readFile(__filename, () => {
  const ioOrder = [];
  setTimeout(() => {
    ioOrder.push("timeout");
    assert.deepStrictEqual(order, [
      "sync1", "sync2", "tick1", "tick2-nested", "promise1", "microtask1", "tick-in-promise"
    ]);
    assert.deepStrictEqual(ioOrder, ["immediate", "timeout"]);
    console.log("event_loop_order:ok");
  }, 0);
  setImmediate(() => {
    ioOrder.push("immediate");
  });
});
