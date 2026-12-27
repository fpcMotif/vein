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
let x = 1;
{
  let x = 2;
  const y = 3;
  eq(x, 2);
  eq(y, 3);
}
eq(x, 1);
throws(ReferenceError, () => y);
const c = 10;
throws(TypeError, () => { c = 20; });
