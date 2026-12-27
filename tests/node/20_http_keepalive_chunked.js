'use strict';
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const http = require('node:http');
const net = require('node:net');

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(
      `[20_http_keepalive_chunked] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`
    );
  }

  // 1. Half-open TCP socket (`allowHalfOpen: true`): client sends FIN early, reads full response
  const halfServer = net.createServer({ allowHalfOpen: true }, (sock) => {
    const parts = [];
    sock.on('data', (c) => parts.push(Buffer.from(c)));
    sock.on('end', () => {
      const total = Buffer.concat(parts).toString('utf8');
      sock.end(`HALF_OK:${total.length}:${total}`);
    });
  });
  await new Promise((resolve) => halfServer.listen(0, '127.0.0.1', resolve));
  const halfPort = halfServer.address().port;

  try {
    const halfOut = await new Promise((resolve, reject) => {
      const client = net.createConnection(
        { host: '127.0.0.1', port: halfPort, allowHalfOpen: true },
        () => {
          client.write('partA-');
          client.end('partB');
        }
      );
      const recv = [];
      client.on('data', (c) => recv.push(Buffer.from(c)));
      client.on('end', () => resolve(Buffer.concat(recv).toString('utf8')));
      client.on('error', reject);
    });
    assert.equal(halfOut, 'HALF_OK:11:partA-partB');
    check('net_half_open', halfOut);
  } finally {
    await new Promise((resolve) => halfServer.close(resolve));
  }

  // 2. HTTP/1.1 Keep-Alive connection reuse, chunked binary echo, and AbortController abort
  let tcpConnections = 0;
  const openSockets = new Set();
  const server = http.createServer((req, res) => {
    if (req.url.startsWith('/seq/')) {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ url: req.url, conns: tcpConnections }));
      return;
    }
    if (req.method === 'POST' && req.url === '/chunked-bin') {
      res.writeHead(200, { 'Content-Type': 'application/octet-stream' });
      req.on('data', (c) => res.write(c));
      req.on('end', () => res.end());
      return;
    }
    if (req.url === '/slow') {
      const t = setTimeout(() => {
        res.writeHead(200);
        res.end('too_late');
      }, 2000);
      req.on('close', () => clearTimeout(t));
      return;
    }
    res.writeHead(404);
    res.end();
  });
  server.on('connection', (sock) => {
    tcpConnections++;
    openSockets.add(sock);
    sock.on('close', () => openSockets.delete(sock));
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });

  function getSeq(idx) {
    return new Promise((resolve, reject) => {
      http
        .get({ hostname: '127.0.0.1', port, path: `/seq/${idx}`, agent }, (res) => {
          const chunks = [];
          res.on('data', (c) => chunks.push(Buffer.from(c)));
          res.on('end', () => resolve(JSON.parse(Buffer.concat(chunks).toString('utf8'))));
        })
        .on('error', reject);
    });
  }

  try {
    const s1 = await getSeq(1);
    const s2 = await getSeq(2);
    const s3 = await getSeq(3);
    assert.equal(s1.url, '/seq/1');
    assert.equal(s2.url, '/seq/2');
    assert.equal(s3.url, '/seq/3');
    // With keepAlive + maxSockets: 1, all 3 sequential requests share 1 TCP connection!
    assert.equal(s3.conns, 1);
    check('http_keepalive_reuse', { requests: 3, socketsOpened: s3.conns });

    // Chunked streaming binary POST -> chunked binary response
    const blocks = [];
    for (let i = 0; i < 8; i++) {
      const b = Buffer.alloc(256, (i * 29 + 7) & 0xff);
      blocks.push(b);
    }
    const expectedDigest = crypto
      .createHash('sha256')
      .update(Buffer.concat(blocks))
      .digest('hex');

    const echoedDigest = await new Promise((resolve, reject) => {
      const req = http.request(
        {
          hostname: '127.0.0.1',
          port,
          path: '/chunked-bin',
          method: 'POST',
          agent,
        },
        (res) => {
          const hasher = crypto.createHash('sha256');
          res.on('data', (c) => hasher.update(c));
          res.on('end', () => resolve(hasher.digest('hex')));
        }
      );
      req.on('error', reject);
      for (const b of blocks) req.write(b);
      req.end();
    });
    assert.equal(echoedDigest, expectedDigest);
    check('http_chunked_binary_sha256', echoedDigest.slice(0, 24));

    // AbortController cancelling an in-flight http.request
    const ac = new AbortController();
    const abortErrName = await new Promise((resolve) => {
      const req = http.request(
        {
          hostname: '127.0.0.1',
          port,
          path: '/slow',
          method: 'GET',
          signal: ac.signal,
        },
        (res) => res.resume()
      );
      req.on('error', (err) => resolve(err.name || err.code));
      setTimeout(() => ac.abort(), 15);
    });
    assert.ok(abortErrName === 'AbortError' || abortErrName === 'ABORT_ERR');
    check('http_request_abort', 'AbortError');
  } finally {
    agent.destroy();
    for (const s of openSockets) s.destroy();
    await new Promise((resolve) => server.close(resolve));
  }

  console.log(`[20_http_keepalive_chunked] PASS (${checks} checks)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
