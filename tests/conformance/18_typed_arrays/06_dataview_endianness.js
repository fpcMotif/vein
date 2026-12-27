function eq(a, b, msg) {
  if (!Object.is(a, b)) throw new Error((msg || "eq") + ": got " + String(a) + ", expected " + String(b));
}
function ok(v, msg) {
  if (!v) throw new Error(msg || "assertion failed");
}
function throws(Ctor, fn, msg) {
  try { fn(); } catch (e) {
    if (!(e instanceof Ctor)) throw new Error((msg || "throws") + ": got " + (e && e.name) + ", expected " + Ctor.name);
    return;
  }
  throw new Error((msg || "throws") + ": did not throw " + Ctor.name);
}
const ab = new ArrayBuffer(16);
const dv = new DataView(ab);
dv.setUint32(0, 0x12345678, false); // big-endian
eq(dv.getUint8(0), 0x12);
eq(dv.getUint8(3), 0x78);
eq(dv.getUint32(0, true), 0x78563412);
dv.setFloat64(8, 3.141592653589793, true);
eq(dv.getFloat64(8, true), 3.141592653589793);
