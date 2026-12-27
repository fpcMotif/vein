// META: global=window,worker
"use strict";

function toHex(buf) {
  return [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

test(() => {
  const buf = new Uint8Array(32);
  const ret = crypto.getRandomValues(buf);
  assert_equals(ret, buf, "getRandomValues returns the passed TypedArray");
  assert_true(buf.some((b) => b !== 0), "32 random bytes are non-zero");

  assert_throws_dom("QuotaExceededError", () => {
    crypto.getRandomValues(new Uint8Array(65537));
  }, "getRandomValues > 65536 bytes throws QuotaExceededError");
}, "crypto.getRandomValues fills TypedArray and enforces 65536-byte quota");

test(() => {
  const id1 = crypto.randomUUID();
  const id2 = crypto.randomUUID();
  const uuidV4Re = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
  assert_regexp_match(id1, uuidV4Re);
  assert_regexp_match(id2, uuidV4Re);
  assert_not_equals(id1, id2);
}, "crypto.randomUUID() produces distinct lowercase RFC 4122 v4 UUIDs");

// NIST FIPS 180-4 test vectors for "abc"
const ABC = new TextEncoder().encode("abc");
const SHA_VECTORS = [
  ["SHA-1", "a9993e364706816aba3e25717850c26c9cd0d89d"],
  ["SHA-256", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"],
  [
    "SHA-384",
    "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7",
  ],
  [
    "SHA-512",
    "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
  ],
];

for (const [alg, expectedHex] of SHA_VECTORS) {
  promise_test(async () => {
    const digest = await crypto.subtle.digest(alg, ABC);
    assert_equals(toHex(digest), expectedHex);
  }, `crypto.subtle.digest(${alg}) matches NIST FIPS 180-4 vector`);
}

// RFC 4231 Test Case 2: HMAC-SHA-256("Jefe", "what do ya want for nothing?")
promise_test(async () => {
  const keyBytes = new TextEncoder().encode("Jefe");
  const msgBytes = new TextEncoder().encode("what do ya want for nothing?");
  const key = await crypto.subtle.importKey(
    "raw",
    keyBytes,
    { name: "HMAC", hash: "SHA-256" },
    true,
    ["sign", "verify"]
  );
  const sig = await crypto.subtle.sign("HMAC", key, msgBytes);
  assert_equals(toHex(sig), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
  assert_true(await crypto.subtle.verify("HMAC", key, sig, msgBytes));

  const tampered = new Uint8Array(sig.slice(0));
  tampered[0] ^= 0xff;
  assert_false(await crypto.subtle.verify("HMAC", key, tampered, msgBytes));
}, "HMAC-SHA-256 RFC 4231 vector sign, verify, and tamper rejection");

promise_test(async (t) => {
  const generated = await crypto.subtle.generateKey(
    { name: "HMAC", hash: "SHA-256" },
    true,
    ["sign", "verify"]
  );
  const jwk = await crypto.subtle.exportKey("jwk", generated);
  assert_equals(jwk.kty, "oct");
  assert_equals(jwk.alg, "HS256");

  const reimported = await crypto.subtle.importKey(
    "jwk",
    jwk,
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["verify"]
  );
  const payload = new TextEncoder().encode("jwk-roundtrip");
  const mac = await crypto.subtle.sign("HMAC", generated, payload);
  assert_true(await crypto.subtle.verify("HMAC", reimported, mac, payload));

  await promise_rejects_dom(
    t,
    "InvalidAccessError",
    crypto.subtle.exportKey("raw", reimported),
    "Exporting non-extractable CryptoKey rejects with InvalidAccessError"
  );
}, "HMAC generateKey, JWK export/import roundtrip, and non-extractable key protection");
