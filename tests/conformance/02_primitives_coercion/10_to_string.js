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
eq(String(undefined), "undefined");
eq(String(null), "null");
eq(String(true), "true");
eq(String(false), "false");
eq(String(0), "0");
eq(String(-0), "0");
eq(String(NaN), "NaN");
eq(String(Infinity), "Infinity");
eq(String(-Infinity), "-Infinity");
eq(String(Symbol("abc")), "Symbol(abc)");
throws(TypeError, () => "" + Symbol("abc"));
eq(String([1, null, undefined, 2]), "1,,,2");
eq(String({}), "[object Object]");
