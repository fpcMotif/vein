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
eq(Number.isNaN(NaN), true);
eq(Number.isNaN("NaN"), false);
eq(isNaN("NaN"), true);
eq(Number.isFinite(42), true);
eq(Number.isFinite(Infinity), false);
eq(Number.isFinite("42"), false);
eq(Number.isInteger(5.0), true);
eq(Number.isInteger(5.1), false);
eq(Number.isSafeInteger(9007199254740991), true);
eq(Number.isSafeInteger(9007199254740992), false);
eq(Number.parseInt("  -0x10"), -16);
eq(Number.parseInt("101", 2), 5);
eq(Number.parseFloat("3.14xyz"), 3.14);
