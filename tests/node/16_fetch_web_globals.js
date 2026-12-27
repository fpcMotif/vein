'use strict';
const assert = require('node:assert/strict');
const http = require('node:http');

async function collectWebStream(rs) {
  const out = [];
  for await (const chunk of rs) {
    out.push(Buffer.from(chunk));
  }
  return Buffer.concat(out);
}

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(
      `[16_fetch_web_globals] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`
    );
  }

  // 1. Web globals: Headers, Blob, FormData, Request, Response, structuredClone, atob/btoa
  const h = new Headers({ 'X-One': '1' });
  h.append('x-one', '2');
  h.set('X-Two', 'beta');
  assert.equal(h.get('x-one'), '1, 2');
  assert.equal(h.get('x-two'), 'beta');

  const blob = new Blob(['hello ', new Uint8Array([0x76, 0x65, 0x69, 0x6e])], {
    type: 'text/plain',
  });
  assert.equal(blob.size, 10);
  assert.equal(await blob.text(), 'hello vein');
  assert.equal(await blob.slice(6).text(), 'vein');

  const fd = new FormData();
  fd.append('field', 'v1');
  fd.append('field', 'v2');
  assert.deepStrictEqual(fd.getAll('field'), ['v1', 'v2']);

  const cloned = structuredClone({
    nums: [1, 2, 3],
    map: new Map([['a', 10]]),
    set: new Set(['x', 'y']),
  });
  assert.deepStrictEqual(cloned.nums, [1, 2, 3]);
  assert.equal(cloned.map.get('a'), 10);
  assert.equal(cloned.set.has('y'), true);

  assert.equal(btoa('vein!'), 'dmVpbiE=');
  assert.equal(atob('dmVpbiE='), 'vein!');

  check('web_value_classes', {
    headerXOne: h.get('x-one'),
    blobText: await blob.text(),
    b64: btoa('vein!'),
  });

  // 2. CompressionStream & DecompressionStream (gzip & deflate)
  for (const fmt of ['gzip', 'deflate']) {
    const input = new TextEncoder().encode(`web-compression-stream-${fmt}-`.repeat(25));
    const compressedStream = ReadableStream.from([input]).pipeThrough(new CompressionStream(fmt));
    const compressedBytes = await collectWebStream(compressedStream);
    assert.ok(compressedBytes.length < input.byteLength);

    const decompressedStream = ReadableStream.from([compressedBytes]).pipeThrough(
      new DecompressionStream(fmt)
    );
    const restored = await collectWebStream(decompressedStream);
    assert.equal(Buffer.from(input).equals(restored), true);
  }
  check('compression_streams', 'OK');

  // 3. Global fetch() against local node:http server
  const server = http.createServer((req, res) => {
    if (req.method === 'GET' && req.url === '/info') {
      res.writeHead(200, { 'Content-Type': 'application/json', 'X-Server': 'vein-test' });
      res.end(JSON.stringify({ ok: true, agent: req.headers['x-custom'] || null }));
      return;
    }
    if (req.method === 'POST' && req.url === '/echo') {
      const chunks = [];
      req.on('data', (c) => chunks.push(Buffer.from(c)));
      req.on('end', () => {
        res.writeHead(200, { 'Content-Type': 'application/octet-stream' });
        res.end(Buffer.concat(chunks));
      });
      return;
    }
    res.writeHead(500);
    res.end('unexpected');
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;

  try {
    const r1 = await fetch(`http://127.0.0.1:${port}/info`, {
      headers: { 'X-Custom': 'fetch-client' },
    });
    assert.equal(r1.status, 200);
    assert.equal(r1.ok, true);
    assert.equal(r1.headers.get('x-server'), 'vein-test');
    const j1 = await r1.json();
    assert.deepStrictEqual(j1, { ok: true, agent: 'fetch-client' });

    const r2 = await fetch(`http://127.0.0.1:${port}/echo`, {
      method: 'POST',
      body: 'fetch-post-body-🚀',
    });
    assert.equal(r2.status, 200);
    assert.equal(await r2.text(), 'fetch-post-body-🚀');

    check('global_fetch', { info: j1, echoed: 'fetch-post-body-🚀' });
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }

  console.log(`[16_fetch_web_globals] PASS (${checks} checks)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
