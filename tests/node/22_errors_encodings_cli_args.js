'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { StringDecoder } = require('node:string_decoder');

let checks = 0;
function check(name, val) {
  checks++;
  console.log(
    `[22_errors_encodings_cli_args] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`
  );
}

// 1. Filesystem system error `.code` invariants: ENOENT, EEXIST, EISDIR, ENOTDIR
const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'vein-err-'));
try {
  const regFile = path.join(tmpDir, 'regular.txt');
  fs.writeFileSync(regFile, 'hello');

  assert.throws(
    () => fs.readFileSync(path.join(tmpDir, 'missing.txt')),
    (err) => err.code === 'ENOENT'
  );
  assert.throws(
    () => fs.writeFileSync(regFile, 'dup', { flag: 'wx' }),
    (err) => err.code === 'EEXIST'
  );
  assert.throws(
    () => fs.readFileSync(tmpDir),
    (err) => err.code === 'EISDIR'
  );
  assert.throws(
    () => fs.readFileSync(path.join(regFile, 'child')),
    (err) => err.code === 'ENOTDIR'
  );
  check('fs_error_codes', ['ENOENT', 'EEXIST', 'EISDIR', 'ENOTDIR']);
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}

// 2. StringDecoder multi-byte boundary splits + incomplete trailing UTF-8 sequence flush ('\ufffd')
const sd = new StringDecoder('utf8');
// '𝄞' (U+1D11E) is 4 bytes in UTF-8: F0 9D 84 9E
const clef = Buffer.from([0xf0, 0x9d, 0x84, 0x9e]);
assert.equal(sd.write(clef.subarray(0, 2)), '');
assert.equal(sd.write(clef.subarray(2, 3)), '');
assert.equal(sd.write(clef.subarray(3, 4)), '𝄞');
// Incomplete 3-byte start (E2 82 without AC) flushed via .end() yields U+FFFD
assert.equal(sd.write(Buffer.from([0xe2, 0x82])), '');
const flushedInvalid = sd.end();
assert.equal(flushedInvalid, '\ufffd');
check('string_decoder_boundaries', { clef: '𝄞', incompleteCodePoint: flushedInvalid.codePointAt(0) });

// 3. Buffer base64 / base64url whitespace & unpadded tolerance, hex edge truncation, UTF-16LE surrogates
const b64Spaced = Buffer.from('  a G V s \n b G 8 =  ', 'base64');
assert.equal(b64Spaced.toString('utf8'), 'hello');
const b64Unpadded = Buffer.from('aGVsbG8', 'base64');
assert.equal(b64Unpadded.toString('utf8'), 'hello');
const b64UrlBytes = Buffer.from('_-_8', 'base64url');
assert.equal(b64UrlBytes.toString('hex'), 'ffeffc');

assert.equal(Buffer.from('41424', 'hex').toString('hex'), '4142');
assert.equal(Buffer.from('4142zz43', 'hex').toString('hex'), '4142');

const surrogateBuf = Buffer.from('A𝄞Z', 'utf16le');
assert.equal(surrogateBuf.length, 8); // 1 + 2 (surrogate pair) + 1 UTF-16 code units = 8 bytes
assert.equal(surrogateBuf.toString('utf16le'), 'A𝄞Z');

check('buffer_codec_edges', {
  b64Spaced: b64Spaced.toString('utf8'),
  b64UrlHex: b64UrlBytes.toString('hex'),
  oddHex: Buffer.from('41424', 'hex').toString('hex'),
  u16SurrogateLen: surrogateBuf.length,
});

// 4. Error.cause, AggregateError, Error.captureStackTrace, URL.canParse
const rootCause = new TypeError('low_level_socket_closed');
const wrapped = new Error('high_level_request_failed', { cause: rootCause });
assert.equal(wrapped.cause, rootCause);
assert.equal(wrapped.cause.message, 'low_level_socket_closed');

const agg = new AggregateError([new Error('e1'), new Error('e2')], 'multiple_failures');
assert.equal(agg.message, 'multiple_failures');
assert.equal(agg.errors.length, 2);

function customFrame() {
  const obj = {};
  if (typeof Error.captureStackTrace === 'function') {
    Error.captureStackTrace(obj, customFrame);
    assert.equal(typeof obj.stack, 'string');
    assert.equal(obj.stack.includes('customFrame'), false);
  }
}
customFrame();

assert.equal(URL.canParse('https://vein.dev/docs?v=1'), true);
assert.equal(URL.canParse('/relative/only', 'https://vein.dev'), true);
assert.equal(URL.canParse(':::not-a-valid-url:::'), false);

check('error_and_url_helpers', {
  hasCause: wrapped.cause === rootCause,
  aggCount: agg.errors.length,
  canParse: [URL.canParse('https://vein.dev'), URL.canParse(':::bad:::')],
});

console.log(`[22_errors_encodings_cli_args] PASS (${checks} checks)`);
