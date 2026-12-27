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
class MyArray extends Array {
  sum() { return this.reduce((a, b) => a + b, 0); }
}
const a = new MyArray(1, 2, 3);
ok(a instanceof MyArray && a instanceof Array);
eq(a.sum(), 6);
const b = a.map(x => x * 2);
ok(b instanceof MyArray);
eq(b.sum(), 12);

class MyError extends Error {
  constructor(msg, code) { super(msg); this.code = code; this.name = "MyError"; }
}
const e = new MyError("bad", 500);
ok(e instanceof MyError && e instanceof Error);
eq(e.code, 500);
eq(e.message, "bad");
