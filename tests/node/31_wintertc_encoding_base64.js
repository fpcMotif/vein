const assert = require("node:assert/strict");

const enc = new TextEncoder();
const bytes = enc.encode("Hello 🌍");
assert.ok(bytes instanceof Uint8Array);
assert.equal(bytes.length, 10);

const dec = new TextDecoder("utf-8", { fatal: true });
assert.equal(dec.decode(bytes), "Hello 🌍");
assert.throws(() => dec.decode(new Uint8Array([0xff, 0xfe])), TypeError);

// Streaming decode across split UTF-8 character
const sdec = new TextDecoder();
const p1 = sdec.decode(bytes.subarray(0, 8), { stream: true });
const p2 = sdec.decode(bytes.subarray(8));
assert.equal(p1 + p2, "Hello 🌍");

assert.equal(btoa("Vein!"), "VmVpbiE=");
assert.equal(atob("VmVpbiE="), "Vein!");
console.log("wintertc_encoding:ok");
