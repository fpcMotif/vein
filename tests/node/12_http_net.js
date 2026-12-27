'use strict';
const assert = require('node:assert/strict');
const http = require('node:http');
const net = require('node:net');

function httpRequest(options, body = null) {
  return new Promise((resolve, reject) => {
    const req = http.request(options, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(Buffer.from(c)));
      res.on('end', () => {
        resolve({
          statusCode: res.statusCode,
          headers: res.headers,
          body: Buffer.concat(chunks),
        });
      });
    });
    req.on('error', reject);
    if (body !== null) req.write(body);
    req.end();
  });
}

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(`[12_http_net] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
  }

  // 1. node:net TCP echo server on ephemeral port 0
  const tcpServer = net.createServer((socket) => {
    socket.on('data', (chunk) => {
      socket.write(Buffer.concat([Buffer.from('ECHO:'), Buffer.from(chunk)]));
    });
    socket.on('end', () => socket.end());
  });
  await new Promise((resolve) => tcpServer.listen(0, '127.0.0.1', resolve));
  const tcpPort = tcpServer.address().port;
  assert.ok(Number.isInteger(tcpPort) && tcpPort > 0);

  try {
    const tcpReply = await new Promise((resolve, reject) => {
      const client = net.createConnection({ host: '127.0.0.1', port: tcpPort }, () => {
        client.write('hello-tcp');
        client.end();
      });
      const parts = [];
      client.on('data', (c) => parts.push(Buffer.from(c)));
      client.on('end', () => resolve(Buffer.concat(parts).toString('utf8')));
      client.on('error', reject);
    });
    assert.equal(tcpReply, 'ECHO:hello-tcp');
    check('net_tcp_echo', tcpReply);
  } finally {
    await new Promise((resolve) => tcpServer.close(resolve));
  }

  // 2. node:http server + http.get / http.request (GET, POST JSON, custom headers, status codes, streaming chunks)
  const httpServer = http.createServer((req, res) => {
    if (req.method === 'GET' && req.url === '/hello?mode=fast') {
      res.writeHead(200, {
        'Content-Type': 'text/plain; charset=utf-8',
        'X-Echo-Header': req.headers['x-client-token'] || 'none',
      });
      res.end('hello from vein http');
      return;
    }

    if (req.method === 'POST' && req.url === '/json') {
      const chunks = [];
      req.on('data', (c) => chunks.push(Buffer.from(c)));
      req.on('end', () => {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        res.statusCode = 201;
        res.setHeader('Content-Type', 'application/json');
        res.end(
          JSON.stringify({
            received: parsed,
            sum: parsed.a + parsed.b,
          })
        );
      });
      return;
    }

    if (req.method === 'GET' && req.url === '/stream') {
      res.writeHead(200, { 'Content-Type': 'text/plain' });
      let idx = 0;
      const pushNext = () => {
        if (idx < 4) {
          res.write(`chunk-${idx++};`);
          setTimeout(pushNext, 5);
        } else {
          res.end('done');
        }
      };
      pushNext();
      return;
    }

    res.writeHead(404, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ error: 'not_found', path: req.url }));
  });

  await new Promise((resolve) => httpServer.listen(0, '127.0.0.1', resolve));
  const httpPort = httpServer.address().port;
  assert.ok(Number.isInteger(httpPort) && httpPort > 0);

  try {
    // http.get + custom header
    const getRes = await new Promise((resolve, reject) => {
      http
        .get(
          {
            hostname: '127.0.0.1',
            port: httpPort,
            path: '/hello?mode=fast',
            headers: { 'X-Client-Token': 'secret-123' },
          },
          (res) => {
            const parts = [];
            res.on('data', (c) => parts.push(Buffer.from(c)));
            res.on('end', () =>
              resolve({
                status: res.statusCode,
                echoHeader: res.headers['x-echo-header'],
                text: Buffer.concat(parts).toString('utf8'),
              })
            );
          }
        )
        .on('error', reject);
    });
    assert.deepStrictEqual(getRes, {
      status: 200,
      echoHeader: 'secret-123',
      text: 'hello from vein http',
    });
    check('http_get_headers', getRes);

    // POST JSON via http.request
    const postPayload = JSON.stringify({ a: 19, b: 23, tag: 'vein' });
    const postRes = await httpRequest(
      {
        hostname: '127.0.0.1',
        port: httpPort,
        path: '/json',
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          'Content-Length': Buffer.byteLength(postPayload),
        },
      },
      postPayload
    );
    assert.equal(postRes.statusCode, 201);
    const postJson = JSON.parse(postRes.body.toString('utf8'));
    assert.deepStrictEqual(postJson, {
      received: { a: 19, b: 23, tag: 'vein' },
      sum: 42,
    });
    check('http_post_json', { status: postRes.statusCode, sum: postJson.sum });

    // Streaming chunked response
    const streamRes = await httpRequest({
      hostname: '127.0.0.1',
      port: httpPort,
      path: '/stream',
      method: 'GET',
    });
    assert.equal(streamRes.statusCode, 200);
    assert.equal(streamRes.body.toString('utf8'), 'chunk-0;chunk-1;chunk-2;chunk-3;done');
    check('http_stream_chunks', streamRes.body.toString('utf8'));

    // 404 custom status
    const missRes = await httpRequest({
      hostname: '127.0.0.1',
      port: httpPort,
      path: '/missing-route',
      method: 'GET',
    });
    assert.equal(missRes.statusCode, 404);
    assert.deepStrictEqual(JSON.parse(missRes.body.toString('utf8')), {
      error: 'not_found',
      path: '/missing-route',
    });
    check('http_status_404', JSON.parse(missRes.body.toString('utf8')));
  } finally {
    await new Promise((resolve) => httpServer.close(resolve));
  }

  console.log(`[12_http_net] PASS (${checks} checks)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
