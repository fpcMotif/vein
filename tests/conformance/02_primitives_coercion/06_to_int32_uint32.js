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
eq(0 | 0, 0);
eq(-0 | 0, 0);
eq(NaN | 0, 0);
eq(Infinity | 0, 0);
eq(-Infinity | 0, 0);
eq(4294967296 | 0, 0);
eq(4294967297 | 0, 1);
eq(2147483648 | 0, -2147483648);
eq(-2147483649 | 0, 2147483647);
eq(-1 >>> 0, 4294967295);
eq(4294967297 >>> 0, 1);
eq(-2.9 | 0, -2);
eq(2.9 | 0, 2);
