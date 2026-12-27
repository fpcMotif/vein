const assert = require("node:assert/strict");
const zlib = require("node:zlib");

const text = "Vein pure Blood engine compression test! ".repeat(50);
const gz = zlib.gzipSync(text);
assert.ok(gz.length < text.length);
assert.equal(zlib.gunzipSync(gz).toString("utf8"), text);

const def = zlib.deflateSync(text);
assert.equal(zlib.inflateSync(def).toString("utf8"), text);
console.log("zlib:ok");
