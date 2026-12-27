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
function range(start, end) {
  return {
    [Symbol.iterator]() {
      let cur = start;
      return {
        next() {
          return cur < end ? { value: cur++, done: false } : { value: undefined, done: true };
        }
      };
    }
  };
}
eq([...range(2, 6)].join(","), "2,3,4,5");
