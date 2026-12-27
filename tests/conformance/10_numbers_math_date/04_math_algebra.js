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
eq(Math.abs(-7), 7);
eq(Math.min(3, -1, 5), -1);
eq(Math.min(), Infinity);
eq(Math.max(3, -1, 5), 5);
eq(Math.max(), -Infinity);
eq(Math.pow(2, 10), 1024);
eq(Math.sqrt(81), 9);
eq(Math.cbrt(27), 3);
eq(Math.hypot(3, 4), 5);
eq(Math.imul(0xffffffff, 5), -5);
eq(Math.clz32(1), 31);
eq(Math.clz32(0), 32);
ok(Math.abs(Math.log2(1024) - 10) < 1e-12);
ok(Math.abs(Math.sin(Math.PI / 2) - 1) < 1e-12);
ok(Math.abs(Math.cos(0) - 1) < 1e-12);
