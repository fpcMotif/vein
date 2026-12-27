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
const s = new Set([1, 2, 2, NaN, NaN, -0, +0]);
eq(s.size, 4);
eq(s.has(NaN), true);
eq(s.has(0), true);
s.delete(1);
eq([...s].length, 3);
s.clear();
eq(s.size, 0);
