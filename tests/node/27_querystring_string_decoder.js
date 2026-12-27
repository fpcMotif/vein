const assert = require("node:assert/strict");
const qs = require("node:querystring");
const { StringDecoder } = require("node:string_decoder");

assert.deepStrictEqual({ ...qs.parse("a=1&b=hello%20world&a=2") }, { a: ["1", "2"], b: "hello world" });
assert.equal(qs.stringify({ x: "a b", y: 3 }), "x=a%20b&y=3");

// Multi-byte UTF-8 euro sign split across chunks
const sd = new StringDecoder("utf8");
const euro = Buffer.from([0xe2, 0x82, 0xac]);
assert.equal(sd.write(euro.subarray(0, 1)), "");
assert.equal(sd.write(euro.subarray(1, 2)), "");
assert.equal(sd.write(euro.subarray(2, 3)), "€");
assert.equal(sd.end(), "");
console.log("qs_sd:ok");
