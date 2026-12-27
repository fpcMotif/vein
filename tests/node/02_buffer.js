'use strict';
const assert = require('node:assert/strict');

let checks = 0;
function check(name, val) {
  checks++;
  console.log(`[02_buffer] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
}

// 1. Buffer.from, Buffer.alloc, Buffer.allocUnsafe, Buffer.isBuffer
const bUtf8 = Buffer.from('Hello, Vein! 🚀', 'utf8');
assert.equal(Buffer.isBuffer(bUtf8), true);
assert.equal(bUtf8 instanceof Uint8Array, true);
assert.equal(Buffer.isBuffer(new Uint8Array(4)), false);
assert.equal(Buffer.isBuffer(new ArrayBuffer(4)), false);
assert.equal(Buffer.isBuffer({}), false);

const bZero = Buffer.alloc(8);
assert.deepStrictEqual([...bZero], [0, 0, 0, 0, 0, 0, 0, 0]);
const bFillByte = Buffer.alloc(4, 0xab);
assert.equal(bFillByte.toString('hex'), 'abababab');
const bFillStr = Buffer.alloc(5, 'xy');
assert.equal(bFillStr.toString('utf8'), 'xyxyx');
const bFillHex = Buffer.alloc(4, 'deadbeef', 'hex');
assert.equal(bFillHex.toString('hex'), 'deadbeef');

const bUnsafe = Buffer.allocUnsafe(16);
assert.equal(bUnsafe.length, 16);
bUnsafe.fill(0x5a);
assert.equal(bUnsafe.toString('hex'), '5a'.repeat(16));

// ArrayBuffer shared memory view vs Buffer/Uint8Array copy
const rawAb = new ArrayBuffer(6);
new Uint8Array(rawAb).set([10, 20, 30, 40, 50, 60]);
const bView = Buffer.from(rawAb, 1, 4);
assert.deepStrictEqual([...bView], [20, 30, 40, 50]);
bView[1] = 99;
assert.equal(new Uint8Array(rawAb)[2], 99);
const bCopy = Buffer.from(bView);
bCopy[0] = 77;
assert.equal(bView[0], 20);

check('alloc_and_views', {
  utf8Hex: bUtf8.toString('hex'),
  viewShared: new Uint8Array(rawAb)[2] === 99,
  copyIsolated: bView[0] === 20,
});

// 2. Buffer.byteLength & encodings: utf8, hex, base64, base64url, latin1, utf16le
const sample = 'aé€😀_/+?=';
assert.equal(Buffer.byteLength('aé€😀', 'utf8'), 1 + 2 + 3 + 4);
assert.equal(Buffer.byteLength('deadbeef', 'hex'), 4);
assert.equal(Buffer.byteLength('aGVsbG8=', 'base64'), 5);
assert.equal(Buffer.byteLength('aGVsbG8', 'base64url'), 5);
assert.equal(Buffer.byteLength('abc', 'utf16le'), 6);

const rawSample = Buffer.from(sample, 'utf8');
const asHex = rawSample.toString('hex');
const asB64 = rawSample.toString('base64');
const asB64Url = rawSample.toString('base64url');
assert.ok(!asB64Url.includes('+') && !asB64Url.includes('/') && !asB64Url.includes('='));
assert.equal(Buffer.from(asHex, 'hex').equals(rawSample), true);
assert.equal(Buffer.from(asB64, 'base64').equals(rawSample), true);
assert.equal(Buffer.from(asB64Url, 'base64url').equals(rawSample), true);

const latinBytes = Buffer.from([0x41, 0xe9, 0xff, 0x00, 0x7a]);
const latinStr = latinBytes.toString('latin1');
assert.equal(Buffer.from(latinStr, 'latin1').equals(latinBytes), true);

const u16 = Buffer.from('Vein🚀', 'utf16le');
assert.equal(u16.toString('utf16le'), 'Vein🚀');

check('encodings', { hex: asHex, b64: asB64, b64url: asB64Url, u16Len: u16.length });

// 3. Buffer.concat & Buffer.compare
const c1 = Buffer.from('ve');
const c2 = Buffer.from('in');
const c3 = Buffer.from('JS');
assert.equal(Buffer.concat([c1, c2, c3]).toString('utf8'), 'veinJS');
assert.equal(Buffer.concat([c1, c2, c3], 4).toString('utf8'), 'vein');
assert.equal(Buffer.concat([c1, c2], 6).toString('hex'), '7665696e0000');
assert.equal(Buffer.concat([]).length, 0);

const list = [Buffer.from('b'), Buffer.from('aa'), Buffer.from('a')];
list.sort(Buffer.compare);
assert.deepStrictEqual(
  list.map((b) => b.toString()),
  ['a', 'aa', 'b']
);
assert.equal(Buffer.compare(Buffer.from('abc'), Buffer.from('abc')), 0);
check('concat_compare', list.map((b) => b.toString()));

// 4. Numeric read* and write*
const numBuf = Buffer.alloc(54);
numBuf.writeUInt8(250, 0);
numBuf.writeInt8(-42, 1);
numBuf.writeUInt16LE(0x1234, 2);
numBuf.writeUInt16BE(0x1234, 4);
numBuf.writeUInt32LE(0xdeadbeef, 6);
numBuf.writeUInt32BE(0xdeadbeef, 10);
numBuf.writeInt32LE(-123456789, 14);
numBuf.writeInt32BE(-123456789, 18);
numBuf.writeBigUInt64LE(0x0102030405060708n, 22);
numBuf.writeBigUInt64BE(0x0102030405060708n, 30);
numBuf.writeDoubleLE(Math.PI, 38);
numBuf.writeDoubleBE(-2.5, 46);

assert.equal(numBuf.readUInt8(0), 250);
assert.equal(numBuf.readInt8(1), -42);
assert.equal(numBuf.readUInt16LE(2), 0x1234);
assert.equal(numBuf.readUInt16BE(2), 0x3412);
assert.equal(numBuf.readUInt16BE(4), 0x1234);
assert.equal(numBuf.readUInt32LE(6), 0xdeadbeef);
assert.equal(numBuf.readUInt32BE(10), 0xdeadbeef);
assert.equal(numBuf.readInt32LE(14), -123456789);
assert.equal(numBuf.readInt32BE(18), -123456789);
assert.equal(numBuf.readBigUInt64LE(22), 0x0102030405060708n);
assert.equal(numBuf.readBigUInt64BE(30), 0x0102030405060708n);
assert.equal(numBuf.readDoubleLE(38), Math.PI);
assert.equal(numBuf.readDoubleBE(46), -2.5);

const strWriteBuf = Buffer.alloc(8, 0x2e);
const written = strWriteBuf.write('vein', 2, 4, 'utf8');
assert.equal(written, 4);
assert.equal(strWriteBuf.toString('utf8'), '..vein..');

check('numeric_rw', {
  hex: numBuf.toString('hex'),
  bigU64: numBuf.readBigUInt64LE(22).toString(16),
  strWrite: strWriteBuf.toString('utf8'),
});

// 5. subarray, slice, copy, equals, indexOf, lastIndexOf, includes, toJSON
const base = Buffer.from('0123456789abcdef', 'utf8');
const sub = base.subarray(4, 8);
const slc = base.slice(8, 12);
assert.equal(Buffer.isBuffer(sub), true);
assert.equal(Buffer.isBuffer(slc), true);
assert.equal(sub.toString(), '4567');
assert.equal(slc.toString(), '89ab');
sub[0] = 0x58; // 'X'
slc[0] = 0x59; // 'Y'
assert.equal(base.toString(), '0123X567Y9abcdef');

// copy including overlapping region
const cp = Buffer.from('abcdefghij');
const copied = cp.copy(cp, 2, 0, 6);
assert.equal(copied, 6);
assert.equal(cp.toString(), 'ababcdefij');

const hay = Buffer.from('bananarama');
assert.equal(hay.indexOf('na'), 2);
assert.equal(hay.indexOf('na', 3), 4);
assert.equal(hay.indexOf(0x72), 6); // 'r'
assert.equal(hay.indexOf(Buffer.from('rama')), 6);
assert.equal(hay.indexOf('zzz'), -1);
assert.equal(hay.lastIndexOf('na'), 4);
assert.equal(hay.includes('rama'), true);
assert.equal(hay.equals(Buffer.from('bananarama')), true);
assert.equal(hay.equals(Buffer.from('bananaramX')), false);

const jsonObj = Buffer.from([1, 2, 255]).toJSON();
assert.deepStrictEqual(jsonObj, { type: 'Buffer', data: [1, 2, 255] });
assert.deepStrictEqual(JSON.parse(JSON.stringify(Buffer.from([7, 8]))), {
  type: 'Buffer',
  data: [7, 8],
});

check('ops_and_json', {
  mutatedBase: base.toString(),
  overlapCopy: cp.toString(),
  indexOfNa: hay.indexOf('na', 3),
  json: jsonObj,
});

console.log(`[02_buffer] PASS (${checks} checks)`);
