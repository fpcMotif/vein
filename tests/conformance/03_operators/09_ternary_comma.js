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
eq(true ? 1 : 2, 1);
eq(false ? 1 : 2, 2);
eq(false ? 1 : true ? 2 : 3, 2);
let x = 0;
const r = (x += 1, x += 2, x * 10);
eq(r, 30);
eq(x, 3);
