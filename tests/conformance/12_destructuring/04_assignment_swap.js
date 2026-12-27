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
let a = 1, b = 2;
[a, b] = [b, a];
eq(a, 2); eq(b, 1);
let o = {};
({ x: o.p, y: o.q } = { x: 11, y: 22 });
eq(o.p, 11); eq(o.q, 22);
