'use strict';
const assert = require('node:assert/strict');
const stream = require('node:stream');
const { Readable, Writable, Duplex, Transform, PassThrough } = stream;
const streamPromises = require('node:stream/promises');
const util = require('node:util');

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(`[11_streams] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
  }

  // 1. Readable (custom read + Readable.from array & async generator + for-await)
  let count = 0;
  const customReadable = new Readable({
    read() {
      if (count < 4) {
        this.push(Buffer.from(`part${count++};`));
      } else {
        this.push(null);
      }
    },
  });
  const collected1 = [];
  for await (const chunk of customReadable) {
    collected1.push(Buffer.from(chunk).toString('utf8'));
  }
  assert.equal(collected1.join(''), 'part0;part1;part2;part3;');

  async function* gen() {
    yield 'alpha';
    yield 'beta';
    yield 'gamma';
  }
  const fromGen = Readable.from(gen());
  const genItems = [];
  for await (const item of fromGen) genItems.push(String(item));
  assert.deepStrictEqual(genItems, ['alpha', 'beta', 'gamma']);

  check('readable_and_async_iter', { custom: collected1.join(''), genItems });

  // 2. Writable, Transform, PassThrough, stream/promises.pipeline & finished
  const observedLengths = [];
  const tap = new PassThrough();
  tap.on('data', (c) => observedLengths.push(c.length));

  const upperTransform = new Transform({
    transform(chunk, _enc, cb) {
      cb(null, Buffer.from(Buffer.from(chunk).toString('utf8').toUpperCase() + '|'));
    },
    flush(cb) {
      cb(null, Buffer.from('END'));
    },
  });

  const sinkChunks = [];
  let finalized = false;
  const sink = new Writable({
    write(chunk, _enc, cb) {
      sinkChunks.push(Buffer.from(chunk));
      cb();
    },
    final(cb) {
      finalized = true;
      cb();
    },
  });

  await streamPromises.pipeline(
    Readable.from([Buffer.from('one'), Buffer.from('two'), Buffer.from('three')]),
    tap,
    upperTransform,
    sink
  );
  await streamPromises.finished(sink);
  assert.equal(finalized, true);
  assert.deepStrictEqual(observedLengths, [3, 3, 5]);
  assert.equal(Buffer.concat(sinkChunks).toString('utf8'), 'ONE|TWO|THREE|END');

  check('pipeline_and_finished', {
    output: Buffer.concat(sinkChunks).toString('utf8'),
    observedLengths,
    finalized,
  });

  // 3. Callback stream.pipeline error propagation
  const failingTransform = new Transform({
    transform(chunk, _enc, cb) {
      const s = Buffer.from(chunk).toString('utf8');
      if (s === 'boom') cb(new Error('pipeline_Mid_Error'));
      else cb(null, chunk);
    },
  });
  const discardSink = new Writable({
    write(_c, _e, cb) {
      cb();
    },
  });
  await assert.rejects(
    util.promisify(stream.pipeline)(
      Readable.from(['ok', 'boom', 'after']),
      failingTransform,
      discardSink
    ),
    /pipeline_Mid_Error/
  );
  check('pipeline_error_handling', 'OK');

  // 4. Duplex stream (independent read & write sides)
  const writtenToDuplex = [];
  const duplexItems = ['d1', 'd2'];
  const dup = new Duplex({
    read() {
      this.push(duplexItems.length ? duplexItems.shift() : null);
    },
    write(chunk, _enc, cb) {
      writtenToDuplex.push(Buffer.from(chunk).toString('utf8'));
      cb();
    },
  });
  dup.write('wA');
  dup.write('wB');
  dup.end();
  const readFromDuplex = [];
  for await (const c of dup) readFromDuplex.push(Buffer.from(c).toString('utf8'));
  await streamPromises.finished(dup);
  assert.deepStrictEqual(writtenToDuplex, ['wA', 'wB']);
  assert.deepStrictEqual(readFromDuplex, ['d1', 'd2']);
  check('duplex', { writtenToDuplex, readFromDuplex });

  // 5. Web Streams conversion: Readable.toWeb & Readable.fromWeb
  const webReadable = Readable.toWeb(Readable.from([Buffer.from('web-'), Buffer.from('bridge')]));
  assert.equal(typeof webReadable.getReader, 'function');
  const backToNode = Readable.fromWeb(webReadable);
  const webParts = [];
  for await (const c of backToNode) webParts.push(Buffer.from(c).toString('utf8'));
  assert.equal(webParts.join(''), 'web-bridge');

  check('web_streams_interop', webParts.join(''));
  console.log(`[11_streams] PASS (${checks} checks)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
