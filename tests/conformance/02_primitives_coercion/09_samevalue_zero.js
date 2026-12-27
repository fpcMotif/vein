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
eq(Object.is(NaN, NaN), true);
eq(Object.is(+0, -0), false);
eq(Object.is(-0, -0), true);
eq(Object.is(null, undefined), false);
eq(Object.is("a", "a"), true);
// SameValueZero via Array.prototype.includes and Set/Map
eq([NaN].includes(NaN), true);
eq([-0].includes(+0), true);
const set = new Set([NaN, -0]);
eq(set.has(NaN), true);
eq(set.has(+0), true);
eq(set.size, 2);
