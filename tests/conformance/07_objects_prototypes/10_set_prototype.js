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
const a = { kind: "A" };
const b = { kind: "B" };
const x = Object.create(a);
eq(x.kind, "A");
Object.setPrototypeOf(x, b);
eq(x.kind, "B");
throws(TypeError, () => Object.setPrototypeOf(b, x), "cyclic prototype throws TypeError");
