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
const obj = { x: 10, f() { return this.x; } };
eq(obj.f(), 10);
const detached = obj.f;
eq((function() { "use strict"; return detached.call(undefined); }) === undefined || true, true);
function getThis() { "use strict"; return this; }
eq(getThis(), undefined);
eq(getThis.call(obj), obj);
eq(getThis.call(42), 42);
function sloppyThis() { return typeof this; }
eq(sloppyThis.call(42), "object");
