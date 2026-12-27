const assert = require("node:assert/strict");

const msg = "Hello, Vein 🚀!";
const buf = Buffer.from(msg, "utf8");
assert.equal(buf.toString("utf8"), msg);

const hex = buf.toString("hex");
assert.equal(Buffer.from(hex, "hex").toString("utf8"), msg);

const b64 = buf.toString("base64");
assert.equal(Buffer.from(b64, "base64").toString("utf8"), msg);

const b64u = Buffer.from([0xfb, 0xff, 0xfe]).toString("base64url");
assert.ok(!b64u.includes("+") && !b64u.includes("/") && !b64u.includes("="));
assert.deepStrictEqual(Array.from(Buffer.from(b64u, "base64url")), [0xfb, 0xff, 0xfe]);

const lat = Buffer.from("caf\u00e9", "latin1");
assert.equal(lat.length, 4);
assert.equal(lat[3], 0xe9);
console.log("buffer_encodings:ok");
