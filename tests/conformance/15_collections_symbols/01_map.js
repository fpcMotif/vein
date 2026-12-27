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
const m = new Map([["a", 1], ["b", 2]]);
m.set(NaN, "nan");
m.set(-0, "zero");
eq(m.get(NaN), "nan");
eq(m.get(+0), "zero");
eq(m.has("a"), true);
eq(m.size, 4);
eq(m.delete("b"), true);
eq([...m.keys()].length, 3);
// -0 key normalized to +0
for (const k of m.keys()) {
  if (k === 0) eq(Object.is(k, +0), true);
}
m.clear();
eq(m.size, 0);
