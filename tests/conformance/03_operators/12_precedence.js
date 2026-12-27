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
eq(2 + 3 * 4, 14);
eq((2 + 3) * 4, 20);
eq(1 + 2 << 2, 12);
eq(1 | 2 & 0, 1);
eq(false || true && false, false);
eq(2 ** 3 * 4, 32);
eq(10 - 3 - 2, 5);
let a, b;
a = b = 7;
eq(a, 7); eq(b, 7);
