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
let side = 0;
function inc() { side++; return 99; }
eq(false && inc(), false);
eq(side, 0);
eq(true || inc(), true);
eq(side, 0);
eq(0 ?? inc(), 0);
eq("" ?? inc(), "");
eq(false ?? inc(), false);
eq(NaN ?? inc(), NaN);
eq(side, 0);
eq(null ?? inc(), 99);
eq(undefined ?? inc(), 99);
eq(side, 2);
