/*---
esid: sec-indexed-collections
description: >
  Array methods (including change-array-by-copy toSorted/toReversed/toSpliced/with, findLast, at, flatMap),
  all 11 TypedArray views, DataView endianness, resizable ArrayBuffer, and ArrayBuffer transfer/detachment.
features: [change-array-by-copy, TypedArray, DataView, resizable-arraybuffer, arraybuffer-transfer]
---*/

// 1. Modern immutable Array methods (ES2023 change-array-by-copy) & negative indexing
const orig = [30, 10, 40, 20];
assert.compareArray(orig.toSorted((a, b) => a - b), [10, 20, 30, 40], "toSorted sorts numerically");
assert.compareArray(orig, [30, 10, 40, 20], "toSorted does not mutate original array");
assert.compareArray(orig.toReversed(), [20, 40, 10, 30], "toReversed returns reversed copy");
assert.compareArray(orig.toSpliced(1, 2, 99, 88), [30, 99, 88, 20], "toSpliced replaces slice immutably");
assert.compareArray(orig.with(-1, 77), [30, 10, 40, 77], "Array.prototype.with supports negative index");
assert.sameValue(orig.at(-2), 40, "Array.prototype.at(-2)");
assert.sameValue(orig.findLast((x) => x >= 20), 20, "findLast scans from right to left");
assert.sameValue(orig.findLastIndex((x) => x >= 20), 3, "findLastIndex returns rightmost index");

// Sparse array holes handling in flat() vs change-array-by-copy (which densifies holes to undefined)
const sparse = [1, , [2, , [3]]];
assert.compareArray(sparse.flat(2), [1, 2, 3], "Array.prototype.flat elides empty slots");
const densified = [1, , 3].toReversed();
assert.sameValue(1 in densified, true, "toReversed densifies sparse hole into own undefined property");
assert.sameValue(densified[1], undefined, "Densified slot value is undefined");

// 2. All 11 standard TypedArray views: element sizes, clamping, signed/unsigned wrap, BigInt64, Float32/64
const rawBuf = new ArrayBuffer(32);

const i8 = new Int8Array(rawBuf, 0, 4);
i8.set([-128, -1, 0, 127]);
assert.sameValue(i8.BYTES_PER_ELEMENT, 1, "Int8Array BYTES_PER_ELEMENT");
assert.compareArray([...new Uint8Array(rawBuf, 0, 4)], [128, 255, 0, 127], "Uint8Array aliases underlying Int8Array bytes");

const clamped = new Uint8ClampedArray([-15, 0, 127.6, 128.5, 999, NaN]);
assert.compareArray([...clamped], [0, 0, 128, 128, 255, 0], "Uint8ClampedArray clamps and uses round-half-to-even");

const i16 = new Int16Array([-32768, 32767]);
const u16 = new Uint16Array(i16.buffer);
assert.compareArray([...u16], [32768, 32767], "Int16Array and Uint16Array 16-bit two's complement");

const i32 = new Int32Array([-2147483648, -1, 2147483647]);
const u32 = new Uint32Array(i32.buffer);
assert.compareArray([...u32], [2147483648, 4294967295, 2147483647], "Int32Array and Uint32Array 32-bit view sharing");

const f32 = new Float32Array([1.5, -0, NaN]);
assert.sameValue(f32[0], 1.5, "Float32Array exact binary fraction");
assert.sameValue(Object.is(f32[1], -0), true, "Float32Array preserves -0");
assert.sameValue(Number.isNaN(f32[2]), true, "Float32Array preserves NaN");

const f64 = new Float64Array([Number.MAX_VALUE, Math.PI]);
assert.sameValue(f64[1], Math.PI, "Float64Array preserves full IEEE-754 double precision");

const bi64 = new BigInt64Array([-9223372036854775808n, -1n, 9223372036854775807n]);
const bu64 = new BigUint64Array(bi64.buffer);
assert.sameValue(bu64[1], 18446744073709551615n, "BigInt64Array -1n aliases to 2^64-1 in BigUint64Array");

// subarray shares memory; slice copies memory
const baseU8 = Uint8Array.of(10, 20, 30, 40);
const subU8 = baseU8.subarray(1, 3);
const slicedU8 = baseU8.slice(1, 3);
subU8[0] = 99;
assert.sameValue(baseU8[1], 99, "TypedArray.prototype.subarray shares ArrayBuffer");
assert.sameValue(slicedU8[0], 20, "TypedArray.prototype.slice copies into distinct ArrayBuffer");

// 3. DataView unaligned little-endian and big-endian multi-type access
const dvBuf = new ArrayBuffer(16);
const dv = new DataView(dvBuf);
dv.setUint32(1, 0x12345678, false); // big-endian at unaligned offset 1
assert.sameValue(dv.getUint8(1), 0x12, "Big-endian MSB at offset 1");
assert.sameValue(dv.getUint8(4), 0x78, "Big-endian LSB at offset 4");
assert.sameValue(dv.getUint32(1, true), 0x78563412, "Reading big-endian bytes as little-endian reverses byte order");

dv.setBigInt64(8, -0x0102030405060708n, true);
assert.sameValue(dv.getBigInt64(8, true), -0x0102030405060708n, "DataView getBigInt64/setBigInt64 little-endian roundtrip");

// 4. ArrayBuffer.prototype.transfer / transferToFixedLength / detached & $262.detachArrayBuffer
const srcAb = new Uint8Array([11, 22, 33, 44]).buffer;
assert.sameValue(srcAb.detached, false, "Fresh ArrayBuffer is not detached");
const movedAb = srcAb.transfer(8);
assert.sameValue(srcAb.detached, true, "Original ArrayBuffer is detached after transfer()");
assert.sameValue(srcAb.byteLength, 0, "Detached ArrayBuffer has byteLength 0");
assert.sameValue(movedAb.byteLength, 8, "Transferred ArrayBuffer resized to 8 bytes");
assert.compareArray([...new Uint8Array(movedAb)], [11, 22, 33, 44, 0, 0, 0, 0], "Transferred bytes preserved and zero-padded");

assert.throws(TypeError, () => {
  srcAb.transfer();
}, "Transferring an already-detached ArrayBuffer throws TypeError");

// Verify $262.detachArrayBuffer invalidates TypedArray views
const viewForDetach = new Uint32Array([1, 2, 3]);
$262.detachArrayBuffer(viewForDetach.buffer);
assert.sameValue(viewForDetach.buffer.detached, true, "$262.detachArrayBuffer detaches buffer");
assert.sameValue(viewForDetach.length, 0, "TypedArray length becomes 0 when backing buffer detaches");
assert.throws(TypeError, () => {
  viewForDetach.sort();
}, "TypedArray method throws TypeError on detached backing buffer");

// 5. Resizable ArrayBuffer (ES2023)
const rab = new ArrayBuffer(4, { maxByteLength: 16 });
assert.sameValue(rab.resizable, true, "ArrayBuffer with maxByteLength is resizable");
const rabTrackView = new Uint8Array(rab);
rabTrackView.set([1, 2, 3, 4]);
rab.resize(6);
assert.sameValue(rabTrackView.length, 6, "Length-tracking TypedArray grows when resizable ArrayBuffer expands");
assert.compareArray([...rabTrackView], [1, 2, 3, 4, 0, 0], "Expanded resizable ArrayBuffer bytes are zeroed");
