'use strict';
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const util = require('node:util');

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(`[08_crypto] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
  }

  // 1. createHash: sha1, sha256, sha384, sha512, blake2b512, blake2s256 (NIST/RFC vectors for "abc")
  const hashVectors = {
    sha1: 'a9993e364706816aba3e25717850c26c9cd0d89d',
    sha256: 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    sha384:
      'cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7',
    sha512:
      'ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f',
    blake2b512:
      'ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923',
    blake2s256: '508c5e8c327c14e2e1a72ba34eeb452f37458b209ed63a294d999b4c86675982',
  };
  for (const [alg, expected] of Object.entries(hashVectors)) {
    const d = crypto.createHash(alg).update('a').update(Buffer.from('bc')).digest('hex');
    assert.equal(d, expected, `hash mismatch for ${alg}`);
  }
  check('hashes_abc', {
    sha256: hashVectors.sha256.slice(0, 16),
    blake2b512: hashVectors.blake2b512.slice(0, 16),
    blake2s256: hashVectors.blake2s256.slice(0, 16),
  });

  // 2. createHmac (RFC 4231 Test Case 2: key = "Jefe", data = "what do ya want for nothing?")
  const hmacKey = 'Jefe';
  const hmacMsg = 'what do ya want for nothing?';
  const hmacSha256 = crypto.createHmac('sha256', hmacKey).update(hmacMsg).digest('hex');
  const hmacSha512 = crypto.createHmac('sha512', hmacKey).update(hmacMsg).digest('hex');
  assert.equal(hmacSha256, '5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843');
  assert.equal(
    hmacSha512,
    '164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea2505549758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737'
  );
  check('hmac_rfc4231', hmacSha256);

  // 3. randomBytes, randomFillSync, randomUUID, randomInt
  const rb = crypto.randomBytes(32);
  assert.equal(Buffer.isBuffer(rb), true);
  assert.equal(rb.length, 32);
  const rbAsync = await util.promisify(crypto.randomBytes)(24);
  assert.equal(rbAsync.length, 24);

  const fillTarget = new Uint8Array(16);
  crypto.randomFillSync(fillTarget, 4, 8);
  assert.deepStrictEqual([...fillTarget.subarray(0, 4)], [0, 0, 0, 0]);
  assert.deepStrictEqual([...fillTarget.subarray(12, 16)], [0, 0, 0, 0]);

  const uuids = new Set();
  const uuidRe = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
  for (let i = 0; i < 16; i++) {
    const id = crypto.randomUUID();
    assert.match(id, uuidRe);
    uuids.add(id);
  }
  assert.equal(uuids.size, 16);

  for (let i = 0; i < 32; i++) {
    const r1 = crypto.randomInt(10);
    assert.ok(Number.isInteger(r1) && r1 >= 0 && r1 < 10);
    const r2 = crypto.randomInt(50, 55);
    assert.ok(Number.isInteger(r2) && r2 >= 50 && r2 < 55);
  }
  check('csprng_and_uuid', 'OK');

  // 4. AES-128-GCM & AES-256-GCM (createCipheriv / createDecipheriv with setAAD, getAuthTag, setAuthTag)
  for (const [alg, keyHex] of [
    ['aes-128-gcm', '000102030405060708090a0b0c0d0e0f'],
    ['aes-256-gcm', '000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f'],
  ]) {
    const key = Buffer.from(keyHex, 'hex');
    const iv = Buffer.from('cafebabefacedbaddecaf888', 'hex');
    const aad = Buffer.from('header-aad-v1', 'utf8');
    const plain = Buffer.from(`confidential payload for ${alg}`, 'utf8');

    const cipher = crypto.createCipheriv(alg, key, iv);
    cipher.setAAD(aad);
    const ct = Buffer.concat([cipher.update(plain.subarray(0, 10)), cipher.update(plain.subarray(10)), cipher.final()]);
    const tag = cipher.getAuthTag();
    assert.equal(tag.length, 16);

    const decipher = crypto.createDecipheriv(alg, key, iv);
    decipher.setAAD(aad);
    decipher.setAuthTag(tag);
    const pt = Buffer.concat([decipher.update(ct), decipher.final()]);
    assert.equal(pt.equals(plain), true);

    // Tampered auth tag MUST fail authentication
    const badTag = Buffer.from(tag);
    badTag[0] ^= 0xff;
    const badDecipher = crypto.createDecipheriv(alg, key, iv);
    badDecipher.setAAD(aad);
    badDecipher.setAuthTag(badTag);
    assert.throws(() => {
      badDecipher.update(ct);
      badDecipher.final();
    });

    check(alg, { ctHex: ct.toString('hex'), tagHex: tag.toString('hex') });
  }

  // 5. pbkdf2Sync / pbkdf2 & hkdfSync / hkdf & timingSafeEqual
  const pbkdfSyncOut = crypto.pbkdf2Sync('password', 'salt', 1000, 32, 'sha256');
  const pbkdfAsyncOut = await util.promisify(crypto.pbkdf2)('password', 'salt', 1000, 32, 'sha256');
  assert.equal(pbkdfSyncOut.equals(pbkdfAsyncOut), true);
  assert.equal(
    pbkdfSyncOut.toString('hex'),
    '632c2812e46d4604102ba7618e9d6d7d2f8128f6266b4a03264d2a0460b7dcb3'
  );

  const hkdfSyncBuf = Buffer.from(crypto.hkdfSync('sha256', 'ikm', 'salt', 'info', 32));
  const hkdfAsyncBuf = Buffer.from(
    await util.promisify(crypto.hkdf)('sha256', 'ikm', 'salt', 'info', 32)
  );
  assert.equal(hkdfSyncBuf.equals(hkdfAsyncBuf), true);
  assert.equal(
    hkdfSyncBuf.toString('hex'),
    'fe8f9615d2374c0d17f77d1aeaf408c2e75fe0466073d0def23c733e2f862dfd'
  );

  assert.equal(crypto.timingSafeEqual(Buffer.from('abcd'), Buffer.from('abcd')), true);
  assert.equal(crypto.timingSafeEqual(Buffer.from('abcd'), Buffer.from('abce')), false);
  assert.throws(() => crypto.timingSafeEqual(Buffer.from('abc'), Buffer.from('abcd')));

  check('kdf_and_ct_eq', {
    pbkdf2: pbkdfSyncOut.toString('hex'),
    hkdf: hkdfSyncBuf.toString('hex'),
  });

  // 6. Ed25519 sign/verify + X25519 diffieHellman
  const ed = crypto.generateKeyPairSync('ed25519');
  const edMsg = Buffer.from('Ed25519 signed message in Vein', 'utf8');
  const edSig = crypto.sign(null, edMsg, ed.privateKey);
  assert.equal(edSig.length, 64);
  assert.equal(crypto.verify(null, edMsg, ed.publicKey, edSig), true);
  assert.equal(crypto.verify(null, Buffer.from('tampered'), ed.publicKey, edSig), false);

  const aliceX = crypto.generateKeyPairSync('x25519');
  const bobX = crypto.generateKeyPairSync('x25519');
  const sharedA = crypto.diffieHellman({ privateKey: aliceX.privateKey, publicKey: bobX.publicKey });
  const sharedB = crypto.diffieHellman({ privateKey: bobX.privateKey, publicKey: aliceX.publicKey });
  assert.equal(sharedA.length, 32);
  assert.equal(sharedA.equals(sharedB), true);

  check('ed25519_x25519', { edSigLen: edSig.length, x25519SharedLen: sharedA.length });

  // 7. globalThis.crypto.subtle (SHA-256, HMAC, AES-GCM)
  const { subtle } = globalThis.crypto;
  const subtleSha = Buffer.from(
    await subtle.digest('SHA-256', new TextEncoder().encode('abc'))
  ).toString('hex');
  assert.equal(subtleSha, hashVectors.sha256);

  const subtleAesKey = await subtle.importKey(
    'raw',
    Buffer.from('000102030405060708090a0b0c0d0e0f', 'hex'),
    { name: 'AES-GCM' },
    false,
    ['encrypt', 'decrypt']
  );
  const subtleIv = Buffer.from('0102030405060708090a0b0c', 'hex');
  const subtlePt = new TextEncoder().encode('webcrypto-aes-gcm');
  const subtleCt = await subtle.encrypt({ name: 'AES-GCM', iv: subtleIv }, subtleAesKey, subtlePt);
  const subtleDec = await subtle.decrypt({ name: 'AES-GCM', iv: subtleIv }, subtleAesKey, subtleCt);
  assert.equal(new TextDecoder().decode(subtleDec), 'webcrypto-aes-gcm');

  check('webcrypto_subtle', { sha256Match: subtleSha === hashVectors.sha256, ctBytes: subtleCt.byteLength });
  console.log(`[08_crypto] PASS (${checks} checks)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
