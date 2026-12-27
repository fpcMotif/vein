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
function named(a, b, c) {}
eq(named.name, "named");
eq(named.length, 3);
const anon = function(a, b) {};
eq(anon.name, "anon");
eq(anon.length, 2);
const obj = { m(x) {}, get g() { return 1; }, set g(v) {} };
eq(obj.m.name, "m");
eq(Object.getOwnPropertyDescriptor(obj, "g").get.name, "get g");
eq(Object.getOwnPropertyDescriptor(obj, "g").set.name, "set g");
