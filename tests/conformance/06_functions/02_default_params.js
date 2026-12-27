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
function f(a = 1, b = a * 2, c = b + 3) { return [a, b, c]; }
eq(f().join(","), "1,2,5");
eq(f(undefined, 10).join(","), "1,10,13");
const rNull = f(null, 0);
eq(rNull[0], null);
eq(rNull[1], 0);
eq(rNull[2], 3);

// Parameter scope is separate from body scope
var x = 1;
function scopeTest(a = () => x) {
  var x = 2;
  return a();
}
eq(scopeTest(), 1);
eq(f.length, 0);
function g(a, b = 1, c) {}
eq(g.length, 1);
