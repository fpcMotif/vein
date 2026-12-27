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
let a = 5;
eq(a++, 5);
eq(a, 6);
eq(++a, 7);
eq(a--, 7);
eq(a, 6);
eq(--a, 5);
let s = "10";
eq(++s, 11);
eq(typeof s, "number");
const o = { v: 3 };
eq(o.v++, 3);
eq(o.v, 4);
