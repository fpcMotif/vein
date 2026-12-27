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
function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
eq(fib(15), 610);
function mutualA(n) { return n === 0 ? 1 : mutualB(n - 1); }
function mutualB(n) { return n === 0 ? 0 : mutualA(n - 1); }
eq(mutualA(10), 1);
eq(mutualA(11), 0);
