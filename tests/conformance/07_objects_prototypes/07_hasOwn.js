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
const base = { inherited: 1 };
const o = Object.create(base);
o.own = 2;
eq(Object.hasOwn(o, "own"), true);
eq(Object.hasOwn(o, "inherited"), false);
eq(o.hasOwnProperty("own"), true);
eq(o.hasOwnProperty("inherited"), false);
const nullProto = Object.create(null);
nullProto.a = 1;
eq(Object.hasOwn(nullProto, "a"), true);
