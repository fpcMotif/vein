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
const o1 = { a: 1 };
Object.preventExtensions(o1);
eq(Object.isExtensible(o1), false);
(function() { "use strict"; throws(TypeError, () => { o1.b = 2; }); })();

const o2 = { a: 1 };
Object.seal(o2);
eq(Object.isSealed(o2), true);
o2.a = 2;
eq(o2.a, 2);
(function() { "use strict"; throws(TypeError, () => { delete o2.a; }); })();

const o3 = { a: 1 };
Object.freeze(o3);
eq(Object.isFrozen(o3), true);
(function() { "use strict"; throws(TypeError, () => { o3.a = 2; }); })();
