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
eq(Number(undefined), NaN);
eq(Number(null), 0);
eq(Number(true), 1);
eq(Number(false), 0);
eq(Number(""), 0);
eq(Number("   \t\n "), 0);
eq(Number(" 42 "), 42);
eq(Number("-0"), -0);
eq(Number("0x10"), 16);
eq(Number("0b101"), 5);
eq(Number("0o10"), 8);
eq(Number("Infinity"), Infinity);
eq(Number("-Infinity"), -Infinity);
eq(Number("123abc"), NaN);
eq(Number([]), 0);
eq(Number([5]), 5);
eq(Number([1, 2]), NaN);
eq(Number({}), NaN);
throws(TypeError, () => Number(Symbol("s")));
