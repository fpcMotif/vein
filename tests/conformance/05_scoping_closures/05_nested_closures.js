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
function makeAdder(a) {
  return function(b) {
    return function(c) {
      return a + b + c;
    };
  };
}
eq(makeAdder(1)(2)(3), 6);

function makePair() {
  let secret = 0;
  return [
    (d) => { secret += d; return secret; },
    () => secret
  ];
}
const [inc, get] = makePair();
eq(inc(5), 5);
eq(inc(7), 12);
eq(get(), 12);
