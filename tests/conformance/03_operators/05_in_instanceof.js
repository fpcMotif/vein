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
const proto = { inherited: 1 };
const o = Object.create(proto);
o.own = 2;
eq("own" in o, true);
eq("inherited" in o, true);
eq("missing" in o, false);
eq(0 in [10, 20], true);
eq(2 in [10, 20], false);
const sparse = [1, , 3];
eq(1 in sparse, false);
throws(TypeError, () => "a" in null);
throws(TypeError, () => "a" in 42);

class A {}
class B extends A {}
const b = new B();
eq(b instanceof B, true);
eq(b instanceof A, true);
eq(b instanceof Object, true);
eq(b instanceof Array, false);
const custom = { [Symbol.hasInstance](x) { return x === 7; } };
eq(7 instanceof custom, true);
eq(8 instanceof custom, false);
