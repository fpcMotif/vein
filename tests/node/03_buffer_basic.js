const assert = require("node:assert/strict");

const b1 = Buffer.from("hello world", "utf8");
assert.equal(Buffer.isBuffer(b1), true);
assert.ok(b1 instanceof Uint8Array);
assert.equal(b1.length, 11);
assert.equal(Buffer.byteLength("😀", "utf8"), 4);

const z = Buffer.alloc(8);
assert.equal(z.length, 8);
for (let i = 0; i < 8; i++) assert.equal(z[i], 0);
const filled = Buffer.alloc(4, 0x41);
assert.equal(filled.toString("ascii"), "AAAA");

const joined = Buffer.concat([Buffer.from("foo"), Buffer.from("-"), Buffer.from("bar")]);
assert.equal(joined.toString("utf8"), "foo-bar");
assert.equal(joined.equals(Buffer.from("foo-bar")), true);
assert.equal(Buffer.compare(Buffer.from("abc"), Buffer.from("abd")), -1);
assert.equal(joined.indexOf("bar"), 4);
assert.equal(joined.includes("foo"), true);

const sub = joined.subarray(0, 3);
assert.equal(sub.toString(), "foo");
const dst = Buffer.alloc(3);
joined.copy(dst, 0, 4, 7);
assert.equal(dst.toString(), "bar");
console.log("buffer_basic:ok");
