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
eq(Math.floor(2.9), 2);
eq(Math.floor(-2.1), -3);
eq(Math.ceil(2.1), 3);
eq(Math.ceil(-2.9), -2);
eq(Math.round(2.5), 3);
eq(Math.round(-2.5), -2);
eq(Math.trunc(2.9), 2);
eq(Math.trunc(-2.9), -2);
eq(Math.sign(-5), -1);
eq(Math.sign(5), 1);
eq(Math.sign(-0), -0);
eq(Math.fround(1.337) !== 1.337, true);
