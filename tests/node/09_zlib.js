'use strict';
const assert = require('node:assert/strict');
const util = require('node:util');
const zlib = require('node:zlib');

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(`[09_zlib] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
  }

  const payloads = [
    Buffer.alloc(0),
    Buffer.from('Hello, Vein Zlib & Blood Compress! 🚀', 'utf8'),
    Buffer.from(
      JSON.stringify(
        Array.from({ length: 150 }, (_, i) => ({
          id: i,
          tag: `item-${i % 7}`,
          active: i % 2 === 0,
        }))
      ),
      'utf8'
    ),
  ];

  // 1. gzipSync / gunzipSync
  for (const src of payloads) {
    const gz = zlib.gzipSync(src);
    assert.equal(gz[0], 0x1f);
    assert.equal(gz[1], 0x8b);
    const out = zlib.gunzipSync(gz);
    assert.equal(out.equals(src), true);
  }
  assert.throws(() => zlib.gunzipSync(Buffer.from('not-valid-gzip-bytes')));
  check('gzip_sync', { largeSrcLen: payloads[2].length });

  // 2. deflateSync / inflateSync (zlib wrapper)
  for (const src of payloads) {
    const def = zlib.deflateSync(src);
    const out = zlib.inflateSync(def);
    assert.equal(out.equals(src), true);
  }
  assert.throws(() => zlib.inflateSync(Buffer.from([0x78, 0x9c, 0xff, 0xff, 0x00])));
  check('deflate_sync', 'OK');

  // 3. deflateRawSync / inflateRawSync
  for (const src of payloads) {
    const raw = zlib.deflateRawSync(src);
    const out = zlib.inflateRawSync(raw);
    assert.equal(out.equals(src), true);
  }
  check('deflate_raw_sync', 'OK');

  // 4. brotliDecompressSync against pre-computed RFC 7932 Brotli vectors
  const brotliVectors = [
    ['3b', ''],
    [
      '0b128048656c6c6f2c205665696e2042726f746c69204465636f6d70726573736f722120f09f9a8003',
      'Hello, Vein Brotli Decompressor! 🚀',
    ],
    [
      '1bb70b00045a7248a7d48282e4b7af555e2b61f3ce381f1b00a02700',
      'vein-blood-jsc-'.repeat(200),
    ],
  ];
  for (const [hex, expected] of brotliVectors) {
    const dec = zlib.brotliDecompressSync(Buffer.from(hex, 'hex')).toString('utf8');
    assert.equal(dec, expected);
  }
  check('brotli_decompress_sync', {
    msg: zlib.brotliDecompressSync(Buffer.from(brotliVectors[1][0], 'hex')).toString('utf8'),
    repeatLen: zlib.brotliDecompressSync(Buffer.from(brotliVectors[2][0], 'hex')).length,
  });

  // 5. Async callbacks + util.promisify
  const gzipAsync = util.promisify(zlib.gzip);
  const gunzipAsync = util.promisify(zlib.gunzip);
  const deflateAsync = util.promisify(zlib.deflate);
  const inflateAsync = util.promisify(zlib.inflate);
  const deflateRawAsync = util.promisify(zlib.deflateRaw);
  const inflateRawAsync = util.promisify(zlib.inflateRaw);
  const brotliDecompressAsync = util.promisify(zlib.brotliDecompress);

  const sample = payloads[2];
  const [agz, adef, araw, abr] = await Promise.all([
    gzipAsync(sample).then((c) => gunzipAsync(c)),
    deflateAsync(sample).then((c) => inflateAsync(c)),
    deflateRawAsync(sample).then((c) => inflateRawAsync(c)),
    brotliDecompressAsync(Buffer.from(brotliVectors[2][0], 'hex')),
  ]);
  assert.equal(agz.equals(sample), true);
  assert.equal(adef.equals(sample), true);
  assert.equal(araw.equals(sample), true);
  assert.equal(abr.toString('utf8'), brotliVectors[2][1]);

  // Direct callback verification
  const cbRoundtrip = await new Promise((resolve, reject) => {
    zlib.gzip(Buffer.from('callback-ok'), (e1, compressed) => {
      if (e1) return reject(e1);
      zlib.gunzip(compressed, (e2, plain) => {
        if (e2) return reject(e2);
        resolve(plain.toString('utf8'));
      });
    });
  });
  assert.equal(cbRoundtrip, 'callback-ok');
  check('async_and_promisify', cbRoundtrip);

  // 6. zlib.crc32 (IEEE 802.3 standard vector + incremental chaining)
  assert.equal(zlib.crc32(''), 0);
  assert.equal(zlib.crc32('123456789'), 0xcbf43926);
  assert.equal(zlib.crc32(Buffer.from('hello')), 907060870);
  const chained = zlib.crc32(' world', zlib.crc32('hello'));
  assert.equal(chained, zlib.crc32('hello world'));
  assert.equal(chained, 222957957);
  check('crc32', { std: zlib.crc32('123456789'), helloWorld: chained });

  console.log(`[09_zlib] PASS (${checks} checks)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
