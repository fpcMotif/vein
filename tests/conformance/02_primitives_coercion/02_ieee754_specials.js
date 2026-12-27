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
eq(0.1 + 0.2 === 0.3, false);
ok(Math.abs((0.1 + 0.2) - 0.3) < Number.EPSILON);
eq(1 / 0, Infinity);
eq(1 / -0, -Infinity);
eq(0 / 0, NaN);
eq(Infinity - Infinity, NaN);
eq(Infinity * 0, NaN);
eq(-0 === 0, true);
eq(Object.is(-0, 0), false);
eq(Object.is(-0, -0), true);
eq(Object.is(NaN, NaN), true);
eq(NaN === NaN, false);
eq(NaN !== NaN, true);
eq(-1 * 0, -0);
eq(0 * -1, -0);
