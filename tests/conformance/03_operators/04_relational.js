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
eq(1 < 2, true);
eq(2 <= 2, true);
eq(3 > 2, true);
eq(3 >= 4, false);
eq("a" < "b", true);
eq("10" < "2", true, "lexicographic string compare");
eq("10" < 2, false, "numeric compare when one side is number");
eq(NaN < 1, false);
eq(NaN > 1, false);
eq(NaN <= 1, false);
eq(NaN >= 1, false);
eq(null < 1, true);
eq(undefined < 1, false);
eq(undefined > 1, false);
