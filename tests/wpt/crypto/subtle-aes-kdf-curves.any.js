// META: global=window,worker
"use strict";

function fromHex(hex) {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) {
    out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

function toHex(buf) {
  return [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

for (const bits of [128, 256]) {
  promise_test(async (t) => {
    const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: bits }, true, [
      "encrypt",
      "decrypt",
    ]);
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const aad = new TextEncoder().encode("authenticated-header-v1");
    const plain = new TextEncoder().encode(`Confidential AES-${bits}-GCM message payload`);

    const ct = await crypto.subtle.encrypt(
      { name: "AES-GCM", iv, additionalData: aad },
      key,
      plain
    );
    assert_equals(ct.byteLength, plain.byteLength + 16, "Ciphertext includes 128-bit GCM auth tag");

    const pt = await crypto.subtle.decrypt(
      { name: "AES-GCM", iv, additionalData: aad },
      key,
      ct
    );
    assert_equals(new TextDecoder().decode(pt), `Confidential AES-${bits}-GCM message payload`);

    // AAD mismatch must fail authentication with OperationError
    await promise_rejects_dom(
      t,
      "OperationError",
      crypto.subtle.decrypt(
        { name: "AES-GCM", iv, additionalData: new TextEncoder().encode("wrong-aad") },
        key,
        ct
      )
    );

    // Ciphertext bit flip must fail authentication with OperationError
    const corrupted = new Uint8Array(ct.slice(0));
    corrupted[corrupted.length - 1] ^= 1;
    await promise_rejects_dom(
      t,
      "OperationError",
      crypto.subtle.decrypt({ name: "AES-GCM", iv, additionalData: aad }, key, corrupted)
    );
  }, `AES-${bits}-GCM encrypt/decrypt with AAD and authentication tag tamper rejection`);
}

promise_test(async () => {
  const kek = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, [
    "wrapKey",
    "unwrapKey",
  ]);
  const innerKey = await crypto.subtle.generateKey({ name: "AES-GCM", length: 128 }, true, [
    "encrypt",
    "decrypt",
  ]);
  const wrapIv = crypto.getRandomValues(new Uint8Array(12));
  const wrapped = await crypto.subtle.wrapKey("raw", innerKey, kek, { name: "AES-GCM", iv: wrapIv });

  const unwrapped = await crypto.subtle.unwrapKey(
    "raw",
    wrapped,
    kek,
    { name: "AES-GCM", iv: wrapIv },
    { name: "AES-GCM", length: 128 },
    true,
    ["encrypt", "decrypt"]
  );
  assert_equals(
    toHex(await crypto.subtle.exportKey("raw", unwrapped)),
    toHex(await crypto.subtle.exportKey("raw", innerKey))
  );
}, "AES-GCM wrapKey and unwrapKey roundtrip");

// PBKDF2-HMAC-SHA256 known vector ("password", "salt", c=4096, dkLen=32)
promise_test(async () => {
  const baseKey = await crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode("password"),
    "PBKDF2",
    false,
    ["deriveBits", "deriveKey"]
  );
  const bits = await crypto.subtle.deriveBits(
    {
      name: "PBKDF2",
      salt: new TextEncoder().encode("salt"),
      iterations: 4096,
      hash: "SHA-256",
    },
    baseKey,
    256
  );
  assert_equals(toHex(bits), "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a");
}, "PBKDF2-HMAC-SHA256 deriveBits matches standard test vector");

// RFC 5869 Test Case 1: HKDF-SHA256
promise_test(async () => {
  const ikm = fromHex("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b");
  const salt = fromHex("000102030405060708090a0b0c");
  const info = fromHex("f0f1f2f3f4f5f6f7f8f9");
  const baseKey = await crypto.subtle.importKey("raw", ikm, "HKDF", false, ["deriveBits"]);
  const okm = await crypto.subtle.deriveBits(
    { name: "HKDF", hash: "SHA-256", salt, info },
    baseKey,
    42 * 8
  );
  assert_equals(
    toHex(okm),
    "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
  );
}, "HKDF-SHA256 deriveBits matches RFC 5869 Test Case 1");

// Ed25519 key generation, signing, verification, and RFC 8032 Test 1 public key & signature verification
promise_test(async () => {
  const kp = await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]);
  const msg = new TextEncoder().encode("Ed25519 WebCrypto message");
  const sig = await crypto.subtle.sign({ name: "Ed25519" }, kp.privateKey, msg);
  assert_equals(sig.byteLength, 64);
  assert_true(await crypto.subtle.verify({ name: "Ed25519" }, kp.publicKey, sig, msg));

  const badSig = new Uint8Array(sig.slice(0));
  badSig[10] ^= 0x80;
  assert_false(await crypto.subtle.verify({ name: "Ed25519" }, kp.publicKey, badSig, msg));

  // RFC 8032 §7.1 TEST 1 (empty message) raw public key import & verify
  const rfcPub = fromHex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
  const rfcSig = fromHex(
    "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155" +
      "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
  );
  const importedPub = await crypto.subtle.importKey("raw", rfcPub, { name: "Ed25519" }, true, [
    "verify",
  ]);
  assert_true(
    await crypto.subtle.verify({ name: "Ed25519" }, importedPub, rfcSig, new Uint8Array(0)),
    "RFC 8032 Test 1 Ed25519 signature verifies"
  );
}, "Ed25519 generateKey, sign, verify, and RFC 8032 Test 1 vector");

// X25519 Diffie-Hellman shared secret agreement
promise_test(async () => {
  const alice = await crypto.subtle.generateKey({ name: "X25519" }, true, ["deriveBits", "deriveKey"]);
  const bob = await crypto.subtle.generateKey({ name: "X25519" }, true, ["deriveBits", "deriveKey"]);

  const aliceShared = await crypto.subtle.deriveBits(
    { name: "X25519", public: bob.publicKey },
    alice.privateKey,
    256
  );
  const bobShared = await crypto.subtle.deriveBits(
    { name: "X25519", public: alice.publicKey },
    bob.privateKey,
    256
  );
  assert_equals(aliceShared.byteLength, 32);
  assert_equals(toHex(aliceShared), toHex(bobShared), "X25519 ECDH shared secret matches between Alice and Bob");
}, "X25519 ECDH generateKey and symmetric 256-bit shared secret derivation");
