const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");

const ee = new EventEmitter();
const log = [];
const h1 = (x) => log.push("h1:" + x);
const h2 = (x) => log.push("h2:" + x);

ee.on("data", h1);
ee.once("data", h2);
ee.prependListener("data", (x) => log.push("pre:" + x));
assert.equal(ee.listenerCount("data"), 3);
assert.deepStrictEqual(ee.eventNames(), ["data"]);

assert.equal(ee.emit("data", 1), true);
assert.equal(ee.emit("data", 2), true);
assert.deepStrictEqual(log, ["pre:1", "h1:1", "h2:1", "pre:2", "h1:2"]);

ee.off("data", h1);
assert.equal(ee.listenerCount("data"), 1);
ee.removeAllListeners("data");
assert.equal(ee.emit("data", 3), false);

// Unhandled 'error' event throws
assert.throws(() => ee.emit("error", new Error("unhandled")), /unhandled/);
console.log("events:ok");
