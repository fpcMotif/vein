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
const grand = { a: 1, b: 2 };
const parent = Object.create(grand);
parent.b = 20;
const child = Object.create(parent);
child.c = 300;
eq(child.a, 1);
eq(child.b, 20);
eq(child.c, 300);
eq(Object.getPrototypeOf(child), parent);
eq(Object.getPrototypeOf(parent), grand);
eq(Object.getPrototypeOf(Object.create(null)), null);
eq(parent.isPrototypeOf(child), true);
eq(grand.isPrototypeOf(child), true);
