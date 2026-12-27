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
const bi = new BigInt64Array([1n, -1n, 9223372036854775807n]);
eq(bi[0], 1n); eq(bi[1], -1n); eq(bi[2], 9223372036854775807n);
const bu = new BigUint64Array([-1n]);
eq(bu[0], 18446744073709551615n);
