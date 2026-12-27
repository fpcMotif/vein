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
eq(null == undefined, true);
eq(undefined == null, true);
eq(null == 0, false);
eq(null == false, false);
eq(null == "", false);
eq(undefined == 0, false);
eq("0" == 0, true);
eq("" == 0, true);
eq(" \t " == 0, true);
eq(false == 0, true);
eq(true == 1, true);
eq(true == "1", true);
eq(false == "", true);
eq([] == false, true);
eq([] == 0, true);
eq([] == "", true);
eq([0] == 0, true);
eq([1] == true, true);
eq(NaN == NaN, false);
eq(1n == 1, true);
eq(1n == "1", true);
eq(1n == true, true);
eq(0n == false, true);
eq(1n == 1.5, false);
