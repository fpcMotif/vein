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
const res = ((x) => x * x)(9);
eq(res, 81);
const compose = (f, g) => x => f(g(x));
const double = x => x * 2;
const inc = x => x + 1;
eq(compose(double, inc)(5), 12);
eq(compose(inc, double)(5), 11);
