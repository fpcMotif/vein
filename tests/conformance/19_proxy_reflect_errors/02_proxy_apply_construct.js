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
function fn(a, b) { return a + b; }
const pf = new Proxy(fn, {
  apply(t, thisArg, args) { return t.apply(thisArg, args) * 2; }
});
eq(pf(3, 4), 14);

class Box { constructor(x) { this.x = x; } }
const PB = new Proxy(Box, {
  construct(t, args) { return new t(args[0] + 100); }
});
eq(new PB(5).x, 105);
