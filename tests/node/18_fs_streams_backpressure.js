'use strict';
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const fsp = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const { Transform, Writable } = require('node:stream');
const { pipeline } = require('node:stream/promises');

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(
      `[18_fs_streams_backpressure] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`
    );
  }

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'vein-fs-bp-'));
  try {
    // 1. Byte-range fs.createReadStream({ start, end }) (inclusive end!)
    const rangeFile = path.join(tmpDir, 'alphabet.txt');
    fs.writeFileSync(rangeFile, '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ', 'utf8');
    const rangeParts = [];
    for await (const c of fs.createReadStream(rangeFile, { start: 10, end: 19 })) {
      rangeParts.push(Buffer.from(c));
    }
    const rangeSlice = Buffer.concat(rangeParts).toString('utf8');
    assert.equal(rangeSlice, 'ABCDEFGHIJ');
    check('byte_range_read_stream', rangeSlice);

    // 2. Small highWaterMark backpressure pipeline: ReadStream -> XOR Transform -> slow WriteStream
    const srcBinPath = path.join(tmpDir, 'source.bin');
    const dstBinPath = path.join(tmpDir, 'transformed.bin');
    const srcBytes = Buffer.alloc(4096);
    for (let i = 0; i < srcBytes.length; i++) srcBytes[i] = (i * 37 + 13) & 0xff;
    fs.writeFileSync(srcBinPath, srcBytes);

    const xorTransform = new Transform({
      highWaterMark: 64,
      transform(chunk, _enc, cb) {
        const buf = Buffer.from(chunk);
        for (let i = 0; i < buf.length; i++) buf[i] ^= 0x55;
        cb(null, buf);
      },
    });

    await pipeline(
      fs.createReadStream(srcBinPath, { highWaterMark: 64 }),
      xorTransform,
      fs.createWriteStream(dstBinPath, { highWaterMark: 64 })
    );

    const transformedOnDisk = fs.readFileSync(dstBinPath);
    assert.equal(transformedOnDisk.length, srcBytes.length);
    for (let i = 0; i < transformedOnDisk.length; i++) transformedOnDisk[i] ^= 0x55;
    const expectedHash = crypto.createHash('sha256').update(srcBytes).digest('hex');
    const restoredHash = crypto.createHash('sha256').update(transformedOnDisk).digest('hex');
    assert.equal(restoredHash, expectedHash);
    check('backpressure_pipeline_sha256', restoredHash.slice(0, 24));

    // 3. fs.promises.open FileHandle (write, read, stat, truncate, close)
    const fhPath = path.join(tmpDir, 'handle.dat');
    const fh = await fsp.open(fhPath, 'w+');
    try {
      await fh.write(Buffer.from('0123456789abcdef'), 0, 16, 0);
      const st1 = await fh.stat();
      assert.equal(st1.size, 16);

      const readBuf = Buffer.alloc(6);
      const { bytesRead } = await fh.read(readBuf, 0, 6, 5);
      assert.equal(bytesRead, 6);
      assert.equal(readBuf.toString('utf8'), '56789a');

      await fh.truncate(8);
      const st2 = await fh.stat();
      assert.equal(st2.size, 8);
    } finally {
      await fh.close();
    }
    assert.equal(fs.readFileSync(fhPath, 'utf8'), '01234567');
    check('file_handle_ops', fs.readFileSync(fhPath, 'utf8'));

    // 4. ENOENT propagation through stream pipeline
    const sink = new Writable({
      write(_c, _e, cb) {
        cb();
      },
    });
    await assert.rejects(
      pipeline(fs.createReadStream(path.join(tmpDir, 'missing.bin')), sink),
      (err) => err && err.code === 'ENOENT'
    );
    check('stream_enoent_error', 'ENOENT');

    console.log(`[18_fs_streams_backpressure] PASS (${checks} checks)`);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
