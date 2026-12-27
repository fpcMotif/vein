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
const o = { b: 2, a: 1, 1: "one", 0: "zero" };
eq(Object.keys(o).join(","), "0,1,b,a");
eq(Object.values(o).join(","), "zero,one,2,1");
eq(Object.entries(o).map(([k, v]) => k + "=" + v).join(";"), "0=zero;1=one;b=2;a=1");
const rebuilt = Object.fromEntries([["k1", 10], ["k2", 20]]);
eq(rebuilt.k1, 10);
eq(rebuilt.k2, 20);
