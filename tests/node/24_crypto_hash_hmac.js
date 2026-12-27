const assert = require("node:assert/strict");
const crypto = require("node:crypto");

assert.equal(
  crypto.createHash("sha256").update("abc").digest("hex"),
  "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
);
assert.equal(
  crypto.createHash("sha1").update("abc").digest("hex"),
  "a9993e364706816aba3e25717850c26c9cd0d89d"
);
assert.equal(
  crypto.createHash("md5").update("abc").digest("hex"),
  "900150983cd24fb0d6963f7d28e17f72"
);
assert.equal(
  crypto.createHmac("sha256", "key").update("The quick brown fox jumps over the lazy dog").digest("hex"),
  "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
);

const rb = crypto.randomBytes(16);
assert.equal(rb.length, 16);
const uuid = crypto.randomUUID();
assert.match(uuid, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
assert.equal(crypto.timingSafeEqual(Buffer.from("abcd"), Buffer.from("abcd")), true);
assert.equal(crypto.timingSafeEqual(Buffer.from("abcd"), Buffer.from("abce")), false);
console.log("crypto:ok");
