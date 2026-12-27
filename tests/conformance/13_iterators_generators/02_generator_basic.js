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
function* gen() {
  yield 1;
  yield 2;
  return 3;
}
const g = gen();
eq(g.next().value, 1);
eq(g.next().value, 2);
const last = g.next();
eq(last.value, 3);
eq(last.done, true);
eq(g.next().done, true);
eq([...gen()].join(","), "1,2");
