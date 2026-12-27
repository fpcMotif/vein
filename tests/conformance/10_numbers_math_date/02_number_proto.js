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
eq((123.456).toFixed(2), "123.46");
eq((0).toFixed(3), "0.000");
eq((123.456).toPrecision(4), "123.5");
eq((1234).toExponential(2), "1.23e+3");
eq((255).toString(16), "ff");
eq((10).toString(2), "1010");
eq((-10).toString(16), "-a");
throws(RangeError, () => (1).toString(37));
