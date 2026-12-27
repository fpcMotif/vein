const assert = require("node:assert/strict");

const b = Buffer.alloc(24);
b.writeInt8(-42, 0);
b.writeUInt8(250, 1);
b.writeInt16LE(-12345, 2);
b.writeInt16BE(-12345, 4);
b.writeUInt32LE(0x12345678, 6);
b.writeUInt32BE(0x12345678, 10);
b.writeDoubleLE(3.141592653589793, 14);

assert.equal(b.readInt8(0), -42);
assert.equal(b.readUInt8(1), 250);
assert.equal(b.readInt16LE(2), -12345);
assert.equal(b.readInt16BE(4), -12345);
assert.equal(b.readUInt32LE(6), 0x12345678);
assert.equal(b.readUInt32BE(10), 0x12345678);
assert.equal(b.readDoubleLE(14), 3.141592653589793);
assert.equal(b[6], 0x78);
assert.equal(b[10], 0x12);
console.log("buffer_ints:ok");
