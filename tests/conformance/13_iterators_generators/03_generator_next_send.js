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
function* acc() {
  let total = 0;
  while (true) {
    const x = yield total;
    if (x === null) return total;
    total += x;
  }
}
const g = acc();
eq(g.next().value, 0);
eq(g.next(10).value, 10);
eq(g.next(25).value, 35);
const done = g.next(null);
eq(done.value, 35);
eq(done.done, true);
