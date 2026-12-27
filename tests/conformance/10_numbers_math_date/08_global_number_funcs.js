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
eq(parseInt("08"), 8);
eq(parseInt("0x20"), 32);
eq(parseInt("111", 2), 7);
eq(parseFloat("  -1.25e2"), -125);
eq(isFinite(123), true);
eq(isFinite("123"), true);
eq(isFinite(Infinity), false);
eq(isNaN(NaN), true);
eq(isNaN("abc"), true);
