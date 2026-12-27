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
let closed = false;
const it = {
  [Symbol.iterator]() {
    let i = 0;
    return {
      next() { return { value: ++i, done: false }; },
      return() { closed = true; return { done: true }; }
    };
  }
};
const [first, second] = it;
eq(first, 1); eq(second, 2);
eq(closed, true);
