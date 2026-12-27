'use strict';
const assert = require('node:assert/strict');
const crypto = require('node:crypto');

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(
      `[19_crypto_webcrypto_interop] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`
    );
  }

  const { subtle } = globalThis.crypto;

  // 1. AES-256-GCM cross-decrypt between node:crypto and crypto.subtle
  const rawAesKey = Buffer.from(
    '000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f',
    'hex'
  );
  const iv = Buffer.from('0102030405060708090a0b0c', 'hex');
  const aad = Buffer.from('interop-aad', 'utf8');
  const msg = Buffer.from('node:crypto <-> crypto.subtle AES-256-GCM!', 'utf8');

  const cipher = crypto.createCipheriv('aes-256-gcm', rawAesKey, iv);
  cipher.setAAD(aad);
  const nodeCt = Buffer.concat([cipher.update(msg), cipher.final()]);
  const nodeTag = cipher.getAuthTag();
  const webCombined = Buffer.concat([nodeCt, nodeTag]);

  const webAesKey = await subtle.importKey('raw', rawAesKey, { name: 'AES-GCM' }, false, [
    'encrypt',
    'decrypt',
  ]);
  const subtleOpened = Buffer.from(
    await subtle.decrypt(
      { name: 'AES-GCM', iv, additionalData: aad, tagLength: 128 },
      webAesKey,
      webCombined
    )
  );
  assert.equal(subtleOpened.equals(msg), true);

  // Reverse direction: encrypt in subtle -> decrypt in node:crypto
  const subtleSealed = Buffer.from(
    await subtle.encrypt(
      { name: 'AES-GCM', iv, additionalData: aad, tagLength: 128 },
      webAesKey,
      msg
    )
  );
  const decipher = crypto.createDecipheriv('aes-256-gcm', rawAesKey, iv);
  decipher.setAAD(aad);
  decipher.setAuthTag(subtleSealed.subarray(subtleSealed.length - 16));
  const nodeOpened = Buffer.concat([
    decipher.update(subtleSealed.subarray(0, subtleSealed.length - 16)),
    decipher.final(),
  ]);
  assert.equal(nodeOpened.equals(msg), true);
  check('aes_256_gcm_interop', webCombined.toString('hex'));

  // 2. Ed25519 cross-sign & cross-verify via SPKI / PKCS#8 DER
  const webEd = await subtle.generateKey({ name: 'Ed25519' }, true, ['sign', 'verify']);
  const spki = Buffer.from(await subtle.exportKey('spki', webEd.publicKey));
  const pkcs8 = Buffer.from(await subtle.exportKey('pkcs8', webEd.privateKey));
  const nodePub = crypto.createPublicKey({ key: spki, format: 'der', type: 'spki' });
  const nodePriv = crypto.createPrivateKey({ key: pkcs8, format: 'der', type: 'pkcs8' });

  const edPayload = Buffer.from('cross-runtime-ed25519-payload', 'utf8');
  const sigFromWeb = Buffer.from(await subtle.sign({ name: 'Ed25519' }, webEd.privateKey, edPayload));
  assert.equal(crypto.verify(null, edPayload, nodePub, sigFromWeb), true);

  const sigFromNode = crypto.sign(null, edPayload, nodePriv);
  assert.equal(await subtle.verify({ name: 'Ed25519' }, webEd.publicKey, sigFromNode, edPayload), true);
  assert.equal(sigFromNode.equals(sigFromWeb), true); // Ed25519 signatures are deterministic!
  check('ed25519_interop', { spkiBytes: spki.length, pkcs8Bytes: pkcs8.length, deterministicEq: true });

  // 3. X25519 cross-peer key agreement (Alice in node:crypto, Bob in crypto.subtle)
  const aliceNode = crypto.generateKeyPairSync('x25519');
  const aliceSpki = aliceNode.publicKey.export({ format: 'der', type: 'spki' });

  const bobWeb = await subtle.generateKey({ name: 'X25519' }, true, ['deriveBits']);
  const bobSpki = Buffer.from(await subtle.exportKey('spki', bobWeb.publicKey));

  const bobPubForNode = crypto.createPublicKey({ key: bobSpki, format: 'der', type: 'spki' });
  const alicePubForWeb = await subtle.importKey('spki', aliceSpki, { name: 'X25519' }, false, []);

  const aliceShared = crypto.diffieHellman({
    privateKey: aliceNode.privateKey,
    publicKey: bobPubForNode,
  });
  const bobShared = Buffer.from(
    await subtle.deriveBits({ name: 'X25519', public: alicePubForWeb }, bobWeb.privateKey, 256)
  );
  assert.equal(aliceShared.length, 32);
  assert.equal(aliceShared.equals(bobShared), true);
  check('x25519_cross_peer', { sharedLen: aliceShared.length, match: true });

  // 4. HMAC-SHA256, PBKDF2-SHA256, and HKDF-SHA256 cross-check
  const secret = Buffer.from('shared-kdf-secret');
  const salt = Buffer.from('vein-salt-2026');
  const info = Buffer.from('vein-hkdf-context');

  const webHmacKey = await subtle.importKey(
    'raw',
    secret,
    { name: 'HMAC', hash: 'SHA-256' },
    false,
    ['sign']
  );
  const webMac = Buffer.from(await subtle.sign('HMAC', webHmacKey, info));
  const nodeMac = crypto.createHmac('sha256', secret).update(info).digest();
  assert.equal(webMac.equals(nodeMac), true);

  const webPbkdfKey = await subtle.importKey('raw', secret, 'PBKDF2', false, ['deriveBits']);
  const webPbkdfBits = Buffer.from(
    await subtle.deriveBits(
      { name: 'PBKDF2', hash: 'SHA-256', salt, iterations: 500 },
      webPbkdfKey,
      256
    )
  );
  const nodePbkdfBits = crypto.pbkdf2Sync(secret, salt, 500, 32, 'sha256');
  assert.equal(webPbkdfBits.equals(nodePbkdfBits), true);

  const webHkdfKey = await subtle.importKey('raw', secret, 'HKDF', false, ['deriveBits']);
  const webHkdfBits = Buffer.from(
    await subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt, info }, webHkdfKey, 256)
  );
  const nodeHkdfBits = Buffer.from(crypto.hkdfSync('sha256', secret, salt, info, 32));
  assert.equal(webHkdfBits.equals(nodeHkdfBits), true);

  check('hmac_pbkdf2_hkdf_interop', {
    hmacHex: nodeMac.toString('hex').slice(0, 16),
    pbkdf2Hex: nodePbkdfBits.toString('hex').slice(0, 16),
    hkdfHex: nodeHkdfBits.toString('hex').slice(0, 16),
  });

  console.log(`[19_crypto_webcrypto_interop] PASS (${checks} checks)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
