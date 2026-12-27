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
const o = {};
Object.defineProperty(o, "x", { value: 10, writable: false, enumerable: false, configurable: false });
const d = Object.getOwnPropertyDescriptor(o, "x");
eq(d.value, 10);
eq(d.writable, false);
eq(d.enumerable, false);
eq(d.configurable, false);
eq(Object.keys(o).length, 0);
(function() {
  "use strict";
  throws(TypeError, () => { o.x = 20; });
  throws(TypeError, () => { delete o.x; });
})();
throws(TypeError, () => Object.defineProperty(o, "x", { value: 20 }));
