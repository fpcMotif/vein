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
eq(ab.byteLength, 16);
const u8 = new Uint8Array(ab);
u8[0] = 10; u8[15] = 20;
const sliced = ab.slice(0, 4);
eq(sliced.byteLength, 4);
eq(new Uint8Array(sliced)[0], 10);
eq(ArrayBuffer.isView(u8), true);
eq(ArrayBuffer.isView(ab), false);
