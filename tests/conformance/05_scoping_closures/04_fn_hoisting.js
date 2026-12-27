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
eq(hoisted(5), 25);
function hoisted(n) { return n * n; }

// Strict mode block-scoped function declarations
(function() {
  "use strict";
  let r1, r2;
  {
    r1 = f();
    function f() { return "inner"; }
  }
  r2 = typeof f;
  eq(r1, "inner");
  eq(r2, "undefined");
})();
