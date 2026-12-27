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
throws(SyntaxError, () => Function("const a;"));
throws(SyntaxError, () => Function("let a = 1; let a = 2;"));
throws(SyntaxError, () => Function("return 1; // ok inside Function", "1 + * 2"));
throws(SyntaxError, () => Function("'use strict'; var eval = 1;"));
throws(SyntaxError, () => Function("'use strict'; function f(a, a) {}"));
throws(SyntaxError, () => Function("break;"));
throws(SyntaxError, () => Function("continue;"));
