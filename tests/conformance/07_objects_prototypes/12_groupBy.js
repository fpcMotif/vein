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
const items = [1, 2, 3, 4, 5, 6];
const g = Object.groupBy(items, n => n % 2 === 0 ? "even" : "odd");
eq(Object.getPrototypeOf(g), null);
eq(g.even.join(","), "2,4,6");
eq(g.odd.join(","), "1,3,5");
