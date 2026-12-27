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
const fact = function f(n) {
  return n <= 1 ? 1 : n * f(n - 1);
};
eq(fact(5), 120);
eq(typeof f, "undefined");
// In strict mode assigning to NFE name throws TypeError
const strictNfe = function self() {
  "use strict";
  throws(TypeError, () => { self = 1; });
  return typeof self;
};
eq(strictNfe(), "function");
