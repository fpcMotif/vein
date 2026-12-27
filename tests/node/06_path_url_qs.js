'use strict';
const assert = require('node:assert/strict');
const path = require('node:path');
const url = require('node:url');
const qs = require('node:querystring');
const { StringDecoder } = require('node:string_decoder');

let checks = 0;
function check(name, val) {
  checks++;
  console.log(`[06_path_url_qs] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
}

// 1. node:path (posix & win32 & host)
const p = path.posix;
assert.equal(p.join('/usr', 'local/', '../bin', './vein'), '/usr/bin/vein');
assert.equal(p.join('', ''), '.');
assert.equal(p.normalize('/a/b//c/.././d/'), '/a/b/d/');
assert.equal(p.resolve('/var/log', '../lib', 'app.js'), '/var/lib/app.js');
assert.equal(p.relative('/data/orandea/test/aaa', '/data/orandea/impl/bbb'), '../../impl/bbb');
assert.equal(p.relative('/same/dir', '/same/dir'), '');
assert.equal(p.dirname('/foo/bar/baz.txt'), '/foo/bar');
assert.equal(p.basename('/foo/bar/baz.txt'), 'baz.txt');
assert.equal(p.basename('/foo/bar/baz.txt', '.txt'), 'baz');
assert.equal(p.extname('archive.tar.gz'), '.gz');
assert.equal(p.extname('.bashrc'), '');
assert.equal(p.extname('file.'), '.');
assert.equal(p.isAbsolute('/etc/hosts'), true);
assert.equal(p.isAbsolute('relative/path'), false);

const parsedPosix = p.parse('/home/user/dir/file.txt');
assert.deepStrictEqual(parsedPosix, {
  root: '/',
  dir: '/home/user/dir',
  base: 'file.txt',
  ext: '.txt',
  name: 'file',
});
assert.equal(p.format(parsedPosix), '/home/user/dir/file.txt');

const w = path.win32;
assert.equal(w.sep, '\\');
assert.equal(w.delimiter, ';');
assert.equal(w.join('C:\\foo', 'bar', '..\\baz\\app.exe'), 'C:\\foo\\baz\\app.exe');
assert.equal(w.normalize('C:\\temp\\\\foo\\bar\\..\\'), 'C:\\temp\\foo\\');
assert.equal(w.isAbsolute('C:\\Windows'), true);
assert.equal(w.isAbsolute('\\\\server\\share\\file'), true);
assert.equal(w.isAbsolute('foo\\bar'), false);
assert.equal(w.basename('C:\\temp\\myfile.html', '.html'), 'myfile');
assert.deepStrictEqual(w.parse('C:\\path\\dir\\file.txt'), {
  root: 'C:\\',
  dir: 'C:\\path\\dir',
  base: 'file.txt',
  ext: '.txt',
  name: 'file',
});

check('path_posix_win32', {
  posixRel: p.relative('/data/orandea/test/aaa', '/data/orandea/impl/bbb'),
  winJoin: w.join('C:\\foo', 'bar', '..\\baz\\app.exe'),
});

// 2. node:url (URL, URLSearchParams, fileURLToPath, pathToFileURL, domainToASCII, domainToUnicode)
const u = new url.URL('../api/v1/items?b=2&a=1#top', 'https://user:pass@example.com:8443/app/root/');
assert.equal(u.href, 'https://user:pass@example.com:8443/app/api/v1/items?b=2&a=1#top');
assert.equal(u.origin, 'https://example.com:8443');
assert.equal(u.pathname, '/app/api/v1/items');
assert.equal(u.hash, '#top');
u.searchParams.append('a', '3');
u.searchParams.sort();
assert.equal(u.searchParams.toString(), 'a=1&a=3&b=2');
assert.deepStrictEqual(u.searchParams.getAll('a'), ['1', '3']);

// fileURLToPath & pathToFileURL with spaces and percent/unicode characters
const trickyPath = path.posix.join('/tmp', 'vein dir', 'café 100%.js');
if (process.platform !== 'win32') {
  const fileUrl = url.pathToFileURL(trickyPath);
  assert.equal(fileUrl.protocol, 'file:');
  assert.ok(fileUrl.href.includes('%20'));
  assert.equal(url.fileURLToPath(fileUrl), trickyPath);
  assert.equal(url.fileURLToPath(fileUrl.href), trickyPath);
}

// IDNA domainToASCII & domainToUnicode
const asciiDomain = url.domainToASCII('bücher.example.com');
const unicodeDomain = url.domainToUnicode('xn--bcher-kva.example.com');
assert.equal(asciiDomain, 'xn--bcher-kva.example.com');
assert.equal(unicodeDomain, 'bücher.example.com');
assert.equal(url.domainToASCII('español.com'), 'xn--espaol-zwa.com');
assert.equal(url.domainToUnicode('xn--espaol-zwa.com'), 'español.com');

check('url_and_idna', {
  sortedQuery: u.searchParams.toString(),
  asciiDomain,
  unicodeDomain,
});

// 3. node:querystring
const qsParsed = { ...qs.parse('foo=bar&tag=x&tag=y&msg=hello+world%21&utf=%C3%A9') };
assert.deepStrictEqual(qsParsed, {
  foo: 'bar',
  tag: ['x', 'y'],
  msg: 'hello world!',
  utf: 'é',
});
const qsEncoded = qs.stringify({ a: '1 2', b: ['x', 'y'], c: 'é' });
assert.equal(qsEncoded, 'a=1%202&b=x&b=y&c=%C3%A9');
const qsCustom = { ...qs.parse('k1:v1;k2:v2', ';', ':') };
assert.deepStrictEqual(qsCustom, { k1: 'v1', k2: 'v2' });

check('querystring', { qsParsed, qsEncoded, qsCustom });

// 4. node:string_decoder (streaming split multi-byte UTF-8 & base64)
const sdUtf8 = new StringDecoder('utf8');
// 'a' (1B) + 'é' (2B: c3 a9) + '€' (3B: e2 82 ac) + '😀' (4B: f0 9f 98 80)
const utf8Bytes = Buffer.from('aé€😀', 'utf8');
let streamedText = '';
for (let i = 0; i < utf8Bytes.length; i++) {
  streamedText += sdUtf8.write(utf8Bytes.subarray(i, i + 1));
}
streamedText += sdUtf8.end();
assert.equal(streamedText, 'aé€😀');

const sdB64 = new StringDecoder('base64');
const b64Out =
  sdB64.write(Buffer.from([0x66])) +
  sdB64.write(Buffer.from([0x6f])) +
  sdB64.end(Buffer.from([0x6f, 0x62]));
assert.equal(b64Out, Buffer.from('foob').toString('base64'));

check('string_decoder', { streamedText, b64Out });

console.log(`[06_path_url_qs] PASS (${checks} checks)`);
