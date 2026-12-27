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
const u = new Uint8Array(4);
eq(u[10], undefined);
u[10] = 99;
eq(u.length, 4);
throws(RangeError, () => new Int32Array(new ArrayBuffer(6)));
throws(RangeError, () => new DataView(new ArrayBuffer(4)).getUint32(2));
