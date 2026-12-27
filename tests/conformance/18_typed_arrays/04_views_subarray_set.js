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
const full = new Int32Array(ab);
full.set([10, 20, 30, 40]);
const sub = full.subarray(1, 3);
eq(sub.byteOffset, 4);
eq(sub.length, 2);
sub[0] = 99;
eq(full[1], 99, "subarray shares buffer");
const copy = full.slice(1, 3);
copy[0] = 77;
eq(full[1], 99, "slice copies buffer");
