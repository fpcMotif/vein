'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const fsp = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');

(async () => {
  let checks = 0;
  function check(name, val) {
    checks++;
    console.log(`[07_fs] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
  }

  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'vein-fs-suite-'));
  try {
    // 1. Sync file & directory operations
    const fileA = path.join(tmpRoot, 'alpha.txt');
    assert.equal(fs.existsSync(fileA), false);
    fs.writeFileSync(fileA, 'Hello, Vein FS!', 'utf8');
    assert.equal(fs.existsSync(fileA), true);
    assert.equal(fs.readFileSync(fileA, 'utf8'), 'Hello, Vein FS!');
    fs.appendFileSync(fileA, '\nLine 2');
    const contentA = fs.readFileSync(fileA, 'utf8');
    assert.equal(contentA, 'Hello, Vein FS!\nLine 2');

    const stFile = fs.statSync(fileA);
    assert.equal(stFile.isFile(), true);
    assert.equal(stFile.isDirectory(), false);
    assert.equal(stFile.size, Buffer.byteLength(contentA));

    // Recursive mkdir + readdir (withFileTypes & recursive)
    const nestedDir = path.join(tmpRoot, 'tree', 'branch', 'leaf');
    fs.mkdirSync(nestedDir, { recursive: true });
    assert.equal(fs.statSync(nestedDir).isDirectory(), true);
    fs.writeFileSync(path.join(tmpRoot, 'tree', 'root.txt'), 'r');
    fs.writeFileSync(path.join(tmpRoot, 'tree', 'branch', 'mid.txt'), 'm');
    fs.writeFileSync(path.join(nestedDir, 'deep.txt'), 'd');

    const topEntries = fs
      .readdirSync(path.join(tmpRoot, 'tree'), { withFileTypes: true })
      .map((d) => ({ name: d.name, dir: d.isDirectory(), file: d.isFile() }))
      .sort((a, b) => a.name.localeCompare(b.name));
    assert.deepStrictEqual(topEntries, [
      { name: 'branch', dir: true, file: false },
      { name: 'root.txt', dir: false, file: true },
    ]);

    const recEntries = fs
      .readdirSync(path.join(tmpRoot, 'tree'), { recursive: true })
      .map((p) => p.split(path.sep).join('/'))
      .sort();
    assert.deepStrictEqual(recEntries, [
      'branch',
      'branch/leaf',
      'branch/leaf/deep.txt',
      'branch/mid.txt',
      'root.txt',
    ]);

    // symlink, lstatSync, realpathSync
    const linkPath = path.join(tmpRoot, 'alpha.link');
    fs.symlinkSync(fileA, linkPath);
    assert.equal(fs.lstatSync(linkPath).isSymbolicLink(), true);
    assert.equal(fs.statSync(linkPath).isFile(), true);
    assert.equal(fs.realpathSync(linkPath), fs.realpathSync(fileA));

    // copyFileSync, renameSync, unlinkSync, rmSync recursive
    const copyPath = path.join(tmpRoot, 'alpha_copy.txt');
    const renamedPath = path.join(tmpRoot, 'alpha_renamed.txt');
    fs.copyFileSync(fileA, copyPath);
    assert.equal(fs.readFileSync(copyPath, 'utf8'), contentA);
    fs.renameSync(copyPath, renamedPath);
    assert.equal(fs.existsSync(copyPath), false);
    assert.equal(fs.readFileSync(renamedPath, 'utf8'), contentA);
    fs.unlinkSync(renamedPath);
    assert.equal(fs.existsSync(renamedPath), false);
    fs.unlinkSync(linkPath);

    fs.rmSync(path.join(tmpRoot, 'tree'), { recursive: true, force: true });
    assert.equal(fs.existsSync(path.join(tmpRoot, 'tree')), false);

    check('sync_ops', { size: stFile.size, recEntries });

    // 2. Low-level fd openSync / writeSync / readSync / closeSync
    const fdFile = path.join(tmpRoot, 'fd_test.bin');
    const fd = fs.openSync(fdFile, 'w+');
    try {
      const src = Buffer.from('0123456789ABCDEF', 'utf8');
      const written1 = fs.writeSync(fd, src, 0, 10, 0);
      const written2 = fs.writeSync(fd, src, 10, 6, 10);
      assert.equal(written1 + written2, 16);

      const dst = Buffer.alloc(6);
      const bytesRead = fs.readSync(fd, dst, 0, 6, 4);
      assert.equal(bytesRead, 6);
      assert.equal(dst.toString('utf8'), '456789');
    } finally {
      fs.closeSync(fd);
    }
    check('fd_sync_rw', '456789');

    // 3. node:fs/promises async operations
    const asyncDir = path.join(tmpRoot, 'async_dir', 'sub');
    await fsp.mkdir(asyncDir, { recursive: true });
    const asyncFile = path.join(asyncDir, 'hello.json');
    await fsp.writeFile(asyncFile, JSON.stringify({ async: true, n: 7 }), 'utf8');
    const readAsync = JSON.parse(await fsp.readFile(asyncFile, 'utf8'));
    assert.deepStrictEqual(readAsync, { async: true, n: 7 });
    const stAsync = await fsp.stat(asyncFile);
    assert.equal(stAsync.isFile(), true);
    const asyncEntries = await fsp.readdir(path.join(tmpRoot, 'async_dir'), {
      withFileTypes: true,
    });
    assert.equal(asyncEntries.length, 1);
    assert.equal(asyncEntries[0].name, 'sub');
    assert.equal(asyncEntries[0].isDirectory(), true);

    check('fs_promises', readAsync);

    // 4. createWriteStream & createReadStream roundtrip
    const streamFile = path.join(tmpRoot, 'streamed.bin');
    const chunksToWrite = [];
    for (let i = 0; i < 32; i++) {
      chunksToWrite.push(Buffer.from(`chunk-${String(i).padStart(2, '0')}-payload\n`, 'utf8'));
    }
    const expectedTotal = Buffer.concat(chunksToWrite);

    await new Promise((resolve, reject) => {
      const ws = fs.createWriteStream(streamFile);
      ws.on('error', reject);
      ws.on('finish', resolve);
      for (const c of chunksToWrite) ws.write(c);
      ws.end();
    });

    const readChunks = [];
    await new Promise((resolve, reject) => {
      const rs = fs.createReadStream(streamFile, { highWaterMark: 128 });
      rs.on('error', reject);
      rs.on('data', (chunk) => readChunks.push(Buffer.from(chunk)));
      rs.on('end', resolve);
    });
    const actualTotal = Buffer.concat(readChunks);
    assert.equal(actualTotal.equals(expectedTotal), true);

    check('read_write_streams', {
      totalBytes: actualTotal.length,
      matches: actualTotal.equals(expectedTotal),
    });

    console.log(`[07_fs] PASS (${checks} checks)`);
  } finally {
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
